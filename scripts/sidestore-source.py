#!/usr/bin/env python3
"""Writes the SideStore/AltStore source (apps.json) for a release's unsigned iOS build.

    python3 -I scripts/sidestore-source.py <tag> <framemate-unsigned.ipa> <out.json>

Users add https://github.com/nailuj05/framemate/releases/latest/download/sidestore.json
to SideStore (or AltStore) once; it then offers each new release. The release job (CI) attaches
the output as `sidestore.json`, so that URL always lists the latest version.

Bundle ID, version, minimum iOS and the privacy prompts are read from the .ipa itself: the
stores refuse an app whose permissions differ from what its source declares.
"""

import datetime
import json
import os
import plistlib
import sys
import zipfile

REPO = "nailuj05/framemate"
RAW = f"https://raw.githubusercontent.com/{REPO}/main"
ASSET = "framemate-unsigned.ipa"


def main() -> None:
    if len(sys.argv) != 4:
        sys.exit(__doc__.strip().splitlines()[2].strip())
    tag, ipa, out = sys.argv[1:]

    with zipfile.ZipFile(ipa) as z:
        name = next(
            n for n in z.namelist()
            if n.startswith("Payload/") and n.endswith(".app/Info.plist") and n.count("/") == 2
        )
        info = plistlib.loads(z.read(name))

    version = info["CFBundleShortVersionString"]
    if version != tag.removeprefix("v"):
        sys.exit(f"{ipa} is version {version}, not {tag}")

    source = {
        "name": "FrameMate",
        "identifier": "dev.framemate.source",
        "subtitle": "Companion app for the Steam Frame",
        "website": f"https://github.com/{REPO}",
        "sourceURL": f"https://github.com/{REPO}/releases/latest/download/sidestore.json",
        "iconURL": f"{RAW}/app/src-tauri/icons/icon.png",
        "apps": [
            {
                "name": "FrameMate",
                "bundleIdentifier": info["CFBundleIdentifier"],
                "developerName": "FrameMate contributors",
                "subtitle": "Companion app for the Steam Frame",
                "localizedDescription": (
                    "Mirror your Steam Frame to your phone and keep an eye on battery, "
                    "controllers, downloads and what's playing. Needs the FrameMate agent "
                    "on the Frame. Free software (GPL-3.0-or-later), source: "
                    f"https://github.com/{REPO}"
                ),
                "iconURL": f"{RAW}/app/src-tauri/icons/icon.png",
                "category": "utilities",
                "screenshots": [
                    f"{RAW}/docs/screenshots/{s}.png" for s in ("home", "downloads", "system")
                ],
                "versions": [
                    {
                        "version": version,
                        "buildVersion": info.get("CFBundleVersion", version),
                        "date": datetime.date.today().isoformat(),
                        "localizedDescription": f"https://github.com/{REPO}/releases/tag/{tag}",
                        "downloadURL": f"https://github.com/{REPO}/releases/download/{tag}/{ASSET}",
                        "size": os.path.getsize(ipa),
                        "minOSVersion": info.get("MinimumOSVersion", "15.0"),
                    }
                ],
                "appPermissions": {
                    # Unsigned build: no entitlements of its own.
                    "entitlements": [],
                    "privacy": {
                        k: v for k, v in info.items()
                        if k.startswith("NS") and k.endswith("UsageDescription")
                    },
                },
            }
        ],
        "news": [],
    }
    with open(out, "w") as f:
        json.dump(source, f, indent=2)
        f.write("\n")
    print(f"Wrote {out}: {info['CFBundleIdentifier']} {version}, {os.path.getsize(ipa)} bytes")


if __name__ == "__main__":
    main()
