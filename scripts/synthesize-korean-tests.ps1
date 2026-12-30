param([string]$OutputDirectory = 'artifacts\quality-latency\synthetic-audio')
# 本機已安裝的韓文語音只寫測試 WAV；不播放、不錄音、不下載語音或讀取使用者影片。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
$target = [IO.Path]::GetFullPath((Join-Path $ProjectRoot $OutputDirectory))
if (-not $target.StartsWith([IO.Path]::GetFullPath((Join-Path $ProjectRoot 'artifacts')) + '\', [StringComparison]::OrdinalIgnoreCase)) { throw '測試輸出必須在專案 artifacts 內' }
New-Item -ItemType Directory -Force -Path $target | Out-Null
$voice = New-Object -ComObject SAPI.SpVoice
$korean = @($voice.GetVoices() | Where-Object { ($_.GetAttribute('Language') -split ';') -contains '412' }) | Select-Object -First 1
if ($null -eq $korean) { throw '沒有已安裝的韓文 SAPI 語音；未自動下載' }
$voice.Voice = $korean
$cases = (Get-Content -Raw -Encoding utf8 (Join-Path $ProjectRoot 'tests\fixtures\korean_quality.json') | ConvertFrom-Json).cases
foreach ($case in $cases) {
    $stream = New-Object -ComObject SAPI.SpFileStream
    try {
        $stream.Format.Type = 18 # SAFT16kHz16BitMono
        $stream.Open((Join-Path $target ($case.id + '.wav')), 3, $false)
        $voice.AudioOutputStream = $stream
        [void]$voice.Speak($case.source, 0)
    } finally { $stream.Close(); [void][Runtime.InteropServices.Marshal]::ReleaseComObject($stream) }
}
@{kind='local-SAPI-synthetic-fixtures'; voice=$korean.GetDescription(); count=$cases.Count; recorded=$false; played=$false; downloaded=$false} | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $target 'provenance.json')
Write-Output "已建立 $($cases.Count) 筆本機合成韓文測試，不代表真人語音。"
