#!/usr/bin/env python3
"""Run one command in a private KWin Wayland + D-Bus benchmark session.

The session owns its runtime, D-Bus socket, config/data/cache/state and HOME in
local/linx-private-benchmark. It never uses the desktop DISPLAY or user bus.
"""
from pathlib import Path
import os
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / "local/linx-private-benchmark"


def stop_group(proc):
    if proc is None or proc.poll() is not None:
        return
    os.killpg(proc.pid, signal.SIGTERM)
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, signal.SIGKILL)
        proc.wait()


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        print(f"Usage: {Path(sys.argv[0]).name} COMMAND [ARG ...]\nStarts private KWin and D-Bus, then runs COMMAND.")
        return 0 if len(sys.argv) > 1 else 2
    for name in ("runtime", "config", "cache", "data", "state", "home", "results", "logs"):
        (BASE / name).mkdir(parents=True, exist_ok=True)
    runtime = BASE / "runtime"
    runtime.chmod(0o700)
    for stale in (runtime / "wayland-bench", runtime / "bus"):
        if stale.exists() or stale.is_socket():
            raise SystemExit(f"Refusing stale private-session endpoint: {stale}")

    env = os.environ.copy()
    env.pop("DISPLAY", None)
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("DBUS_SESSION_BUS_ADDRESS", None)
    env.update({
        "LINX_BENCHMARK_PRIVATE": "1",
        "LINX_BENCH_ROOT": str(BASE.resolve()),
        "HOME": str((BASE / "home").resolve()),
        "XDG_RUNTIME_DIR": str(runtime.resolve()),
        "XDG_CONFIG_HOME": str((BASE / "config").resolve()),
        "XDG_CACHE_HOME": str((BASE / "cache").resolve()),
        "XDG_DATA_HOME": str((BASE / "data").resolve()),
        "XDG_STATE_HOME": str((BASE / "state").resolve()),
        "XDG_SESSION_TYPE": "wayland",
        "WAYLAND_DISPLAY": "wayland-bench",
    })
    dbus = kwin = None
    status = 1
    try:
        dbus = subprocess.Popen(
            ["dbus-daemon", "--session", "--nofork", "--address=unix:path=" + str(runtime / "bus"), "--print-address=1"],
            env=env, stdout=subprocess.PIPE, stderr=open(BASE / "logs/dbus.log", "wb"),
            text=True, start_new_session=True,
        )
        address = dbus.stdout.readline().strip()
        if not address.startswith("unix:path=") or str(BASE.resolve()) not in address:
            raise RuntimeError("private D-Bus did not bind inside the benchmark root")
        env["DBUS_SESSION_BUS_ADDRESS"] = address
        with (BASE / "logs/kwin.log").open("wb") as log:
            kwin = subprocess.Popen(
                ["kwin_wayland", "--virtual", "--width", "1280", "--height", "800",
                 "--scale", "1", "--socket", "wayland-bench", "--no-lockscreen",
                 "--no-global-shortcuts", "--no-kactivities", "--inputmethod", "/bin/true"],
                env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
            )
        for _ in range(150):
            if (runtime / "wayland-bench").is_socket():
                break
            if kwin.poll() is not None or dbus.poll() is not None:
                raise RuntimeError("private KWin or D-Bus exited during startup")
            time.sleep(0.1)
        else:
            raise RuntimeError("private KWin did not create its Wayland socket")
        status = subprocess.run(sys.argv[1:], cwd=ROOT, env=env, check=False).returncode
    except (OSError, RuntimeError) as error:
        print(f"Private benchmark session failed: {error}", file=sys.stderr)
        status = 1
    finally:
        stop_group(kwin)
        stop_group(dbus)
        for socket in (runtime / "wayland-bench", runtime / "bus"):
            try:
                if socket.is_socket():
                    socket.unlink()
            except OSError:
                pass
    return status


if __name__ == "__main__":
    raise SystemExit(main())
