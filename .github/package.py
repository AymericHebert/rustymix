"""Build rustyfiles release assets from one Windows executable per architecture."""

import argparse
import hashlib
import json
import struct
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
VERSION = PACKAGE["version"]
SOURCE = PACKAGE["repository"]
REPO = SOURCE.removeprefix("https://github.com/")
MACHINES = {"x64": 0x8664, "arm64": 0xAA64}


def package(exe, arch, output):
    # Reject accidental swaps between the two Windows builds.
    with exe.open("rb") as stream:
        if stream.read(2) != b"MZ":
            raise ValueError(f"Invalid executable: {exe}")
        stream.seek(0x3C)
        stream.seek(int.from_bytes(stream.read(4), "little"))
        if stream.read(6) != struct.pack("<4sH", b"PE\0\0", MACHINES[arch]):
            raise ValueError(f"Expected a Windows {arch} executable: {exe}")

    archive = output / f"rustymix-{VERSION}-{arch}.zip"
    # Keep the README images accessible without shipping screenshots in the ZIP.
    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    assets = f"https://raw.githubusercontent.com/{REPO}/v{VERSION}/docs/"
    with ZipFile(archive, "w", compression=ZIP_DEFLATED) as bundle:
        bundle.write(exe, "rustymix.exe")
        bundle.write(ROOT / "LICENSE", "LICENSE")
        bundle.writestr("README.md", readme.replace('src="docs/', f'src="{assets}').replace("](docs/", f"]({assets}"))

    with archive.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    archive.with_suffix(".zip.sha256").write_text(
        f"{digest}  {archive.name}\n", encoding="ascii", newline="\n"
    )
    return {
        "url": f"{SOURCE}/releases/download/v{VERSION}/{archive.name}",
        "sha256": digest,
        "size": archive.stat().st_size,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--x64", required=True, type=Path)
    parser.add_argument("--arm64", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    parser.add_argument("--tag", default=f"v{VERSION}")
    args = parser.parse_args()
    if args.tag != f"v{VERSION}":
        parser.error(f"Expected v{VERSION}, got {args.tag}")

    args.output.mkdir(parents=True, exist_ok=True)
    files = {"x64": package(args.x64, "x64", args.output)}
    if args.arm64:
        files["arm64"] = package(args.arm64, "arm64", args.output)
    entry = {
        "id": PACKAGE["name"],
        "name": "RustyMix",
        "version": VERSION,
        "license": PACKAGE["license"],
        "by": "community",
        "author": REPO.split("/")[0],
        "source": SOURCE,
        "files": files,
        "icon": f"https://raw.githubusercontent.com/{REPO}/v{VERSION}/docs/icon.png",
        "summary": "Control game, voice chat, media and background audio from one Windows mixer.",
        "description": "Group apps, adjust individual volumes and hide apps to mute them. "
                       "Balance game and chat on any headset, with optional SteelSeries ChatMix wheel support.",
        "usage": "Play audio, then drag apps between groups in Mixer. Use Apps to search or hide them. "
                 "Choose Quit from the tray to restore app volumes.",
    }
    (args.output / "addons-entry.json").write_text(
        json.dumps(entry, indent=2) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
