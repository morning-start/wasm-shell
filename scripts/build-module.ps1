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
$witDir = Join-Path $moduleDir "wit"
New-Item -ItemType Directory -Force -Path $witDir | Out-Null
Copy-Item (Join-Path $root "wit/*.wit") $witDir -Force

Push-Location $moduleDir
try {
    Write-Host "==> wit-bindgen moonbit"
    & $witBindgen moonbit wit --out-dir . --project-name $Name --derive-eq --derive-debug --derive-error
    if ($LASTEXITCODE -ne 0) { throw "wit-bindgen failed with exit code $LASTEXITCODE" }

    # wit-bindgen rewrites the generated package files on every run, so the
    # UTF-8 helper import is re-added here instead of being hand-edited.
    Get-ChildItem (Join-Path $moduleDir "gen/interface") -Recurse -Filter moon.pkg -ErrorAction SilentlyContinue |
        ForEach-Object {
            $text = [System.IO.File]::ReadAllText($_.FullName)
            if ($text -notmatch "encoding/utf8") {
                $header = "import {" + [Environment]::NewLine +
                    '  "moonbitlang/core/encoding/utf8" @utf8,' + [Environment]::NewLine +
                    "}" + [Environment]::NewLine + [Environment]::NewLine
                [System.IO.File]::WriteAllText($_.FullName, $header + $text)
            }
        }

    Write-Host "==> moon build --target wasm --release"
    & moon build --target wasm --release
    if ($LASTEXITCODE -ne 0) { throw "moon build failed with exit code $LASTEXITCODE" }

    $core = Join-Path $moduleDir "_build/wasm/release/build/gen/gen.wasm"
    if (-not (Test-Path $core)) { throw "expected core module not found: $core" }

    # MoonBit strings are UTF-16; the embed step inserts the transcoding.
    Write-Host "==> wasm-tools component embed --encoding utf16"
    & $wasmTools component embed wit $core --encoding utf16 -o "$Name.core.wasm"
    if ($LASTEXITCODE -ne 0) { throw "component embed failed" }

    Write-Host "==> wasm-tools component new"
    & $wasmTools component new "$Name.core.wasm" -o "$Name.component.wasm"
    if ($LASTEXITCODE -ne 0) { throw "component new failed" }

    Write-Host "==> component interface"
    & $wasmTools component wit "$Name.component.wasm"

    $out = Join-Path $moduleDir "$Name.component.wasm"
    Write-Host ""
    Write-Host "built $out ($((Get-Item $out).Length) bytes)"
    Write-Host "run: cargo run -q -p shell-cli -- $out [args...]"
}
finally {
    Pop-Location
}