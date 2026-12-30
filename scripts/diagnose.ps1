param([string]$DataDirectory = '', [int]$Hours = 24)
# 唯讀收集程式版本、效能設定與 Windows 故障碼；不啟動擷取、不讀字幕或憑證。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
if (-not $DataDirectory) { $DataDirectory = Join-Path $ProjectRoot 'runtime-data' }
$diagnosticOutput = Join-Path $ProjectRoot ('artifacts\diagnostics\' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $diagnosticOutput | Out-Null
$report = [ordered]@{ at = (Get-Date).ToUniversalTime().ToString('o'); audioCaptured = $false; paidRequests = $false; sourceRevision = ''; hardware = $null; settings = @{}; crashes = @() }
try {
    $report.sourceRevision = (& git -C $ProjectRoot rev-parse HEAD 2>$null)
} catch { $report.sourceRevision = 'unknown' }
try {
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $computer = Get-CimInstance Win32_ComputerSystem
    $graphics = @(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion)
    $report.hardware = @{ cpu = $cpu.Name; logicalCores = $cpu.NumberOfLogicalProcessors; memoryGB = [math]::Round($computer.TotalPhysicalMemory / 1GB, 1); graphics = $graphics; osVersion = [Environment]::OSVersion.VersionString; processArchitecture = [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture.ToString() }
    $nvidiaQuery = Get-Command nvidia-smi -ErrorAction SilentlyContinue
    if ($nvidiaQuery) { $report.hardware.nvidia = @(& $nvidiaQuery.Source --query-gpu=name,memory.total,driver_version --format=csv,noheader) }
} catch { $report.hardware = @{ unavailable = $true } }
$settingsFile = Join-Path $DataDirectory 'settings.json'
if (Test-Path -LiteralPath $settingsFile) {
    try {
        $settings = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json
        foreach ($name in @('schemaVersion', 'sourceLanguage', 'speechRealtime', 'localTranslationEngine', 'hyBackend', 'autoHardware', 'translationProvider', 'translationDevice', 'speechBackend', 'segmentSeconds', 'silenceSeconds', 'overlapSeconds', 'queueLimit', 'cpuThreads', 'speechTimeoutSeconds', 'translationTimeoutSeconds', 'overlayEnabled')) {
            if ($null -ne $settings.$name) { $report.settings[$name] = $settings.$name }
        }
    } catch { $report.settings = @{ invalid = $true } }
}
try {
    $events = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Id = 1000,1001,1026; StartTime = (Get-Date).AddHours(-[math]::Clamp($Hours, 1, 168)) } -MaxEvents 500 -ErrorAction Stop
    $report.crashes = @($events | Where-Object { $faultXml=$_.ToXml(); $faultXml -match '(?i)(livecaption|livecaptionai|whisper-server)\.exe' -or ($faultXml -match '(?i)python\.exe' -and $faultXml.Contains($ProjectRoot)) } | ForEach-Object {
        $eventXml = [xml]$_.ToXml()
        $safe = [ordered]@{ at = $_.TimeCreated.ToUniversalTime().ToString('o'); id = $_.Id; provider = $_.ProviderName }
        foreach ($item in $eventXml.Event.EventData.Data) {
            if ($item.Name -in @('AppName', 'ModuleName', 'ExceptionCode', 'FaultingOffset')) { $safe[$item.Name] = $item.InnerText }
        }
        $safe
    })
} catch { $report.crashEventsUnavailableOrEmpty = $true }
$sessionDirectory = Join-Path $DataDirectory 'diagnostics'
if (Test-Path -LiteralPath $sessionDirectory) {
    Get-ChildItem -LiteralPath $sessionDirectory -Filter 'session-*.jsonl' -File | Sort-Object LastWriteTime -Descending | Select-Object -First 12 | Where-Object Length -LE 1001000 | Copy-Item -Destination $diagnosticOutput
    Get-ChildItem -LiteralPath $sessionDirectory -Filter 'native-*.log' -File | Sort-Object LastWriteTime -Descending | Select-Object -First 12 | Where-Object Length -LE 10000 | Copy-Item -Destination $diagnosticOutput
}
$application = Join-Path $ProjectRoot 'apps\livecaption\build\windows\x64\runner\Release\livecaption.exe'
if (Test-Path -LiteralPath $application) { $report.applicationSha256 = (Get-FileHash -LiteralPath $application -Algorithm SHA256).Hash }
$report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $diagnosticOutput 'report.json') -Encoding utf8
Write-Output "診斷結果：$diagnosticOutput"
