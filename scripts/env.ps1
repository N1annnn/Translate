# 將 SDK 首次啟動資料與套件快取留在專案，並關閉 .NET 工具遙測。
$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$env:DOTNET_CLI_HOME = Join-Path $ProjectRoot '.tools\dotnet'
$env:NUGET_PACKAGES = Join-Path $ProjectRoot '.tools\nuget'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_SKIP_FIRST_TIME_EXPERIENCE = '1'
$env:DOTNET_ADD_GLOBAL_TOOLS_TO_PATH = '0'
$env:DOTNET_CLI_USE_MSBUILD_SERVER = '0'
# 僅影響此 PowerShell/子行程，避免受限環境讀寫使用者全域 NuGet 設定。
$env:APPDATA = Join-Path $ProjectRoot '.tools\appdata'
New-Item -ItemType Directory -Force -Path $env:APPDATA | Out-Null
# Flutter / Rust 的安裝與快取只影響本專案及目前子行程。
$env:RUSTUP_HOME = Join-Path $ProjectRoot '.tools\rustup'
$env:CARGO_HOME = Join-Path $ProjectRoot '.tools\cargo'
$env:PUB_CACHE = Join-Path $ProjectRoot '.tools\pub-cache'
$env:FLUTTER_SUPPRESS_ANALYTICS = 'true'
$env:DART_SUPPRESS_ANALYTICS = 'true'
$env:CI = 'true'
$env:PATH = (Join-Path $ProjectRoot '.tools\flutter\bin') + ';' + (Join-Path $env:CARGO_HOME 'bin') + ';' + $env:PATH

