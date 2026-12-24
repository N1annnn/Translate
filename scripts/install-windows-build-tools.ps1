param([switch]$Execute)
# 系統安裝獨立於專案 SDK；未傳入 -Execute 時只顯示可審核的安裝內容。
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$installer = Join-Path $project '.tools\downloads\vs_BuildTools.exe'
if (-not (Test-Path -LiteralPath $installer)) { throw '請先下載並驗證 Microsoft 官方 Build Tools 安裝器' }
$signature = Get-AuthenticodeSignature -LiteralPath $installer
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'CN=Microsoft Corporation,') { throw 'Microsoft 安裝器簽章無法驗證，已停止' }
$components = @('Microsoft.VisualStudio.Workload.VCTools','Microsoft.VisualStudio.Component.VC.Tools.x86.x64','Microsoft.VisualStudio.Component.VC.CMake.Project','Microsoft.VisualStudio.Component.Windows11SDK.26100')
$installPath = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools'
$manifest = [ordered]@{Publisher=$signature.SignerCertificate.Subject;InstallPath=$installPath;Components=$components;RestartAutomatically=$false;ChangesWindowsDevelopmentTools=$true}
$manifest | ConvertTo-Json -Depth 4
if ($Execute) {
    $arguments = @('--passive','--norestart','--wait','--nocache','--installPath',('"'+$installPath+'"'))
    foreach ($component in $components) { $arguments += @('--add',$component) }
    $process = Start-Process -FilePath $installer -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -notin @(0,3010)) { throw ('Microsoft Build Tools 安裝失敗，結束碼 '+$process.ExitCode) }
    Write-Output ('Build Tools install exit code: '+$process.ExitCode)
}
