#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Regenerate one MoonBit module's bindings from the root WIT, build it,
    and componentize it.
.EXAMPLE
    ./scripts/build-module.ps1 cat
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [string]$Name = "cat"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$moduleDir = Join-Path $root "modules/$Name"
if (-not (Test-Path $moduleDir)) { throw "module not found: $moduleDir" }

function Resolve-Tool([string]$toolName, [string]$fallback) {
    $cmd = Get-Command $toolName -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    if (Test-Path $fallback) { return $fallback }
    throw "$toolName not found. Install with: cargo install $toolName"
}

$witBindgen = Resolve-Tool "wit-bindgen" (Join-Path $env:USERPROFILE ".cargo/bin/wit-bindgen.exe")
$wasmTools = Resolve-Tool "wasm-tools" (Join-Path $env:USERPROFILE ".cargo/bin/wasm-tools.exe")

# WIT is owned by the workspace root; the per-module copy is a build input.
# Modules that need WASI declare it in world.txt (e.g. "shell-guest").
$world = "shell-module"
$worldFile = Join-Path $moduleDir "world.txt"
if (Test-Path $worldFile) { $world = (Get-Content $worldFile -Raw).Trim() }

$witDir = Join-Path $moduleDir "wit"
Remove-Item -Recurse -Force $witDir -ErrorAction SilentlyContinue
Copy-Item (Join-Path $root "wit") $moduleDir -Recurse -Force

Push-Location $moduleDir
try {
    Write-Host "==> wit-bindgen moonbit"
    # wit-bindgen rewrites moon.mod; keep user dependencies (e.g. regexp).
    $moonModPath = Join-Path $moduleDir "moon.mod"
    $savedMoonMod = if (Test-Path $moonModPath) { [System.IO.File]::ReadAllText($moonModPath) } else { $null }
    & $witBindgen moonbit wit --out-dir . --project-name $Name -w $world --derive-eq --derive-debug --derive-error
    if ($LASTEXITCODE -ne 0) { throw "wit-bindgen failed with exit code $LASTEXITCODE" }
    if ($null -ne $savedMoonMod) { [System.IO.File]::WriteAllText($moonModPath, $savedMoonMod) }

    # wit-bindgen rewrites the generated package files on every run, so the
    # UTF-8 helper import is re-added here instead of being hand-edited.
    Get-ChildItem (Join-Path $moduleDir "gen/interface") -Recurse -Filter moon.pkg -ErrorAction SilentlyContinue |
        ForEach-Object {
            $text = [System.IO.File]::ReadAllText($_.FullName)
            if ($text -match "encoding/utf8") { return }

            $lines = @("import {")
            if ($world -eq "shell-guest") {
                $lines += '  "' + $Name + '/interface/wasi/filesystem/preopens" @preopens,'
                $lines += '  "' + $Name + '/interface/wasi/filesystem/types" @types,'
            }
            $moonMod = Join-Path $moduleDir "moon.mod"
            if ((Test-Path $moonMod) -and ((Get-Content $moonMod -Raw) -match "moonbitlang/regexp")) {
                $lines += '  "moonbitlang/regexp" @regexp,'
            }
            $lines += '  "moonbitlang/core/encoding/utf8" @utf8,'
            $lines += "}"
            $header = ($lines -join [Environment]::NewLine) + [Environment]::NewLine + [Environment]::NewLine
            [System.IO.File]::WriteAllText($_.FullName, $header + $text)
        }

    Write-Host "==> moon build --target wasm --release"
    & moon build --target wasm --release
    if ($LASTEXITCODE -ne 0) { throw "moon build failed with exit code $LASTEXITCODE" }

    $core = Join-Path $moduleDir "_build/wasm/release/build/gen/gen.wasm"
    if (-not (Test-Path $core)) { throw "expected core module not found: $core" }

    # MoonBit strings are UTF-16; the embed step inserts the transcoding.
    Write-Host "==> wasm-tools component embed --encoding utf16"
    & $wasmTools component embed wit $core -w $world --encoding utf16 -o "$Name.core.wasm"
    if ($LASTEXITCODE -ne 0) { throw "component embed failed" }

    Write-Host "==> wasm-tools component new"
    & $wasmTools component new "$Name.core.wasm" -o "$Name.component.wasm"
    if ($LASTEXITCODE -ne 0) { throw "component new failed" }

    Write-Host "==> component interface"
    & $wasmTools component wit "$Name.component.wasm"

    $out = Join-Path $moduleDir "$Name.component.wasm"
    Write-Host ""
    Write-Host "built $out (($(Get-Item $out).Length) bytes)"

    # Keep capabilities.json digest in step with the bytes we just produced:
    # a stale digest makes the module disappear from the agent tool table.
    $capsPath = Join-Path $moduleDir "capabilities.json"
    if (Test-Path $capsPath) {
        $digest = "sha256:" + (Get-FileHash $out -Algorithm SHA256).Hash.ToLower()
        $caps = [System.IO.File]::ReadAllText($capsPath)
        # Rewrite the digest line if present, otherwise insert one after "{".
        if ($caps -match '"digest"\s*:\s*"[^"]*"') {
            $caps = [regex]::Replace($caps, '"digest"\s*:\s*"[^"]*"', '"digest": "' + $digest + '"')
        } else {
            $insert = '"digest": "' + $digest + '",'
            $caps = $caps.Replace("{", ("{" + [Environment]::NewLine + "  " + $insert), 1)
        }
        [System.IO.File]::WriteAllText($capsPath, $caps)
        Write-Host "capabilities digest -> $digest"
    }
    Write-Host "run: cargo run -q -p shell-cli -- $out [args...]"
}
finally {
    Pop-Location
}
