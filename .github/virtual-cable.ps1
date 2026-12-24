# CI only: a disposable Windows VM has no sound card. Installs two free virtual ones to play into.
$ErrorActionPreference = 'Stop'
foreach ($service in 'AudioEndpointBuilder', 'Audiosrv') {
  if ((Get-Service $service).StartType -eq 'Disabled') { Set-Service $service -StartupType Manual }
  Start-Service $service
}
function Get-Driver($url, $name) {
  $dir = Join-Path $env:RUNNER_TEMP $name
  Invoke-WebRequest $url -OutFile "$dir.zip"
  Expand-Archive "$dir.zip" $dir
  # Trust the publisher up front, or Windows asks in a window nobody sees.
  $store = [System.Security.Cryptography.X509Certificates.X509Store]::new('TrustedPublisher', 'LocalMachine')
  $store.Open('ReadWrite')
  foreach ($file in Get-ChildItem $dir -Recurse -Include '*.cat', '*.exe') {
    $signature = Get-AuthenticodeSignature $file.FullName
    if ($signature.SignerCertificate) { $store.Add($signature.SignerCertificate) }
  }
  $store.Close()
  $dir
}
function Install-Driver($exe, $arguments) {
  $setup = Start-Process $exe -ArgumentList $arguments -PassThru
  if ($setup.WaitForExit(60000)) { Write-Host "$(Split-Path -Leaf $exe) exit code $($setup.ExitCode)"; return }
  Write-Host "$(Split-Path -Leaf $exe) is waiting for someone:"
  Get-Process | Where-Object MainWindowTitle | Format-Table ProcessName, MainWindowTitle
  $setup.Kill($true)
}
# Two cables, so that a microphone can come in on one and leave on the other. Only that check needs the first; the last one
# installed becomes the default output.
$dir = Get-Driver 'https://download.vb-audio.com/Download_CABLE/HiFiCableAsioBridgeSetup_v1007.zip' 'hificable'
Get-ChildItem $dir -Recurse | Select-Object -ExpandProperty Name
$exe = Get-ChildItem $dir -Recurse -Filter '*Setup*.exe' | Select-Object -First 1
if ($exe) { Install-Driver $exe.FullName @('-i', '-h') }
$dir = Get-Driver 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip' 'vbcable'
Install-Driver "$dir\VBCABLE_Setup_x64.exe" @('-i', '-h')
Start-Sleep 3
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Format-Table Status, FriendlyName
exit 0
