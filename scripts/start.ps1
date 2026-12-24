param([string]$DataDirectory = '')
# 開發版一鍵建置與啟動；不自動開始音訊擷取或下載模型。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
if (-not $DataDirectory) { $DataDirectory = Join-Path $ProjectRoot 'runtime-data' }
& dotnet build (Join-Path $ProjectRoot 'apps\windows\LiveCaption.Windows.csproj') --nologo --disable-build-servers -m:1 -v:minimal
if ($LASTEXITCODE -ne 0) { throw '建置失敗' }
& (Join-Path $ProjectRoot 'apps\windows\bin\Debug\net10.0-windows\LiveCaptionAI.exe') --data-dir $DataDirectory
