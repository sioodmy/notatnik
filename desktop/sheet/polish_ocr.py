"""Conservative, offline correction of common Polish OCR character confusions."""

import gzip
import re
import unicodedata
from functools import lru_cache
from itertools import combinations, product
from pathlib import Path

POLISH_MARKS = re.compile(r"[ąćęłńóśźż]", re.IGNORECASE)
WORD = re.compile(r"https?://\S+|\S+@\S+|(?<![\w/\\])[^\W\d_]+(?![\w/])")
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
CYRILLIC_LOOKALIKES = str.maketrans("аеорсухікмвт", "aeopcyxikmbt")
# In connected handwriting GLM-OCR can read the stroke through ł as a t.
CONFUSIONS["t"] = "ł"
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


def _correct_word(word, counts, min_count=5):
    lower = word.lower()
    if not 3 <= len(lower) <= 40 or lower in MATH_WORDS:
        return word
    if not (word.islower() or word.istitle() or word.isupper()):
        return word
    original_count = counts.get(lower, 0)
    if original_count >= 20:
        return word

    latin = lower.translate(CYRILLIC_LOOKALIKES)
    if not re.fullmatch(r"[a-ząćęłńóśźż]+", latin):
        return word
    candidates = {}
    if latin != lower and latin in counts:
        candidates[latin] = counts[latin]
    alternatives = [(i, CONFUSIONS[ch]) for i, ch in enumerate(latin) if ch in CONFUSIONS]
    for size in (1, 2):
        for edits in combinations(alternatives, size):
            for letters in product(*(chars for _, chars in edits)):
                chars = list(latin)
                for (i, _), replacement in zip(edits, letters):
                    chars[i] = replacement
                candidate = "".join(chars)
                if POLISH_MARKS.search(candidate) and candidate in counts:
                    candidates[candidate] = counts[candidate] / 4**(size - 1)

    ranked = sorted(candidates, key=candidates.get, reverse=True)
    if not ranked:
        return word
    best = ranked[0]
    runner_up = candidates[ranked[1]] if len(ranked) > 1 else 0
    if candidates[best] < max(min_count, original_count * 10, runner_up * 3):
        return word
    return best.upper() if word.isupper() else best.capitalize() if word.istitle() else best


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
        return WORD.sub(lambda match: _correct_word(match[0], counts, min_count=250), text)
    counts = _word_counts()
    if not marked and sum(counts.get(token.lower(), 0) >= 20 for token in tokens) < 2:
        return text
    return WORD.sub(lambda match: _correct_word(match[0], counts), text)
