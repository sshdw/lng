#requires -Version 7.0
# Keep local account and checkout paths out of Rust diagnostics in distributed builds.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$previous = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location $root
try {
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE) { throw 'Unable to locate Rust' }
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $flags = @()
    if ($previous) { $flags += $previous.Split([char]31) }
    elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS -split '\s+' }
    # The last matching remap takes precedence.
    $flags += "--remap-path-prefix=$HOME=/local"
    $flags += "--remap-path-prefix=$cargoHome=/cargo"
    $flags += "--remap-path-prefix=$sysroot=/rust"
    $flags += "--remap-path-prefix=$root=/lng"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    cargo build --locked --release -p lng --bin lng --example lng_npp
    if ($LASTEXITCODE) { throw 'Release build failed' }
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
    Pop-Location
}
