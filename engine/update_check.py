#!/usr/bin/python3 -I
"""The Blood LinX updating itself from a pretend GitHub: real HTTPS with the real
host names, in a sandbox that has no network. Good, damaged, tampered and
misdirected updates. `update_check.py home` is a copy from install.sh, `system`
one from a package, with a pretend installer. Started only by check-graph.sh."""
import sys; sys.path.insert(0, "/")
from window_tools import *
import hashlib, http.server, io, ssl, tarfile
assert os.getuid() == 0 and not os.path.exists("/etc/pki")   # only in the sandbox
SYSTEM = sys.argv[1] == "system"
HOME, CACHE = "/tmp/home/.local", "/tmp/cache/linx"
NOW = sys.argv[2]            # the version the engine says it is

# ---------- the pretend GitHub ----------
HOSTS = ["api.github.com", "github.com", "release-assets.githubusercontent.com", "evil.org"]
open("/etc/hosts", "w").write("127.0.0.1 " + " ".join(HOSTS) + "\n")
open("/proc/sys/net/ipv4/ip_unprivileged_port_start", "w").write("0")
os.environ["OPENSSL_CONF"] = "/tmp/openssl.cnf"
open("/tmp/openssl.cnf", "w").write("[req]\ndistinguished_name=dn\nx509_extensions=ca\n[dn]\n[ca]\nbasicConstraints=critical,CA:TRUE\nsubjectKeyIdentifier=hash\n")
def openssl(*a): subprocess.run(["openssl", *a], check=True, capture_output=True)
openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "/tmp/ca.key", "-out", "/tmp/ca.pem", "-subj", "/CN=Pretend", "-days", "2")
open("/tmp/names", "w").write("subjectAltName=" + ",".join("DNS:" + h for h in HOSTS))
openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", "/tmp/site.key", "-out", "/tmp/site.csr", "-subj", "/CN=github.com")
openssl("x509", "-req", "-in", "/tmp/site.csr", "-CA", "/tmp/ca.pem", "-CAkey", "/tmp/ca.key", "-out", "/tmp/site.pem", "-extfile", "/tmp/names", "-days", "2")
TRUST = "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem"
os.makedirs(os.path.dirname(TRUST))
asked, site = [], {}         # what was asked for, and what there is: address -> (status, headers, body)
class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def do_GET(self):
        where = self.server.scheme + self.headers["Host"] + self.path
        asked.append((where, dict(self.headers)))
        status, headers, body = site.get(where, (404, {}, b"no"))
        if "etag" in headers and self.headers.get("If-None-Match") == headers["etag"]: status, body = 304, b""
        self.send_response(status)
        for k, v in headers.items(): self.send_header(k, v)
        if "Content-Length" not in headers: self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close"); self.end_headers(); self.close_connection = True
        try:
            if "slow" in headers:
                for i in range(0, len(body), 1000): self.wfile.write(body[i:i + 1000]); time.sleep(.2)
            else: self.wfile.write(body)
        except OSError: pass
class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    def handle_error(self, *a): pass
for port, scheme in ((443, "https://"), (80, "http://")):
    s = Server(("127.0.0.1", port), Site); s.scheme = scheme
    if port == 443:
        c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain("/tmp/site.pem", "/tmp/site.key")
        s.socket = c.wrap_socket(s.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=s.serve_forever, daemon=True).start()
LIST = "https://api.github.com/repos/joenilan/beacn-link-linux/releases?per_page=20"
ASSETS = "https://release-assets.githubusercontent.com/"
def package(v): return f"linx-{v}-1.fc44.x86_64.rpm" if SYSTEM else f"linx-{v}-x86_64-linux.tar.gz"
def base(v): return f"https://github.com/joenilan/beacn-link-linux/releases/download/v{v}/"
def publish(v, data, size=None, sums=None, **extra):
    """A release with its package behind GitHub's usual redirect."""
    name = package(v)
    sums = f"{hashlib.sha256(data).hexdigest()}  {name}\n" if sums is None else sums
    site[LIST] = (200, {"etag": f'"{v}{len(asked)}"'}, json.dumps([{"tag_name": "v" + v, "draft": False, "assets":
        [{"name": name, "size": size or len(data)}, {"name": "SHA256SUMS", "size": 9}]}]).encode())
    site[base(v) + "SHA256SUMS"] = (302, {"Location": ASSETS + "sums" + v}, b"")
    site[ASSETS + "sums" + v] = (200, {}, sums.encode())
    site[base(v) + name] = (302, {"Location": ASSETS + "file" + v}, b"moved")
    site[ASSETS + "file" + v] = (200, extra, data)
NEW_LINX = b"#!/bin/sh\necho \"$0 $*\" > /tmp/restarted\n"
ICON, ENTRY = "share/icons/hicolor/scalable/apps/io.github.linx.svg", "share/applications/io.github.linx.desktop"
def archive(v, **change):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w:gz") as t:
        files = {"bin/linx": NEW_LINX, "bin/linx-console": b"new window", ICON: b"new icon", ENTRY: b"new entry", "bin/other": b"not LinX's", **change}
        for name, data in files.items():
            i = tarfile.TarInfo(f"linx-{v}-x86_64-linux/usr/{name}")
            if data is None: continue
            if isinstance(data, str): i.type, i.linkname = tarfile.SYMTYPE, data; t.addfile(i)
            else: i.size = len(data); t.addfile(i, io.BytesIO(data))
    return out.getvalue()
def folders(): return [f for f in os.listdir(CACHE)] if os.path.exists(CACHE) else []
def installed(): return {f: open(f"{HOME}/{f}", "rb").read() for f in ("bin/linx", "bin/linx-console", ICON, ENTRY)}

# ---------- pressing the one button ----------
def state_of(w):
    while (b := w.read(w.settings)) is not None: w.last = b
    return w.last[6]
def press_it(w, action=7):
    state_of(w); w.settings.send(w.last[:4] + bytes([action]) + w.last[5:])
def failures(w):
    """Reads until nothing is under way. True when something was reported as failed."""
    bad = False
    end = time.time() + 12
    while time.time() < end:
        if select.select([w.settings], [], [], .4)[0]: w.last = w.read(w.settings); bad |= w.last[7] == 1
        elif w.last[6] not in (1, 5, 8): return bad
    raise SystemExit(f"stuck at {w.last[6]}\n{log()[-1500:]}")
def window():
    w = Window().open()
    def draw():              # a window that stops reading would be closed
        while not w.gone: w.look(); time.sleep(.05)
    threading.Thread(target=draw, daemon=True).start()
    until("its settings", lambda: select.select([w.settings], [], [], 0)[0]); state_of(w)
    w.settings.send(b"LXS1" + bytes(12)); time.sleep(.2); state_of(w)
    return w
def look(w): press_it(w, 5); assert not failures(w) or w.last[6] == 4, log(); return w.last[6]
def said(text): return text in log().splitlines()[-1] or text in "\n".join(log().splitlines()[-3:])

running = start_sound()
os.makedirs(CACHE + "/update-999999-1"); os.makedirs(CACHE + "/other"); open(CACHE + "/update-999999-1/old", "w")
os.makedirs(f"{CACHE}/update-{os.getpid()}-1")
mine = [f"update-{os.getpid()}-1", "other"]
program = "/usr/bin/linx" if SYSTEM else HOME + "/bin/linx"
if not SYSTEM:
    for f in ("bin/linx-console", ICON, ENTRY): os.makedirs(os.path.dirname(f"{HOME}/{f}"), exist_ok=True); open(f"{HOME}/{f}", "w").write("old")
    shutil.copy("/engine", program); os.chmod(program, 0o755)
site[LIST] = (200, {"etag": '"first"'}, json.dumps([{"tag_name": "v" + NOW, "draft": False, "assets": []}]).encode())
app = linx("--studio", program=program); started = time.time(); w = window()
ok("an old download is cleared, and nothing else", sorted(folders()) == sorted(mine))
ok("nothing is asked for at once, and there's nothing to install", not asked and w.last[6] == 0 and w.last[5] & 40 == 8)

# A server that the system doesn't trust.
ok("an untrusted server is refused", look(w) == 4 and not asked and said("Could not reach the update service."))
shutil.copy("/tmp/ca.pem", TRUST)
ok("up to date", look(w) == 2)
where, sent = asked[-1]
ok("the request says LinX and its version, and nothing more", where == LIST and sent == {"Host": "api.github.com", "User-Agent": "LinX/" + NOW,
    "Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28"})
ok("asking again only asks whether it changed", look(w) == 2 and asked[-1][1].get("If-None-Match") == '"first"')
site[LIST] = (403, {}, b"slow down"); ok("a refusal is shown", look(w) == 4 and said("limiting"))
site[LIST] = (200, {}, b"x" * (1 << 20) + b"x"); ok("so is an endless list", look(w) == 4 and said("too large"))
site[LIST] = (302, {"Location": "https://evil.org/list"}, b""); ok("and one sent elsewhere", look(w) == 4 and "https://evil.org/list" not in [a[0] for a in asked])

good = os.urandom(300000) if SYSTEM else archive("9.0.0")
publish("9.0.0", good, sums="")
ok("a new version", look(w) == 3 and w.last[5] & 32)
ok("nothing is downloaded before a click", sorted(folders()) == sorted(mine) and not any("download" in a[0] for a in asked))

# ---------- bad downloads ----------
name, wrong = package("9.0.0"), hashlib.sha256(b"x").hexdigest()
def refused(what, why, **change):
    publish("9.0.0", change.pop("data", good), **change.pop("how", {}))
    site.update(change.pop("site", {}))
    press_it(w); bad = failures(w)
    ok(what, bad and w.last[6] == 3 and w.last[5] & 32 and sorted(folders()) == sorted(mine) and why in log())
    open("/tmp/blood.log", "a").write(f"-- {what}\n")
refused("no checksum for it", "no valid published SHA-256", how={"sums": f"{wrong}  other\n"})
refused("two checksums that disagree", "no valid published SHA-256", how={"sums": f"{wrong}  {name}\n{'0' * 64}  {name}\n"})
refused("no checksum list", "checksums are not published", site={base("9.0.0") + "SHA256SUMS": (404, {}, b"")})
refused("a changed file", "did not match the published SHA-256", how={"sums": f"{wrong}  {name}\n"})
# The list isn't read again before a download, so these keep the size it gave.
size = len(good)
publish("9.0.0", good); assert look(w) == 3
refused("a longer file", "larger than the published size", data=good + b"more")
refused("a shorter file", "was incomplete", data=good[:-5])
refused("a broken transfer", "interrupted or timed out", how={"Content-Length": str(size)}, data=good[:-5])
refused("a missing file", "is not published", site={ASSETS + "file9.0.0": (404, {}, b"no")})
refused("a server error", "HTTP 500", site={ASSETS + "file9.0.0": (500, {}, b"no")})
for there in ("https://evil.org/file", "http://github.com/file", "https://github.com:444/file", "https://github.com@evil.org/file", "file:///engine"):
    site["https://evil.org/file"] = site["http://github.com/file"] = (200, {}, good)
    refused(f"a download sent to {there}", "sent LinX somewhere else", site={base("9.0.0") + name: (302, {"Location": there}, b"")})
ok("nobody else was ever asked", not any("evil" in a[0] or a[0].startswith("http:") for a in asked))
refused("a circle of redirects", "sent LinX somewhere else", site={base("9.0.0") + name: (302, {"Location": base("9.0.0") + name}, b"")})
ok("and the circle was left early", sum(a[0] == base("9.0.0") + name for a in asked[-8:]) == 6)

# ---------- good ones ----------
def downloaded():
    press_it(w); bad = failures(w)
    ok("a good download", not bad and w.last[6] == 6)
    d = [f for f in folders() if f not in mine]; assert len(d) == 1, d
    f = f"{CACHE}/{d[0]}/{os.listdir(CACHE + '/' + d[0])[0]}"
    assert stat.S_IMODE(os.stat(os.path.dirname(f)).st_mode) == 0o700 and stat.S_IMODE(os.stat(f).st_mode) == 0o600
    return f
publish("9.0.0", good); f = downloaded()
ok("only the owner can reach it", open(f, "rb").read() == good)
ok("looking again keeps it", (lambda: (look(w), w.last[6] == 6)[1])())
before = None if SYSTEM else installed()
with open(f, "r+b") as t: t.seek(100); t.write(b"tampered")
press_it(w); bad = failures(w)
ok("a file changed after the download is not installed", bad and w.last[6] == 3 and "changed after verification" in log() and not os.path.exists(f)
   and not os.path.exists("/tmp/installer") and (SYSTEM or installed() == before))
f = downloaded()
if SYSTEM:
    def installer(code, text=""): open("/tmp/installer-says", "w").write(f"{code}\n{text}")
    installer(126); press_it(w); bad = failures(w)
    ok("no password, and the download is kept", bad and w.last[6] == 6 and os.path.exists(f) and said("Authentication was cancelled."))
    installer(1, "first\nNot enough space\n\n"); press_it(w); bad = failures(w)
    ok("a failing installer, with its reason", bad and w.last[6] == 6 and said("The installer failed (1): Not enough space"))
    installer(0); press_it(w); bad = failures(w)
    want = ["/usr/bin/dnf", "install", "-y", f]
    ok("installed through the system", not bad and w.last[6] == 7 and [json.loads(l) for l in open("/tmp/installer")] == [want] * 3)
else:
    # Right checksum, wrong contents.
    for n, (what, change) in enumerate({"no icon": {ICON: None}, "a link as LinX": {"bin/linx": "/engine"}, "a huge entry": {ENTRY: b"x" * (1 << 20) + b"x"},
                                        "a link as the window": {"bin/linx-console": "/engine"}}.items()):
        v = f"9.1.{n}"; publish(v, archive(v, **change)); assert look(w) == 3
        ok("a newer version replaces the download", not os.path.exists(f)); f = downloaded()
        press_it(w); bad = failures(w)
        ok(f"an archive with {what}", bad and w.last[6] == 6 and "The update archive is missing" in log().splitlines()[-1] and installed() == before
           and [x for x in folders() if x not in mine] == [os.path.basename(os.path.dirname(f))])
    publish("9.2.0", b"no archive"); look(w); downloaded(); press_it(w)
    ok("no archive at all", failures(w) and w.last[6] == 6 and said("could not be unpacked") and installed() == before)
    os.chmod(HOME + "/bin/linx-console", 0o640)
    publish("9.3.0", archive("9.3.0")); look(w); downloaded(); press_it(w); bad = failures(w)
    ok("installed for this user", not bad and w.last[6] == 7 and installed() == {"bin/linx": NEW_LINX, "bin/linx-console": b"new window", ICON: b"new icon", ENTRY: b"new entry"})
    modes = [stat.S_IMODE(os.stat(f"{HOME}/{x}").st_mode) for x in ("bin/linx", "bin/linx-console", ICON)]
    ok("with the right rights, and nothing else", modes == [0o755, 0o755, 0o644] and sorted(os.listdir(HOME + "/bin")) == ["linx", "linx-console"] and os.listdir(f"{HOME}/share/applications") == ["io.github.linx.desktop"])
ok("no download is left", sorted(folders()) == sorted(mine))
press_it(w, 5); time.sleep(.3); ok("nothing to look for any more", state_of(w) == 7)
ok("LinX still runs", app.poll() is None)
if SYSTEM: shutil.rmtree("/tmp/installer", ignore_errors=True); app.terminate()
else: press_it(w)
ok("LinX closes", app.wait(8) == 0)
if not SYSTEM: ok("and the new one starts", until("the new one", lambda: os.path.exists("/tmp/restarted") and open("/tmp/restarted").read()) == f"{program} --studio\n")

# ---------- by itself ----------
if SYSTEM:
    # The choice is kept, and off means off.
    begun = len(asked); app = linx("--studio", program=program); w = window(); t0 = time.time()
    until("its own look", lambda: len(asked) > begun, 17); took = time.time() - t0
    ok("LinX looks by itself a while after starting", 12 < took < 17 and len(asked) == begun + 1); failures(w)
    press_it(w, 4); failures(w)
    ok("switched off", not w.last[5] & 8 and open(CONFIG + "/updates").read() == "linx-updates=1\nmode=off\n")
    # Quitting in the middle of a download.
    publish("9.0.0", good, slow="1"); assert look(w) == 3
    press_it(w); until("half a download", lambda: [f for f in folders() if f not in mine and os.listdir(f"{CACHE}/{f}")]); time.sleep(.5)
    began = time.time(); app.terminate()
    ok("quitting stops a download and clears it", app.wait(8) == 0 and time.time() - began < 3 and sorted(folders()) == sorted(mine))
    begun = len(asked); app = linx("--studio", program=program); w = window(); time.sleep(16.5)
    ok("switched off, nothing is asked for", len(asked) == begun and not w.last[5] & 8)
    press_it(w, 4); failures(w); ok("switched on, it looks at once", len(asked) == begun + 1 and w.last[5] & 8)
    app.terminate(); app.wait(8)
else:
    app = linx("--studio"); w = window(); look(w)
    ok("a copy that wasn't installed only tells", w.last[6] == 3 and not w.last[5] & 32); press_it(w); time.sleep(.3)
    ok("and downloads nothing", state_of(w) == 3 and sorted(folders()) == sorted(mine))
    app.terminate(); app.wait(8)
for p in running: p.kill()
print(f"PASS updating {'through the system' if SYSTEM else 'a copy in ~/.local'}: {len(checks)} checks")
