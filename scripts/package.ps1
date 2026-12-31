# 只封裝 CMake 安裝清單與主程式，排除舊插件、模型、Python 及個人資料。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$release = [IO.Path]::GetFullPath((Join-Path $ProjectRoot 'apps\livecaption\build\windows\x64\runner\Release'))
$manifest = Join-Path $ProjectRoot 'apps\livecaption\build\windows\x64\install_manifest.txt'
$versionLine = Get-Content (Join-Path $ProjectRoot 'core\livecaption_core\Cargo.toml') | Where-Object { $_ -match '^version\s*=\s*"([0-9.]+)"' } | Select-Object -First 1
if ($versionLine -notmatch '^version\s*=\s*"([0-9.]+)"') { throw '無法取得版本' }
$version = $Matches[1]
$target = Join-Path $ProjectRoot ('artifacts\packages\LiveCaption-' + $version + '-win-x64-dev-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$sources = @((Get-Content -LiteralPath $manifest) + (Join-Path $release 'livecaption.exe')) | Sort-Object -Unique
foreach ($source in $sources) {
    $absolute = [IO.Path]::GetFullPath($source)
    if (-not $absolute.StartsWith($release + '\', [StringComparison]::OrdinalIgnoreCase) -or -not (Test-Path -LiteralPath $absolute -PathType Leaf)) { throw '安裝清單含非 Release 檔案或檔案不存在，請先完成建置' }
    $relative = [IO.Path]::GetRelativePath($release, $absolute)
    $destination = Join-Path $target $relative
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
    Copy-Item -LiteralPath $absolute -Destination $destination
}
foreach ($doc in @('PERMANENT-SYNC.md', 'TESTING.md', 'DEVICE-SYNC.md', 'QUALITY-0.1.4.md', 'REALTIME-RESEARCH.md', 'OFFLINE-LINK.md', 'SYNC-DEPENDENCIES.json')) { Copy-Item -LiteralPath (Join-Path $ProjectRoot $doc) -Destination $target }
$notices = & (Join-Path $PSScriptRoot 'collect-licenses.ps1')
Copy-Item -LiteralPath $notices -Destination (Join-Path $target 'THIRD-PARTY-NOTICES.txt')
$files = @(Get-ChildItem -LiteralPath $target -File -Recurse | ForEach-Object { @{path=[IO.Path]::GetRelativePath($target,$_.FullName); bytes=$_.Length; sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()} })
@{version=$version; sourceParent=(& git rev-parse HEAD); sourceModified=[bool](& git status --porcelain); modelsIncluded=$false; personalDataIncluded=$false; files=$files} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $target 'package-manifest.json') -Encoding utf8
Compress-Archive -Path (Join-Path $target '*') -DestinationPath ($target + '.zip')
Write-Output $target
Get-FileHash -LiteralPath ($target + '.zip') -Algorithm SHA256
