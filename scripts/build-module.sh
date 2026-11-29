#!/usr/bin/env bash
# Regenerate one MoonBit module's bindings from the root WIT, build it,
# and componentize it.
set -euo pipefail

name="${1:-cat}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
module_dir="$root/modules/$name"
[ -d "$module_dir" ] || { echo "module not found: $module_dir" >&2; exit 1; }

wit_bindgen="${WIT_BINDGEN:-wit-bindgen}"
wasm_tools="${WASM_TOOLS:-wasm-tools}"
command -v "$wit_bindgen" >/dev/null || { echo "wit-bindgen not found (cargo install wit-bindgen-cli)" >&2; exit 1; }
command -v "$wasm_tools" >/dev/null || { echo "wasm-tools not found (cargo install wasm-tools)" >&2; exit 1; }

# WIT is owned by the workspace root; the per-module copy is a build input.
mkdir -p "$module_dir/wit"
cp "$root"/wit/*.wit "$module_dir/wit/"

cd "$module_dir"
echo "==> wit-bindgen moonbit"
"$wit_bindgen" moonbit wit --out-dir . --project-name "$name" --derive-eq --derive-debug --derive-error

# wit-bindgen rewrites the generated package files on every run, so the
# UTF-8 helper import is re-added here instead of being hand-edited.
for pkg in "$module_dir"/gen/interface/*/*/*/moon.pkg; do
    [ -f "$pkg" ] || continue
    if ! grep -q "encoding/utf8" "$pkg"; then
        printf 'import {\n  "moonbitlang/core/encoding/utf8" @utf8,\n}\n\n' | cat - "$pkg" > "$pkg.tmp"
        mv "$pkg.tmp" "$pkg"
    fi
done

echo "==> moon build --target wasm --release"
moon build --target wasm --release

core="$module_dir/_build/wasm/release/build/gen/gen.wasm"
[ -f "$core" ] || { echo "expected core module not found: $core" >&2; exit 1; }

# MoonBit strings are UTF-16; the embed step inserts the transcoding.
echo "==> wasm-tools component embed --encoding utf16"
"$wasm_tools" component embed wit "$core" --encoding utf16 -o "$name.core.wasm"

echo "==> wasm-tools component new"
"$wasm_tools" component new "$name.core.wasm" -o "$name.component.wasm"

echo "==> component interface"
"$wasm_tools" component wit "$name.component.wasm"

echo
echo "built $module_dir/$name.component.wasm"
echo "run: cargo run -q -p shell-cli -- $module_dir/$name.component.wasm [args...]"