"""A private desktop with a pretend tray, shortcuts portal and Studio, for
app_check.py and window_check.py. Started only by check-graph.sh."""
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

# ---------- the desktop's keyboard shortcuts ----------
PORTAL, DESKTOP = "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop"
portal = {"calls": [], "session": None, "key": "Ctrl+Alt+M"}
PORTAL_XML = """<node><interface name="org.freedesktop.host.portal.Registry">
<method name="Register"><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/></method></interface>
<interface name="org.freedesktop.portal.GlobalShortcuts"><property name="version" type="u" access="read"/>
<method name="CreateSession"><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
<method name="BindShortcuts"><arg type="o" direction="in"/><arg type="a(sa{sv})" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
</interface></node>"""
def asked(_c, sender, _p, _i, method, args, call):
    args = args.unpack()
    client = sender[1:].replace(".", "_")
    if method == "Register":
        portal["calls"].append([method, args]); return call.return_value(None)
    options = args[-1]
    request = f"{DESKTOP}/request/{client}/{options['handle_token']}"
    if method == "CreateSession":
        portal["session"] = f"{DESKTOP}/session/{client}/{options['session_handle_token']}"
        portal["calls"].append([method, sorted(options)])
        result = {"session_handle": GLib.Variant("s", portal["session"])}
    else:
        portal["calls"].append([method, args[0] == portal["session"], args[1], args[2], sorted(options)])
        said = {"description": GLib.Variant("s", "x"), "trigger_description": GLib.Variant("s", portal["key"])}
        result = {"shortcuts": GLib.Variant("a(sa{sv})", [(args[1][0][0], said)])}
    bus.emit_signal(sender, request, "org.freedesktop.portal.Request", "Response", GLib.Variant("(ua{sv})", (0, result)))
    call.return_value(GLib.Variant("(o)", (request,)))
def press(session=None, name="sound-map"):
    bus.emit_signal(None, DESKTOP, "org.freedesktop.portal.GlobalShortcuts", "Activated",
                    GLib.Variant("(osta{sv})", (session or portal["session"], name, 1, {})))
for interface in Gio.DBusNodeInfo.new_for_xml(PORTAL_XML).interfaces:
    bus.register_object(DESKTOP, interface, asked, lambda *a: GLib.Variant("u", 2), None)
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName", GLib.Variant("(su)", (PORTAL, 4)), None, 0, 2000)

threading.Thread(target=loop.run, daemon=True).start()
def watcher(on):
    args = GLib.Variant("(su)", (WATCHER, 4)) if on else GLib.Variant("(s)", (WATCHER,))
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName" if on else "ReleaseName", args, None, 0, 2000)

state = {"which": "setup"}   # whose turn it is, for the logs
def until(what, ready, seconds=12):
    end = time.time() + seconds
    while True:
        got = ready()
        if got: return got
        if time.time() > end: raise SystemExit(f"timeout: {state['which']}: {what}\n" + open(f"/tmp/{state['which']}.log").read()[-1500:])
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
def launch(name): return subprocess.Popen(commands[name], env=env, stdout=open(f"/tmp/{state['which']}.log", "a"), stderr=subprocess.STDOUT)
def other_launch(name): return subprocess.run(commands[name], env=env, capture_output=True, timeout=8).returncode

def start_sound():
    open("/tmp/setup.log", "w")
    watcher(True)
    running = [quiet("pipewire")]
    until("PipeWire", lambda: "linx_test_secondary" in out("pw-cli", "ls", "Node"))
    running.append(quiet("wireplumber", "--profile=policy"))
    until("a default output", lambda: "linx_test_primary" in out("pw-metadata", "-n", "default"))
    props = '{ application.name = "Music" node.name = track_a state.restore-target = false state.restore-props = false }'
    running.append(quiet("pw-cat", "--playback", "--raw", "--rate", "48000", "--channels", "2", "--format", "f32", "--properties", props, "-", stdin=open("/dev/zero")))
    until("sound", lambda: plays("track_a") == "linx_test_primary")
    return running
