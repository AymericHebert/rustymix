# Temporary: opens the window and photographs its pages.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
}
'@
$out = New-Item -ItemType Directory -Force look
$env:RUSTYMIX_CONFIG_DIR = Join-Path $env:RUNNER_TEMP 'look'
$env:RUST_LOG = 'rustymix=info'
New-Item -ItemType Directory -Force $env:RUSTYMIX_CONFIG_DIR | Out-Null
# (the two cables stand for a headset and a microphone; the app itself only offers real ones)
function Id($flow, $name) {
  Get-PnpDevice -Class AudioEndpoint | Where-Object { $_.FriendlyName -like $name -and $_.FriendlyName -notlike '*16*' -and $_.InstanceId -like "*{0.0.$flow.*" } |
    ForEach-Object { ($_.InstanceId -split '\\')[-1].ToLower() } | Select-Object -First 1
}
$headset = Id 0 '*(VB-Audio Virtual Cable)'; $mic = Id 1 'Hi-Fi*'; "$headset $mic"
$config = @{ studio = @{ headset = @{ output = $headset }; strips = @(@{}, @{}, @{}, @{}, @{ source = $mic }) } }
$config | ConvertTo-Json -Depth 9 | Set-Content "$env:RUSTYMIX_CONFIG_DIR\config.json"
$app = Start-Process target\debug\rustymix.exe -PassThru -RedirectStandardError look\log.txt
Start-Sleep 8
$app.Refresh(); $h = $app.MainWindowHandle
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; "$screen, window $h"
$w = [Math]::Min(1120, $screen.Width); $t = [Math]::Min(720, $screen.Height - 40)
function Click($x, $y) { [U]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 200; [U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep 2 }
function Shot($name) {
  $b = [System.Drawing.Bitmap]::new($w, $t); $g = [System.Drawing.Graphics]::FromImage($b)
  $g.CopyFromScreen(0, 0, 0, 0, $b.Size); $m = [System.IO.MemoryStream]::new(); $b.Save($m, [System.Drawing.Imaging.ImageFormat]::Png)
  $text = [Convert]::ToBase64String($m.ToArray()); "@@ $name"
  for ($i = 0; $i -lt $text.Length; $i += 4000) { "@=" + $text.Substring($i, [Math]::Min(4000, $text.Length - $i)) }
  $g.Dispose(); $b.Dispose()
}
[U]::MoveWindow($h, 0, 0, $w, $t, $true) | Out-Null; [U]::SetForegroundWindow($h) | Out-Null
Start-Sleep 2; Shot 1-mixer
$left = ($w - 607) / 2
function Installed($when) { "$when`: " + ((Get-ChildItem 'HKLM:\SOFTWARE\RustyMix\Engine\Devices' -ErrorAction SilentlyContinue).PSChildName -join ' ') }
# (buttons are found by trying along the right edge of the panel, where they are)
Click ($left + 120) 56; Shot 2-headset
Click ($w - 100) 178; Start-Sleep 12; Shot 3-headset-set-up; Installed 'after headset'
Click ($left + 313) 56; Shot 4-microphone
Click ($w - 100) 170; Start-Sleep 12; Shot 5-microphone-set-up; Installed 'after microphone'
Click ($left + 34) 56; Shot 6-mixer
Click ($left + 120) 56
Click ($w - 100) 178; Start-Sleep 12; Shot 7-headset-removed; Installed 'after removing headset'
Stop-Process $app
& target\debug\rustymix.exe --engine | Out-Default; Installed 'at the end'
Get-Content look\log.txt
exit 0
