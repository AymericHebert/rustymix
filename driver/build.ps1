# Build a pre-signing package. Never changes the host's trust store or installs a driver.
$ErrorActionPreference = 'Stop'
$oldPath = $env:PATH
Push-Location $PSScriptRoot
try {
    nuget restore packages.config -PackagesDirectory packages -Source https://api.nuget.org/v3/index.json -NonInteractive
    if ($LASTEXITCODE) { throw 'WDK restore failed' }
    # NuGet supplies the standalone WDK tools outside Visual Studio's PATH.
    $kit = Get-ChildItem packages -Directory -Filter 'Microsoft.Windows.WDK.x64.*' | Select-Object -First 1
    foreach ($tool in 'stampinf.exe','inf2cat.exe','infverif.exe','tracewpp.exe') {
        $exe = Get-ChildItem $kit.FullName -Recurse -Filter $tool |
            Where-Object FullName -Match '\\(x64|x86)\\' | Sort-Object FullName | Select-Object -First 1
        if ($exe) { $env:PATH = "$($exe.DirectoryName);$env:PATH" }
    }
    msbuild SimpleAudioSample.sln /m /t:Rebuild /p:Configuration=Release /p:Platform=x64 /p:SignMode=Off /p:SpectreMitigation=false /v:minimal
    if ($LASTEXITCODE) { throw 'WDK build failed' }
    $cat = Get-ChildItem -Recurse -Filter RustyMixMic.cat | Where-Object FullName -Match '\\x64\\Release\\' | Select-Object -First 1
    if (!$cat) { throw 'No driver catalog was built' }
    New-Item -Type Directory -Force out | Out-Null
    foreach ($file in 'RustyMixMic.inf','RustyMixMic.sys','RustyMixMic.cat') {
        Copy-Item (Join-Path $cat.DirectoryName $file) out
    }
    Copy-Item LICENSE out
} finally {
    $env:PATH = $oldPath
    Pop-Location
}
