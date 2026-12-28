param([switch]$SkipFlutter, [switch]$NativeWindows)
# 統一執行主要 Rust / Flutter 檢查；不自動擷取音訊、下載模型或使用付費服務。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$testOutput = Join-Path $ProjectRoot 'artifacts\tests'
New-Item -ItemType Directory -Force -Path $testOutput | Out-Null
Push-Location $ProjectRoot
try {
    & cargo test -p livecaption_core -- --test-threads=1 2>&1 | Tee-Object -FilePath (Join-Path $testOutput 'rust.log')
    if ($LASTEXITCODE -ne 0) { throw 'Rust 測試失敗，請查看 artifacts/tests/rust.log' }
    if ($NativeWindows) {
        & cargo test -p livecaption_core native_overlay_renders_hidden_and_releases_resources -- --ignored --test-threads=1 2>&1 | Tee-Object -FilePath (Join-Path $testOutput 'native-overlay.log')
        if ($LASTEXITCODE -ne 0) { throw '原生字幕繪圖／資源測試失敗' }
    }
    $testPython = Join-Path $ProjectRoot '.tools\offline-python\Scripts\python.exe'
    if (Test-Path -LiteralPath $testPython) {
        $env:LIVECAPTION_TEST_PYTHON = $testPython
        & cargo test -p livecaption_core sidecar_faults_and_cancellation_do_not_hang -- --ignored --test-threads=1 2>&1 | Tee-Object -FilePath (Join-Path $testOutput 'sidecar-faults.log')
        if ($LASTEXITCODE -ne 0) { throw '子行程故障／取消測試失敗' }
        & $testPython -m unittest discover -s tests -p test_translation_bridge.py -v 2>&1 | Tee-Object -FilePath (Join-Path $testOutput 'translation-bridge.log')
        if ($LASTEXITCODE -ne 0) { throw '本機翻譯橋接測試失敗' }
    }
    if (-not $SkipFlutter) {
        Push-Location (Join-Path $ProjectRoot 'apps\livecaption')
        try {
            & flutter analyze --no-pub 2>&1 | Tee-Object -FilePath (Join-Path $testOutput 'flutter-analyze.log')
            if ($LASTEXITCODE -ne 0) { throw 'Flutter 分析失敗' }
            & flutter test --no-pub --reporter expanded 2>&1 | Tee-Object -FilePath (Join-Path $testOutput 'flutter-test.log')
            if ($LASTEXITCODE -ne 0) { throw 'Flutter 測試失敗' }
        } finally { Pop-Location }
    }
} finally { Pop-Location }
