# 專案內使用 NTFS 目錄接合點供 Flutter 尋找外掛，不更動 Developer Mode 或系統權限。
$ErrorActionPreference = 'Stop'
if (-not $ProjectRoot) { . (Join-Path $PSScriptRoot 'env.ps1') }
$pluginManifest = Join-Path $ProjectRoot 'apps\livecaption\.flutter-plugins-dependencies'
if (-not (Test-Path -LiteralPath $pluginManifest)) { throw '請先在 apps/livecaption 執行 flutter pub get' }
$pluginDirectory = [IO.Path]::GetFullPath((Join-Path $ProjectRoot 'apps\livecaption\windows\flutter\ephemeral\.plugin_symlinks'))
$cachePrefix = [IO.Path]::GetFullPath((Join-Path $ProjectRoot '.tools\pub-cache')) + [IO.Path]::DirectorySeparatorChar
New-Item -ItemType Directory -Force -Path $pluginDirectory | Out-Null
$manifest = Get-Content -LiteralPath $pluginManifest -Raw | ConvertFrom-Json
foreach ($plugin in $manifest.plugins.windows) {
    if ($plugin.name -notmatch '^[a-z][a-z0-9_]*$') { throw '外掛名稱格式無效' }
    $pluginTarget = [IO.Path]::GetFullPath($plugin.path)
    if (-not $pluginTarget.StartsWith($cachePrefix, [StringComparison]::OrdinalIgnoreCase)) { throw '外掛必須位於專案 .tools/pub-cache；請先載入 scripts/env.ps1 並重新 pub get' }
    if (-not (Test-Path -LiteralPath $pluginTarget -PathType Container)) { throw "外掛尚未下載：$($plugin.name)" }
    $pluginLink = Join-Path $pluginDirectory $plugin.name
    if (Test-Path -LiteralPath $pluginLink) {
        $existingLink = Get-Item -LiteralPath $pluginLink -Force
        if (-not $existingLink.LinkType) { throw "外掛連結位置已有一般檔案或目錄，保留原內容：$($plugin.name)" }
        $existingTarget = [IO.Path]::GetFullPath($existingLink.Target)
        if ($existingTarget.TrimEnd('\') -ine $pluginTarget.TrimEnd('\')) { throw "外掛連結指向舊快取，請檢查：$($plugin.name)" }
    } else {
        New-Item -ItemType Junction -Path $pluginLink -Target $pluginTarget | Out-Null
    }
}
