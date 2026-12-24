# Prepara una versión de Fly Wave para GitHub Releases: la compila, crea el
# instalador y firma lo que descargan las copias ya instaladas.
#
#   .\scripts\release-windows.ps1
#
# La clave privada está en %USERPROFILE%\.tauri\flywave.key, nunca en el
# repositorio. Sin ella nadie puede publicar actualizaciones: guarda una copia.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$key = Join-Path $env:USERPROFILE '.tauri\flywave.key'
if (-not (Test-Path -LiteralPath $key)) { throw "Falta la clave de firma: $key" }
$version = [regex]::Match([IO.File]::ReadAllText("$root/Cargo.toml"), '(?m)^version = "([^"]+)"').Groups[1].Value
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }

# Sin esto el programa llevaría dentro las carpetas de quien lo compila. Gana
# la última regla que coincide, así que van de la más general a la más precisa.
$flags = foreach ($rule in "$env:USERPROFILE=~", "$cargo=cargo", "$root=fly-wave") {
    '--remap-path-prefix'; $rule
}
# Con las piezas de Visual C++ dentro. Windows no las trae de serie, y sin
# ellas no abre ni el instalador.
$flags += '-C', 'target-feature=+crt-static'
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
Push-Location -LiteralPath $root
try {
    cargo build --release --locked -p flywave
    if ($LASTEXITCODE) { throw 'No compiló.' }
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$root/target/release/FlyWave.exe"))
    if ($text -match '(?i)(vcruntime|msvcp)\d+\w*\.dll') { throw "El programa necesita $($Matches[0]), que muchos Windows no tienen." }
    & (Join-Path $PSScriptRoot 'package-windows.ps1') | Out-Null
    $name = "FlyWave-$version-windows-x86_64.exe"
    $env:CARGO_ENCODED_RUSTFLAGS = $null
    cargo run -q --locked -p flywave-core --example firma -- archivo $key $version "dist/windows/$name"
    if ($LASTEXITCODE) { throw 'No se pudo firmar.' }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $null
    Pop-Location
}
Get-ChildItem -LiteralPath "$root/dist/windows" -Filter "FlyWave-*" | Where-Object { $_.Name -like "FlyWave-$version-*" -or $_.Name -eq "FlyWave-Setup.exe" } | Format-Table Name, Length
