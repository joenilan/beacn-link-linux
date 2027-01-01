#!/usr/bin/python3 -I
"""Stands in for the window's program: hands its sockets to window_check.py and
stays until told to leave. Started by LinX itself."""
import json, os, socket
names = ("LINX_ACTIVATION_FD", "LINX_APPEARANCE_FD", "LINX_SETTINGS_FD")
check = socket.socket(socket.AF_UNIX)
check.connect("/tmp/console.sock")
about = {"pid": os.getpid(), "env": {k: v for k, v in os.environ.items() if k.startswith(("LINX_", "XDG_ACT"))},
         "blocked": [l.split()[1] for l in open("/proc/self/status") if l.startswith("SigBlk")][0],
         "open": sorted(os.readlink(f"/proc/self/fd/{n}").split(":")[0] for n in os.listdir("/proc/self/fd") if os.path.exists(f"/proc/self/fd/{n}"))}
socket.send_fds(check, [json.dumps(about).encode()], [0, 1] + [int(os.environ[n]) for n in names])
for fd in [0, 1] + [int(os.environ[n]) for n in names]: os.close(fd)
check.recv(1)
