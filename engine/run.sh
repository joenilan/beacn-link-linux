#!/usr/bin/env bash
# Check the Blood engine, then compare it with the Rust engine on random cases.
# Nothing here opens audio, USB or LinX's own settings.
set -euo pipefail
cd "$(dirname "$0")"
case "${1:-}" in
    ""|--test) ;;
    *) echo "Usage: $0 [--test]  (LINX_ENGINE_CASES=N, LINX_ENGINE_SEED=N)" >&2; exit 2 ;;
esac
export PATH="$PATH:$HOME/.blood/bin" BLOOD_TOOLCHAIN_AUTO=0 BLOOD_TOOLCHAIN=0.0.29
cases=${LINX_ENGINE_CASES:-200000} seed=${LINX_ENGINE_SEED:-1}
mkdir -p build "$HOME/.cache"
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' ../app-gpui/Cargo.toml | head -1)
if ! grep -qF "LINX_VERSION: str = \"$version\"" updates.blood || ! grep -qF "version = \"$version\"" update_vectors/Cargo.toml; then
    echo "updates.blood and update_vectors/Cargo.toml must say LinX $version" >&2; exit 1
fi
blood check .
found=$(blood lint . 2>&1 | grep 'lint\[' || true)
if [[ -n $found ]]; then
    echo "$found" >&2; exit 1
fi
blood test .
[[ ${1:-} != --test ]] || exit 0
blood build engine.main --release -o build/engine
(cd ../app-core && cargo build --release --locked --features link --example engine_vectors)
(cd update_vectors && cargo build --release --locked)
flock -u 9
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
../app-core/target/release/examples/engine_vectors "$seed" "$cases" "$work"
mkdir "$work/updates"
(cd update_vectors && cargo run --quiet --release --locked -- "$seed" "$((cases / 10))" "$work/updates")
cat "$work/updates/cases" >> "$work/cases"
cat "$work/updates/expected" >> "$work/expected"
cases=$((cases + cases / 10))
./build/engine < "$work/cases" > "$work/got"
[[ $(wc -l < "$work/expected") == "$cases" ]] || { echo "Expected $cases answers" >&2; exit 1; }
if ! cmp "$work/expected" "$work/got"; then
    line=$(cmp "$work/expected" "$work/got" 2>/dev/null | sed 's/.* //')
    for f in cases expected got; do echo "$f: $(sed -n "${line:-1}p" "$work/$f" | cut -c1-2000)"; done >&2
    exit 1
fi
echo "PASS $cases random cases, seed $seed: Blood and Rust engines gave identical answers"
