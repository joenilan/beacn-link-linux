#!/usr/bin/python3 -I
"""Take the Rust LinX and the Blood one through the same steps without a window,
on a private desktop with a pretend tray and Studio, and compare what the tray
shows, what gets saved and where sound plays. Started only by check-graph.sh."""
import glob, json, os, re, shutil, signal, subprocess, sys, threading, time
import warnings; warnings.simplefilter("ignore")
import gi
from gi.repository import Gio, GLib

assert os.environ["LINX_PRIVATE_GRAPH"] == "1" and os.environ["XDG_RUNTIME_DIR"] == "/run/linx"
assert not os.path.exists("/dev/snd") and not os.path.exists("/sys/bus")
assert all(os.stat(n).st_rdev == os.stat("/dev/null").st_rdev for n in glob.glob("/dev/bus/usb/*/*"))
WATCHER = "org.kde.StatusNotifierWatcher"
CONFIG = "/tmp/config/linx"
CHANNELS = CONFIG + "/channels"
items = []
loop = GLib.MainLoop()
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
XML = f"""<node><interface name="{WATCHER}">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<signal name="StatusNotifierItemRegistered"><arg type="s"/></signal><signal name="StatusNotifierHostRegistered"/>
</interface></node>"""
def register(_c, sender, _p, _i, method, args, call):
    if method == "RegisterStatusNotifierItem": items.append(args[0] if args[0][0] != "/" else sender)
    call.return_value(None)
def prop(_c, _s, _p, _i, name):
    return {"IsStatusNotifierHostRegistered": GLib.Variant("b", True), "ProtocolVersion": GLib.Variant("i", 0)}.get(name, GLib.Variant("as", items))
bus.register_object("/StatusNotifierWatcher", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], register, prop, None)
threading.Thread(target=loop.run, daemon=True).start()
def watcher(on):
    args = GLib.Variant("(su)", (WATCHER, 4)) if on else GLib.Variant("(s)", (WATCHER,))
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName" if on else "ReleaseName", args, None, 0, 2000)

def until(what, ready, seconds=12):
    end = time.time() + seconds
    while True:
        got = ready()
        if got: return got
        if time.time() > end: raise SystemExit(f"timeout: {which}: {what}\n" + open(f"/tmp/{which}.log").read()[-1500:])
        time.sleep(.05)
def out(*a): return subprocess.run(a, capture_output=True, text=True, timeout=5).stdout
def quiet(*a, **k): return subprocess.Popen(a, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **k)
def plays(track):
    to, source = [], ""
    for line in out("pw-link", "-l").splitlines():
        if not line.startswith(" "): source = line
        elif "|-> " in line and source.startswith(track + ":output_"): to.append(line.split("|-> ")[1].split(":")[0])
    return "+".join(sorted(set(to)))
def call(name, path, interface, method, args, kind=None):
    return bus.call_sync(name, path, interface, method, args, kind and GLib.VariantType(kind), 0, 2000).unpack()

class Tray:
    def __init__(self, name): self.name = name
    def item(self, name=None):
        every = call(self.name, "/StatusNotifierItem", "org.freedesktop.DBus.Properties", "GetAll", GLib.Variant("(s)", ("org.kde.StatusNotifierItem",)))[0]
        return every[name] if name else every
    def menu(self):
        def row(r): return {**r[1], "rows": [row(c) for c in r[2]], "id": r[0]}
        return row(call(self.name, "/MenuBar", "com.canonical.dbusmenu", "GetLayout", GLib.Variant("(iias)", (0, -1, [])))[1])
    def click(self, label):
        def find(r):
            if r.get("label") == label: return r["id"]
            return next((f for f in map(find, r["rows"]) if f is not None), None)
        args = GLib.Variant("(isvu)", (find(self.menu()), "clicked", GLib.Variant("i", 0), 0))
        call(self.name, "/MenuBar", "com.canonical.dbusmenu", "Event", args)
    def shown(self):
        """Everything a desktop would draw. Row numbers and defaults are each program's own."""
        def plain(r):
            p = {k: v for k, v in r.items() if k not in ("id", "rows") and (k, v) not in (("enabled", True), ("visible", True))}
            return [p, [plain(c) for c in r["rows"]]]
        item = {k: v for k, v in self.item().items() if k in ("Category", "Id", "Title", "Status", "Menu", "ItemIsMenu", "ToolTip", "IconPixmap", "AttentionIconPixmap", "OverlayIconPixmap", "WindowId")}
        return json.dumps([item, plain(self.menu())[1]], sort_keys=True, default=list)

def studio(address):
    root = "/sys/devices/pretend/usb1/1-4"
    for d in ("/sys/bus/usb/devices", "/sys/class/sound", "/sys/devices/pretend/sound/card2"): os.makedirs(d)
    for n in range(4):
        os.makedirs(f"{root}/1-4:1.{n}")
        open(f"{root}/1-4:1.{n}/bInterfaceNumber", "w").write(f"{n:02x}\n")
        open(f"{root}/1-4:1.{n}/bAlternateSetting", "w").write(" 0\n")
    for name, text in {"idVendor": "33ae", "idProduct": "4003", "busnum": "1", "devnum": str(address)}.items(): open(f"{root}/{name}", "w").write(text + "\n")
    open(f"{root}/descriptors", "wb").write(bytes.fromhex(open("/descriptors").read()))
    os.symlink("/sys/bus/usb", f"{root}/subsystem")
    os.symlink(f"{root}/1-4:1.0", "/sys/devices/pretend/sound/card2/device")
    os.symlink("/sys/devices/pretend/sound/card2", "/sys/class/sound/card2")
    os.symlink(root, "/sys/bus/usb/devices/1-4")
def answers(frame):
    open("/fake/next", "w").write(frame); os.rename("/fake/next", "/fake/mode")

env = {**os.environ, "LD_LIBRARY_PATH": "/fake/lib"}
commands = {"rust": ["/rust", "--studio", "--headless"], "blood": ["/engine", "--headless"]}
def launch(name): return subprocess.Popen(commands[name], env=env, stdout=open(f"/tmp/{which}.log", "a"), stderr=subprocess.STDOUT)
def other_launch(name): return subprocess.run(commands[name], env=env, capture_output=True, timeout=8).returncode

def steps():
    """One engine's whole run. What it returns must be the same for both."""
    said = []
    def note(what, value): said.append((what, value))
    for d in ("/sys/bus", "/sys/class", "/sys/devices"): shutil.rmtree(d, True)
    shutil.rmtree(CONFIG, True); os.makedirs(CONFIG)
    for name, text in {"seed": "1", "log": "", "mode": "ffffffac"}.items(): open(f"/fake/{name}", "w").write(text)
    os.makedirs("/sys/bus/usb/devices")
    open(f"{CONFIG}/hidden-outputs", "w").write("linx-hidden-outputs=1\n" + b"linx_test_secondary".hex() + "\n")
    items.clear()
    app = launch(which)
    def tray(): return Tray(until("a tray icon", lambda: items and items[-1]))
    t = tray()
    until("the channels", lambda: "linx_link_in_4" in out("pw-cli", "ls", "Node"))
    until("the outputs in the menu", lambda: "BEACN Studio (LinX)" in t.shown())
    until("a settled menu", lambda: '"Waiting for audio"' in t.shown() and "Private speakers" in t.shown())
    note("the tray without a Studio", t.shown())
    t.click("BEACN Studio (LinX)")
    until("LinX as the output", lambda: plays("track_a") == "linx_link_in_1")
    until("its mark", lambda: json.loads(t.shown())[1][3][1][-1][0]["toggle-state"] == 1)
    note("after choosing LinX", t.shown())
    note("another launch of either one", [other_launch(n) for n in commands] + [app.poll()])
    note("only one set of channels", out("pw-cli", "ls", "Node").count('node.name = "linx_link_in_1"'))
    os.rmdir("/sys/bus/usb/devices"); os.removedirs("/sys/bus/usb")
    studio(7)
    until("the Studio", lambda: open("/fake/log").read().count("write 03 000001ac") > 2)
    answers("080000ac05034d7573696300")                      # BEACN App: Music on Link In 3
    until("Music on Link In 3", lambda: plays("track_a") == "linx_link_in_3")
    until("the saved file", lambda: os.path.exists(CHANNELS))
    note("channels", open(CHANNELS).read())
    answers("ffffffac")
    t.click("Stop link")
    until("sound on this PC", lambda: plays("track_a") == "linx_test_primary")
    until("a stopped tray", lambda: "Link disconnected" in t.item("Title"))
    note("the tray when stopped", t.shown())
    log = open("/fake/log").read()
    until("the Studio released", lambda: open("/fake/log").read().endswith("exit 1 = 0\n"))
    t.click("Quit")
    note("quit", app.wait(8))
    note("left behind", sorted(f for f in os.listdir("/run/linx") if "linx-instance" in f))
    # Started again: it remembers, and a polite kill is as good as Quit.
    items.clear(); app = launch(which); tray()
    until("Music back on Link In 3", lambda: plays("track_a") == "linx_link_in_3")
    app.send_signal(signal.SIGTERM)
    note("ended by the desktop", app.wait(8))
    until("sound on this PC again", lambda: plays("track_a") == "linx_test_primary")
    note("channels after that", open(CHANNELS).read())
    # The tray host goes away.
    items.clear(); app = launch(which); tray(); time.sleep(.5)
    watcher(False)
    note("without a tray host", app.wait(8))
    watcher(True)
    # Something else is in the settings file: never replaced.
    note("its files", sorted(os.listdir(CONFIG)))
    return said

which = "setup"; open("/tmp/setup.log", "w")
watcher(True)
running = [quiet("pipewire")]
until("PipeWire", lambda: "linx_test_secondary" in out("pw-cli", "ls", "Node"))
running.append(quiet("wireplumber", "--profile=policy"))
until("a default output", lambda: "linx_test_primary" in out("pw-metadata", "-n", "default"))
props = '{ application.name = "Music" node.name = track_a state.restore-target = false state.restore-props = false }'
running.append(quiet("pw-cat", "--playback", "--raw", "--rate", "48000", "--channels", "2", "--format", "f32", "--properties", props, "-", stdin=open("/dev/zero")))
until("sound", lambda: plays("track_a") == "linx_test_primary")
results = {}
for which in sys.argv[1:]:
    open(f"/tmp/{which}.log", "w")
    out("pw-metadata", "-d", "0", "default.configured.audio.sink")
    until("the usual output", lambda: plays("track_a") == "linx_test_primary")
    results[which] = steps()
    print(f"PASS {which}: {len(results[which])} things noted", flush=True)
for p in running: p.kill()
if len(results) == 2:
    bad = [(a, b) for a, b in zip(*results.values()) if a != b]
    for a, b in bad: print(f"Different: {a[0]}\n  {str(a[1])[-900:]}\n  {str(b[1])[-900:]}")
    if bad: sys.exit(1)
    print(f"PASS both showed the same tray, saved the same files and ended the same way ({len(results['blood'])} comparisons)")
