param([ValidateSet('Release', 'Debug')][string]$Configuration = 'Release')
# 主要 Flutter / Rust Windows 建置；產物保留整個資料夾，不只複製 exe。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$buildOutput = Join-Path $ProjectRoot 'artifacts\build'
New-Item -ItemType Directory -Force -Path $buildOutput | Out-Null
Push-Location $ProjectRoot
try {
    if (-not (Test-Path -LiteralPath (Join-Path $ProjectRoot 'apps\livecaption\.flutter-plugins-dependencies'))) { & (Join-Path $PSScriptRoot 'restore.ps1') }
    $buildRevision = & git rev-parse --short HEAD 2>$null
    if ($LASTEXITCODE -ne 0) { $buildRevision = 'source' }
    $buildChanges = & git status --porcelain 2>$null
    $env:LIVECAPTION_BUILD = if ($buildChanges) { "$buildRevision+modified" } else { "$buildRevision" }
    $cargoArguments = @('build', '-p', 'livecaption_core')
    if ($Configuration -eq 'Release') { $cargoArguments += '--release' }
    & cargo @cargoArguments 2>&1 | Tee-Object -FilePath (Join-Path $buildOutput 'rust.log')
    if ($LASTEXITCODE -ne 0) { throw 'Rust 建置失敗' }
    & (Join-Path $PSScriptRoot 'prepare-windows-plugins.ps1')
    Push-Location (Join-Path $ProjectRoot 'apps\livecaption')
    try {
        & flutter build windows "--$($Configuration.ToLowerInvariant())" --no-pub 2>&1 | Tee-Object -FilePath (Join-Path $buildOutput 'flutter.log')
        if ($LASTEXITCODE -ne 0) { throw 'Flutter Windows 建置失敗' }
    } finally { Pop-Location }
    Write-Output (Join-Path $ProjectRoot "apps\livecaption\build\windows\x64\runner\$Configuration")
} finally { Pop-Location }
