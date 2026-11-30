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
# Modules that need WASI declare it in world.txt (e.g. "shell-guest").
world="shell-module"
if [ -f "$module_dir/world.txt" ]; then
    world="$(tr -d '\r\n' < "$module_dir/world.txt")"
fi

rm -rf "$module_dir/wit"
cp -R "$root/wit" "$module_dir/"

cd "$module_dir"
echo "==> wit-bindgen moonbit (world: $world)"
# wit-bindgen rewrites moon.mod; keep user dependencies (e.g. regexp).
moon_mod_backup=""
if [ -f "$module_dir/moon.mod" ]; then
    moon_mod_backup="$(cat "$module_dir/moon.mod")"
fi
"$wit_bindgen" moonbit wit --out-dir . --project-name "$name" -w "$world" --derive-eq --derive-debug --derive-error
if [ -n "$moon_mod_backup" ]; then
    printf '%s\n' "$moon_mod_backup" > "$module_dir/moon.mod"
fi

# wit-bindgen rewrites the generated package files on every run, so helper
# imports are re-added here instead of being hand-edited.
for pkg in "$module_dir"/gen/interface/*/*/*/moon.pkg; do
    [ -f "$pkg" ] || continue
    if grep -q "encoding/utf8" "$pkg"; then
        continue
    fi
    header='import {\n'
    if [ "$world" = "shell-guest" ]; then
        header="$header  \"$name/interface/wasi/filesystem/preopens\" @preopens,\n"
        header="$header  \"$name/interface/wasi/filesystem/types\" @types,\n"
    fi
    if grep -q "moonbitlang/regexp" "$module_dir/moon.mod" 2>/dev/null; then
        header="$header  \"moonbitlang/regexp\" @regexp,\n"
    fi
    header="$header  \"moonbitlang/core/encoding/utf8\" @utf8,\n}\n\n"
    printf "$header" | cat - "$pkg" > "$pkg.tmp"
    mv "$pkg.tmp" "$pkg"
done

echo "==> moon build --target wasm --release"
moon build --target wasm --release

core="$module_dir/_build/wasm/release/build/gen/gen.wasm"
[ -f "$core" ] || { echo "expected core module not found: $core" >&2; exit 1; }

# MoonBit strings are UTF-16; the embed step inserts the transcoding.
echo "==> wasm-tools component embed --encoding utf16 (world: $world)"
"$wasm_tools" component embed wit "$core" -w "$world" --encoding utf16 -o "$name.core.wasm"

echo "==> wasm-tools component new"
"$wasm_tools" component new "$name.core.wasm" -o "$name.component.wasm"

echo "==> component interface"
"$wasm_tools" component wit "$name.component.wasm"

echo
echo "built $module_dir/$name.component.wasm"
echo "run: cargo run -q -p shell-cli -- $module_dir/$name.component.wasm [args...]"