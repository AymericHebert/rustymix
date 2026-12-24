# CI only: a disposable Windows VM has no sound card. Installs the free VB-CABLE so tests have a real endpoint.
$ErrorActionPreference = 'Stop'
foreach ($service in 'AudioEndpointBuilder', 'Audiosrv') {
  if ((Get-Service $service).StartType -eq 'Disabled') { Set-Service $service -StartupType Manual }
  Start-Service $service
}
$dir = Join-Path $env:RUNNER_TEMP 'vbcable'
Invoke-WebRequest 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip' -OutFile "$dir.zip"
Expand-Archive "$dir.zip" $dir
$cat = Get-ChildItem $dir -Filter '*.cat' | Select-Object -First 1
$sig = Get-AuthenticodeSignature $cat.FullName
Write-Host "driver signature: $($sig.Status) · $($sig.SignerCertificate.Subject)"
$store = [System.Security.Cryptography.X509Certificates.X509Store]::new('TrustedPublisher', 'LocalMachine')
$store.Open('ReadWrite')
foreach ($c in Get-ChildItem $dir -Filter '*.cat') {
  $s = Get-AuthenticodeSignature $c.FullName
  if ($s.SignerCertificate) { $store.Add($s.SignerCertificate) }
}
$store.Close()
$setup = Start-Process "$dir\VBCABLE_Setup_x64.exe" -ArgumentList '-i', '-h' -PassThru -Wait
Write-Host "setup exit code $($setup.ExitCode)"
Start-Sleep 3
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Format-Table Status, FriendlyName
