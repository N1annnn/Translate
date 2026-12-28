param([switch]$Offline)
# 正常解析套件後補齊專案內連結；不要求修改 Developer Mode。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$restoreOutput = Join-Path $ProjectRoot 'artifacts\build'
New-Item -ItemType Directory -Force -Path $restoreOutput | Out-Null
$restoreLog = Join-Path $restoreOutput 'restore.log'
Push-Location (Join-Path $ProjectRoot 'apps\livecaption')
try {
    $restoreArguments = @('pub', 'get')
    if ($Offline) { $restoreArguments += '--offline' }
    & flutter @restoreArguments 2>&1 | Tee-Object -FilePath $restoreLog
    $restoreCode = $LASTEXITCODE
    if ($restoreCode -ne 0 -and (Get-Content -LiteralPath $restoreLog -Raw) -notmatch 'Building with plugins requires symlink support') { throw 'Flutter 套件解析失敗，請查看 artifacts/build/restore.log' }
    & (Join-Path $PSScriptRoot 'prepare-windows-plugins.ps1')
    if ($restoreCode -ne 0) {
        # 第一次已更新依賴清單；連結補齊後再產生對應的 C++ 註冊碼及 CMake。
        & flutter @restoreArguments 2>&1 | Tee-Object -FilePath $restoreLog -Append
        if ($LASTEXITCODE -ne 0) { throw 'Flutter 外掛註冊碼產生失敗，請查看 restore.log' }
    }
} finally { Pop-Location }
