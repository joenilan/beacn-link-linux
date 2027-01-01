#!/usr/bin/python3 -I
"""The Blood LinX with a scripted window in place of linx-console: opening it,
changes, settings, appearance, the Sound map's shortcut, pausing and closing.
Started only by check-graph.sh."""
import sys; sys.path.insert(0, "/")
from app_tools import *
import select, socket, stat, struct

state["which"] = "blood"
LOGIN = "/tmp/config/autostart/io.github.linx.desktop"
server = socket.socket(socket.AF_UNIX); server.bind("/tmp/console.sock"); server.listen(4); server.settimeout(8)
env["LINX_BLOOD_CONTROL"] = "/console"
env["LINX_BLOOD_MONITOR"] = env["WAYLAND_DEBUG"] = "1"; env["XDG_ACTIVATION_TOKEN"] = "first token"
def linx(*args): return subprocess.Popen(["/engine", *args], env=env, stdout=open("/tmp/blood.log", "a"), stderr=subprocess.STDOUT)
def log(): return open("/tmp/blood.log").read()

class Window:
    def __init__(self):
        self.program, _ = server.accept()
        data, fds, _, _ = socket.recv_fds(self.program, 65536, 5)
        self.about = json.loads(data)
        self.feed, self.control, self.focus, self.style, self.settings = [socket.socket(fileno=f) for f in fds]
        for s in (self.feed, self.control, self.focus, self.style, self.settings): s.setblocking(False)
        self.id, self.frame, self.parity, self.answers, self.gone = 0, b"", 0, [], False
    def read(self, s):
        try: return s.recv(70000)
        except BlockingIOError: return None
        except ConnectionError: self.gone = True
    def look(self):
        while (b := self.read(self.feed)) is not None:
            if b == b"LXBY": self.gone = True; break
            self.frame = b
        while (b := self.read(self.control)) is not None: self.answers.append(b)
        return self
    def until(self, what, ready, seconds=5):
        def go(): self.look(); return ready(self)
        try: return until(what, go, seconds)
        except SystemExit as e:
            f = self.frame
            apps = [a[8:56].rstrip(b"\0").decode() for p in self.pages() for a in (p[96 + i * 104:][:104] for i in range(4)) if f and a[1]]
            raise SystemExit(f"{e}\nphase {f[4]}, flags {f[5]:08b}, studio {f[49]}, map {f[43]}, applications {apps}, answers {self.answers}")
    def open(self):
        self.until("a first picture", lambda w: w.frame)
        assert self.frame[34] == 1
        for kind in (8, 1): self.focus.send(b"LXF1" + bytes([kind, 1, 0, 0]) + bytes(8))
        self.report(0)
        self.until("the whole window", lambda w: w.frame[34] == 3)
        return self
    def report(self, kind, parity=0): self.control.send(b"LXK2" + bytes([kind, parity]))
    phase = property(lambda w: w.frame[4])
    revision = property(lambda w: struct.unpack_from("<Q", w.frame, 208)[0])
    def pages(self): return [self.frame[216 + n * 512:][:512] for n in range(self.frame[6])]
    def app(self, name):
        for n, p in enumerate(self.pages()):
            for a in (p[96 + i * 104:][:104] for i in range(4)):
                if a[8:56].rstrip(b"\0").decode() == name: return n, struct.unpack_from("<I", a, 4)[0], a
    def output(self, name):
        for n, p in enumerate(self.pages()):
            for o in (p[i * 48:][:48] for i in range(2)):
                if o[:42].rstrip(b"\0").decode() == name: return n, struct.unpack_from("<I", o, 44)[0], o[42]
    def ask(self, tag, count=0, page=0, all=0, quoted=None, token=0, rest=b""):
        self.look(); self.id += 1
        self.control.send(b"LXC1" + bytes([tag, count, page, all]) + struct.pack("<QQI", self.id, self.revision if quoted is None else quoted, token) + rest.ljust(16, b"\0"))
        self.until(f"an answer to {tag}", lambda w: any(struct.unpack_from("<Q", a, 8)[0] == self.id for a in w.answers))
        a = self.answers.pop()
        return a[4], struct.unpack_from("<Q", a, 24)[0]
    def setting(self, action, want=0):
        """Presses one setting and returns the flags after it."""
        while (b := self.read(self.settings)) is not None: self.last = b
        self.settings.send(self.last[:4] + bytes([action]) + self.last[5:])
        until("a setting", lambda: select.select([self.settings], [], [], .1)[0])
        self.last = self.read(self.settings)
        assert self.last[7] == want, self.last
        return self.last[5]
    def leave(self): self.program.send(b"x")

running = start_sound()
checks = []
def ok(what, good=True):
    assert good, what + "\n" + log()[-1500:]
    checks.append(what)

os.makedirs(CONFIG)
for name, text in {"seed": "1", "log": "", "mode": "ffffffac"}.items(): open(f"/fake/{name}", "w").write(text)
studio(7); answers("ffffffac")
app = linx("--studio")
w = Window()
ok("the window's program gets its own sockets and nothing else", w.about["env"] == {"LINX_MAP_CONTROL": "1", "LINX_PRIVATE_GRAPH": "1", **{k: v for k, v in w.about["env"].items() if k.endswith("_FD")}}
   and w.about["open"].count("socket") == 6 and not any("linx.lock" in f or "anon" in f for f in w.about["open"]))
ok("it starts with no signal blocked", int(w.about["blocked"], 16) == 0)
ok("its look was waiting for it", w.read(w.style)[:6] == b"LXP1\x80\x00")
w.open()
t = Tray(until("a tray icon", lambda: items and items[-1]))
w.until("sound and the Studio", lambda w: w.phase == 2 and w.app("Music") and w.frame[49] == 2 and w.output("Ärger headset"))
offer = until("its permission to come forward", lambda: w.read(w.focus))
ok("it is asked to come forward", offer[4:6] == b"\x02\x01" and len(offer) == 24)
w.focus.send(b"LXF1" + bytes([3, 1, 0, 0]) + offer[8:16])
ok("with the launcher's permission, once", until("the permission", lambda: w.read(w.focus))[16:] == b"first token")
w.focus.send(b"LXF1" + bytes([3, 1, 0, 0]) + offer[8:16]); time.sleep(.2)
ok("and never twice", w.read(w.focus) is None)

# Changes. Without the real sound card the Studio can't be chosen here.
ok("the Studio is refused while it has no sound card", w.ask(14)[0] == 6)
page, row, _ = w.app("Music")
where, other, _ = w.output("Ärger headset")
code, undo = w.ask(5, 1, where, token=other, rest=struct.pack("<I", row))
ok("a move is confirmed when it has happened", (code, undo) == (0, w.id) and plays("track_a") == "linx_test_secondary" and w.app("Music")[2][0] >= 5 and w.frame[27] == 1)
ok("and was saved first", b"linx_test_secondary".hex() in open(f"{CONFIG}/placements").read())
page, here, _ = w.output("Private speakers")
ok("this PC's volume", w.ask(17, 50, page, token=here)[0] == 0)
ok("its mute", w.ask(18, 1, page, token=here)[0] == 0 and w.frame[26] == 3 and w.ask(18, 0, page, token=here)[0] == 0)
page, row, _ = w.app("Music")
ok("the application's own volume", w.ask(19, 40, page, token=row)[0] == 0 and w.app("Music")[2][2] == 40)
ok("an old number is refused", w.ask(20, 1, page, token=row + 500)[0] == 2)
ok("undo", w.ask(8, quoted=undo, rest=struct.pack("<Q", w.look().revision))[0] == 0 and plays("track_a") == "linx_test_primary" and w.frame[27] == 0)
page, token, _ = w.output("Ärger headset")
ok("hiding an output", w.ask(9, page=page, token=token)[0] == 0 and w.output("Ärger headset")[2] == 2)
ok("in the file and the tray", b"linx_test_secondary".hex() in open(f"{CONFIG}/hidden-outputs").read() and until("a shorter menu", lambda: "Ärger" not in t.shown()))
ok("showing it again", w.ask(10, page=page, token=token)[0] == 0 and w.output("Ärger headset")[2] == 0)

# Settings.
flags = w.setting(1)
ok("not connecting at start", not flags & 1 and open(f"{CONFIG}/preferences").read().endswith("auto-connect=false\n"))
w.setting(1)
ok("starting at login", w.setting(2) & 6 == 2 and "Exec=/engine --start-hidden\n" in open(LOGIN).read())
ok("in the background", w.setting(3) & 6 == 6 and "Exec=/engine --headless\n" in open(LOGIN).read())
ok("not any more", w.setting(2) & 6 == 0 and not os.path.exists(LOGIN))
open(LOGIN, "w").write("[Desktop Entry]\nName=Other\n")
w.setting(2, want=1)
ok("another program's login file stays", open(LOGIN).read() == "[Desktop Entry]\nName=Other\n")
w.style.send(b"LXP1" + bytes([5, 1 | 2 << 2, 0, 0]) + struct.pack("<Q", 1))
until("a saved look", lambda: os.path.exists(f"{CONFIG}/appearance"))
ok("a light violet window", open(f"{CONFIG}/appearance").read() == "linx-appearance=1\ntheme=light\nlayout=orbit\naccent=Violet\n")

# The shortcut and the Sound map.
until("the shortcut", lambda: "the Sound map shortcut is Ctrl+Alt+M" in log())
press("/org/freedesktop/portal/desktop/session/other/one"); press(name="other"); time.sleep(.3); w.look()
ok("another program's shortcut does nothing", w.frame[43] == 0)
press(); w.until("the map", lambda w: w.frame[43] == 1)
w.report(2, 1); press(); w.until("the map closing", lambda w: w.frame[43] == 0); w.report(3, 0)
ok("the shortcut opens and closes the map")
w.report(1); w.until("the map again", lambda w: w.frame[43] == 1); w.report(2, 1); w.report(3, 1)
ok("so does the window's own button")
t.click("Sound map"); w.until("the map from the tray", lambda w: w.frame[43] == 0); w.report(2, 0); w.report(3, 0)
ok("and the tray")

# Pausing and connecting.
code, _ = w.ask(21)
ok("pausing gives sound back", code == 0 and w.phase == 3 and until("sound here", lambda: plays("track_a") == "linx_test_primary"))
ok("nothing else can be asked then", w.ask(3, 0, all=1)[0] == 6)
code, _ = w.ask(22)
ok("connecting again", code == 0 and w.phase == 2)
w.until("Music", lambda w: w.app("Music"))

# Closing leaves LinX running. Another launch and the tray open it again.
w.leave(); until("the window gone", lambda: not os.path.exists(f"/proc/{w.about['pid']}"))
time.sleep(.4)
ok("closing the window leaves LinX in the tray", app.poll() is None and "Open LinX" in t.shown())
ok("a second launch ends at once", linx("--studio").wait(8) == 0)
w = Window().open()
ok("opens it again in the chosen look", w.read(w.style)[5] == 1 | 2 << 2)
os.kill(w.about["pid"], signal.SIGKILL); time.sleep(.5)
ok("a crashed window doesn't take LinX along", app.poll() is None and "zombie" not in open(f"/proc/{app.pid}/status").read())
press()
w = Window().open()
w.until("the map", lambda w: w.frame[43] == 1)
ok("the shortcut opens the map from the tray alone")
# A window that stops reading is given up, and the sound goes on.
pid = w.about["pid"]; until("a given up window", lambda: "the window stopped responding" in log(), 20)
until("its end", lambda: not os.path.exists(f"/proc/{pid}"))
ok("a stuck window is closed", app.poll() is None)
t.click("Open LinX"); w = Window()
until("a window that never opens", lambda: "the window didn't open" in log(), 8)
ok("so is one that never draws", app.poll() is None)
t.click("Open LinX"); w = Window().open()
w.until("its settings", lambda _: select.select([w.settings], [], [], 0)[0]); w.last = w.read(w.settings)
w.settings.send(w.last[:4] + b"\x06" + w.last[5:])
ok("Quit in the window ends LinX", app.wait(8) == 0 and not [f for f in os.listdir("/run/linx") if "instance" in f])
ok("and the window", until("the end", lambda: w.look().gone))
until("sound on this PC", lambda: plays("track_a") == "linx_test_primary")
# Its launch options, one at a time and together.
ok("an unknown option is refused", linx("--studoi").wait(8) == 2 and linx("--studio", "--nope").wait(8) == 2)
for options in (["--headless"], ["--start-hidden"], ["--studio", "--blood-desktop", "--headless"]):
    at = len(items); app = linx(*options); until("its icon", lambda: len(items) > at); time.sleep(1)
    ok(f"{' '.join(options)} starts in the tray", app.poll() is None and not [p for p in os.listdir("/proc") if p.isdigit() and b"/console" in open(f"/proc/{p}/cmdline", "rb").read().split(b"\0")[:3] and p != "1"])
    app.terminate(); app.wait(8)
app = linx("--map"); w = Window().open(); w.until("the map", lambda w: w.frame[43] == 1)
ok("--map starts with the Sound map"); app.terminate(); app.wait(8)
# With no tray, closing the window is the end.
watcher(False); app = linx("--studio"); w = Window().open(); w.leave()
ok("without a tray, closing the window ends LinX", app.wait(8) == 0)
for p in running: p.kill()
print(f"PASS a scripted window: {len(checks)} checks")
