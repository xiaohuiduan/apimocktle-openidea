# `cc`-compatible wrapper for Zig 0.17.1 on wasm32-wasip2.
#
# tree-sitter's build script compiles C through `cc`. Zig can produce the
# object files, but its 0.17 target query does not know `wasm32-wasip2`; the
# C ABI is the wasm32-wasi one, so drop cc-rs's target flag and pin wasi.
$ErrorActionPreference = 'Stop'
$zig = $env:ZIG_PATH
if (-not $zig) { $zig = 'zig' }
$rest = @($args | Where-Object { $_ -notmatch '^(--target|-target)=' })
& $zig cc -target wasm32-wasi @rest
exit $LASTEXITCODE
