#!/usr/bin/env bash
# Build the pinned renderer once for both private memory-hint trials.
# Keep the lab library and the host SDK untouched.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
    ""|--fetch) ;;
    *) echo 'Usage: compare/build-memory.sh [--fetch]' >&2; exit 2 ;;
esac
export CARGO_FORK_AUTO_UPDATE=0 WGPU_NATIVE_VERSION=v29.0.1.1
revision=6aed50955d934ac36049ba8d002034841633ae02
headers=${LINX_WGPU_HEADERS:-"$HOME/git/blood-lab/tools/wgpu-native/include/webgpu"}
mkdir -p build/wgpu-trial "$HOME/.cache"
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
cd build/wgpu-trial
if [[ ${1:-} == --fetch && ! -f wgpu-native.tar.gz ]]; then
    curl -q --proto '=https' --fail --show-error --silent --location --max-time 90 \
        "https://codeload.github.com/gfx-rs/wgpu-native/tar.gz/$revision" -o wgpu-native.tar.gz
fi
echo 'bff001ca2f891d13dd9b5bd1fd6efc2003c54cfed9cdb21d3f84fc16d549e335  wgpu-native.tar.gz' | sha256sum -c -
echo "a483031c3fed05ea5dd1c74082a71676c46c5b2b820ccca10da515c033efc997  $headers/webgpu.h" | sha256sum -c -
python3 - "$revision" "$headers" <<'PY'
from pathlib import Path
import sys
import tarfile

# Only the C API's device descriptor conversion changes. The default
# continues to use wgpu's own default. Explicit mode logs prove selection.
root = Path("wgpu-native-" + sys.argv[1])
headers = Path(sys.argv[2])
original = b"memory_hints: Default::default(),"
trial = b'''memory_hints: match std::env::var("LINX_WGPU_HINT").as_deref() {
                Ok("memory") => {
                    eprintln!("LINX_WGPU_HINT memory");
                    wgt::MemoryHints::MemoryUsage
                }
                Ok("default") => {
                    eprintln!("LINX_WGPU_HINT default");
                    Default::default()
                }
                _ => Default::default(),
            },'''

def stage(path, data, pristine=None):
    if path.exists():
        existing = path.read_bytes()
        if existing == data:
            return
        if existing != pristine:
            raise SystemExit(f"Unexpected local contents in {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)

# Use the project's Rust version, skip the dependency's toolchain file.
with tarfile.open("wgpu-native.tar.gz") as archive:
    for name in ("Cargo.lock", "Cargo.toml", "LICENSE.APACHE", "LICENSE.MIT", "build.rs",
                 "ffi/wgpu.h", "src/conv.rs", "src/lib.rs", "src/logging.rs",
                 "src/unimplemented.rs", "src/utils.rs"):
        path = root / name
        data = archive.extractfile(str(path)).read()
        if name == "ffi/wgpu.h" and data != (headers / "wgpu.h").read_bytes():
            raise SystemExit("Wrong wgpu-native header revision")
        if name == "src/conv.rs":
            if data.count(original) != 1:
                raise SystemExit("Unexpected descriptor conversion")
            stage(path, data.replace(original, trial), data)
        else:
            stage(path, data)
stage(root / "ffi/webgpu-headers/webgpu.h", (headers / "webgpu.h").read_bytes())
PY
manifest="wgpu-native-$revision/Cargo.toml"
if [[ ${1:-} == --fetch ]]; then
    cargo fetch --manifest-path "$manifest" --locked --target x86_64-unknown-linux-gnu
fi
cargo rustc --manifest-path "$manifest" --lib --crate-type cdylib --release --frozen \
    --message-format=json-render-diagnostics | python3 -c '
import json, sys
from pathlib import Path
paths = [Path(p).resolve(strict=True) for row in map(json.loads, sys.stdin)
         if row.get("reason") == "compiler-artifact" and row["target"]["name"] == "wgpu_native"
         for p in row["filenames"] if p.endswith("/libwgpu_native.so")]
if len(paths) != 1:
    raise SystemExit("No unique renderer artifact")
Path("library.path").write_text(str(paths[0]) + "\n")
'
sha256sum "$(cat library.path)" "wgpu-native-$revision/Cargo.lock" "wgpu-native-$revision/src/conv.rs"
