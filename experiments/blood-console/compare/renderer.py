"""Renderer identity and private per-process GPU readings."""
import hashlib
import os
from pathlib import Path
import subprocess
import time

from measure import require

NVIDIA = os.environ.get("LINX_BENCH_NVIDIA")
HINT = os.environ.get("LINX_WGPU_HINT")


def renderer_info():
    with open("/wgpu/libwgpu_native.so", "rb") as lib:
        info = dict(wgpu_sha256=hashlib.file_digest(lib, "sha256").hexdigest(), memory_hint=HINT)
    if NVIDIA:
        info["nvidia_driver"] = NVIDIA
    return info


def check_hint(client, lines, expected=HINT):
    markers = [line for line in lines if line.startswith("LINX_WGPU_HINT ")]
    if client == "blood" and expected:
        require(markers and all(s == "LINX_WGPU_HINT " + expected for s in markers),
                "missing or inconsistent wgpu memory hint")
    else:
        require(not markers, "unexpected wgpu memory hint")
    return len(markers)


def check_gpu(pid):
    require(any(p.resolve() == Path("/dev/nvidia0") for p in Path(f"/proc/{pid}/fd").iterdir()),
            "window owner has no NVIDIA handle")


def gpu_samples(lines, ids, owner, minimum=3):
    # Only keep this trial's PIDs. A dash from the driver is not a zero.
    names = {pid: name for name, (pid, _) in ids.items()}
    rows = {name: [] for name in ids}
    columns = []
    for line in lines:
        fields = line.split()
        if fields[:3] == ["#", "gpu", "pid"]:
            columns = fields[1:]
        if not fields or fields[0] != "0" or not columns:
            continue
        row = dict(zip(columns, fields))
        if not row.get("pid", "").isdigit() or int(row["pid"]) not in names:
            continue
        role = names[int(row["pid"])]
        rows[role].append({k: int(row[k]) if row.get(k, "").isdigit() else None
                           for k in ("sm", "mem", "fb")})
    require(len(rows[owner]) >= minimum and all((r["fb"] or 0) > 0 for r in rows[owner]),
            "no NVIDIA framebuffer accounting for the window owner")
    return rows


def framebuffer(pid, start, deadline):
    # Sample between input events. Discard every other process's row.
    begin = time.monotonic_ns()
    data = subprocess.check_output(["nvidia-smi", "pmon", "-i", "0", "-s", "m", "-c", "1"],
                                   stderr=subprocess.DEVNULL, timeout=2, text=True)
    done = time.monotonic_ns()
    require(done < deadline, "GPU sample overran the image check")
    rows = gpu_samples(data.splitlines(), {"ui": (pid, None)}, "ui", minimum=1)["ui"]
    require(len(rows) == 1, "ambiguous framebuffer reading")
    return dict(begin_ns=begin-start, end_ns=done-start, fb=rows[0]["fb"])
