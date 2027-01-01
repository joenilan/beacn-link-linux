"""The scripted window, for window_check.py and update_check.py. It gets the
sockets of fake_console.py, which LinX starts in place of linx-console."""
from app_tools import *
import select, socket, stat, struct

state["which"] = "blood"
server = socket.socket(socket.AF_UNIX); server.bind("/tmp/console.sock"); server.listen(4); server.settimeout(8)
env["LINX_BLOOD_CONTROL"] = "/console"
env["LINX_BLOOD_MONITOR"] = env["WAYLAND_DEBUG"] = "1"; env["XDG_ACTIVATION_TOKEN"] = "first token"
def linx(*args, program="/engine"): return subprocess.Popen([program, *args], env=env, stdout=open("/tmp/blood.log", "a"), stderr=subprocess.STDOUT)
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

checks = []
def ok(what, good=True):
    assert good, what + "\n" + log()[-1500:]
    checks.append(what)
