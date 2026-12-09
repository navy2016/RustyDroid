#!/usr/bin/env python3
"""Build the deterministic APK container used by the Boa bundle spike."""

from __future__ import annotations

from pathlib import Path
from zipfile import ZIP_STORED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[2]
SOURCE_APK = ROOT / "golden/engines/wasm/wasm-demo.apk"
BUNDLE = Path(__file__).resolve().parent / "fixtures/index.android.bundle"
OUTPUT = ROOT / "golden/engines/react-native/js-spike.apk"


def add_stored(archive: ZipFile, name: str, data: bytes) -> None:
    entry = ZipInfo(name, (2026, 1, 1, 0, 0, 0))
    entry.compress_type = ZIP_STORED
    entry.create_system = 3
    entry.external_attr = 0o600 << 16
    archive.writestr(entry, data)


def main() -> None:
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(SOURCE_APK) as source:
        manifest = source.read("AndroidManifest.xml")
    with ZipFile(OUTPUT, "w") as apk:
        add_stored(apk, "AndroidManifest.xml", manifest)
        add_stored(apk, "assets/index.android.bundle", BUNDLE.read_bytes())


if __name__ == "__main__":
    main()
