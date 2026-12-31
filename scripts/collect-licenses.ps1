# 從官方 Cargo 快取收集目前 Windows 建置使用的授權，不下載檔案或讀取專案外的使用者資料。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$metadataText = & cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw '無法取得已還原的 Cargo 套件資料，請先完成建置' }
$metadata = $metadataText | ConvertFrom-Json
$packages = @{}; foreach ($package in $metadata.packages) { $packages[$package.id] = $package }
$nodes = @{}; foreach ($node in $metadata.resolve.nodes) { $nodes[$node.id] = $node }
$rootPackage = $metadata.packages | Where-Object name -EQ 'livecaption_core' | Select-Object -First 1
$stack = [Collections.Generic.Stack[string]]::new(); $stack.Push($rootPackage.id)
$seen = [Collections.Generic.HashSet[string]]::new()
while ($stack.Count) { $id = $stack.Pop(); if ($seen.Add($id)) { foreach ($dependency in $nodes[$id].deps) { $stack.Push($dependency.pkg) } } }
$text = [Text.StringBuilder]::new()
[void]$text.AppendLine('Third-party Rust dependency notices for the Windows build. Sources and checksums: Cargo.lock. Flutter/native notices are also included in application assets.')
$registry = [IO.Path]::GetFullPath((Join-Path $env:CARGO_HOME 'registry\src')) + '\'
foreach ($package in @($seen | ForEach-Object { $packages[$_] } | Where-Object source | Sort-Object name,version)) {
    $directory = [IO.Path]::GetFullPath((Split-Path -Parent $package.manifest_path))
    if (-not $directory.StartsWith($registry,[StringComparison]::OrdinalIgnoreCase)) { throw '套件授權來源不在專案官方 Cargo 快取內' }
    [void]$text.AppendLine("`n========================================================================`n$($package.name) $($package.version)`nLicense: $($package.license)`nRepository: $($package.repository)")
    $licenses = @(Get-ChildItem -LiteralPath $directory -File | Where-Object Name -Match '^(LICENSE|LICENCE|COPYING|NOTICE)')
    if ($package.license_file) {
        $declared = [IO.Path]::GetFullPath((Join-Path $directory $package.license_file))
        if ($declared.StartsWith($directory + '\',[StringComparison]::OrdinalIgnoreCase) -and (Test-Path -LiteralPath $declared -PathType Leaf)) { $licenses += Get-Item -LiteralPath $declared }
    }
    if (-not $licenses.Count) { [void]$text.AppendLine('No standalone license file was included in this registry package; consult the declared license and upstream repository above.') }
    foreach ($license in @($licenses | Sort-Object FullName -Unique)) {
        if ($license.Length -gt 500000) { throw '授權文件超過預期上限' }
        [void]$text.AppendLine("`n--- $($license.Name) ---")
        [void]$text.AppendLine([IO.File]::ReadAllText($license.FullName))
    }
}
$output = Join-Path $ProjectRoot 'artifacts\licenses\THIRD-PARTY-NOTICES.txt'
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $output) | Out-Null
[IO.File]::WriteAllText($output,$text.ToString(),[Text.UTF8Encoding]::new($false))
Write-Output $output
