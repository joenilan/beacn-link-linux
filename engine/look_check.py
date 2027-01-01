#!/usr/bin/python3 -I
"""The Blood LinX with its real window on a private virtual KWin, which is asked
what is on the screen after every step. Started only by check-graph.sh."""
import sys; sys.path.insert(0, "/")
from app_tools import *

state["which"] = "blood"
os.environ["__EGL_VENDOR_LIBRARY_FILENAMES"] = env["__EGL_VENDOR_LIBRARY_FILENAMES"] = "/usr/share/glvnd/egl_vendor.d/50_mesa.json"
env.update({"WAYLAND_DISPLAY": "linx-look", "XDG_SESSION_TYPE": "wayland", "LINX_BLOOD_CONTROL": "/window/linx-console",
            "LD_LIBRARY_PATH": "/fake/lib:/window:/window/lib", "VK_DRIVER_FILES": "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json"})
def log(): return open("/tmp/blood.log").read()
told = []
bus.register_object("/Look", Gio.DBusNodeInfo.new_for_xml('<node><interface name="io.linx.Look"><method name="Seen"><arg type="s" direction="in"/></method></interface></node>').interfaces[0],
    lambda _c, _s, _p, _i, _m, args, reply: (told.append(json.loads(args.unpack()[0])), reply.return_value(None)), None, None)
open("/tmp/look.js", "w").write("""callDBus("%s", "/Look", "io.linx.Look", "Seen", JSON.stringify(workspace.windowList().map(w =>
    [w.caption, w.active, w.visible !== false && !w.minimized, Math.round(w.frameGeometry.width), Math.round(w.frameGeometry.height), w.layer, String(w.resourceClass)])))""" % bus.get_unique_name())
def seen():
    """Every window: its title, whether it has the keyboard, whether it shows, its size and layer.
    The Sound map has no title: a full-screen sheet above everything, holding the keyboard."""
    told.clear()
    name = str(time.monotonic_ns())
    number = call("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "loadScript", GLib.Variant("(ss)", ("/tmp/look.js", name)))[0]
    call("org.kde.KWin", f"/Scripting/Script{number}", "org.kde.kwin.Script", "run", None)
    got = until("KWin's answer", lambda: told)[0]
    call("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", GLib.Variant("(s)", (name,)))
    return [w for w in got if "linx" in w[6]]
def windows(): return [p for p in os.listdir("/proc") if p.isdigit() and os.path.exists(f"/proc/{p}/exe") and os.readlink(f"/proc/{p}/exe").endswith("linx-console")]

open("/tmp/blood.log", "w")
kwin = subprocess.Popen(["kwin_wayland", "--virtual", "--no-lockscreen", "--no-global-shortcuts", "--no-kactivities", "--width", "1280", "--height", "800",
    "--socket", "linx-look"], stdout=open("/tmp/kwin.log", "w"), stderr=subprocess.STDOUT, env={**os.environ, "QT_FORCE_STDERR_LOGGING": "1"})
until("a compositor", lambda: os.path.exists("/run/linx/linx-look"), 20); time.sleep(1)
running = start_sound()
os.makedirs(CONFIG); studio(7)
for name, text in {"seed": "1", "log": "", "mode": "080000ac05014d7573696300"}.items(): open(f"/fake/{name}", "w").write(text)
app = subprocess.Popen(["/engine", "--studio"], env=env, stdout=open("/tmp/blood.log", "a"), stderr=subprocess.STDOUT)
t = Tray(until("a tray icon", lambda: items and items[-1]))
until("the shortcut", lambda: "the Sound map shortcut is" in log())
if kwin.poll() is not None: raise SystemExit(f"KWin ended ({kwin.returncode})\n" + open("/tmp/kwin.log").read()[-2500:])
first = until("the window", seen, 15)
assert len(first) == 1 and first[0][1] and first[0][2], first
time.sleep(1)
press()
opened = until("the Sound map", lambda: (w := seen()) and any(x[3:5] == [1280, 800] for x in w) and w)
press()
until("the map gone", lambda: seen() == first or [x[:1] + x[3:] for x in seen()] == [x[:1] + x[3:] for x in first])
t.click("Sound map")
until("the map from the tray", lambda: any(x[3:5] == [1280, 800] for x in seen()))
t.click("Sound map")
until("only the window", lambda: len(seen()) == 1)
t.click("Quit")
assert app.wait(8) == 0 and not windows(), log()
until("an empty screen", lambda: not seen())
# The shortcut alone, from the tray.
items.clear(); app = subprocess.Popen(["/engine", "--headless"], env=env, stdout=open("/tmp/blood.log", "a"), stderr=subprocess.STDOUT)
until("a tray icon", lambda: items); time.sleep(1)
assert not seen() and not windows(), "started in the tray with a window"
press(); began = time.time()
until("the map from nothing", lambda: any(x[3:5] == [1280, 800] for x in seen()), 15)
took = time.time() - began
time.sleep(.5); assert len(seen()) == 1, ("more than the map", seen())
press(); until("nothing left", lambda: not seen() and not windows())
assert app.poll() is None, log()
press(); until("the map again", lambda: any(x[3:5] == [1280, 800] for x in seen()), 15)
t = Tray(items[-1]); t.click("Open LinX")
until("the window in place of the map", lambda: [x[1:5] for x in seen()] == [x[1:5] for x in first], 15)
press(); until("the map over the window", lambda: len(seen()) == 2)
press(); until("the window still there", lambda: [x[1:5] for x in seen()] == [x[1:5] for x in first])
app.send_signal(signal.SIGTERM); assert app.wait(8) == 0 and not windows(), log()
print(f"PASS the real window {first}, with its Sound map {opened}; from the tray alone the map took {took:.1f} s")
for p in running + [kwin]: p.kill()
