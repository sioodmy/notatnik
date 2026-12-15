"""Download one public Polish Wikipedia shard and split it by article."""
import hashlib
import json
import random
import re
import textwrap
import unicodedata
from pathlib import Path

from huggingface_hub import hf_hub_download
from pyarrow.parquet import ParquetFile

DATASET = "wikimedia/wikipedia"
REVISION = "3e1f92c331f318af862b87e2319ed5dc26d80f5d"
SHARD = "20231101.pl/train-00005-of-00006.parquet"
POLISH = "abcdefghijklmnopqrstuvwxyząćęłńóśźż"
DIACRITICS = str.maketrans("ąćęłńóśźż", "acelnoszz")
WORD = re.compile(r"[a-ząćęłńóśźż]+", re.IGNORECASE)
BREAK = re.compile(r"(?<=[.!?])\s+(?=[A-ZĄĆĘŁŃÓŚŹŻ])|\n+")
ALLOWED = set(POLISH + POLISH.upper() + '0123456789 ,.!?:;–—-()„”"’\'/%°')
TECHNICAL_TITLE = re.compile(
    r"algorytm|elektron|elektrycz|transformator|rezyst|tranzyst|kondensator|"
    r"wzmacniacz|inwerter|oscyloskop|macierz|wektor|pochodna|równanie różniczk|"
    r"termodynam|kinematyk|naprężen|sterownik|regulator|współczynnik|cyrkulac|"
    r"hydraul|obliczen|procesor|mikrokontroler|półprzewodnik|metrolog|mechanik",
    re.IGNORECASE,
)


def write_json(path, value):
    pending = path.with_suffix(path.suffix + ".tmp")
    pending.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    pending.replace(path)


def article_lines(text):
    text = unicodedata.normalize("NFC", text)
    for paragraph in BREAK.split(text):
        line = " ".join(paragraph.split())
        if not 42 <= len(line) <= 360 or any(char not in ALLOWED for char in line):
            continue
        for chunk in textwrap.wrap(line, width=112, break_long_words=False, break_on_hyphens=False):
            if 40 <= len(chunk) <= 112 and len(WORD.findall(chunk)) >= 6:
                yield chunk


def build_corpus(parquet, output, limits):
    counts = dict.fromkeys(limits, 0)
    seen = set()
    pending = output.with_suffix(".tmp")
    with pending.open("w", encoding="utf-8") as file:
        batches = ParquetFile(parquet).iter_batches(batch_size=64, columns=["id", "url", "title", "text"])
        for batch in batches:
            for article in batch.to_pylist():
                key = hashlib.sha256(article["id"].encode()).digest()
                split = "eval" if key[0] < 26 else "train"
                if TECHNICAL_TITLE.search(article["title"]):
                    split = "technical_" + split
                if counts[split] >= limits[split]:
                    continue
                lines = list(article_lines(article["text"]))
                random.Random(key).shuffle(lines)
                for line in lines[:32]:
                    fingerprint = hashlib.sha256(line.casefold().encode()).digest()
                    if fingerprint in seen:
                        continue
                    seen.add(fingerprint)
                    file.write(json.dumps({"split": split, "text": line, "url": article["url"]},
                                          ensure_ascii=False) + "\n")
                    counts[split] += 1
                    if counts[split] == limits[split]:
                        break
            if counts == limits:
                break
    if counts != limits:
        raise RuntimeError(f"Za mało tekstu w korpusie: {counts}, potrzeba {limits}.")
    pending.replace(output)


def corpus(base: Path, smoke: bool):
    base.mkdir(parents=True, exist_ok=True)
    file = base / ("pl-smoke-v2.jsonl" if smoke else "pl-full-v2.jsonl")
    if not file.exists():
        print("Pobieram polski tekst Wikipedii (231 MB)...", flush=True)
        parquet = hf_hub_download(DATASET, SHARD, revision=REVISION, repo_type="dataset")
        limits = (128, 40, 24, 8) if smoke else (100_000, 4_000, 1600, 100)
        build_corpus(parquet, file, dict(zip(("train", "eval", "technical_train", "technical_eval"), limits)))
    splits = {key: [] for key in ("train", "eval", "technical_train", "technical_eval")}
    with file.open(encoding="utf-8") as stream:
        for line in stream:
            row = json.loads(line)
            splits[row["split"]].append(row["text"])
    print(f"Korpus: {len(splits['train']):,} ogólne i {len(splits['technical_train']):,} techniczne "
          "fragmenty treningowe.", flush=True)
    return splits
