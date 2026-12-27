# Release RustyMix

1. Update the package version in `Cargo.toml` and `Cargo.lock`. If `engine/` or `sound/` changed since the last release, also raise `VERSION` in `sound/src/place.rs`, so that RustyMix offers the new engine to those who have the old one. Merge the tested changes into `main` and confirm Windows CI passes.
2. From that commit, push a matching tag such as `v0.3.0`, or run **Actions → Release** on `main`. Use a new version for each release.
3. Check the [published release](https://github.com/AymericHebert/rustymix/releases). Each Windows ZIP contains `rustymix.exe`, `LICENSE` and `README.md` at its root. Each accompanying `.sha256` file covers the entire ZIP.
4. Download **addons-entry.json** from that release. Add its object to the `addons` array in [rustyfiles’ catalog](https://github.com/gelenmedya/rustyfiles/blob/main/addons.json), replacing the existing `rustymix` entry on updates. Submit the change to rustyfiles for review.

The catalog verifies each ZIP against its SHA-256 digest. Use the generated entry from the published release. Repacking an executable changes the checksum.

## Local packaging check

With Python 3.11 or later and an x64 Windows release build, run

```powershell
python .github/package.py --x64 target/release/rustymix.exe
```

Inspect the preview files in `dist`. The release workflow additionally supplies `--arm64` and checks both executables against their expected processor types before publishing.

## Test the catalog before submission

After publishing, download `addons-entry.json` into the current folder. Close rustyfiles completely. In PowerShell, create a temporary one-entry catalog and launch rustyfiles from the same shell.

```powershell
$entry = Get-Content .\addons-entry.json -Raw | ConvertFrom-Json
$manifest = Join-Path $env:TEMP 'rustymix-catalog.json'
@{ addons = @($entry) } | ConvertTo-Json -Depth 8 | Set-Content $manifest -Encoding Ascii
$env:RUSTYFILES_ADDONS_MANIFEST = $manifest
Start-Process .\rustyfiles.exe
Remove-Item Env:RUSTYFILES_ADDONS_MANIFEST
```

Adjust the executable path for your installation. In **Settings → Add-ons**, check the icon, install RustyMix and select **Open**. Restart rustyfiles normally to return to its public catalog.
