#Requires -RunAsAdministrator
# For Windows 11 x64 validation with a Microsoft-signed driver and WDK tools.
# Never enables test mode, imports certificates or installs an unsigned catalog.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$SignTool,
    [Parameter(Mandatory)][string]$DevCon
)

$ErrorActionPreference = 'Stop'
$hardwareId = 'ROOT\RustyMixMic'
$inf = (Resolve-Path -LiteralPath (Join-Path $Package 'RustyMixMic.inf')).ProviderPath
$sys = (Resolve-Path -LiteralPath (Join-Path $Package 'RustyMixMic.sys')).ProviderPath
$cat = (Resolve-Path -LiteralPath (Join-Path $Package 'RustyMixMic.cat')).ProviderPath
$signature = Get-AuthenticodeSignature -LiteralPath $cat
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') {
    throw 'A valid Microsoft-signed catalog is required.'
}
$sign = (Resolve-Path -LiteralPath $SignTool).ProviderPath
$dev = (Resolve-Path -LiteralPath $DevCon).ProviderPath

foreach ($tool in $sign, $dev) {
    $signature = Get-AuthenticodeSignature -LiteralPath $tool
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') {
        throw "Expected an original Microsoft WDK tool at $tool"
    }
}
foreach ($file in $inf, $sys) {
    & $sign verify /kp /c $cat $file
    if ($LASTEXITCODE -ne 0) { throw "Kernel signing verification failed for $file" }
}

# DevCon install always creates a new root devnode. Update an existing one in place.
$existing = @(Get-PnpDevice -PresentOnly | Where-Object { $_.HardwareID -contains $hardwareId })
if ($existing.Count -gt 1) { throw 'Duplicate adapters. Resolve them in Device Manager first.' }
$operation = if ($existing.Count) { 'update' } else { 'install' }
& $dev $operation $inf $hardwareId
if ($LASTEXITCODE -eq 1) { Write-Warning 'Restart Windows to finish driver setup.'; return }
if ($LASTEXITCODE -ne 0) { throw "DevCon $operation failed" }
$installed = @(Get-PnpDevice -PresentOnly | Where-Object { $_.HardwareID -contains $hardwareId })
if ($installed.Count -ne 1 -or $installed[0].Status -ne 'OK') {
    throw 'Check the RustyMix device status in Device Manager.'
}
$installed | Format-List FriendlyName, InstanceId, Status
