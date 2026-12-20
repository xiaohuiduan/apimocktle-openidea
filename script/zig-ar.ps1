# `ar`-compatible wrapper for Zig 0.17.1, used by cc-rs for wasm32-wasip2.
$ErrorActionPreference = 'Stop'
$zig = $env:ZIG_PATH
if (-not $zig) { $zig = 'zig' }
& $zig ar @args
exit $LASTEXITCODE
