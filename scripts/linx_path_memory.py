#!/usr/bin/env python3
"""Run private synthetic path-cache memory cases; no installed app or live audio.

Use scripts/linx_private_benchmark_session.py to supply the private compositor.
The same diagnostic executable tests original and 8 MiB payload policies.
Heaptrack cases are separate attribution runs, never timing/RSS comparisons.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT/'local/research/gpui-fast/path-memory'
HEAP = Path(os.environ.get('LINX_HEAPTRACK', shutil.which('heaptrack') or 'heaptrack'))

def stop(proc):
    if proc.poll() is None:
        os.killpg(proc.pid, signal.SIGTERM)
        try: proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL); proc.wait()

def read_memory(pid):
    data=Path(f'/proc/{pid}/smaps_rollup').read_text()
    return {k:int(v)*1024 for k,v in re.findall(r'^(\w+):\s+(\d+) kB',data,re.M)}

def run(binary, label, budget, profile):
    case=OUT/label
    case.mkdir(exist_ok=False)
    env=os.environ.copy();env['LINX_PATH_CACHE_BYTES']=str(budget)
    cmd=[str(binary),'--benchmark','--scene','memory-cycle','--apps','64','--seconds','44']
    if profile:cmd=[str(HEAP),'--record-only','--output',str(case/'heaptrack')]+cmd
    samples=[];markers=[];scroll=[];pid=None;seen=0;cpu_start=None;cpu_last=None
    started=time.monotonic()
    with (case/'app.log').open('w') as log:
        proc=subprocess.Popen(cmd,env=env,cwd=ROOT,stdout=log,stderr=log,start_new_session=True)
        try:
            while proc.poll() is None:
                if time.monotonic()-started>120:raise RuntimeError(label+' timed out')
                lines=(case/'app.log').read_text(errors='replace').splitlines()
                for line in lines[seen:]:
                    if line.startswith('MEM_READY '):pid=int(line.split('pid=')[1].split()[0])
                    if line.startswith('MEM_PHASE '):
                        mark=json.loads(line[len('MEM_PHASE '):]);mark['elapsed_s']=time.monotonic()-started
                        if pid:
                            try:mark['memory']=read_memory(pid)
                            except (OSError,ProcessLookupError):pass
                        markers.append(mark)
                        print(json.dumps({'case':label,'phase':mark['phase'],'cycle':mark['cycle'],'windows':mark['windows'],'cache_mib':round(mark['cache'][1]/2**20,2),'rss_mib':round(mark.get('memory',{}).get('Rss',0)/2**20,2)}),flush=True)
                    if line.startswith('MEM_SCROLL '):scroll.append(json.loads(line[len('MEM_SCROLL '):]))
                seen=len(lines)
                if pid:
                    try:
                        m=read_memory(pid);m['elapsed_s']=time.monotonic()-started;samples.append(m)
                        fields=Path(f'/proc/{pid}/stat').read_text().rsplit(')',1)[1].split()
                        ticks=int(fields[11])+int(fields[12]);now=time.monotonic()
                        if cpu_start is None:cpu_start=(now,ticks)
                        cpu_last=(now,ticks)
                    except (OSError,ProcessLookupError):pass
                time.sleep(.2)
            if proc.returncode:raise RuntimeError(f'{label} exited {proc.returncode}; inspect {case / "app.log"}')
        finally:stop(proc)
    # Drain final lines emitted between the last poll and exit.
    for line in (case/'app.log').read_text().splitlines()[seen:]:
        if line.startswith('MEM_PHASE '):markers.append(json.loads(line[len('MEM_PHASE '):]))
        if line.startswith('MEM_SCROLL '):scroll.append(json.loads(line[len('MEM_SCROLL '):]))
    assert any(m['phase']=='done' for m in markers), 'No final checkpoint'
    closed=[m for m in markers if m['phase'] in ['closed','closed_final','done']]
    assert len([m for m in markers if m['phase']=='closed_final'])==2
    assert all(m['windows']==0 for m in closed), 'Closed window checkpoint failed'
    assert len(scroll)==2 and all(m['returned_to_zero'] and m['min_offset_y'] < -20 for m in scroll), 'Scroll-back failed'
    if budget:assert all(m['cache'][1]<=budget for m in markers), 'Path payload exceeded budget'
    final=next(m for m in reversed(markers) if m['phase']=='closed_final')
    done=next(m for m in markers if m['phase']=='done')
    assert done['map_renders']==final['map_renders'] and done['ui_renders']==final['ui_renders'],'Redraw after close'
    cpu=None
    if cpu_start and cpu_last and cpu_last[0]>cpu_start[0]:cpu=(cpu_last[1]-cpu_start[1])/os.sysconf('SC_CLK_TCK')/(cpu_last[0]-cpu_start[0])*100
    result=dict(case=label,budget_bytes=budget,profiled=profile,markers=markers,scroll=scroll,samples=samples,
                cpu_one_core_pct=cpu,binary_sha256=hashlib.file_digest(binary.open('rb'),'sha256').hexdigest())
    (case/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    return result

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--profile',action='store_true')
    parser.add_argument('--smoke',action='store_true')
    parser.add_argument('--rings',action='store_true')
    args=parser.parse_args()
    assert os.environ.get('LINX_BENCHMARK_PRIVATE')=='1','Use private session runner'
    OUT.mkdir(parents=True,exist_ok=True);OUT.chmod(0o700)
    binary=args.binary.resolve(strict=True)
    if args.smoke:cases=[('smoke-original',0,False)]
    elif args.rings and args.profile:
        os.environ['LINX_MEMORY_APP_VOLUME']='750'
        cases=[('rings-heap-original',0,True),('rings-heap-budget',8*1024*1024,True)]
    elif args.rings:
        os.environ['LINX_MEMORY_APP_VOLUME']='750'
        cases=[('rings-1-original',0,False),('rings-2-budget',8*1024*1024,False),('rings-3-budget',8*1024*1024,False),('rings-4-original',0,False)]
    elif args.profile:cases=[('heap-original',0,True),('heap-budget',8*1024*1024,True)]
    else:cases=[('1-original',0,False),('2-budget',8*1024*1024,False),('3-budget',8*1024*1024,False),('4-original',0,False)]
    for label,budget,profile in cases:run(binary,label,budget,profile)
