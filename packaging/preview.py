#!/usr/bin/env python3
"""Install or remove the opt-in LinX desktop for this user. Never start LinX."""
import argparse
import fcntl
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

SOURCE = Path(__file__).resolve().parent
HOME = Path.home()
APP = "io.github.linx.desktop"
ROOT = HOME / ".local/lib/linx-blood-preview"
PAYLOAD = ("linx", "linx-console", "libwgpu_native.so")
FILES = (*PAYLOAD, "SHA256SUMS", "preview.py", APP, "io.github.linx.svg",
         "LICENSE", "THIRD_PARTY_NOTICES.txt", "PREVIEW.md", "BUILD.txt")
MARK = "X-LinX-Blood-Preview=1"


def xdg(key, default):
    value = Path(os.getenv(key, ""))
    return value if value.is_absolute() else HOME / default


MENU = xdg("XDG_DATA_HOME", ".local/share") / "applications" / APP
LOGIN = xdg("XDG_CONFIG_HOME", ".config") / "autostart" / APP
COMMAND = f"{ROOT}/linx --studio --blood-desktop"


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def read(path):
    require(not path.is_symlink(), f"Refusing a symlink at {path}")
    if not path.exists():
        return None
    require(path.is_file() and path.stat().st_uid == os.getuid(), f"Unexpected owner or type at {path}")
    return path.read_bytes()


def replace(path, before, after):
    if before == after:
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=path.parent, prefix=".linx-") as d:
        new = Path(d) / APP
        if after is not None:
            new.write_bytes(after)
            new.chmod(0o644)
        require(read(path) == before, f"{path} changed during setup. Try again.")
        if after is None:
            path.unlink()
        elif before is None:
            os.link(new, path)
        else:
            new.replace(path)


def verified(folder):
    expected = "".join(f"{hashlib.sha256((folder / f).read_bytes()).hexdigest()}  {f}\n"
                       for f in PAYLOAD)
    require((folder / "SHA256SUMS").read_text() == expected, "Payload checksum mismatch.")


def managed_login(data, rollback, original):
    if data is None:
        return None  # Leave login off, including when switched off during the preview.
    lines = data.decode().splitlines()
    commands = [line[5:] for line in lines if line.startswith("Exec=")]
    require("X-LinX-Autostart=1" in lines and len(commands) == 1,
            "Custom login entry found. Leave it in place and use the manual launch instead.")
    command = commands[0]
    base, _, flag = command.rpartition(" ")
    require(flag in ("--headless", "--start-hidden"), "Unknown login mode. No changes made.")
    if rollback:
        if base != COMMAND:
            return data
        if original is None:
            return None
        old = next(s[5:] for s in original.decode().splitlines() if s.startswith("Exec="))
        base = old.rsplit(" ", 1)[0]
    else:
        require(base in (COMMAND, "/usr/bin/linx --studio", f"{HOME}/.local/bin/linx --studio",
                         "/usr/local/bin/linx --studio", f"{HOME}/.local/lib/linx-blood/linx --studio --blood-desktop"),
                "Custom LinX login command found. No changes made.")
        base = COMMAND
    return data.replace(f"Exec={command}".encode(), f"Exec={base} {flag}".encode(), 1)


def change(rollback):
    present = ROOT.exists()
    require(not ROOT.is_symlink(), "Unexpected preview directory symlink.")
    require(present or not rollback, "No installed preview.")
    menu, login = read(MENU), read(LOGIN)
    if present:
        require(ROOT.is_dir() and ROOT.stat().st_uid == os.getuid() and
                read(ROOT / ".owner") == b"linx-preview-1\n", "Unrecognized preview directory.")
        allowed = set(FILES) | {".owner", "old-menu", "old-login", "installed-menu"}
        require(all(p.name in allowed and p.is_file() and not p.is_symlink() for p in ROOT.iterdir()),
                "Unexpected files in the preview directory. Nothing removed.")
        require(menu is not None and menu == read(ROOT / "installed-menu"),
                "The desktop entry has changed. Nothing overwritten.")
        old_menu, old_login = read(ROOT / "old-menu"), read(ROOT / "old-login")
    else:
        require(menu is None or (b"StartupWMClass=io.github.linx\n" in menu and
                                 MARK.encode() not in menu), "Unrecognized desktop entry.")
        old_menu, old_login = menu, login
    target_login = managed_login(login, rollback, old_login)
    target_menu = old_menu
    ROOT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT.parent, prefix=".linx-preview-") as temp:
        new, previous = Path(temp) / "new", Path(temp) / "previous"
        if not rollback:
            new.mkdir(mode=0o700)
            for name in FILES:
                shutil.copyfile(SOURCE / name, new / name)
                (new / name).chmod(0o700 if name in ("linx", "linx-console", "preview.py") else 0o600)
            verified(new)
            text = (new / APP).read_text()
            require(text.count("Exec=linx --studio\n") == 1, "Unexpected desktop template.")
            text = text.replace("Exec=linx --studio\n", f"Exec={COMMAND}\n")
            text = text.replace("Icon=io.github.linx\n", f"Icon={ROOT}/io.github.linx.svg\n")
            target_menu = (text.rstrip() + "\n" + MARK + "\n").encode()
            (new / "installed-menu").write_bytes(target_menu)
            (new / ".owner").write_bytes(b"linx-preview-1\n")
            for name, data in (("old-login", old_login), ("old-menu", old_menu)):
                if data is not None:
                    (new / name).write_bytes(data)
        if present:
            ROOT.rename(previous)
        try:
            if not rollback:
                new.rename(ROOT)
            replace(MENU, menu, target_menu)
            try:
                replace(LOGIN, login, target_login)
            except BaseException:
                replace(MENU, target_menu, menu)
                raise
        except BaseException:
            if not rollback and not new.exists():
                ROOT.rename(new)
            if present:
                previous.rename(ROOT)
            raise
    return login != target_login


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("install", "rollback"))
    args = parser.parse_args()
    require(os.getuid() != 0, "Run as your desktop user, without sudo.")
    require(re.fullmatch(r"/[A-Za-z0-9_./+-]+", str(HOME)), "Use a home path without spaces or special characters.")
    runtime = Path(os.environ.get("XDG_RUNTIME_DIR", ""))
    require(runtime.is_absolute() and runtime.stat().st_uid == os.getuid(), "Run in your desktop session.")
    os.umask(0o077)
    with open(runtime / "linx.lock", "a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("Quit LinX from its tray first. Closing the window leaves audio running.")
        changed = change(args.action == "rollback")
    if changed and shutil.which("systemctl") and (runtime / "systemd/private").is_socket():
        if subprocess.run(["systemctl", "--user", "daemon-reload"]).returncode:
            print("Refresh the user session manager before relying on login startup.")
    print("Preview installed. Open LinX from the application menu." if args.action == "install"
          else "Preview removed. Previous launchers restored. Audio preferences retained.")


if __name__ == "__main__":
    main()
