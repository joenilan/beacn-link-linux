#!/usr/bin/env python3
"""Build isolated benchmark executables. Never launches or installs an app."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'local/research/gpui-fast/builds'
OUT.mkdir(parents=True, exist_ok=True)

def sha(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()

builds = []
for label, extra in [('default', ''), ('fast-patched', ',gpui-fast')]:
    features = 'studio,native-control,perf-harness' + extra
    cmd = ['cargo', 'build', '--release', '--locked', '--manifest-path',
           str(ROOT/'app-gpui/Cargo.toml'), '--features', features,
           '--bin', 'beacn-linx-gpui', '--message-format=json-render-diagnostics']
    source = None
    with (OUT/f'{label}.log').open('w') as log:
        proc = subprocess.Popen(cmd, cwd=ROOT, text=True, stdout=subprocess.PIPE, stderr=log)
        for line in proc.stdout:
            log.write(line)
            try: event = json.loads(line)
            except json.JSONDecodeError: continue
            if (event.get('reason') == 'compiler-artifact'
                    and event.get('target', {}).get('name') == 'beacn-linx-gpui'
                    and event.get('executable')):
                source = Path(event['executable']).resolve(strict=True)
        if proc.wait():
            raise SystemExit(f'{label} build failed: {OUT / (label+".log")}')
    if source is None: raise SystemExit(f'Cargo did not report {label} executable')
    destination = OUT / f'linx-DEV-{label}'
    fd, name = tempfile.mkstemp(prefix='.'+destination.name, dir=OUT)
    os.close(fd)
    temporary = Path(name)
    try:
        shutil.copy2(source, temporary)
        temporary.replace(destination)
    finally: temporary.unlink(missing_ok=True)
    builds.append(dict(backend=label, features=features, sha256=sha(destination),
                       executable=str(destination), profile='release', synthetic_only=True))
    print(f'{label} build ready: {destination}', flush=True)
assert builds[0]['sha256'] != builds[1]['sha256']
manifest = dict(builds=builds, commit=subprocess.check_output(['git','rev-parse','HEAD'],cwd=ROOT,text=True).strip(),
                dirty=bool(subprocess.check_output(['git','status','--porcelain'],cwd=ROOT)),
                lockfile_sha256=sha(ROOT/'app-gpui/Cargo.lock'))
(OUT/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
