"""Conservative, offline correction of common Polish OCR character confusions."""

import gzip
import hashlib
import re
import unicodedata
from functools import lru_cache
from itertools import combinations, product
from pathlib import Path

POLISH_MARKS = re.compile(r"[ąćęłńóśźż]", re.IGNORECASE)
WORD = re.compile(r"`+[\s\S]*?`+|(?:https?://|www\.)\S+|\S+@\S+|(?<![\w/\\])[^\W\d_]+(?![\w/])")
PL_CONTEXT = {
    "jest", "są", "był", "była", "oraz", "albo", "żeby", "żebyś", "się", "przed", "między",
    "przez", "przy", "pod", "dla", "też", "już", "czy", "gdy", "można", "zapis", "zapisz",
    "oblicz", "wyznacz",
}
CONFUSIONS = {
    char: group.replace(char, "")
    for group in ("aą", "cć", "eę", "lł", "nń", "oó", "sś", "zźż")
    for char in group
}
OCR_LOOKALIKES = str.maketrans("аеорсухікмвтž", "aeopcyxikmbtż")
# In connected handwriting GLM-OCR can read the stroke through ł as a t.
CONFUSIONS["t"] = "ł"
CONFUSIONS["ł"] += "t"
CONFUSIONS["ą"] += "ę"
CONFUSIONS["ę"] += "ą"
INEXACT_CONFUSIONS = {"d": "t", "t": "d", "o": "c", "c": "o"}
MATH_WORDS = {
    "int", "integral", "lim", "sum", "prod", "sin", "cos", "tan", "log", "exp", "sqrt", "det",
    "diff", "plot", "solve", "max", "min",
}
TECHNICAL_FORMS = ("całkę", "całkami", "całkach", "różniczka", "różniczkę", "różniczki")


@lru_cache(maxsize=1)
def _word_counts():
    path = Path(__file__).with_name("ocr_data") / "kwjp-words.tsv.gz"
    with gzip.open(path, "rt", encoding="utf-8") as source:
        counts = {}
        for line in source:
            if not line.startswith("#"):
                word, count = line.split()
                counts[word] = int(count)
    for word in TECHNICAL_FORMS:
        counts.setdefault(word, 40)
    return counts


@lru_cache(maxsize=1)
def _valid_forms():
    here = Path(__file__).parent
    for path in (here / "ocr_data/valid-forms.gz", here.parent / "assets/proofreading/context-gru/valid-forms.gz"):
        if path.is_file():
            with gzip.open(path, "rb") as source:
                data = source.read()
            if len(data) == 1 << 23:
                return data
    return b""


def _is_valid_form(word):
    data = _valid_forms()
    if not data:
        return False
    digest = hashlib.blake2b(word.encode("utf-8"), digest_size=8).digest()
    first = int.from_bytes(digest[:4], "little")
    stride = int.from_bytes(digest[4:], "little") | 1
    bit_mask = len(data) * 8 - 1
    return all(data[bit // 8] & (1 << (bit % 8))
               for bit in ((first + step * stride) & bit_mask for step in range(3)))


def _correct_word(word, counts, min_count=5, after_do=False):
    lower = word.lower()
    if not 3 <= len(lower) <= 40 or lower in MATH_WORDS:
        return word
    if not (word.islower() or word.istitle()):
        return word
    original_count = counts.get(lower, 0)
    # "szkoty" is valid, but after "do" it cannot be the intended genitive.
    if original_count >= 20 or (_is_valid_form(lower) and not (after_do and lower == "szkoty")):
        return word

    latin = lower.translate(OCR_LOOKALIKES)
    if not re.fullmatch(r"[a-ząćęłńóśźż]+", latin):
        return word
    candidates = {}
    if latin != lower and latin in counts:
        candidates[latin] = counts[latin]
    alternatives = [(i, CONFUSIONS[ch]) for i, ch in enumerate(latin) if ch in CONFUSIONS]
    for size in (1, 2, 3) if len(alternatives) <= 16 else (1, 2):
        for edits in combinations(alternatives, size):
            for letters in product(*(chars for _, chars in edits)):
                chars = list(latin)
                for (i, _), replacement in zip(edits, letters):
                    chars[i] = replacement
                candidate = "".join(chars)
                if candidate in counts:
                    candidates[candidate] = counts[candidate] / 4**(size - 1)
    if len(latin) >= 5:
        for i, char in enumerate(latin):
            for replacement in INEXACT_CONFUSIONS.get(char, ""):
                candidate = latin[:i] + replacement + latin[i + 1:]
                if candidate in counts:
                    candidates[candidate] = max(candidates.get(candidate, 0), counts[candidate] / 12)
    if len(latin) >= 6:
        for i in range(1, len(latin)):
            for mark in "ąćęłńóśźż":
                candidate = latin[:i] + mark + latin[i:]
                if candidate in counts:
                    candidates[candidate] = max(candidates.get(candidate, 0), counts[candidate] / 8)
        # A detached diacritic can make two neighbouring letters read out of order.
        for i in range(len(latin) - 1):
            left, right = latin[i:i + 2]
            for pair in (right + mark for mark in CONFUSIONS.get(left, "") if POLISH_MARKS.fullmatch(mark)):
                candidate = latin[:i] + pair + latin[i + 2:]
                if candidate in counts:
                    candidates[candidate] = max(candidates.get(candidate, 0), counts[candidate] / 12)

    ranked = sorted(candidates, key=candidates.get, reverse=True)
    if not ranked:
        return word
    best = ranked[0]
    runner_up = candidates[ranked[1]] if len(ranked) > 1 else 0
    if candidates[best] < max(min_count, original_count * 10, runner_up * 3):
        return word
    return best.capitalize() if word.istitle() else best


def _correct_match(match, text, counts, min_count=5):
    word = match[0]
    before = text[:match.start()]
    if word.istitle() and before.rstrip().rstrip("„\"(").rstrip()[-1:] not in ("", ".", "!", "?"):
        return word
    after_do = word.lower() == "szkoty" and bool(re.search(r"\bdo[ \t]+$", before, re.IGNORECASE))
    return _correct_word(word, counts, min_count, after_do)


def correct_polish(text):
    text = unicodedata.normalize("NFC", text)
    tokens = WORD.findall(text)
    marked = any(POLISH_MARKS.search(token) for token in tokens if token.isalpha())
    context = any(token.lower() in PL_CONTEXT for token in tokens)
    if not marked and not context:
        if len(tokens) != 1 or not tokens[0].isalpha():
            return text
        # A standalone heading has no language context. Require a common, unambiguous form.
        counts = _word_counts()
        return WORD.sub(lambda match: _correct_match(match, text, counts, min_count=250), text)
    counts = _word_counts()
    if not marked and sum(counts.get(token.lower(), 0) >= 20 for token in tokens) < 2:
        return text
    return WORD.sub(lambda match: _correct_match(match, text, counts), text)
