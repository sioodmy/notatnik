"""Check the final APK, not just cargo-ndk's intermediate libraries."""

from pathlib import Path
from subprocess import check_output
from sys import argv
from tempfile import TemporaryDirectory
from zipfile import ZipFile


# Android ELF headers are little-endian. e_machine identifies the target CPU.
MACHINES = {"armeabi-v7a": 40, "arm64-v8a": 183, "x86": 3, "x86_64": 62}
JNI_METHOD = "Java_pl_notatnik_core_NotatnikCoreModule_executeNative"


def check(path):
    with ZipFile(path) as apk, TemporaryDirectory() as tmp:
        lib = Path(tmp) / "libnotatnik_mobile.so"
        for abi, machine in MACHINES.items():
            contents = apk.read(f"lib/{abi}/{lib.name}")
            if int.from_bytes(contents[18:20], "little") != machine:
                raise SystemExit(f"{path}: wrong machine for {abi}")
            lib.write_bytes(contents)
            if abi in {"arm64-v8a", "x86_64"}:
                headers = check_output(["readelf", "--program-headers", "--wide", lib], text=True)
                alignments = [int(line.split()[-1], 16) for line in headers.splitlines()
                              if line.lstrip().startswith("LOAD ")]
                if not alignments or min(alignments) < 16384:
                    raise SystemExit(f"{path}: {abi} does not support 16 KiB pages")
            symbols = check_output(["readelf", "--dyn-syms", "--wide", lib], text=True)
            if JNI_METHOD not in symbols.split():
                raise SystemExit(f"{path}: missing JNI entry point for {abi}")


if len(argv) < 2:
    raise SystemExit("Usage: python3 scripts/check-apk.py APK [APK ...]")
for apk_path in argv[1:]:
    check(apk_path)
