param([switch]$Test, [switch]$Check, [string]$OutputDirectory = "$PSScriptRoot/dist/rust")
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$cargoArgs = @()
if (Test-Path -LiteralPath "$PSScriptRoot/.toolchain/w64devkit/bin/gcc.exe") {
    $env:PATH = "$PSScriptRoot/.toolchain/w64devkit/bin;" + $env:PATH
    $env:RUSTFLAGS = '-C link-self-contained=yes'
    $cargoArgs += '+1.98.1-x86_64-pc-windows-gnu'
}
if ($Test) { $cargoArgs += @('test', '--locked', '--all-targets') }
elseif ($Check) { $cargoArgs += @('check', '--locked', '--all-targets') }
elseif ($cargoArgs -contains '+1.98.1-x86_64-pc-windows-gnu') {
    # Use Rust's matching linker and runtime for the final executable.
    $cargoArgs += @('rustc', '--locked', '--release', '--bin', 'lan-transfer', '--',
        '-C', 'linker=rust-lld', '-C', 'linker-flavor=ld.lld')
}
else { $cargoArgs += @('build', '--locked', '--release') }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "Rust build/check failed ($LASTEXITCODE)." }
if (!$Test -and !$Check) {
    New-Item -ItemType Directory -Force $OutputDirectory | Out-Null
    Copy-Item -LiteralPath "$PSScriptRoot/target/release/lan-transfer.exe" -Destination (Join-Path $OutputDirectory 'LANTransfer.exe') -Force
    Write-Host "Ready: $OutputDirectory/LANTransfer.exe"
}
