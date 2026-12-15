"""SJP.PL inflections used to protect valid Polish forms during typo ranking."""
import gzip
import hashlib
from pathlib import Path
from urllib.request import urlretrieve
import zipfile

from corpus import WORD

ARCHIVE = "sjp-odm-20261204.zip"
SOURCE = f"https://sjp.pl/sl/odmiany/{ARCHIVE}"
SHA256 = "9caf387482bfaad0662703f374cbcb0fb2fa37ee426d62fbe1da0b3db94573ca"
FILTER_BYTES = 1 << 23


def indexes(word):
    # Three probes in a fixed-size Bloom filter. False positives only suppress suggestions.
    digest = hashlib.blake2b(word.encode("utf-8"), digest_size=8).digest()
    first = int.from_bytes(digest[:4], "little")
    stride = int.from_bytes(digest[4:], "little") | 1
    mask = FILTER_BYTES * 8 - 1
    for i in range(3):
        bit = (first + i * stride) & mask
        yield bit >> 3, 1 << (bit & 7)


class ValidForms:
    def __init__(self, path):
        with gzip.open(path, "rb") as file:
            self.data = file.read()
        if len(self.data) != FILTER_BYTES:
            raise ValueError(f"Uszkodzony filtr form fleksyjnych: {path}")

    def __contains__(self, word):
        return all(self.data[byte] & bit for byte, bit in indexes(word))


def prepare(directory: Path, output: Path, technical_terms):
    directory.mkdir(parents=True, exist_ok=True)
    archive = directory / ARCHIVE
    if not archive.exists():
        print(f"Pobieram formy fleksyjne SJP.PL ({ARCHIVE})...", flush=True)
        pending = archive.with_suffix(".tmp")
        urlretrieve(SOURCE, pending)
        with pending.open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() != SHA256:
                raise ValueError("Niezgodny SHA-256 pobranego słownika SJP.PL.")
        pending.replace(archive)

    terms = {token for item in technical_terms for token in WORD.findall(item.lower()) if len(token) >= 5}
    technical_forms = set()
    bloom = bytearray(FILTER_BYTES)
    with zipfile.ZipFile(archive) as zipped:
        (output.parent / "SJP-README.txt").write_bytes(zipped.read("README.txt"))
        with zipped.open("odm.txt") as file:
            for raw in file:
                items = raw.decode("utf-8-sig").strip().split(", ")
                technical = items[0] in terms
                for word in items:
                    if 3 <= len(word) <= 26 and word.islower() and WORD.fullmatch(word):
                        for byte, bit in indexes(word):
                            bloom[byte] |= bit
                        if technical:
                            technical_forms.add(word)
    pending = output.with_suffix(".tmp")
    with gzip.open(pending, "wb", compresslevel=3) as file:
        file.write(bloom)
    pending.replace(output)
    return technical_forms
