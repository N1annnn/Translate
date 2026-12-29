param(
    [string]$DataDirectory = '',
    [string]$Python = '',
    [ValidateSet('tiny','base','small','medium','large-v3')][string]$SpeechModel = 'tiny',
    [ValidateSet('auto','cpu','cuda')][string]$SpeechRuntime = 'auto',
    [switch]$SkipSpeech
)
# 安裝範圍只在專案及指定資料夾，不使用 API Key、不呼叫付費服務。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
if (-not $DataDirectory) { $DataDirectory = Join-Path $ProjectRoot 'runtime-data' }
$DataDirectory = [IO.Path]::GetFullPath($DataDirectory)
New-Item -ItemType Directory -Force -Path $DataDirectory | Out-Null
if (-not $Python) { $Python = (Get-Command python.exe -ErrorAction Stop).Source }
$runtime = Join-Path $ProjectRoot '.tools\offline-python'
$offlinePython = Join-Path $runtime 'Scripts\python.exe'
if (-not (Test-Path -LiteralPath $offlinePython)) {
    & $Python -m venv $runtime
    if ($LASTEXITCODE -ne 0) { throw '無法建立離線翻譯 Python 環境，請安裝 Python 3.11 或 3.12' }
}
$env:PIP_CACHE_DIR = Join-Path $ProjectRoot '.tools\pip-cache'
& $offlinePython -m pip install --disable-pip-version-check 'argostranslate==1.11.0' 'opencc-python-reimplemented==0.1.7'
if ($LASTEXITCODE -ne 0) { throw '免費翻譯引擎套件安裝失敗' }
$models = Join-Path $DataDirectory 'translation-models'
& $offlinePython (Join-Path $ProjectRoot 'providers\local\install_models.py') --models-dir $models
if ($LASTEXITCODE -ne 0) { throw '離線翻譯語言模型安裝失敗' }
$settingsPath = Join-Path $DataDirectory 'settings.json'
$settings = if (Test-Path -LiteralPath $settingsPath) { Get-Content -LiteralPath $settingsPath -Raw | ConvertFrom-Json -AsHashtable } else { @{} }
$settings['offlinePythonPath'] = $offlinePython
$settings['offlineBridgePath'] = Join-Path $ProjectRoot 'providers\local\argos_bridge.py'
$settings['offlineModelsPath'] = $models
$settings['translationProvider'] = 'local'
$settings['speechProvider'] = 'local'
$settings | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath ($settingsPath + '.tmp') -Encoding utf8
Move-Item -LiteralPath ($settingsPath + '.tmp') -Destination $settingsPath -Force
if (-not $SkipSpeech) {
    & cargo run --manifest-path (Join-Path $ProjectRoot 'Cargo.toml') -p livecaption_core --bin livecaption_cli -- --setup-local --data-dir $DataDirectory --model $SpeechModel --runtime $SpeechRuntime
    if ($LASTEXITCODE -ne 0) { throw 'Rust 本機辨識引擎安裝失敗' }
}
Write-Output ('免費本機模式安裝完成。資料位置：' + $DataDirectory)
