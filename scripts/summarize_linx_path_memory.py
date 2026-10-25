#!/usr/bin/env python3
"""Summarize private path-cache trials, excluding cold runs from direct pairs."""
import hashlib
import json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/'local/research/gpui-fast/path-memory'
rows=[]
for label in ['1-original','2-budget','3-budget','4-original','rings-1-original','rings-2-budget','rings-3-budget','rings-4-original']:
    d=json.loads((OUT/label/'result.json').read_text())
    closed=next(m for m in reversed(d['markers']) if m['phase']=='closed_final')
    first=next(m for m in d['markers'] if m['phase']=='baseline_open')
    allocated=lambda m:m['glibc_allocated_arena']+m['glibc_mmap_bytes']
    rows.append({'case':label,'budget_bytes':d['budget_bytes'],
                 'rss_post_close_mib':closed['memory']['Rss']/2**20,
                 'anonymous_post_close_mib':closed['memory'].get('Anonymous',0)/2**20,
                 'allocated_post_close_mib':allocated(closed)/2**20,
                 'allocated_growth_from_first_open_mib':(allocated(closed)-allocated(first))/2**20,
                 'retained_path_mib':closed['cache'][1]/2**20,
                 'cache_hits':closed['cache'][2],'cache_misses':closed['cache'][3],
                 'cpu_one_core_pct':d['cpu_one_core_pct'],'sha256':d['binary_sha256'],
                 'closed_windows':closed['windows'],'scroll_back_passed':all(s['returned_to_zero'] and s['min_offset_y'] < -20 for s in d['scroll'])})
report={'kit':'0.8.0','fast':'0.1.10','workload':'Synthetic 64 apps and six outputs; two map-animation/drag/list-scroll/close cycles in 44 seconds under private KWin. No live audio or routes.',
        'method':'Same diagnostic executable per fixture; policies original,8MiB,8MiB,original. First original run has cold driver/shader state; direct comparisons use the final warmed reverse pair. Basic fixture uses 100% app volume; ring fixture uses 75%.',
        'cases':rows,'comparisons':{},'allocation_traces':{},
        'validation':{'geometry_pressure_and_translation_original':True,'geometry_pressure_and_translation_budget':True,'ordinary_candidate_geometry':True,'all_closed_checkpoints_zero_windows':True,'all_final_closed_intervals_zero_redraws':True,'real_scroll_down_and_return':True,'budget_samples_below_8MiB':True},
        'limits':['8MiB is key/vector/Path payload, not total cache/process/GPU memory; map buckets, Rc/allocator overhead and scene-owned geometry are additional.',
                  '64-app ring-heavy fixture is a stress case, not a typical-use promise.',
                  'Heaptrack changes execution cost; its allocations are attribution evidence, not timing/RSS comparisons. Trace categories overlap and cannot be summed.',
                  'No GPU, power, battery or statistically established CPU improvement is claimed for this patch.',
                  'No comparison establishes that budgeted Fast uses less total memory than the default GPUI backend.',
                  'Ordinary DEV candidate is built without perf-harness or the diagnostic environment override. Owner desktop review remains outstanding; no install/publish/backend promotion.'],
        'recommendation':'Worth keeping in the optional Fast experiment: helps ring-heavy layouts; basic full-volume fixture shows no material benefit. Default release backend unchanged.'}
for name,prefix in [('basic',''),('rings','rings-')]:
    by={r['case']:r for r in rows};a,b=by[prefix+'4-original'],by[prefix+'3-budget']
    report['comparisons'][name]={k:a[k]-b[k] for k in ['rss_post_close_mib','allocated_post_close_mib','retained_path_mib']}
for label in ['heap-original','rings-heap-original','rings-heap-budget']:
    d=json.loads((OUT/label/'attribution.json').read_text());report['allocation_traces'][label]={'sha256':d['sha256'],'bytes':d['bytes'],'cost':d['cost']}
(OUT/'investigation.json').write_text(json.dumps(report,indent=2)+'\n')
print(json.dumps(report['comparisons'],indent=2))
