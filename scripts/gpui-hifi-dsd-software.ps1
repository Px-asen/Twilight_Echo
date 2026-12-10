param(
    [Parameter(Mandatory=$true)][string]$Reference,
    [Parameter(Mandatory=$true)][string]$Output
)
# Run from the GPUI tree. Use a fresh directory: retain complete prior runs, and never point the scanner at a personal library.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$out = [IO.Path]::GetFullPath($Output)
$ref = (Resolve-Path -LiteralPath $Reference).Path
if (Test-Path -LiteralPath $out) { throw "Output must be a new directory: $out" }
$media = Join-Path $out media
$original = Join-Path $out original
$native = Join-Path $out native
$addon = Join-Path $ref 'resources/audio-engine/twilight_audio_node.node'
$deps = $env:TWILIGHT_DEPENDENCIES_ROOT
if (!$deps) { throw 'Set TWILIGHT_DEPENDENCIES_ROOT to the configured Windows toolchain.' }
function CheckExit { if ($LASTEXITCODE -ne 0) { throw "Last step exited with $LASTEXITCODE" } }
Push-Location $repo
try {
    New-Item -ItemType Directory $media -Force | Out-Null
    . (Join-Path $deps 'rust/ActivateRust.ps1')
    & (Join-Path $deps 'w64devkit/bin/g++.exe') -std=c++17 -static audio-engine/tests/export_scarletbook_fixture.cpp -o "$out/disc-fixture.exe"; CheckExit
    & "$out/disc-fixture.exe" "$media/Twilight Album.iso"; CheckExit
    node scripts/gpui-hifi-dsd-fixtures.cjs $media; CheckExit
    node scripts/gpui-hifi-dsd-reference.cjs $addon $media $original; CheckExit
    cargo build --offline -p twilight-app --features visual-tests --example hifi_dsd_software; CheckExit
    $env:PATH = "$repo/target/debug;$ref/resources/audio-engine;$env:PATH"
    & "$repo/target/debug/examples/hifi_dsd_software.exe" $media $native; CheckExit
    & "$repo/target/debug/examples/hifi_dsd_software.exe" $media $native --reopen; CheckExit
    node scripts/gpui-hifi-dsd-ui-reference.cjs $addon $media $original $native; CheckExit
    $env:TWILIGHT_GPUI_SIGNAL_WIRE = "$original/vue-wire.json"
    node scripts/gpui-preset-shell-reference.cjs $ref "$out/electron" --home-signal; CheckExit
    node scripts/gpui-hifi-dsd-review.cjs $original $native "$out/electron"; CheckExit
} finally { Pop-Location }
