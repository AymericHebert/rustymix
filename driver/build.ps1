# Build a pre-signing package. Never changes the host's trust store or installs a driver.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    nuget restore packages.config -PackagesDirectory packages -Source https://api.nuget.org/v3/index.json -NonInteractive
    if ($LASTEXITCODE) { throw 'WDK restore failed' }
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
    Pop-Location
}
