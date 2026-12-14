# Windows build with the GNU toolchain. Usage: powershell -File build.ps1 [check|build|test|release|<cargo command>]
param([string]$Mode = "check")
$env:CARGO_TARGET_DIR = "$env:USERPROFILE\fast-cut-target"
# MinGW (WinLibs from winget) provides as.exe for dlltool
$mg = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs*\mingw64\bin" -Directory -ErrorAction SilentlyContinue | Select-Object -First 1
if ($mg) { $env:PATH = "$($mg.FullName);$env:PATH" }
# without a full MinGW, fall back to rustup's self-contained dlltool and ld
$sc = Get-ChildItem "$env:USERPROFILE\.rustup\toolchains\*\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained" -Directory -ErrorAction SilentlyContinue | Select-Object -First 1
if ($sc -and -not $mg) { $env:PATH = "$($sc.FullName);$env:PATH" }
Set-Location $PSScriptRoot
if ($Mode -eq "release") {
  # embed FFmpeg when the archive exists (tools/fetch-ffmpeg.sh)
  if (Test-Path "$PSScriptRoot\vendor\ffmpeg.tar.xz") { cargo build --release --features bundled-ffmpeg } else { cargo build --release }
} elseif ($Mode -eq "test") { cargo test } elseif ($Mode -eq "build") { cargo build } else { cargo $Mode }
