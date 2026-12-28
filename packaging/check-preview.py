"""Exercise only extracted preview files with a fresh home and session lock."""
from pathlib import Path
import fcntl
import os
import subprocess
import sys
import tempfile

source = Path(sys.argv[1]).resolve(strict=True)
app = "io.github.linx.desktop"
with tempfile.TemporaryDirectory() as d:
    home = Path(d)
    env = dict(PATH="/usr/bin", HOME=d, XDG_RUNTIME_DIR=d, LANG="C.UTF-8")
    root = home / ".local/lib/linx-blood-preview"
    menu = home / ".local/share/applications" / app
    login = home / ".config/autostart" / app
    saved = home / ".config/linx/channels"
    saved.parent.mkdir(parents=True)
    saved.write_bytes(b"keep my assignments\n")

    def run(action, success=True, folder=source):
        p = subprocess.run([sys.executable, "-B", folder / "preview.py", action],
                           capture_output=True, text=True, env=env, timeout=15)
        assert (p.returncode == 0) == success, (action, p.returncode, p.stderr)
        assert saved.read_bytes() == b"keep my assignments\n"

    def check_installed():
        subprocess.run(["desktop-file-validate", menu], env=env, check=True)
        assert f"Exec={root}/linx --studio --blood-desktop\n" in menu.read_text()
        subprocess.run(["sha256sum", "--check", "--quiet", "SHA256SUMS"], cwd=root, env=env, check=True)
        version = subprocess.check_output([root / "linx", "--version"], env=env, text=True).strip()
        assert version == "LinX " + sys.argv[2]
        libs = subprocess.check_output(["ldd", root / "linx-console"], env=env, text=True)
        assert str(root / "libwgpu_native.so") in libs and "not found" not in libs

    with (home / "linx.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        run("install", False)
        assert not menu.exists() and not root.exists()
    print("PASS active session refusal")
    run("install")
    check_installed()
    assert not login.exists()
    damaged = home / "damaged"
    damaged.mkdir()
    for f in source.iterdir():
        if f.name == "linx-console":
            (damaged / f.name).write_bytes(b"damaged download")
        elif f.name == "preview.py":
            (damaged / f.name).write_bytes(f.read_bytes())
        else:
            (damaged / f.name).symlink_to(f)
    run("install", False, damaged)
    check_installed()
    print("PASS damaged upgrade preserves working preview")
    run("rollback", folder=root)
    assert not menu.exists() and not root.exists() and not login.exists()
    print("PASS clean installation, local graphics library and removal")
    login.parent.mkdir(parents=True, exist_ok=True)
    old_menu = (source / app).read_bytes()
    menu.write_bytes(old_menu)
    login.write_text("[Desktop Entry]\nExec=custom\n")
    run("install", False)
    assert not root.exists() and menu.read_bytes() == old_menu
    print("PASS custom login refusal")
    for flag in ("--headless", "--start-hidden"):
        old = (f"[Desktop Entry]\nType=Application\nName=LinX\nExec=/usr/bin/linx --studio {flag}\n"
               "X-LinX-Autostart=1\n")
        login.write_text(old)
        run("install")
        check_installed()
        assert f"Exec={root}/linx --studio --blood-desktop {flag}\n" in login.read_text()
        subprocess.run(["desktop-file-validate", login], env=env, check=True)
        # Replace a prior payload without changing the backed-up launchers.
        (root / "linx-console").write_bytes(b"previous version")
        run("install")
        check_installed()
        run("rollback")
        assert menu.read_bytes() == old_menu and login.read_text() == old and not root.exists()
        print("PASS package overlay, upgrade and rollback", flag)
    run("install")
    login.unlink()
    run("rollback")
    assert not login.exists()
    print("PASS turning off login survives removal")
