"""Private KWin integration test for the ignored GPUI graphical_primary case."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import time

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

HOME = Path(os.environ["HOME"])
if not (os.environ.get("LINX_PRIVATE_DESKTOP_TEST") == "1"
        and os.environ.get("WAYLAND_DISPLAY") == "linx-private-focus"
        and HOME == Path(os.environ["XDG_RUNTIME_DIR"])
        and os.environ["DBUS_SESSION_BUS_ADDRESS"].split(",")[0] == f"unix:path={HOME}/bus"
        and (HOME / "bus").is_socket() and (HOME / "linx-private-focus").is_socket()):
    raise SystemExit("Run through check-focus.sh --primary")

DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
WATCHER = "org.kde.StatusNotifierWatcher"
SNI = "org.kde.StatusNotifierItem"
PORTAL = "org.freedesktop.portal.Desktop"
ROOT = "/org/freedesktop/portal/desktop"
SHORTCUTS = "org.freedesktop.portal.GlobalShortcuts"
PROPERTIES = "org.freedesktop.DBus.Properties"
OBS = "io.github.linx.PrivateTest"
TEST = "link_ui::private_desktop::graphical_primary"


def interface(dest, path, iface):
    return dbus.Interface(bus.get_object(dest, path), iface)


def until(predicate, label, seconds=6):
    deadline = time.monotonic() + seconds
    loop = GLib.MainContext.default()
    while time.monotonic() < deadline:
        while loop.pending():
            loop.iteration(False)
        if predicate():
            return
        time.sleep(.01)
    raise RuntimeError(f"Timed out waiting for {label}")


def settle(seconds=.4):
    end = time.monotonic() + seconds
    until(lambda: time.monotonic() >= end, "quiet interval", seconds + 1)


class Watcher(dbus.service.Object):
    def __init__(self):
        super().__init__(bus, "/StatusNotifierWatcher")
        self.items = []
        self.name = dbus.service.BusName(WATCHER, bus=bus, do_not_queue=True)

    @dbus.service.method(WATCHER, in_signature="s")
    def RegisterStatusNotifierItem(self, service):
        self.items.append(str(service))

    @dbus.service.method(PROPERTIES, in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        assert (iface, prop) == (WATCHER, "IsStatusNotifierHostRegistered")
        return dbus.Boolean(True)

    def menu(self):
        return interface(self.items[-1], "/MenuBar", "com.canonical.dbusmenu")

    def entries(self):
        _, (_, _, rows) = self.menu().GetLayout(0, 1, [])
        return {props.get("label"): (key, props.get("enabled", True)) for key, props, _ in rows}

    def click(self, label, token=None):
        key, enabled = self.entries()[label]
        assert enabled, label
        if token:
            item = interface(self.items[-1], "/StatusNotifierItem", SNI)
            item.ProvideXdgActivationToken(token)
        self.menu().Event(key, "clicked", dbus.Int32(0), dbus.UInt32(0))


class Versioned(dbus.service.Object):
    @dbus.service.method(PROPERTIES, in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        return {"version": dbus.UInt32(1)}

    @dbus.service.method(PROPERTIES, in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        assert prop == "version"
        return dbus.UInt32(1)


class Session(Versioned):
    @dbus.service.signal("org.freedesktop.portal.Session", signature="a{sv}")
    def Closed(self, options):
        pass


class Portal(Versioned):
    def __init__(self):
        super().__init__(bus, ROOT)
        self.name = dbus.service.BusName(PORTAL, bus=bus, do_not_queue=True)
        self.binds = 0
        self.clients = []
        self.result = "bound"

    @dbus.service.method("org.freedesktop.host.portal.Registry", in_signature="sa{sv}",
                         sender_keyword="sender")
    def Register(self, app, options, sender=None):
        assert app == "io.github.linx"
        self.clients.append(sender)

    def respond(self, options, data, status=0):
        path = f"{ROOT}/request/{self.owner}/{options['handle_token']}"
        signal = dbus.lowlevel.SignalMessage(path, "org.freedesktop.portal.Request", "Response")
        signal.append(status, data, signature="ua{sv}")
        def reply():
            bus.send_message(signal)
            return False

        GLib.idle_add(reply)
        return path

    @dbus.service.method(SHORTCUTS, in_signature="a{sv}", out_signature="o",
                         sender_keyword="sender")
    def CreateSession(self, options, sender=None):
        assert sender == self.clients[-1]
        self.owner = sender[1:].replace(".", "_")
        self.path = f"{ROOT}/session/{self.owner}/{options['session_handle_token']}"
        self.session = Session(bus, self.path)
        return self.respond(options, {"session_handle": self.path})

    @dbus.service.method(SHORTCUTS, in_signature="oa(sa{sv})sa{sv}", out_signature="o",
                         sender_keyword="sender")
    def BindShortcuts(self, session, shortcuts, parent, options, sender=None):
        assert session == self.path and sender == self.clients[-1] and not parent
        (key, info), = shortcuts
        assert key == "sound-map" and info["preferred_trigger"] == "CTRL+ALT+M"
        self.binds += 1
        if self.result == "deny":
            return self.respond(options, {}, 1)
        rows = [] if self.result == "empty" else [
            (key, {"description": info["description"], "trigger_description": "Super+F9"})]
        return self.respond(options, {"shortcuts": dbus.Array(rows, signature="(sa{sv})")})

    @dbus.service.signal(SHORTCUTS, signature="osta{sv}")
    def Activated(self, session, shortcut, stamp, options):
        pass

    def press(self, shortcut="sound-map", session=None):
        self.Activated(session or self.path, shortcut, time.monotonic_ns() // 1000000, {})


class Windows(dbus.service.Object):
    """Observe compositor events independently of LinX's own acknowledgements."""
    def __init__(self):
        super().__init__(bus, "/Windows")
        self.name = dbus.service.BusName(OBS, bus=bus, do_not_queue=True)
        self.ready = False
        self.live = {}
        self.initial_frames = {}
        self.events = []
        self.active = None

    def script(self, code, name):
        path = HOME / (name + ".js")
        path.write_text(code)
        scripting = interface("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting")
        number = scripting.loadScript(str(path))
        assert number >= 0
        interface("org.kde.KWin", f"/Scripting/Script{number}", "org.kde.kwin.Script").run()

    def observe(self):
        self.script("""
            function notify(event, w) {
                const r = w ? w.frameGeometry : null;
                callDBus("io.github.linx.PrivateTest", "/Windows", "io.github.linx.PrivateTest",
                         "Notice", JSON.stringify([event, w ? String(w.internalId) : "",
                            w ? w.pid : 0, w ? w.caption : "", w ? w.minimized : false,
                            r ? [String(w.resourceClass), r.width, r.height] : null]));
            }
            workspace.windowAdded.connect(w => {
                notify("add", w);
                w.minimizedChanged.connect(() => notify("min", w));
            });
            workspace.windowRemoved.connect(w => notify("remove", w));
            workspace.windowActivated.connect(w => notify("focus", w));
            notify("ready", null);
        """, "observer")
        until(lambda: self.ready, "KWin observer")

    @dbus.service.method(OBS, in_signature="s")
    def Notice(self, message):
        event, key, pid, caption, minimized, frame = json.loads(message)
        self.events.append((event, key, pid, caption, minimized))
        if event == "ready":
            self.ready = True
        elif event == "focus":
            self.active = key
        elif event == "remove":
            self.live.pop(key, None)
            self.initial_frames.pop(key, None)
        else:
            self.live[key] = (pid, caption, minimized)
            if event == "add":
                self.initial_frames[key] = frame


LOG = HOME / "primary.log"
HIDDEN = "(None, false, false)"
CONSOLE = "(Some(true), false, false)"
MAP = "(Some(true), true, false)"
NATIVE_MAP = "(None, false, true)"


def owners():
    return [s.removeprefix("Private desktop ") for s in LOG.read_text().splitlines()
            if s.startswith("Private desktop ")]


def owner(state):
    until(lambda: owners()[-1:] == [state], f"owner {state}")


def identity(pid):
    root = Path("/proc") / str(pid)
    fields = (root / "stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[19]), (root / "exe").resolve(strict=True)


def child(args, **kwargs):
    proc = subprocess.Popen(args, **kwargs)
    proc.started = identity(proc.pid)
    return proc


def start(mode, output, **env):
    return child([os.environ["LINX_TEST_BIN"], "--ignored", "--exact", TEST, "--nocapture"],
                 env=dict(os.environ, LINX_TEST_LAUNCH=mode, **env), stdout=output, stderr=output)


def stop(proc):
    if proc.poll() is None:
        assert proc.started == identity(proc.pid)
        proc.terminate()
        try:
            proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            assert proc.started == identity(proc.pid)
            proc.kill()
            proc.wait()


@contextmanager
def primary(mode="login", binding="bound", tray=True, **env):
    portal.result = binding
    binds, items = portal.binds, len(watcher.items)
    with LOG.open("w") as output:
        proc = start(mode, output, **env)
    try:
        until(lambda: portal.binds > binds and (not tray or len(watcher.items) > items),
              "tray and portal setup")
        text = {"bound": "sound-map = Super+F9", "deny": "shortcut unavailable",
                "empty": "no Sound Map binding"}[binding]
        until(lambda: text in LOG.read_text(), "shortcut result")
        if tray:
            until(lambda: watcher.entries().get("Sound map", (0, False))[1], "running tray")
        yield proc
        until(lambda: proc.poll() is not None, "primary quit")
        assert proc.returncode == 0
        assert portal.binds == len(portal.clients) == binds + 1
        assert len(watcher.items) == items + int(tray)
        until(lambda: not windows.live, "window cleanup")
    except BaseException:
        print(LOG.read_text()[-1800:], windows.events[-8:])
        raise
    finally:
        stop(proc)


def launch(mode, token=None):
    proc = start(mode, subprocess.DEVNULL, **({"XDG_ACTIVATION_TOKEN": token} if token else {}))
    try:
        until(lambda: proc.poll() is not None, "secondary acknowledgement")
        assert proc.returncode == 0
    finally:
        stop(proc)


@contextmanager
def issuer(expect_return=False):
    # Real compositor token via an inherited socket. Never print the token.
    rx, tx = socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM)
    with rx, tx:
        env = dict(os.environ)
        if expect_return:
            env["LINX_TEST_FOCUS_RETURN"] = "1"
        source = child([env["LINX_TEST_ISSUER"]], stdin=tx, env=env)
        try:
            rx.settimeout(5)
            token = rx.recv(4096)
            assert 0 < len(token) <= 4095
            yield token.decode(), source, rx
            until(lambda: source.poll() is not None, "issuer keyboard focus")
            assert source.returncode == 0, source.returncode
            until(lambda: not any(pid == source.pid for pid, _, _ in windows.live.values()),
                  "issuer cleanup")
        finally:
            stop(source)


def show(origin):
    with issuer() as (token, _, _):
        if origin == "tray":
            watcher.click("Open LinX", token)
        else:
            launch("show", token)
        owner(CONSOLE)
    until(lambda: len(windows.live) == 1 and windows.active in windows.live, "focused console")
    pid, caption, minimized = windows.live[windows.active]
    assert caption == "LinX · Guarded routing" and not minimized
    assert Path(f"/proc/{pid}/exe").resolve() == Path(os.environ["LINX_BLOOD_CONTROL"])
    return pid


def sound_map(origin, dismiss):
    expect_reuse = os.environ.get("LINX_EXPECT_GPU_REUSE") == "1"
    if expect_reuse:
        before = LOG.read_text().count("LINX_MAP_SHARED")
    with issuer(True) as (token, client, rx):
        if origin == "tray":
            watcher.click("Sound map", token)
        elif origin == "launch":
            launch("map", token)
        else:
            portal.press()
        owner(MAP)
        assert rx.recv(2) == b"L"
        settle(.25)
        assert client.poll() is None and owners()[-1] == MAP
        if expect_reuse:
            assert LOG.read_text().count("LINX_MAP_SHARED") == before + 1, origin
        dismiss()
        owner(CONSOLE)


def close_console(pid):
    windows.script("""
        for (const w of workspace.windowList())
            if (w.pid == %d) w.closeWindow();
    """ % pid, f"close-{pid}")
    until(lambda: not windows.live, "console close")
    owner(HIDDEN)


def shortcut_dismiss():
    # Two more presses reverse a dismissal. There must be no focus flicker.
    before = owners()
    portal.press()
    portal.press()
    settle(.5)
    assert owners() == before
    portal.press()


def pause_and_dismiss():
    watcher.click("Stop link")
    until(lambda: not watcher.entries()["Sound map"][1], "paused tray")
    assert owners()[-1] == MAP
    portal.press()


def inactive_shortcut():
    previous = owners()
    portal.press()
    settle()
    assert owners() == previous


def native_console(proc, minimized):
    until(lambda: len(windows.live) == 1 and any(
        pid == proc.pid and hidden == minimized for pid, _, hidden in windows.live.values()
    ), "native console")


def overlapping_opens(proc, blood_pid=None):
    # Queue both fully framed secondary requests before the next primary
    # tick. Each destination gets its own fresh, private compositor token.
    with issuer() as (map_token, map_src, _), issuer() as (show_token, show_src, _):
        with socket.socket(socket.AF_UNIX) as first, socket.socket(socket.AF_UNIX) as second:
            fd = os.pidfd_open(proc.pid)
            try:
                assert proc.poll() is None and proc.started == identity(proc.pid)
                signal.pidfd_send_signal(fd, signal.SIGSTOP)
                try:
                    until(lambda: "\nState:\tT" in Path(f"/proc/{proc.pid}/status").read_text(),
                          "private primary paused")
                    for peer, dest, token in [(first, 2, map_token), (second, 1, show_token)]:
                        peer.settimeout(3)
                        peer.connect(str(HOME / "linx-instance.sock"))
                        payload = token.encode()
                        peer.sendall(bytes((0, dest)) + len(payload).to_bytes(2, "little") + payload)
                        peer.shutdown(socket.SHUT_WR)
                finally:
                    signal.pidfd_send_signal(fd, signal.SIGCONT)
            finally:
                os.close(fd)
            for peer in (first, second):
                assert peer.recv(3, socket.MSG_WAITALL) == b"ok\n"
        if blood_pid is None:
            owner(NATIVE_MAP)
            settle()
            assert all(pid in (proc.pid, map_src.pid, show_src.pid)
                       for pid, _, _ in windows.live.values())
            launch("map")
            owner(HIDDEN)
        else:
            owner(CONSOLE)
            settle(.6)
            assert owners()[-1] == CONSOLE
            assert not any(state.endswith("true)") for state in owners())
    if blood_pid is None:
        native_console(proc, False)
        assert CONSOLE not in owners()
    else:
        until(lambda: len(windows.live) == 1 and windows.active in windows.live
              and windows.live[windows.active][0] == blood_pid, "original console after Show")


def denied_focus(pid):
    # A compositor can ignore a well-formed but unissued token. The existing
    # console must not steal focus, retry or launch another owner.
    with issuer() as (fresh, source, _):
        launch("show", "linx-private-unissued")
        settle(.65)
        assert source.poll() is None and owners()[-1] == CONSOLE
        assert windows.live[windows.active][0] == source.pid
        assert sorted(w[0] for w in windows.live.values()) == sorted([pid, source.pid])
        launch("show", fresh)
    until(lambda: windows.active in windows.live and windows.live[windows.active][0] == pid,
          "fresh Show after focus denial")


def lose_companion(primary_pid, pid):
    # Pin this fixture's direct child before opening the layer. Never
    # select or signal a process by name, title or numeric PID alone.
    fd = os.pidfd_open(pid)
    try:
        initial = identity(pid)
        assert initial[0] == primary_pid and initial[2] == Path(os.environ["LINX_BLOOD_CONTROL"])
        with issuer(True) as (_, source, rx):
            portal.press()
            owner(MAP)
            assert rx.recv(2) == b"L" and source.poll() is None
            assert identity(pid) == initial
            signal.pidfd_send_signal(fd, signal.SIGKILL)
            owner(HIDDEN)
        until(lambda: not windows.live, "dead companion removal")
    finally:
        os.close(fd)


def run():
    # A large inventory fills the display socket while the renderer starts.
    # Delay only the exec, keeping the PID and all inherited sockets. The
    # actual console must still render, acknowledge and own the window.
    delayed = HOME / "slow-console"
    console = os.environ["LINX_BLOOD_CONTROL"]
    delayed.write_text("#!/usr/bin/python3 -I\nimport os, time\n"
                       "time.sleep(2.6)\n"
                       f"os.execv({console!r}, [{console!r}])\n")
    delayed.chmod(0o700)
    with primary("console", LINX_BLOOD_CONTROL=str(delayed)) as proc:
        until(lambda: len(windows.live) == 1, "slow first window")
        pid = next(iter(windows.live.values()))[0]
        assert pid != proc.pid, "slow startup incorrectly selected native fallback"
        assert identity(pid)[::2] == (proc.pid, Path(console))
        owner(CONSOLE)
        assert show("launch") == pid
        watcher.click("Quit")
    print("PASS delayed first frame keeps one Blood owner and handles Show", flush=True)

    with primary() as proc:
        launch("hidden")
        owner(HIDDEN)
        assert not windows.live
        pid = show("tray")
        assert show("launch") == pid
        print("PASS hidden login, hidden secondary, tray Show and second-launch focus", flush=True)
        denied_focus(pid)
        print("PASS denied token keeps issuer focused, fresh Show recovers", flush=True)
        overlapping_opens(proc, pid)
        print("PASS simultaneous Map and Show return to the original Blood owner", flush=True)
        before = owners()
        portal.press("other")
        settle()
        portal.press(session=ROOT + "/session/foreign/test")
        settle()
        assert owners() == before
        sound_map("shortcut", shortcut_dismiss)
        print("PASS rebound key, session and ID filters, rapid toggles and focus return", flush=True)
        sound_map("tray", lambda: launch("map"))
        sound_map("launch", lambda: watcher.click("Sound map"))
        sound_map("shortcut", lambda: launch("show"))
        assert show("tray") == pid
        print("PASS tray and second-launch Map in both directions", flush=True)
        close_console(pid)
        assert proc.poll() is None
        reopened = show("launch")
        assert reopened != pid
        close_console(reopened)
        assert proc.poll() is None
        assert show("tray") not in (pid, reopened)
        print("PASS close and reopen by launch and tray with original primary", flush=True)
        sound_map("shortcut", pause_and_dismiss)
        inactive_shortcut()
        assert not any(state.endswith("true)") for state in owners())
        watcher.click("Quit")
    print("PASS pause during map, shortcut dismissal while paused, Quit", flush=True)

    with primary("console"):
        owner(CONSOLE)
        portal.session.Closed({})
        settle()
        inactive_shortcut()
        sound_map("launch", lambda: launch("map"))
        watcher.click("Quit")
    print("PASS portal closure leaves second-launch Map available", flush=True)

    with primary("console", "deny"):
        owner(CONSOLE)
        inactive_shortcut()
        sound_map("tray", lambda: watcher.click("Sound map"))
        watcher.click("Quit")
    print("PASS denied shortcut leaves tray Map available", flush=True)

    with primary("console", "empty", LINX_BLOOD_CONTROL=str(HOME / "missing")) as proc:
        native_console(proc, False)
        inactive_shortcut()
        with issuer() as (token, _, _):
            launch("show", token)
        native_console(proc, False)
        overlapping_opens(proc)
        print("PASS simultaneous native Map and Show with one GPUI owner", flush=True)
        watcher.click("Quit")
    print("PASS missing binding, failed child spawn and native Show fallback", flush=True)

    with primary("unowned") as proc:
        native_console(proc, False)
        settle()
        assert owners() == [HIDDEN] and not (HOME / "linx-instance.sock").exists()
        watcher.click("Quit")
    print("PASS no instance guard leaves control disabled", flush=True)

    with primary("console", LINX_BLOOD_MONITOR=os.environ["LINX_BLOOD_CONTROL"]) as proc:
        until(lambda: len(windows.live) == 2 and any(
            pid == proc.pid for pid, _, _ in windows.live.values()), "native and read-only windows")
        viewers = [(pid, title) for pid, title, _ in windows.live.values() if pid != proc.pid]
        assert len(viewers) == 1 and viewers[0][1] == "LinX · Read-only monitor"
        assert identity(viewers[0][0])[0] == proc.pid and owners() == [HIDDEN]
        viewer = next(key for key, w in windows.live.items() if w[0] == viewers[0][0])
        assert windows.initial_frames[viewer] == ["io.github.linx.monitor", 788, 568], windows.initial_frames[viewer]
        watcher.click("Quit")
    print("PASS conflicting modes allow only the read-only companion", flush=True)

    with primary("console", LINX_BLOOD_CONTROL=os.environ["LINX_TEST_ISSUER"]) as proc:
        owner("(Some(false), false, false)")
        native_console(proc, False)
        assert "timed out" in LOG.read_text().lower()
        assert CONSOLE not in owners()
        watcher.click("Quit")
    print("PASS unresponsive desktop times out before native fallback", flush=True)

    with primary() as proc:
        with issuer(True) as (token, _, rx):
            launch("map", token)
            owner(NATIVE_MAP)
            assert rx.recv(2) == b"L"
            settle()
            launch("map")
            owner(HIDDEN)
        print("PASS native Map with a hidden primary and no companion", flush=True)
        lose_companion(proc.pid, show("tray"))
        assert proc.poll() is None
        print("PASS abrupt companion loss during shortcut Map with focus return", flush=True)
        pid = show("tray")
        close_console(pid)
        bus.release_name(WATCHER)
    print("PASS hidden primary quits on tray loss", flush=True)

    with primary(tray=False) as proc:
        native_console(proc, True)
        with issuer() as (token, _, _):
            launch("show", token)
        native_console(proc, False)
        stop(proc)
    print("PASS login without tray minimizes, second launch restores", flush=True)


def bundle_trial(desktop, geometry, click):
    """Run the actual release binaries without injected client or library paths."""
    from shlex import split
    assert not {"LINX_BLOOD_CONTROL", "LINX_WAYLAND_ACTIVATION", "LD_LIBRARY_PATH"} & os.environ.keys()
    normal = ["/bundle/linx", "--studio", "--blood-desktop"]

    @contextmanager
    def session(args):
        previous = len(watcher.items)
        with LOG.open("w") as output:
            proc = child(args, stdout=output, stderr=output)
        try:
            until(lambda: len(watcher.items) > previous, "tray startup")
            yield proc
            watcher.click("Quit")
            until(lambda: proc.poll() is not None, "normal shutdown")
            assert proc.returncode == 0
            until(lambda: not windows.live, "window cleanup")
        except BaseException:
            print(LOG.read_text()[-1300:])
            raise
        finally:
            stop(proc)

    def secondary():
        result = subprocess.run(normal, capture_output=True, timeout=4, check=True)
        assert b"already running" in result.stderr

    def login():
        line, = (s for s in desktop.read_text().splitlines() if s.startswith("Exec="))
        return split(line[5:])

    with session(normal) as proc:
        x, y = geometry(proc, "io.github.linx")
        pid = next(iter(windows.live.values()))[0]
        assert "/bundle/libwgpu_native.so" in Path(f"/proc/{pid}/maps").read_text()
        secondary()
        settle()
        assert [v[0] for v in windows.live.values()] == [pid]
        click(x, y, 674, 28)
        click(x, y, 362, 220)
        until(desktop.exists, "enable at login")
        hidden = login()
        assert hidden == normal + ["--start-hidden"], hidden
        click(x, y, 362, 270)
        until(lambda: "--headless" in login(), "background at login")
        headless = login()
        assert headless == normal + ["--headless"], headless
        print("PASS local wgpu, one viewer after second launch, both Settings login entries")

    for args in (hidden, headless):
        with session(args) as proc:
            settle()
            assert not windows.live
            if args == hidden:
                watcher.click("Open LinX")
            else:
                secondary()
            until(lambda: len(windows.live) == 1, "opening after " + args[-1])
            pid = next(iter(windows.live.values()))[0]
            assert identity(pid)[::2] == (proc.pid, Path("/bundle/linx-console"))
            assert login() == headless
            print("PASS", args[-1], "followed by Blood desktop")

    for args in (normal[:2], ["/fallback/linx", *normal[1:]]):
        with session(args) as proc:
            until(lambda: len(windows.live) == 1, "GPUI console", 10)
            settle()
            assert [v[0] for v in windows.live.values()] == [proc.pid]
            assert login() == headless
            print("PASS native window with", args)


def settings_trial():
    # Only check-settings.sh mounts these executables and an empty /run.
    assert HOME == Path("/run/linx") and "DISPLAY" not in os.environ
    assert not Path("/run/user").exists() and not Path("/dev/snd").exists()
    assert all(line.split(":")[0].strip() == "lo" for line in Path("/proc/net/dev").read_text().splitlines()[2:])
    desktop = Path(os.environ["XDG_CONFIG_HOME"]) / "autostart/io.github.linx.desktop"
    updates = Path(os.environ["XDG_CONFIG_HOME"]) / "linx/updates"

    def geometry(proc, app_id):
        until(lambda: len(windows.live) == 1, "one console")
        window = next(iter(windows.live))
        pid = windows.live[window][0]
        viewer = "/bundle/linx-console" if os.environ.get("LINX_TEST_BUNDLE") else "/console"
        assert identity(pid)[::2] == (proc.pid, Path(viewer))
        assert windows.initial_frames[window][0] == app_id, windows.initial_frames[window]
        windows.script("""
            for (const w of workspace.windowList()) if (w.pid == %d) {
                const r = w.frameGeometry;
                callDBus("io.github.linx.PrivateTest", "/Windows", "io.github.linx.PrivateTest",
                         "Notice", JSON.stringify(["rect", "bounds", 0,
                         JSON.stringify([r.x,r.y,r.width,r.height]), false, null]));
            }
        """ % pid, "geometry-%d" % pid)
        until(lambda: "bounds" in windows.live, "frame origin")
        x, y, w, h = json.loads(windows.live.pop("bounds")[1])
        assert (w, h) == (788, 568)
        settle()
        return x, y

    def changes():
        return [line for line in LOG.read_text().splitlines() if line.startswith("Private settings")]

    def click_at(x, y, px, py):
        for a, b, button in [(x + px, y + py, -1), (-1, -1, 1), (-1, -1, 0)]:
            ctl.stdin.write(f"{a} {b} {button}\n")
            ctl.stdin.flush()
            assert ctl.stdout.readline().strip() == "ok"
            settle(.07)
        settle(.32)

    def click(px, py):
        click_at(x, y, px, py)

    with subprocess.Popen(["/control"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as ctl:
        if os.environ.get("LINX_TEST_BUNDLE") == "1":
            return bundle_trial(desktop, geometry, click_at)
        reopen = "Reopen read-only monitor"
        with primary("login", LINX_BLOOD_MONITOR="/console") as proc:
            x, y = geometry(proc, "io.github.linx.monitor")
            assert reopen not in watcher.entries()
            for _ in range(2):
                pid = next(iter(windows.live.values()))[0]
                close_console(pid)
                until(lambda: watcher.entries().get(reopen, (0, False))[1], "closed reader menu")
                assert not Path(f"/proc/{pid}").exists()
                assert proc.poll() is None and watcher.entries()["Sound map"][1]
                watcher.click(reopen)
                x, y = geometry(proc, "io.github.linx.monitor")
                until(lambda: reopen not in watcher.entries(), "active reader menu")
                assert len(windows.live) == 1 and owners() == [HIDDEN]
                replacement, title, _ = next(iter(windows.live.values()))
                assert replacement != pid and title == "LinX · Read-only monitor"
            print("PASS two tray reopens with one primary, no duplicate viewer or guarded owner")
            click(674, 28)
            before = changes()
            for point in [(362, 170), (362, 220), (362, 270), (596, 365), (624, 425), (614, 478)]:
                click(*point)
            assert proc.poll() is None and not desktop.exists()
            assert changes() == before and "mode=off" in updates.read_text()
            watcher.click("Quit")
        print("PASS read-only Settings cannot change preferences, check or quit")
        with primary("console") as proc:
            owner(CONSOLE)
            x, y = geometry(proc, "io.github.linx")
            assert reopen not in watcher.entries()
            click(674, 28)
            click(362, 270)
            assert not desktop.exists()
            click(362, 220)
            until(desktop.exists, "enable at login")
            assert " --start-hidden" in desktop.read_text() and " --headless" not in desktop.read_text()
            click(362, 270)
            until(lambda: " --headless" in desktop.read_text(), "background login")
            assert " --start-hidden" not in desktop.read_text()
            click(362, 220)
            until(lambda: not desktop.exists(), "disable autostart")
            print("PASS enable, background, disable and gated background")
            before = changes()[-1]
            click(362, 170)
            until(lambda: changes()[-1] != before, "auto-connect worker change")
            click(362, 170)
            until(lambda: changes()[-1] == before, "auto-connect worker restore")
            print("PASS connect on launch round trip")
            click(596, 365)
            until(lambda: "Failed" in changes()[-1], "offline check feedback")
            print("PASS manual update check with network isolated")
            click(624, 425)
            until(lambda: "mode=notify" in updates.read_text(), "notify")
            click(624, 425)
            until(lambda: "mode=off" in updates.read_text(), "off")
            print("PASS automatic check preferences")
            click(640, 98)
            assert proc.poll() is None
            click(674, 28)
            click(614, 478)
            until(lambda: proc.poll() is not None, "Quit LinX")
        print("PASS dismiss, reopen and Quit through real primary")
        ctl.stdin.close()


watcher = Watcher()
portal = Portal()
windows = Windows()
windows.observe()
if os.environ.get("LINX_PRIVATE_SETTINGS_TEST") == "1":
    settings_trial()
else:
    run()
