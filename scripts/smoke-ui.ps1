param([string]$ApplicationPath = '')
# 只在獨立 artifacts 資料目錄渲染頁面；不開始音訊、模型下載或區網服務。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
if (-not $ApplicationPath) { $ApplicationPath = Join-Path $ProjectRoot 'apps\livecaption\build\windows\x64\runner\Release\livecaption.exe' }
$application = [IO.Path]::GetFullPath($ApplicationPath)
if (-not (Test-Path -LiteralPath $application -PathType Leaf)) { throw '找不到已建置的程式' }
$testDirectory = Join-Path $ProjectRoot ('artifacts\device-sync\ui-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory -Force -Path $testDirectory | Out-Null
$testProcess = Start-Process -FilePath $application -ArgumentList @('--data-dir', ('"' + $testDirectory + '"'), '--ui-smoke') -WindowStyle Hidden -PassThru
if (-not $testProcess.WaitForExit(60000)) { throw "UI 檢查未在一分鐘內結束，保留測試行程供檢查：$testDirectory" }
$report = Get-Content -LiteralPath (Join-Path $testDirectory 'flutter-ui-smoke.json') -Raw | ConvertFrom-Json
$summary = [ordered]@{
    passed = $report.passed -and $testProcess.ExitCode -eq 0 -and -not $report.recording -and $null -eq $report.syncHost -and $null -eq $report.syncReceiver
    exitCode = $testProcess.ExitCode; pages = $report.pages.Count; errors = $report.errors; coreVersion = $report.coreVersion
    audioCaptured = $report.recording; networkListening = $null -ne $report.syncHost; receiving = $null -ne $report.syncReceiver
    applicationSha256 = (Get-FileHash -LiteralPath $application -Algorithm SHA256).Hash
    coreSha256 = (Get-FileHash -LiteralPath (Join-Path (Split-Path -Parent $application) 'livecaption_core.dll') -Algorithm SHA256).Hash
    dataDirectory = $testDirectory
}
$summary | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $testDirectory 'summary.json') -Encoding utf8
$summary | ConvertTo-Json -Depth 5
if (-not $summary.passed) { throw '實際視窗檢查失敗，請查看該 artifacts 資料夾' }
