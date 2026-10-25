#!/usr/bin/env python3
"""Summarize recorded paired runs; missing GPU utilization is never zero."""
import json
from pathlib import Path
from statistics import mean

ROOT=Path(__file__).resolve().parents[1]
BASE=ROOT/'local/linx-private-benchmark'
scenes=['map-idle','map-active','list-scroll','drag','repeated-open-close']
report={'scope':'Synthetic LinX UI on private 1280x800 KWin, 64 apps/6 outputs. No live audio. CPU draw times are not GPU execution times. Whole-device power is contextual, not attributable to this app. No allocation-stack tracing tools installed.', 'scenes':{}}
for scene in scenes:
    runs=[json.loads((BASE/'results'/f'pass{i}-{scene}.json').read_text()) for i in [1,2]]
    row={}
    for backend in ['default','patched']:
        values=[run[backend] for run in runs]
        pmon=[]
        for value in values:
            rows=[]
            for line in Path(value['pmon_log']).read_text().splitlines():
                fields=line.split()
                if len(fields)>10 and fields[1]==str(value['pid']):rows.append(fields)
            for fields in rows[3:]:
                pmon.append(dict(sm_pct=float(fields[3]) if fields[3]!='-' else None,
                                 framebuffer_mib=float(fields[9]) if fields[9]!='-' else None))
        usable=lambda k:[v[k] for v in pmon if v[k] is not None]
        frames=[v.get('render_stats',{}).get('draw_p95_ms') for v in values]
        frames=[v for v in frames if v is not None]
        row[backend]={
            'rss_mean_mib':round(mean(v['rss_mean_bytes']/2**20 for v in values),2),
            'rss_peak_mib':round(max(v['rss_peak_bytes']/2**20 for v in values),2),
            'cpu_mean_one_core_pct':round(mean(v['cpu_one_core_mean_pct'] for v in values),2),
            'mean_run_p95_cpu_draw_ms':round(mean(frames),3) if frames else None,
            'mean_map_renders':mean(v['map_renders'] for v in values),
            'gpu_framebuffer_mean_mib':round(mean(usable('framebuffer_mib')),2) if usable('framebuffer_mib') else None,
            'gpu_sm_numeric_samples':len(usable('sm_pct')),
            'gpu_sm_all_rows':len(pmon),
            'gpu_sm_numeric_range': [min(usable('sm_pct')),max(usable('sm_pct'))] if usable('sm_pct') else None,
            'whole_device_power_mean_watts':round(mean(g['watts'] for v in values for g in v['whole_gpu_samples']),2),
            'render_stats':[v.get('render_stats') for v in values],
            'binary_sha256':values[0]['binary_sha256'],
        }
        assert len({v['binary_sha256'] for v in values})==1,'Mixed builds'
        assert all('NVIDIA GeForce RTX 3080' in v.get('render_stats',{}).get('gpu','') for v in values),'Renderer mismatch'
    report['scenes'][scene]=row
path=ROOT/'local/research/gpui-fast/comparison.json'
path.write_text(json.dumps(report,indent=2)+'\n')
for scene,row in report['scenes'].items():
    print(scene, {k:{metric:v[metric] for metric in ['rss_mean_mib','cpu_mean_one_core_pct','mean_run_p95_cpu_draw_ms','gpu_framebuffer_mean_mib']} for k,v in row.items()})
