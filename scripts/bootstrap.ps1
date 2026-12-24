param([switch]$SkipRust)
# 下載官方 SDK 至專案，不安裝 Visual Studio、不修改全域 PATH 或系統網路設定。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$downloads = Join-Path $ProjectRoot '.tools\downloads'
New-Item -ItemType Directory -Force -Path $downloads | Out-Null
if (-not $SkipRust -and -not (Test-Path -LiteralPath (Join-Path $env:RUSTUP_HOME 'toolchains\stable-x86_64-pc-windows-msvc\bin\rustc.exe'))) {
    $installer = Join-Path $downloads 'rustup-init.exe'
    & curl.exe --fail --location --silent --show-error --connect-timeout 15 --max-time 180 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' --output $installer
    if ($LASTEXITCODE -ne 0) { throw 'Rust 官方安裝器下載失敗' }
    & $installer -y --no-modify-path --profile minimal --default-host x86_64-pc-windows-msvc --default-toolchain stable
    if ($LASTEXITCODE -ne 0) { throw '專案內 Rust SDK 安裝失敗' }
}
if (-not (Test-Path -LiteralPath (Join-Path $ProjectRoot '.tools\flutter\bin\flutter.bat'))) {
    $index = Invoke-RestMethod -Uri 'https://storage.googleapis.com/flutter_infra_release/releases/releases_windows.json' -TimeoutSec 30
    $release = $index.releases | Where-Object { $_.hash -eq $index.current_release.stable -and $_.dart_sdk_arch -ne 'arm64' } | Select-Object -First 1
    if (-not $release -or $release.sha256 -notmatch '^[0-9a-fA-F]{64}$') { throw 'Flutter 官方索引未提供有效的版本與 SHA-256' }
    $archive = Join-Path $downloads ('flutter-' + $release.version + '.zip')
    if (-not (Test-Path -LiteralPath $archive)) {
        Write-Output ('下載 Flutter ' + $release.version + ' 官方 SDK')
        & curl.exe --fail --location --silent --show-error --connect-timeout 15 --max-time 1800 ($index.base_url + '/' + $release.archive) --output ($archive + '.part')
        if ($LASTEXITCODE -ne 0) { throw 'Flutter SDK 下載失敗' }
        Move-Item -LiteralPath ($archive + '.part') -Destination $archive -Force
    }
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $release.sha256) { throw 'Flutter SDK SHA-256 與官方索引不符' }
    & tar.exe -xf $archive -C (Join-Path $ProjectRoot '.tools')
    if ($LASTEXITCODE -ne 0) { throw 'Flutter SDK 解壓失敗' }
    $release | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $downloads 'flutter-release.json') -Encoding utf8
}
& flutter --disable-analytics
& dart --disable-analytics
& flutter --version
& cargo --version
