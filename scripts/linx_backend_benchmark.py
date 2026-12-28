#!/usr/bin/env python3
"""Compare default/Fast LinX binaries in the private UI benchmark session.

Example:
  python3 scripts/linx_backend_benchmark.py --default /abs/linx-default \
    --patched /abs/linx-fast --scene list-scroll --apps 32 --seconds 20

The harness launches the actual Link Console/SoundMap UI with an in-memory
fixture. RSS is sampled from /proc; render/layout counters come from the app.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
SESSION = ROOT / "scripts/linx_private_benchmark_session.py"
SCENES = ("map-idle", "map-active", "list-scroll", "drag", "repeated-open-close")


def parser():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--default", required=True, help="absolute path to default backend executable")
    p.add_argument("--patched", required=True, help="absolute path to Fast backend executable")
    p.add_argument("--scene", choices=SCENES, default="map-active")
    p.add_argument("--apps", type=int, choices=(4, *range(16, 65)), default=32)
    p.add_argument("--seconds", type=int, default=20)
    p.add_argument("--output", help="result JSON path (default: private session results)")
    p.add_argument("--inside-session", action="store_true", help=argparse.SUPPRESS)
    p.add_argument("--reverse-order", action="store_true")
    p.add_argument("--run-id", default="pass1", choices=("smoke", "pass1", "pass2", "native-fix"))
    return p


def rss_bytes(pid):
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                return int(line.split()[1]) * 1024
    except (OSError, ValueError):
        pass
    return None


def run_one(label, binary, args, root):
    env = os.environ.copy()
    env.update({"LINX_BENCH_APPS": str(args.apps), "LINX_BENCH_SCENE": args.scene,
                "LINX_BENCH_SECONDS": str(args.seconds)})
    cmd = [str(binary), "--benchmark", "--scene", args.scene,
           "--seconds", str(args.seconds), "--apps", str(args.apps)]
    proc = subprocess.Popen(cmd, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True, bufsize=1)
    readings = []
    cpu_samples = []
    whole_gpu = []
    started = time.monotonic()
    previous = None
    gpu_path = root / "logs" / f"{args.run_id}-{label}-{args.scene}-pmon.log"
    gpu_log = gpu_path.open("w")
    gpu_proc = subprocess.Popen(["nvidia-smi", "pmon", "-s", "um", "-d", "1"],
                                stdout=gpu_log, stderr=subprocess.STDOUT)
    sampler_stop = threading.Event()
    def sample_rss():
        nonlocal previous
        next_gpu = 0.0
        while not sampler_stop.is_set():
            now = time.monotonic()
            value = rss_bytes(proc.pid)
            if value is not None and now - started >= 3:
                readings.append(value)
            try:
                fields = Path(f"/proc/{proc.pid}/stat").read_text().rsplit(")", 1)[1].split()
                ticks = int(fields[11]) + int(fields[12])
                if previous is not None and now - started >= 3:
                    cpu_samples.append((ticks-previous[1])/os.sysconf("SC_CLK_TCK")/(now-previous[0])*100)
                previous = (now, ticks)
            except (OSError, ValueError, IndexError):
                pass
            if now >= next_gpu:
                sample = subprocess.run(["nvidia-smi", "--query-gpu=utilization.gpu,power.draw",
                                         "--format=csv,noheader,nounits"], capture_output=True, text=True, timeout=5)
                if now - started >= 3 and sample.returncode == 0:
                    try:
                        utilization, watts = map(float, sample.stdout.strip().split(","))
                        whole_gpu.append(dict(utilization=utilization, watts=watts))
                    except ValueError:
                        pass
                next_gpu = now + 1
            sampler_stop.wait(0.2)
    sampler = threading.Thread(target=sample_rss, daemon=True)
    sampler.start()
    deadline = time.monotonic() + args.seconds + 75
    try:
        output, _ = proc.communicate(timeout=max(1, deadline - time.monotonic()))
    except subprocess.TimeoutExpired as error:
        proc.kill()
        proc.wait()
        raise RuntimeError(f"{label} benchmark timed out") from error
    finally:
        sampler_stop.set()
        sampler.join(timeout=6)
        gpu_proc.terminate()
        gpu_proc.wait(timeout=5)
        gpu_log.close()
    lines = output.splitlines()
    log = root / "logs" / f"{args.run_id}-{label}-{args.scene}.log"
    log.write_text("\n".join(lines) + "\n")
    if proc.returncode:
        raise RuntimeError(f"{label} exited {proc.returncode}; see {log}")
    result_line = next((line[len("BENCH_RESULT "):] for line in reversed(lines)
                        if line.startswith("BENCH_RESULT ")), None)
    if result_line is None:
        raise RuntimeError(f"{label} emitted no BENCH_RESULT; see {log}")
    result = json.loads(result_line)
    outputs = 2 if args.apps == 4 else 6
    if result.get("apps") != args.apps or result.get("outputs") != outputs or result.get("phase") != "Running":
        raise RuntimeError(f"{label} fixture correctness check failed: {result}")
    if args.apps == 4 and args.scene in ("map-idle", "map-active", "drag"):
        if not result.get("fixed_full_map") or result.get("light") is not False:
            raise RuntimeError(f"{label} skipped full map drawing: {result}")
    if args.scene == "list-scroll" and not result.get("scroll_reversed"):
        raise RuntimeError(f"{label} did not complete forward and reverse real picker scrolling: {result}")
    if args.scene in ("map-active", "drag") and not result.get("map_renders", 0):
        raise RuntimeError(f"{label} SoundMap did not render: {result}")
    result["rss_peak_bytes"] = max(readings) if readings else None
    result["rss_mean_bytes"] = round(sum(readings) / len(readings)) if readings else None
    result["rss_samples"] = len(readings)
    result["cpu_one_core_mean_pct"] = sum(cpu_samples)/len(cpu_samples) if cpu_samples else None
    result["whole_gpu_samples"] = whole_gpu
    result["pmon_log"] = str(gpu_path)
    result["pid"] = proc.pid
    result["binary_sha256"] = hashlib.file_digest(binary.open("rb"), "sha256").hexdigest()
    result["log"] = str(log)
    return result


def main():
    args = parser().parse_args()
    if args.scene == "list-scroll" and args.apps == 4:
        raise SystemExit("--scene list-scroll requires at least 16 apps")
    if args.seconds < 5 or args.seconds > 600:
        raise SystemExit("--seconds must be in 5..600")
    for name in ("default", "patched"):
        path = Path(getattr(args, name))
        if not path.is_absolute() or not path.is_file() or not os.access(path, os.X_OK):
            raise SystemExit(f"--{name} must name an executable absolute file")
        setattr(args, name, path.resolve())
    if not args.inside_session and os.environ.get("LINX_BENCHMARK_PRIVATE") != "1":
        command = [sys.executable, str(Path(__file__).resolve()), "--inside-session",
                   "--default", str(args.default), "--patched", str(args.patched),
                   "--scene", args.scene, "--apps", str(args.apps), "--seconds", str(args.seconds)]
        if args.output:
            command += ["--output", args.output]
        command += ["--run-id", args.run_id]
        if args.reverse_order:
            command += ["--reverse-order"]
        return subprocess.run([sys.executable, str(SESSION), *command], cwd=ROOT, check=False).returncode

    root = Path(os.environ.get("LINX_BENCH_ROOT", "")).resolve()
    if os.environ.get("LINX_BENCHMARK_PRIVATE") != "1" or not root.is_dir():
        raise SystemExit("Refusing: use the private benchmark session runner")
    # Explicit outputs must also remain inside the isolated session.
    output = Path(args.output).resolve() if args.output else root / "results" / f"{args.run_id}-{args.scene}.json"
    if not output.is_relative_to(root):
        raise SystemExit("--output must stay inside the private benchmark root")
    if hashlib.file_digest(args.default.open("rb"), "sha256").digest() == hashlib.file_digest(args.patched.open("rb"), "sha256").digest():
        raise SystemExit("Refusing identical backend binaries")
    order = [("default", args.default), ("patched", args.patched)]
    if args.reverse_order:
        order.reverse()
    results = {
        "scene": args.scene,
        "apps": args.apps,
        "outputs": 6,
        "seconds": args.seconds,
        "order": [label for label, _ in order],
        "evidence": "process RSS and UI/layout counters; no allocation-stack profiling",
    }
    for label, binary in order:
        results[label] = run_one(label, binary, args, root)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps(results, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
