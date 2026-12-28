"""Paired LinX UI trials inside compare/run.sh's disposable namespace."""
import argparse
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import struct
import subprocess
import time

from PIL import Image, ImageChops

ROOT = Path("/tmp/linx")
OUT = Path("/evidence")
SUITES = {
    "map": ("map-active", "map-idle", "map-minimal", "map-drag"),
    "console": ("mixer-active", "mixer-idle", "picker-scroll"),
    "raster": ("mixer-active", "mixer-fixed", "mixer-no-ink"),
}
SECOND = 1_000_000_000


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def cmd(*args):
    return subprocess.check_output(args, timeout=5)


def sleep_until(ns):
    time.sleep(max(0, ns - time.monotonic_ns()) / SECOND)


def snapshot(pid):
    # The kernel rolls up CPU across the client's threads in /proc/PID/stat.
    # status here refers to the main thread alone. Switches are not wakeups.
    proc = Path("/proc") / str(pid)
    fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    switches = next(line.split()[1] for line in (proc / "status").read_text().splitlines()
                    if line.startswith("voluntary_ctxt_switches:"))
    return time.monotonic_ns(), int(fields[11]) + int(fields[12]), int(switches)


def count_resumes(rows, start, end):
    # PERF_RECORD_SWITCH followed by PERF_SAMPLE_TIME. A first switch-in
    # can precede any observed switch-out, so attach during warmup.
    blocked = None
    resumed = preempted = 0
    previous = 0
    for kind, misc, size, when in rows:
        require(kind == 14 and size == 16 and previous <= when, "invalid scheduler record")
        previous = when
        if misc & (1 << 13):  # PERF_RECORD_MISC_SWITCH_OUT
            require(blocked is None, "consecutive switch-outs")
            blocked = not (misc & (1 << 14))  # SWITCH_OUT_PREEMPT
        else:
            if start <= when < end:
                require(blocked is not None, "missing switch-out before resume")
                resumed += int(blocked)
                preempted += int(not blocked)
            blocked = None
    require(previous, "no scheduler records during warmup or sampling")
    return dict(main_resumes=resumed, main_after_preemption=preempted)


def collect_resumes(probe, start, end):
    data = ctypes.c_void_p()
    size = probe.read_switches(ctypes.byref(data))
    if size < 0:
        raise OSError(-size, "reading main-thread switches: " + os.strerror(-size))
    return count_resumes(struct.iter_unpack("=IHHQ", ctypes.string_at(data, size)), start, end)


def thread_times(pid):
    # Kernel run time includes time in the driver. Match by TID and birth
    # time and report threads missed at either boundary rather than guessing.
    result = {}
    for task in (Path("/proc") / str(pid) / "task").iterdir():
        try:
            stat = (task / "stat").read_text()
            comm, fields = stat.rsplit(")", 1)
            runtime = int((task / "schedstat").read_text().split()[0])
        except (FileNotFoundError, ProcessLookupError):
            continue
        result[(int(task.name), fields.split()[19])] = (comm.split("(", 1)[1], runtime)
    return result


def thread_costs(pid, start, end):
    # llvmpipe names its raster workers. All other auxiliary threads stay
    # separate and unclassified. The main thread includes presentation.
    groups = {"main": 0, "llvmpipe": 0, "other": 0}
    for key in start.keys() & end.keys():
        name, runtime = end[key]
        group = ("main" if key[0] == pid else
                 "llvmpipe" if name.startswith("llvmpipe-") else "other")
        groups[group] += runtime - start[key][1]
    require(groups["main"] > 0 and min(groups.values()) >= 0, "thread CPU accounting unavailable")
    return dict(thread_cpu_ms={k: round(v / 1e6, 3) for k, v in groups.items()},
                unmatched_threads=len(start.keys() ^ end.keys()))


def pss(pid):
    data = Path(f"/proc/{pid}/smaps_rollup").read_text()
    return next(int(l.split()[1]) for l in data.splitlines() if l.startswith("Pss:"))


def grab(file):
    cmd("grim", "-t", "png", "-l", "2", str(file))
    with Image.open(file) as image:
        require(image.size == (1280, 800), image.size)
        return image.convert("RGB")


def start_compositor(env=None):
    config = ROOT / "sway.conf"
    config.write_text("""output * mode 1280x800
output * bg #425268 solid_color
default_border none
default_floating_border none
focus_follows_mouse no
xwayland disable
""")
    with (OUT / "sway.log").open("w") as log:
        wm = subprocess.Popen(["sway", "--unsupported-gpu", "-c", config],
                              stdout=log, stderr=subprocess.STDOUT, env=env)
    for _ in range(120):
        ipc = next(ROOT.glob("sway-ipc*.sock"), None)
        display = next((f for f in ROOT.glob("wayland-*") if f.is_socket()), None)
        if ipc and display:
            os.environ.update(SWAYSOCK=str(ipc), WAYLAND_DISPLAY=display.name)
            time.sleep(0.4)
            return wm
        require(wm.poll() is None, (OUT / "sway.log").read_text()[-500:])
        time.sleep(0.05)
    raise TimeoutError("private compositor did not start")


def send(pointer, command):
    pointer.stdin.write(command + "\n")
    pointer.stdin.flush()
    return int(pointer.stdout.readline())


def begin_pointer(client, drag):
    pointer = subprocess.Popen(["/probe/pointer"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               text=True)
    require(pointer.stdout.readline().strip() == "ready", "private pointer initialization")
    if not drag:
        send(pointer, "350 315")
        return pointer
    # The designs position Firefox differently. Move to a common starting
    # point under capture before sampling the identical absolute path.
    send(pointer, "239 219" if client == "rust" else "289 201")
    time.sleep(.09)
    send(pointer, "down")
    time.sleep(.09)
    send(pointer, "440 355")
    return pointer


def finish_drag(pointer, client, before):
    final = grab(OUT / f"{client}-map-drag.png")
    send(pointer, "up")
    pointer.stdin.close()
    require(pointer.wait(timeout=2) == 0, "virtual pointer shutdown")
    diff = ImageChops.difference(before, final)
    x, y = (239, 219) if client == "rust" else (289, 201)
    for px, py in [(x, y), (880, 355)]:
        crop = diff.crop((px-18, py-18, px+18, py+18))
        require(crop.getbbox() and max(hi for lo, hi in crop.getextrema()) > 25,
                f"{client} missing badge movement at {px}, {py}")


def latencies(inputs, stamp, end):
    if not inputs:
        return []
    # These scenes have no independent repaint clock. Only accept one
    # submission for each distinct request, with no pre-existing redraws.
    require(len(inputs) == len(stamp), f"{len(inputs)} requests but {len(stamp)} submissions")
    delta = []
    for sent, submitted, deadline in zip(inputs, stamp, inputs[1:] + [end]):
        require(sent <= submitted < deadline, "ambiguous pointer response")
        delta.append(round((submitted-sent)/1e6, 3))
    return delta


def presentation_samples(rows, inputs, start, end, control=False):
    """Match compositor feedback by present ID, never callback arrival order."""
    calls, replies = {}, {}
    for serial, entered, when, status in rows:
        if entered:
            require(serial == len(calls) + 1 and 0 < entered <= when and status == 0,
                    f"invalid Vulkan call {serial}, status {status}")
            calls[serial] = (entered, when)
        else:
            require(serial in calls and serial not in replies, f"stray feedback {serial}")
            replies[serial] = (when, status)
    timed = [key for key, (_, returned) in calls.items() if start <= returned < end]
    require(inputs and len(timed) == len(inputs), f"{len(inputs)} inputs but {len(timed)} calls")
    require(all(key in timed or not start <= when < end for key, (when, _) in replies.items()),
            "unrelated presentation during input window")
    stamp, displayed, flags, requested = [], [], [], []
    for key, sent, limit in zip(timed, inputs, inputs[1:] + [end]):
        entered, returned = calls[key]
        require(start <= sent <= entered <= returned < limit, f"ambiguous Vulkan call {key}")
        stamp.append(returned)
        requested.append(not control or key % 4 < 2)
        if not requested[-1]:
            require(key not in replies, f"unexpected control feedback {key}")
            continue
        require(key in replies, f"missing presentation feedback {key}")
        when, kind = replies[key]
        require(kind >= 0, f"discarded submission {key}")
        # A compositor can present before the asynchronous queue call returns.
        require(entered <= when < limit, f"ambiguous presentation {key}")
        displayed.append(when)
        flags.append(kind)
    if control:
        require(len(inputs) % 4 == 0 and 2 * sum(requested) == len(inputs), "unbalanced control")
        return stamp, dict(feedback_requested=requested)
    return stamp, dict(presented_ns=[t - start for t in displayed], presentation_flags=flags,
                       pointer_to_present_ms=latencies(inputs, displayed, end))


def visible_movement(scene, before, after):
    diff = ImageChops.difference(before, after)
    changed = diff.getbbox() is not None
    require(changed == (scene in ("map-active", "mixer-active")), f"unexpected visible motion: {scene}")
    if scene == "mixer-active":
        # Header activity alone cannot qualify as a moving bank.
        for x in range(0, 1280, 320):
            area = diff.crop((x, 150, x + 320, 750))
            require(area.getbbox() and max(hi for lo, hi in area.getextrema()) > 24,
                    f"no visible meter movement in strip {1+x//320}")
    return changed


def verify_ink(full, blank):
    # These are the twelve Level bounds in the private 1280x800 mixer,
    # including an allowance for stroke caps. Every other pixel must match.
    diff = ImageChops.difference(full, blank)
    for x in (195, 507, 818, 1130):
        for side in (x, x + 11):
            rect = (side - 1, 169, side + 9, 648)
            require(blank.crop(rect).getcolors(1), "stereo ink still visible")
            require(diff.crop(rect).getbbox(), "missing stereo meter difference")
            diff.paste(0, rect)
        rect = (x - 148, 731, x + 119, 744)
        require(blank.crop(rect).getcolors(1), "return ink still visible")
        require(diff.crop(rect).getbbox(), "missing return meter difference")
        diff.paste(0, rect)
    require(diff.getbbox() is None, f"pixels outside Level changed: {diff.getbbox()}")


def verify_raster(trials):
    for t in trials:
        require(148 <= t["submissions"] <= 154 and 270 <= t["ticks"] <= 274,
                "mixer did not maintain the 33 ms redraw clock")
        require(t["thread_cpu_ms"]["llvmpipe"] > 0 and not t["unmatched_threads"],
                "incomplete raster thread accounting")
        compare_fixture(trials[0], t)
    with Image.open(OUT / "blood-mixer-no-ink.png") as blank:
        for scene in ("mixer-active", "mixer-fixed"):
            with Image.open(OUT / f"blood-{scene}.png") as full:
                verify_ink(full.convert("RGB"), blank.convert("RGB"))


def validate_offsets(client, offsets):
    # Blood scrolls one row per notch. GPUI uses a pixel offset.
    positions = [abs(y) for y in offsets]
    require(len(positions) == 21 and positions[0] == 0 and positions[-1] < .5 and
            all(positions[i] < positions[i+1] for i in range(10)) and
            all(positions[i] > positions[i+1] for i in range(10, 20)),
            f"{client} wheel did not traverse and return: {offsets}")
    if client == "blood":
        require(positions[10] == 10, "expected ten rows")


def validate_fixture(client, scene, lines):
    picker = scene == "picker-scroll"
    is_map = scene.startswith("map-")
    result = {}
    if client == "rust":
        result = json.loads(next(l[13:] for l in lines if l.startswith("BENCH_RESULT ")))
        require(result["scene"] == ("map-idle" if scene == "map-drag" else scene) and
                result["apps"] == (32 if picker else 4) and result["outputs"] == (6 if picker else 2) and
                result["fixed_full_map"] == is_map and (not is_map or not result["light"]) and
                result["minimal"] == (scene == "map-minimal") and
                result["render_stats"]["width"] == 1280 and
                result["render_stats"]["height"] == 800 and
                "llvmpipe" in result["render_stats"]["gpu"], result)
    else:
        require(any(l.startswith("BENCH_DONE ") for l in lines), "incomplete Blood fixture")
    if picker:
        if client == "rust":
            rows, offsets = result["rows"], result["offsets"]
        else:
            rows = [[name, int(route), True] for _, route, name in
                    (l.split(" ", 2) for l in lines if l.startswith("BENCH_ROW "))]
            offsets = [int(l.split()[1]) for l in lines if l.startswith("BENCH_OFFSET ")]
        order = sorted(range(32), key=lambda i: (i % 5 == 0, i))
        expected = [[f"Benchmark Application {i:02}", i % 5, True] for i in order]
        require(rows == expected, f"{client} wrong picker inventory: {rows}")
        validate_offsets(client, offsets)
        return dict(rows=rows, offsets=offsets)
    name = "PULSE" if is_map else "METER"
    if client == "rust":
        readings = json.loads(next(l.split(" ", 1)[1] for l in lines if l.startswith(f"BENCH_{name}S ")))
    else:
        readings = [json.loads(l.split(" ", 1)[1]) for l in lines if l.startswith(f"BENCH_{name} ")]
    if is_map:
        require(len(readings) == 4 and all(len(row) == 4 and min(row) > 0 for row in readings),
                f"invalid pulse checkpoints: {readings}")
        return dict(pulses=readings)
    require(len(readings) == 32 and all(len(row) == 6 and -6000 < min(row) <= max(row) < 0
                                        for row in readings), "invalid mixer checkpoints")
    return dict(meters_cdb=readings)


def compare_fixture(first, second):
    if "rows" in first:
        require(first["rows"] == second["rows"], "picker mismatch")
    else:
        key = "pulses" if "pulses" in first else "meters_cdb"
        require(all(abs(a - b) <= 2 for left, right in zip(first[key], second[key], strict=True)
                    for a, b in zip(left, right, strict=True)), f"{key} mismatch")


def run_client(client, scene, run, env, threads, raster=False, feedback=False, resumes=False):
    drag = scene == "map-drag"
    picker = scene == "picker-scroll"
    mode = {"map-drag": "map-idle", "mixer-no-ink": "mixer-active"}.get(scene, scene)
    blood = "/no-ink" if scene == "mixer-no-ink" else "/blood"
    args = [blood] if client == "blood" else [
        "/gpui", "--benchmark", "--scene", mode, "--apps", "32" if picker else "4", "--seconds", "6"]
    prefix = f"{scene}-{client}-{run}"
    logfile = OUT / f"{prefix}.log"
    home = ROOT / prefix
    home.mkdir()
    env = dict(env, HOME=str(home), LINX_BENCH_SCENE=mode,
               VK_LAYER_PATH="/probe", VK_INSTANCE_LAYERS="VK_LAYER_LINX_present")
    for name in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"):
        env[name] = str(home / name)
        Path(env[name]).mkdir()
    fd = os.memfd_create("present")
    with os.fdopen(fd, "rb") as samples, logfile.open("w") as log:
        env["LINX_PRESENT_FD"] = str(fd)
        probe = ctypes.CDLL("/probe/switches.so") if resumes else None
        proc = subprocess.Popen(args, env=env, pass_fds=(fd,), stdout=log, stderr=subprocess.STDOUT)
        try:
            for _ in range(500):
                if "BENCH_READY " in logfile.read_text():
                    break
                require(proc.poll() is None, f"{client} exited at startup")
                time.sleep(.02)
            else:
                raise TimeoutError("no BENCH_READY")
            zero = time.monotonic_ns()
            if probe:
                status = probe.watch_switches(proc.pid)
                if status < 0:
                    raise OSError(-status, "private perf switch events unavailable: " + os.strerror(-status))
            # Screen reads finish before sampling. No image capture or logging
            # thread runs in either client during the timed interval.
            sleep_until(zero + 2 * SECOND)
            before = grab(Path("/tmp/first.png"))
            sleep_until(zero + 2_550_000_000)
            after = grab(Path("/tmp/after.png") if drag else OUT / f"{client}-{scene}.png")
            changed = visible_movement(scene, before, after)
            require(ImageChops.difference(before, background).getbbox(), "empty screen")
            pointer = begin_pointer(client, drag) if drag or picker else None
            sleep_until(zero + 3_200_000_000)
            if threads:
                before_threads = thread_times(proc.pid)
            start, ticks, ctx = snapshot(proc.pid)
            memory = []
            inputs = []
            for step in range(20):
                sleep_until(start + 150_000_000 + step * 240_000_000)
                if picker:
                    inputs.append(send(pointer, "forward" if step < 10 else "backward"))
                elif drag:
                    inputs.append(send(pointer, f"{462 + 22*step} 355"))
                if step in (3, 9, 16):
                    memory.append(pss(proc.pid))
            sleep_until(start + 5 * SECOND)
            end, ticks2, ctx2 = snapshot(proc.pid)
            costs = thread_costs(proc.pid, before_threads, thread_times(proc.pid)) if threads else {}
            if probe:
                costs.update(collect_resumes(probe, start, end))
            if picker:
                pointer.stdin.close()
                require(pointer.wait(timeout=2) == 0, "virtual pointer shutdown")
            elif drag:
                finish_drag(pointer, client, after)
            require(proc.wait(timeout=5) == 0, f"{client} exit {proc.returncode}")
            samples.seek(0)
            if feedback:
                rows = struct.iter_unpack("=qqqq", samples.read())
                stamp, timing = presentation_samples(rows, inputs, start, end, feedback == "control")
                costs.update(timing)
            else:
                events = list(struct.iter_unpack("=qq", samples.read()))
                require(events and all(status == 0 for _, status in events),
                        f"missing Vulkan probe or failed submission: {events[-3:]}")
                stamp = [ts for ts, _ in events if start <= ts < end]
            elapsed = (end - start) / SECOND
            require(4.99 <= elapsed <= 5.05, f"measurement interrupted: {elapsed}")
            lines = logfile.read_text().splitlines()
            fixture = validate_fixture(client, scene, lines)
            if raster:
                fixture["ticks"] = int(next(l.split("=")[1] for l in lines if l.startswith("BENCH_DONE ticks=")))
            delay = latencies(inputs, stamp, end)
            require((len(stamp) > 1 if changed or inputs or raster else not stamp),
                    f"{prefix}: motion={changed}, {len(stamp)} submissions")
            cpu_ms = 1000 * (ticks2 - ticks) / os.sysconf("SC_CLK_TCK")
            return dict(client=client, scene=scene, run=run, **fixture, **costs, seconds=round(elapsed, 4),
                        cpu_ms=cpu_ms, cpu_pct=round(cpu_ms / elapsed / 10, 2),
                        pss_kib=statistics.median(memory), submissions=len(stamp),
                        voluntary_switches_main=ctx2-ctx, autonomous_motion=changed,
                        input_ns=[t - start for t in inputs], submit_ns=[t - start for t in stamp],
                        pointer_to_submit_ms=delay)
        except Exception:
            print(logfile.read_text()[-1100:])
            raise
        finally:
            if probe:
                probe.release_switches()


def summarize(trials):
    summaries = []
    for scene, client in sorted({(t["scene"], t["client"]) for t in trials}):
        group = [t for t in trials if (t["scene"], t["client"]) == (scene, client)]
        seconds = sum(t["seconds"] for t in group)
        total = sum(t["submissions"] for t in group)
        cpu = sum(t["cpu_ms"] for t in group)
        item = dict(scene=scene, client=client, rounds=len(group),
                    submissions_per_s=round(total / seconds, 2),
                    cpu_pct=round(cpu / (10 * seconds), 2),
                    pss_mib=round(statistics.median(t["pss_kib"] for t in group) / 1024, 2))
        if total:
            item["cpu_ms_per_submit"] = round(cpu / total, 2)
        if "main_resumes" in group[0]:
            for name in ("main_resumes", "main_after_preemption"):
                item[name + "_per_s"] = round(sum(t[name] for t in group) / seconds, 2)
        if "thread_cpu_ms" in group[0]:
            item["thread_cpu_pct"] = {
                name: round(sum(t["thread_cpu_ms"][name] for t in group) / (10 * seconds), 2)
                for name in group[0]["thread_cpu_ms"]
            }
            item["unmatched_threads"] = sum(t["unmatched_threads"] for t in group)
            if total:
                item["thread_ms_per_submit"] = {
                    name: round(sum(t["thread_cpu_ms"][name] for t in group) / total, 3)
                    for name in group[0]["thread_cpu_ms"]
                }
        delay = sorted(d for t in group for d in t["pointer_to_submit_ms"])
        if delay:
            item.update(pointer_samples=len(delay),
                        median_ms=round(statistics.median(delay), 3),
                        p95_ms=delay[math.ceil(.95 * len(delay)) - 1])
        if "pointer_to_present_ms" in group[0]:
            shown = sorted(d for t in group for d in t["pointer_to_present_ms"])
            require(len(shown) == len(delay) > 0, "incomplete compositor timings")
            item.update(present_median_ms=round(statistics.median(shown), 3),
                        present_p95_ms=shown[math.ceil(.95 * len(shown)) - 1])
        if "feedback_requested" in group[0]:
            for requested, name in ((True, "with_feedback"), (False, "without_feedback")):
                subset = [ms for t in group for ms, enabled in
                          zip(t["pointer_to_submit_ms"], t["feedback_requested"], strict=True)
                          if enabled == requested]
                item[name + "_median_ms"] = round(statistics.median(subset), 3)
        summaries.append(item)
    return summaries


def run_pairs(options):
    raster = options.suite == "raster"
    peer = ("no-ink", "/no-ink") if raster else ("rust", "/gpui")
    binaries = {}
    for client, binary in (peer, ("blood", "/blood")):
        with open(binary, "rb") as file:
            binaries[client] = hashlib.file_digest(file, "sha256").hexdigest()
    if raster:
        require(binaries["blood"] != binaries["no-ink"], "identical probe binaries")
    trials = []
    # Retain validated trials on interruption, without publishing an
    # incomplete results.json or replacing a prior successful report.
    partial = OUT / "incomplete.json"
    for run in range(1, options.rounds + 1):
        scenes = options.scenes[::-1] if raster and run % 2 == 0 else options.scenes
        clients = ("blood",) if raster else (("rust", "blood") if run % 2 else ("blood", "rust"))
        for scene in scenes:
            first = None
            for client in clients:
                result = run_client(client, scene, run, os.environ, options.threads, raster,
                                    options.feedback, options.resumes)
                print({k: result[k] for k in ("client", "scene", "run", "cpu_pct", "pss_kib", "submissions")})
                if first is not None:
                    compare_fixture(first, result)
                first = result
                trials.append(result)
                partial.with_suffix(".tmp").write_text(json.dumps(
                    {"executables": binaries, "runs": trials}) + "\n")
                partial.with_suffix(".tmp").replace(partial)
                time.sleep(.3)
                empty = grab(Path("/tmp/empty.png"))
                require(ImageChops.difference(background, empty).getbbox() is None, "stale window")
        if raster:
            verify_raster(trials[-len(scenes):])
    report = OUT / "results.json"
    summary = summarize(trials)
    report.with_suffix(".tmp").write_text(json.dumps(
        {"executables": binaries, "summary": summary, "runs": trials}, indent=2) + "\n")
    report.with_suffix(".tmp").replace(report)
    partial.unlink()
    for row in summary:
        print(row)
    print("PASS paired", options.suite, "trials", len(trials))


def require_sandbox():
    require(os.environ["LINX_BENCH_ROOT"] == str(ROOT) == os.environ["XDG_RUNTIME_DIR"] and
            not Path("/run/user").exists() and not Path("/dev/snd").exists() and
            os.environ["WLR_BACKENDS"] == "headless", "requires the private benchmark container")


if __name__ == "__main__":
    require_sandbox()
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--rounds", type=int, choices=(1, 2, 3, 4), default=2)
    parser.add_argument("suite", choices=SUITES)
    parser.add_argument("--threads", action="store_true")
    feedback = parser.add_mutually_exclusive_group()
    feedback.add_argument("--feedback", action="store_const", const="all",
                          help="measure Wayland presentation for spaced inputs")
    feedback.add_argument("--feedback-control", dest="feedback", action="store_const", const="control",
                          help="check the cost of requesting feedback on half the inputs")
    parser.add_argument("--resumes", action="store_true", help="track main-thread scheduler resumptions")
    parser.add_argument("--scenes", nargs="+")
    options = parser.parse_args()
    if options.suite == "raster":
        require(not options.scenes, "raster needs all three controls")
        options.threads = True
        options.scenes = SUITES["raster"]
    elif not options.scenes:
        options.scenes = SUITES["map"][:3] if options.suite == "map" else SUITES["console"]
    require(set(options.scenes) <= set(SUITES[options.suite]), "scene outside selected suite")
    if options.feedback:
        require(options.scenes in (["map-drag"], ["picker-scroll"]),
                "feedback needs --scenes map-drag or --scenes picker-scroll")
    require(len(options.scenes) == len(set(options.scenes)), "duplicate scenes")
    wm = start_compositor()
    try:
        background = grab(Path("/tmp/wall.png"))
        run_pairs(options)
    finally:
        if wm.poll() is None:
            subprocess.run(["swaymsg", "exit"], capture_output=True, timeout=4)
            wm.wait(5)
