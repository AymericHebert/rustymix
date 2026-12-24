# CI only: a disposable Windows VM has no sound card. Installs two free virtual ones, VB-CABLE and Scream, to play into.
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
  foreach ($file in Get-ChildItem $dir -Recurse -Filter '*.cat') {
    $signature = Get-AuthenticodeSignature $file.FullName
    if ($signature.SignerCertificate) { $store.Add($signature.SignerCertificate) }
  }
  $store.Close()
  $dir
}
# Second device first: the last one installed becomes the default. Only the microphone check needs it, so go on without.
$dir = Get-Driver 'https://github.com/duncanthrax/scream/releases/download/4.0/Scream4.0.zip' 'scream'
& "$dir\Install\helpers\devcon-x64.exe" install "$dir\Install\driver\x64\Scream.inf" '*Scream'
Write-Host "scream exit code $LASTEXITCODE"
$global:LASTEXITCODE = 0
$dir = Get-Driver 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip' 'vbcable'
$setup = Start-Process "$dir\VBCABLE_Setup_x64.exe" -ArgumentList '-i', '-h' -PassThru -Wait
Write-Host "setup exit code $($setup.ExitCode)"
Start-Sleep 3
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Format-Table Status, FriendlyName
