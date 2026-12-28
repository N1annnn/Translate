param([string]$DataDirectory = '', [switch]$NoBuild)
# 主要 Flutter / Rust 入口；不自動開始音訊擷取或下載模型。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
if (-not $DataDirectory) { $DataDirectory = Join-Path $ProjectRoot 'runtime-data' }
if (-not $NoBuild) { & (Join-Path $PSScriptRoot 'build.ps1') -Configuration Release }
$application = Join-Path $ProjectRoot 'apps\livecaption\build\windows\x64\runner\Release\livecaption.exe'
if (-not (Test-Path -LiteralPath $application)) { throw '尚無 Flutter Windows 建置，請執行 scripts/build.ps1' }
& $application --data-dir $DataDirectory
