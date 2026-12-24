#!/usr/bin/env bash
# Builds the wasm cdylib and the web bindings into crates/ferrous_viewer_web/pkg.
set -euo pipefail
crate_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$crate_dir/../.." && pwd)"
cd "$root"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
profile="${1:-viewer-web}"
cargo build -p ferrous_viewer_web --target wasm32-unknown-unknown --profile "$profile"
wasm="$(find "$target_dir/wasm32-unknown-unknown/$profile" -maxdepth 1 -name 'ferrous_viewer_web.wasm' | head -n1)"
test -n "$wasm"
mkdir -p "$crate_dir/pkg"
wasm-bindgen --target web --out-dir "$crate_dir/pkg" --out-name ferrous_viewer_web "$wasm"
cp "$crate_dir/viewer.d.ts" "$crate_dir/pkg/ferrous_viewer_web.d.ts"
ls -l "$crate_dir/pkg"
