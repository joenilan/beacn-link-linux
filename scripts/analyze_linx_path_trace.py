#!/usr/bin/env python3
"""Compact heaptrack peak stacks; categories overlap and must not be added."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('input',type=Path)
p.add_argument('output',type=Path)
p.add_argument('--tool',required=True,type=Path)
a=p.parse_args()
cmd=[str(a.tool),'-f',str(a.input),'-F','/dev/stdout','--flamegraph-cost-type','peak','-a','0','-T','0','-p','0']
proc=subprocess.Popen(cmd,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
counts=dict(total=0,path_cache=0,path_tessellation=0,path_copy=0,shape_key=0)
top=[]
for line in proc.stdout:
    if ';' not in line:continue
    try:stack,count=line.rsplit(None,1);count=int(count)
    except ValueError:continue
    counts['total']+=count
    if 'path_cache' in stack:
        counts['path_cache']+=count
        if 'tessellate' in stack:counts['path_tessellation']+=count
        if 'moved' in stack:counts['path_copy']+=count
        if 'shape_key' in stack:counts['shape_key']+=count
        if count:
            top.append((count,stack))
            if len(top)>100:top=sorted(top,reverse=True)[:50]
error=proc.stderr.read();assert proc.wait()==0,error
with a.input.open('rb') as f:digest=hashlib.file_digest(f,'sha256').hexdigest()
result={'input':str(a.input.resolve()),'sha256':digest,'cost':'bytes alive at global tracked heap peak; not post-close RSS','categories_overlap':True,'bytes':counts,'top_path_stacks':sorted(top,reverse=True)[:30]}
a.output.write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps(counts))
