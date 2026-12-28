param([string]$DataDirectory = '')
# 舊 .NET 原型僅保留歷史相容啟動入口，不作為主要產品。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
if (-not $DataDirectory) { $DataDirectory = Join-Path $ProjectRoot 'runtime-data' }
& dotnet build (Join-Path $ProjectRoot 'apps\windows\LiveCaption.Windows.csproj') --nologo --disable-build-servers -m:1 -v:minimal
if ($LASTEXITCODE -ne 0) { throw '舊原型建置失敗' }
& (Join-Path $ProjectRoot 'apps\windows\bin\Debug\net10.0-windows\LiveCaptionAI.exe') --data-dir $DataDirectory
