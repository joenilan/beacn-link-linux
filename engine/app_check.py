#!/usr/bin/python3 -I
"""Take the Rust LinX and the Blood one through the same steps without a window,
on a private desktop with a pretend tray and Studio, and compare what the tray
shows, what gets saved and where sound plays. Started only by check-graph.sh."""
import sys; sys.path.insert(0, "/")
from app_tools import *

def steps():
    """One engine's whole run. What it returns must be the same for both."""
    said = []
    def note(what, value): said.append((what, value))
    for d in ("/sys/bus", "/sys/class", "/sys/devices"): shutil.rmtree(d, True)
    shutil.rmtree(CONFIG, True); os.makedirs(CONFIG)
    for name, text in {"seed": "1", "log": "", "mode": "ffffffac"}.items(): open(f"/fake/{name}", "w").write(text)
    os.makedirs("/sys/bus/usb/devices")
    open(f"{CONFIG}/hidden-outputs", "w").write("linx-hidden-outputs=1\n" + b"linx_test_secondary".hex() + "\n")
    items.clear(); portal["calls"].clear()
    app = launch(which)
    def tray(): return Tray(until("a tray icon", lambda: items and items[-1]))
    t = tray()
    until("the channels", lambda: "linx_link_in_4" in out("pw-cli", "ls", "Node"))
    until("the outputs in the menu", lambda: "BEACN Studio (LinX)" in t.shown())
    until("a settled menu", lambda: '"Waiting for audio"' in t.shown() and "Private speakers" in t.shown())
    until("the shortcut", lambda: len(portal["calls"]) == 3)
    note("what it asked for a shortcut", list(portal["calls"]))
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

running = start_sound()
results = {}
for which in sys.argv[1:]:
    state["which"] = which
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
