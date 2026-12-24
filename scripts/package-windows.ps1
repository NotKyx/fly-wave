$ErrorActionPreference = 'Stop'
# Paths are literal: a folder name can have brackets.
$root = Split-Path $PSScriptRoot
$toml = [IO.File]::ReadAllText("$root/Cargo.toml")
$version = [regex]::Match($toml, '(?m)^version = "([^"]+)"').Groups[1].Value
if (-not $version) { throw 'No version in Cargo.toml' }
$out = [IO.Directory]::CreateDirectory("$root/dist/windows").FullName
$portable = Join-Path $out "FlyWave-$version-windows-x86_64.exe"
# The same name in every version: the button in the README links to it.
$setup = Join-Path $out "FlyWave-Setup.exe"
[IO.File]::Copy("$root/target/release/FlyWave.exe", $portable, $true)
[IO.File]::Copy($portable, $setup, $true)
# Setup removes this trailer when it installs the portable payload.
[IO.File]::AppendAllText($setup, "FlyWave.Setup.v1", [Text.Encoding]::ASCII)
Get-Item -LiteralPath $portable, $setup
