# Build every capability module. Tests need these: echo, cat, ls and grep are
# wasm modules, not builtins, so a checkout with no built modules can run shell
# builtins but not a single pipeline stage.
param(
    [string[]]$Modules = @("echo", "cat", "ls", "grep")
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    foreach ($name in $Modules) {
        Write-Host "==> building $name"
        & powershell -ExecutionPolicy Bypass -File "$PSScriptRoot/build-module.ps1" $name
        if ($LASTEXITCODE -ne 0) { throw "build failed for $name" }
    }
    Write-Host "all modules built"
}
finally {
    Pop-Location
}
