"""Time one native LinX primary with either the GPUI mixer or a Blood child."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import struct
import subprocess
import time
from typing import NamedTuple

from PIL import ImageChops

from measure import (OUT, ROOT, SECOND, grab, pss, require, require_sandbox, sleep_until,
                     start_compositor, thread_costs, thread_times, visible_movement)
from reopen import mixer_id, surface_events
from renderer import NVIDIA, check_gpu, check_hint, gpu_samples, renderer_info

ALLOCATIONS = os.environ.get("LINX_BENCH_ALLOCATIONS")


class Process(NamedTuple):
    parent: int
    birth: int
    state: str
    cpu: int
    reaped: int


def parse_stat(line):
    # comm may contain spaces and parentheses. Fields here start at state (3).
    fields = line.rsplit(")", 1)[1].split()
    return Process(int(fields[1]), int(fields[19]), fields[0], int(fields[11]) + int(fields[12]),
                   int(fields[13]) + int(fields[14]))


def descendants(table, root):
    result = {root: table[root]}
    pending = [root]
    while pending:
        parent = pending.pop()
        for pid, row in table.items():
            if row.parent == parent and pid not in result:
                result[pid] = row
                pending.append(pid)
    return result


def sample(root):
    # A new PID namespace contains only this trial and the private services.
    # Follow PPIDs across all threads (the bridge starts the child off-main).
    table = {}
    for path in Path("/proc").glob("[0-9]*/stat"):
        try:
            table[int(path.parent.name)] = parse_stat(path.read_text())
        except (FileNotFoundError, ProcessLookupError):
            continue
    require(root in table, "primary disappeared")
    return descendants(table, root)


def identify(tree, root, client, executable):
    require(len(tree) == (2 if client == "blood" else 1), "missing or extra LinX process")
    result = {}
    for pid, proc in tree.items():
        path = "/gpui" if pid == root else "/blood"
        require(proc.state not in ("X", "Z") and executable(pid) == path, "unexpected LinX executable")
        role = "gpui" if client == "rust" else "parent" if pid == root else "child"
        result[role] = (pid, proc.birth)
    return result


def executable(pid):
    return os.readlink(f"/proc/{pid}/exe")


def check_tree(tree, identities):
    require({(pid, p.birth) for pid, p in tree.items()} == set(identities.values()),
            "LinX process exited or was replaced")
    require(all(p.state not in ("Z", "X") for p in tree.values()), "dead LinX process")


def check_source(result, client, active):
    require(result["blood"] == (client == "blood") and result["active"] == active and
            result["owns_console"] and result["apps"] == 4 and result["outputs"] == 3 and
            8950 <= result["elapsed_ms"] <= 9300, "wrong desktop or duration")
    tick, published = result["tick"], result["published"]
    if active:
        require(270 <= published <= tick and tick - published <= 3 and
                result["sequences"] == [tick * 2] * 8, "incomplete signal bank or sample cadence")
    else:
        require(tick == published == 0 and result["sequences"] == [None] * 8, "unexpected idle input")


def check_mixer(client, active, before, after):
    visible_movement("mixer-active" if active else "mixer-idle", before, after)
    if client == "blood":
        # A local-only inventory can supply valid readings but leave every
        # guarded Studio fader disabled. Check the four colored rail centers.
        for x in (172, 484, 795, 1107):
            rgb = after.getpixel((x, 560))
            require(max(rgb) > 160 and max(rgb) - min(rgb) > 55, "inactive Studio rail")
    if active:
        # The return bars have their own samples. Each must move as well
        # as the corresponding vertical send meters during warmup.
        diff = ImageChops.difference(before, after)
        for i in range(4):
            x = (195, 507, 818, 1130)[i] if client == "blood" else 199 + 313*i
            y = 737 if client == "blood" else 442
            bottom = 648 if client == "blood" else 355
            require(diff.crop((x, 175, x+19, bottom)).getbbox(), "stationary send")
            require(diff.crop((x-124, y-4, x+114, y+4)).getbbox(), "stationary return")


def startup_times(events, launch, ready, start):
    # The primary announces ownership asynchronously. In particular GPUI
    # can already own the window before Sway sees its first buffer.
    created, first = events[0][0], events[1][0]
    require(launch <= created <= first < start and launch <= ready < start,
            "mixer startup outside this launch")
    return dict(create_ns=created-launch, first_buffer_ns=first-launch,
                ready_observed_ns=ready-launch)


def commits(events, start, end, active):
    require(len(events) >= 3 and events[0][2:] == ("M", "create") and
            events[-1][2:] == ("M", "destroy") and len({e[1] for e in events}) == 1 and
            all(e[2:] == ("M", "buffer") for e in events[1:-1]) and
            events[1][0] < start < end < events[-1][0], "unexpected mixer lifetime")
    times = [e[0]-start for e in events[1:-1] if start <= e[0] < end]
    if active:
        require(all(any(i*SECOND <= t < (i+1)*SECOND for t in times) for i in range(5)),
                "mixer stopped drawing")
    else:
        require(not times, "idle mixer committed buffers")
    return times


def allocation_trace(raw, start, end):
    # Match by opaque handle in append order. Two threads can timestamp
    # unrelated calls in either order. Discard the handles before export.
    require(raw and len(raw) % 40 == 0, "empty or incomplete allocation trace")
    blocks, live = [], {}
    for when, handle, size, kind, flags in struct.iter_unpack("=5Q", raw):
        if size:
            require(handle not in live, "duplicate live Vulkan allocation")
            block = dict(allocated_ns=when-start, bytes=size, memory_type=kind, flags=flags)
            live[handle] = block
            blocks.append(block)
        else:
            require(handle in live, "unmatched Vulkan free")
            block = live.pop(handle)
            require(when-start >= block["allocated_ns"], "Vulkan lifetime went backwards")
            block["freed_ns"] = when-start

    def local_at(t):
        # VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT also covers host-visible
        # device memory. Never count the two properties as separate heaps.
        return sum(b["bytes"] for b in blocks if b["flags"] & 1 and
                   b["allocated_ns"] <= t < b.get("freed_ns", end-start+1))

    first, last = local_at(0), local_at(end-start)
    require(first > 0 and last > 0, "no live device-local memory")
    return dict(local_start_bytes=first, local_end_bytes=last, blocks=blocks)


def measure(root, client, ids):
    def checked_sample():
        tree = sample(root)
        check_tree(tree, ids)
        require(identify(tree, root, client, executable) == ids, "changed executable")
        return tree

    initial = {pid: thread_times(pid) for pid, _ in ids.values()}
    before = checked_sample()
    owner = "child" if client == "blood" else "gpui"
    if NVIDIA:
        pid = ids[owner][0]
        check_gpu(pid)
        monitor = subprocess.Popen(["nvidia-smi", "pmon", "-i", "0", "-s", "um", "-c", "5"],
                                   stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    start = time.monotonic_ns()
    memory = {role: [] for role in ids}
    for at in (1, 2.5, 4):
        sleep_until(start + int(at * SECOND))
        checked_sample()
        for role, (pid, _) in ids.items():
            memory[role].append(pss(pid))
    sleep_until(start + 5*SECOND)
    after = checked_sample()
    end = time.monotonic_ns()
    require(4.99 <= (end-start)/SECOND <= 5.05, "measurement interrupted")
    roles = {}
    for role, (pid, birth) in ids.items():
        require(after[pid].reaped == before[pid].reaped, "unaccounted helper CPU")
        cpu = after[pid].cpu - before[pid].cpu
        require(cpu >= 0, "process CPU went backwards")
        threads = thread_costs(pid, initial[pid], thread_times(pid))
        roles[role] = dict(pid=pid, birth=birth, cpu_ticks=cpu, pss_kib=memory[role], **threads)
    if NVIDIA:
        require(roles[owner]["thread_cpu_ms"]["llvmpipe"] == 0, "software raster worker active")
        data, _ = monitor.communicate(timeout=2)
        require(monitor.returncode == 0, "NVIDIA per-process sampling failed")
        for role, readings in gpu_samples(data.splitlines(), ids, owner).items():
            roles[role]["nvidia"] = readings
    return start, end, roles


def trial(client, active, run, wall):
    scene = "worker-active" if active else "worker-idle"
    label = f"{client}-{scene}-{run}"
    home = ROOT / label
    home.mkdir()
    env = dict(os.environ, HOME=str(home), LINX_BENCH_DESKTOP=client)
    if ALLOCATIONS:
        env.update(VK_LAYER_PATH="/probe", VK_INSTANCE_LAYERS="VK_LAYER_LINX_allocations")
    for key in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"):
        env[key] = str(home / key)
        Path(env[key]).mkdir()
    if client == "blood":
        env.update(LINX_BLOOD_CONTROL="/blood", LINX_WAYLAND_ACTIVATION="1")
    log = OUT / f"{label}.log"
    with log.open("w") as output:
        launch = time.monotonic_ns()
        proc = subprocess.Popen(["/gpui", "--benchmark", "--scene", scene, "--apps", "4",
                                 "--seconds", "6"], env=env, stdout=output, stderr=subprocess.STDOUT)
    try:
        for attempt in range(500):
            require(proc.poll() is None, "desktop startup failed")
            if "WORKER_READY" in log.read_text().splitlines():
                break
            if attempt in (100, 200):
                # An unusually slow start can end in the GPUI fallback.
                # Record only private process roles and observed surfaces
                # before the primary exits and the PID namespace disappears.
                startup = {}
                for pid, state in sample(proc.pid).items():
                    try:
                        binary = executable(pid)
                    except (FileNotFoundError, ProcessLookupError):
                        continue
                    events = surface_events(pid)
                    startup[pid] = dict(binary=binary, state=state.state, cpu_ticks=state.cpu,
                                        birth=state.birth, events=len(events),
                                        buffers=sum(e[3] == "buffer" for e in events),
                                        last=events[-1][3] if events else None)
                print(label, "waiting for desktop", (time.monotonic_ns()-launch)//1_000_000,
                      "ms", startup, flush=True)
            time.sleep(.02)
        else:
            raise TimeoutError("desktop did not become ready")
        zero = time.monotonic_ns()
        sleep_until(zero + 2*SECOND)
        ids = identify(sample(proc.pid), proc.pid, client, executable)
        owner = ids["child" if client == "blood" else "gpui"][0]
        window = mixer_id(owner)
        before = grab(ROOT / "first.png")
        sleep_until(zero + 2_550_000_000)
        after = grab(OUT / f"{client}-{scene}.png")
        require(ImageChops.difference(before, wall).getbbox(), "empty mixer")
        check_mixer(client, active, before, after)
        sleep_until(zero + 3_200_000_000)
        start, end, roles = measure(proc.pid, client, ids)
        require(mixer_id(owner) == window, "mixer replaced")
        require(proc.wait(timeout=5) == 0, f"parent exited with {proc.returncode}")
        lines = log.read_text().splitlines()
        devices = check_hint(client, lines)
        results = [json.loads(line.split(" ", 1)[1]) for line in lines
                   if line.startswith("WORKER_DONE ")]
        require(len(results) == 1, "no clean primary shutdown")
        check_source(results[0], client, active)
        require(not Path(f"/proc/{owner}").exists(), "window owner not reaped")
        if ALLOCATIONS:
            raw = (ROOT / f"allocations-{owner}").read_bytes()
            roles["child" if client == "blood" else "gpui"]["vulkan"] = allocation_trace(raw, start, end)
            if client == "blood":
                require(not (ROOT / f"allocations-{proc.pid}").exists(), "parent also created a Vulkan device")
        if client == "blood":
            require(not surface_events(proc.pid), "Rust also opened a window")
        # The compositor can observe the socket close just after wait().
        time.sleep(.25)
        events = surface_events(owner)
        times = commits(events, start, end, active)
        startup = startup_times(events, launch, zero, start)
        require(not ImageChops.difference(wall, grab(ROOT / "empty.png")).getbbox(), "stale mixer")
        return dict(client=client, scene=scene, run=run, window=window, source=results[0],
                    processes=roles, seconds=(end-start)/SECOND, buffer_ns=times,
                    startup=startup, hint_markers=devices)
    except Exception:
        print(log.read_text()[-900:])
        raise
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=4)


def summarize(trials, hz):
    seconds = sum(t["seconds"] for t in trials)
    frames = sum(len(t["buffer_ns"]) for t in trials)
    summary = dict(client=trials[0]["client"], scene=trials[0]["scene"], rounds=len(trials),
                   buffers_per_s=round(frames/seconds, 2), costs={})
    for name in (*trials[0]["processes"], "tree"):
        ticks, memory = 0, []
        for trial in trials:
            roles = trial["processes"]
            group = list(roles.values()) if name == "tree" else [roles[name]]
            ticks += sum(p["cpu_ticks"] for p in group)
            # Sum simultaneous PSS samples before taking the per-run median.
            memory.append(statistics.median(sum(values) for values in zip(
                *(p["pss_kib"] for p in group), strict=True)))
        costs = dict(cpu_cores=round(ticks/hz/seconds, 4),
                     pss_mib=round(statistics.median(memory)/1024, 2))
        if frames:
            costs["cpu_ms_per_buffer"] = round(1000*ticks/hz/frames, 3)
        summary["costs"][name] = costs
    return summary


def run(rounds):
    report = dict(executables={}, runs=[], hz=os.sysconf("SC_CLK_TCK"), **renderer_info())
    for name in ("gpui", "blood"):
        with open("/" + name, "rb") as binary:
            report["executables"][name] = hashlib.file_digest(binary, "sha256").hexdigest()
    partial = OUT / "incomplete.json"
    wall = grab(ROOT / "wall.png")
    for i in range(1, rounds+1):
        for active in (True, False):
            for client in (("rust", "blood") if i % 2 else ("blood", "rust")):
                row = trial(client, active, i, wall)
                report["runs"].append(row)
                partial.write_text(json.dumps(report, indent=2) + "\n")
                print(i, summarize([row], report["hz"]))
    report["summary"] = [summarize([t for t in report["runs"] if (t["client"], t["scene"]) == key],
                                   report["hz"])
                         for key in sorted({(t["client"], t["scene"]) for t in report["runs"]})]
    partial.write_text(json.dumps(report, indent=2) + "\n")
    partial.replace(OUT / "results.json")
    print("PASS primary and worker trials", len(report["runs"]))


if __name__ == "__main__":
    require_sandbox()
    parser = argparse.ArgumentParser()
    parser.add_argument("suite", choices=["worker"])
    parser.add_argument("--rounds", type=int, choices=(1, 2, 3, 4), default=2)
    args = parser.parse_args()
    wm = start_compositor(dict(os.environ, LD_PRELOAD="/probe/layers.so"))
    try:
        run(args.rounds)
    finally:
        if wm.poll() is None:
            subprocess.run(["swaymsg", "exit"], timeout=4, capture_output=True)
            wm.wait(5)
