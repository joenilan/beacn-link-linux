#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$PATH:$HOME/.blood/bin" BLOOD_TOOLCHAIN_AUTO=0 BLOOD_TOOLCHAIN=0.0.28
if (( $# > 1 )) || [[ $# == 1 && $1 != --test ]]; then
    echo "Usage: $0 [--test]" >&2
    exit 2
fi
mkdir -p build "$HOME/.cache"
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
blood --version
rustc --version
blood build . --release --opt 3 --emit staticlib --emit-header build/meters.h -o build/libmeters.a
rustc --edition 2024 -C opt-level=3 -L native=build "$@" compare.rs -o build/compare
./build/compare
