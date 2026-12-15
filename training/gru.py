"""A character-level ContextGRU language model for local candidate ranking."""
import argparse
from collections import Counter, defaultdict
import json
import math
from pathlib import Path
import random
import re
import unicodedata

import torch
from torch import nn
from torch.nn import functional as F
from safetensors.torch import load_file, save_file
from symspellpy import SymSpell, Verbosity

from corpus import DIACRITICS, POLISH, WORD, write_json
from lexicon import ValidForms, prepare
from technical import TECHNICAL_EVAL, TECHNICAL_TYPOS, TERMS

PAD, START, END, UNKNOWN = range(4)
CHAR_IDS = {letter: index for index, letter in enumerate(POLISH, start=4)}
MAX_WORD = 26
CONTEXT = 44
WORD_SPAN = re.compile(r"(?<!\w)" + WORD.pattern + r"(?!\w)", re.IGNORECASE)
PROTECTED = re.compile(r"```[\s\S]*?(?:```|$)|`[^`\n]*`|\S*://\S+|www\.\S+|\S+@\S+|\S*[_/\\]\S*", re.IGNORECASE)
SENTENCE_BREAK = re.compile(r"[.!?\n]")
CONFUSIONS = (
    ("może", "morze"), ("każe", "karze"), ("lód", "lud"),
    ("Bóg", "buk"), ("waży", "warzy"), ("hart", "chart"), ("hełm", "chełm"),
)


def encode(text):
    return [CHAR_IDS.get(char, UNKNOWN) for char in text]


def tensor(rows, device):
    width = max(map(len, rows))
    return torch.tensor([row + [PAD] * (width - len(row)) for row in rows], device=device)


def example(words, index, candidate=None):
    left = " ".join(words[max(0, index - 3):index])[-CONTEXT:]
    right = " ".join(words[index + 1:index + 4])[:CONTEXT][::-1]
    word = words[index] if candidate is None else candidate
    return [START] + encode(left), [START] + encode(right), [START] + encode(word) + [END]


def word_batches(examples, device):
    return [tensor(rows, device) for rows in zip(*examples)]


class ContextGRU(nn.Module):
    def __init__(self):
        super().__init__()
        size = len(CHAR_IDS) + 4
        self.embedding = nn.Embedding(size, 48, padding_idx=PAD)
        self.context = nn.GRU(48, 128, batch_first=True)
        self.initial_state = nn.Linear(256, 128)
        self.decoder = nn.GRU(48, 128, batch_first=True)
        self.output = nn.Linear(128, size)

    def context_state(self, chars):
        sequence, _ = self.context(self.embedding(chars))
        last = chars.ne(PAD).sum(dim=1) - 1
        return sequence[torch.arange(chars.size(0), device=chars.device), last]

    def forward(self, left, right, prefix):
        context = torch.cat((self.context_state(left), self.context_state(right)), dim=-1)
        initial = self.initial_state(context).tanh().unsqueeze(0)
        decoded, _ = self.decoder(self.embedding(prefix), initial)
        return self.output(decoded)


class Corrector:
    def __init__(self, model, frequencies, valid_forms):
        self.model = model
        self.frequencies = frequencies
        self.valid_forms = valid_forms
        self.speller = SymSpell(max_dictionary_edit_distance=1, prefix_length=6)
        self.unaccented = defaultdict(list)
        for word, count in frequencies.items():
            self.speller.create_dictionary_entry(word, count)
            plain = word.translate(DIACRITICS)
            if plain != word:
                self.unaccented[plain].append(word)
        self.confusions = defaultdict(set)
        for a, b in CONFUSIONS:
            self.confusions[a.lower()].add(b.lower())
            self.confusions[b.lower()].add(a.lower())

    def is_known(self, word):
        return word in self.frequencies or word in self.valid_forms

    def candidates(self, word):
        if not 3 <= len(word) <= MAX_WORD:
            return []
        if self.is_known(word):
            options = {alt: 1 for alt in self.confusions.get(word, ()) if alt in self.frequencies}
        else:
            options = {hit.term: hit.distance for hit in self.speller.lookup(word, Verbosity.ALL)}
            if word.isascii():
                for alt in self.unaccented.get(word, ()):
                    options[alt] = 0.6
        return sorted(options.items(), key=lambda item: (item[1], -self.frequencies[item[0]], item[0]))[:12]

    @torch.inference_mode()
    def rank(self, words, index, candidates):
        word = words[index]
        terms = [(word, 0), *candidates]
        device = next(self.model.parameters()).device
        left, right, targets = word_batches([example(words, index, alt) for alt, _ in terms], device)
        expected = targets[:, 1:]
        scores = self.model(left, right, targets[:, :-1]).log_softmax(dim=-1)
        scores = scores.gather(-1, expected.unsqueeze(-1)).squeeze(-1)
        mask = expected.ne(PAD)
        fluency = (scores * mask).sum(dim=-1) / mask.sum(dim=-1)
        priors = [0.07 * math.log1p(self.frequencies.get(term, 0)) - 0.12 * distance
                  for term, distance in terms]
        return sorted(zip((term for term, _ in terms), [float(s) + p for s, p in zip(fluency, priors)]),
                      key=lambda item: item[1], reverse=True)

    def suggest_word(self, words, index):
        word = words[index]
        candidates = self.candidates(word)
        if not candidates:
            return None
        ranked = self.rank(words, index, candidates)
        best, score = ranked[0]
        margin = 0.24 if self.is_known(word) else 0.10
        if best != word and score - ranked[1][1] >= margin:
            return best
        return None

    def edits(self, text):
        protected = list(PROTECTED.finditer(text))
        cuts = [0, *(match.end() for match in SENTENCE_BREAK.finditer(text)), len(text)]
        for start, end in zip(cuts, cuts[1:]):
            matches = list(WORD_SPAN.finditer(text, start, end))
            words = [unicodedata.normalize("NFC", match.group().lower()) for match in matches]
            for index, match in enumerate(matches):
                if not match.group().islower() or any(
                    span.start() < match.end() and match.start() < span.end() for span in protected
                ):
                    continue
                replacement = self.suggest_word(words, index)
                if replacement:
                    yield {"start": match.start(), "end": match.end(),
                           "original": match.group(), "replacement": replacement}


def typo(word, rng):
    plain = word.translate(DIACRITICS)
    if plain != word and rng.random() < 0.4:
        return plain
    index = rng.randrange(1, len(word) - 1)
    operation = rng.randrange(4)
    if operation == 0:
        return word[:index] + word[index + 1:]
    if operation == 1:
        return word[:index] + word[index + 1] + word[index] + word[index + 2:]
    if operation == 2:
        return word[:index] + word[index] + word[index:]
    return word[:index] + rng.choice(POLISH) + word[index + 1:]


def evaluate(corrector, rows, limit):
    rng = random.Random(144)
    cases = []
    for words in rows:
        positions = [i for i, word in enumerate(words) if 5 <= len(word) <= MAX_WORD]
        if positions:
            index = rng.choice(positions)
            typo_word = typo(words[index], rng)
            if typo_word != words[index]:
                cases.append((words, index, typo_word))
        if len(cases) == limit:
            break

    results = Counter()
    for words, index, typo_word in cases:
        target = words[index]
        corrupted = words.copy()
        corrupted[index] = typo_word
        candidates = corrector.candidates(typo_word)
        results["in_candidates"] += target in {word for word, _ in candidates}
        results["frequency_baseline_exact"] += bool(candidates) and candidates[0][0] == target
        fix = corrector.suggest_word(corrupted, index)
        results["correct"] += fix == target
        results["wrong"] += fix is not None and fix != target
        results["clean_changed"] += corrector.suggest_word(words, index) is not None

    pairs = [
        ("w zatoce morze jest spokojne", 2, "może"),
        ("jutro może padać przez cały dzień", 1, "morze"),
        ("temperatura spada i lód pokrywa jezioro", 3, "lud"),
        ("na scenie władca karze nieposłusznych poddanych", 3, "każe"),
        ("mama każe nam posprzątać pokój", 1, "karze"),
    ]
    real_words = []
    for text, index, corrupt in pairs:
        words = text.split()
        target, words[index] = words[index], corrupt
        real_words.append({"text": " ".join(words), "expected": target,
                           "suggestion": corrector.suggest_word(words, index)})
    technical_typos = [
        {"text": text, "expected": target, "suggestions": list(corrector.edits(text))}
        for text, target in TECHNICAL_TYPOS
    ]
    clean_technical_changes = [
        {"text": text, "suggestions": suggestions}
        for text in TECHNICAL_EVAL
        if (suggestions := list(corrector.edits(text)))
    ]
    return {
        "synthetic_cases": len(cases), **dict(results), "real_word_examples": real_words,
        "technical_typos": technical_typos,
        "technical_exact": sum(any(edit["replacement"] == case["expected"]
                                   for edit in case["suggestions"]) for case in technical_typos),
        "clean_technical_cases": len(TECHNICAL_EVAL),
        "clean_technical_changes": clean_technical_changes,
    }


def train(splits, output, data, device, smoke):
    model = ContextGRU().to(device)
    optimizer = torch.optim.AdamW(model.parameters(), lr=0.002)
    rows = {split: [WORD.findall(line.lower()) for line in lines] for split, lines in splits.items()}
    word_counts = Counter(word for line in rows["train"] for word in line if 3 <= len(word) <= MAX_WORD)
    frequencies = {word: count for word, count in word_counts.most_common(160_000)
                   if smoke or count >= 2}
    for row in rows["technical_train"]:
        for word in row:
            if 3 <= len(word) <= MAX_WORD:
                frequencies.setdefault(word, 2)
    forms = prepare(data, output / "valid-forms.gz", TERMS)
    for word in sorted(forms):
        frequencies.setdefault(word, 2)
    steps, batch_size = (3, 16) if smoke else (5000, 192)
    checkpoint = output / "checkpoint.pt"
    start = 0
    if checkpoint.exists():
        state = torch.load(checkpoint, map_location="cpu", weights_only=True)
        model.load_state_dict(state["model"])
        optimizer.load_state_dict(state["optimizer"])
        start = state["step"]
        print(f"Wznawiam GRU od kroku {start}/{steps}.", flush=True)

    model.train()
    for step in range(start, steps):
        rng = random.Random(5239 + step)
        engineering_size = batch_size // 5
        batch = rng.choices(rows["train"], k=batch_size - engineering_size)
        batch.extend(rng.choices(rows["technical_train"], k=engineering_size))
        examples = [example(row, rng.randrange(len(row))) for row in batch]
        left, right, targets = word_batches(examples, device)
        optimizer.zero_grad(set_to_none=True)
        logits = model(left, right, targets[:, :-1])
        loss = F.cross_entropy(logits.flatten(0, 1), targets[:, 1:].reshape(-1), ignore_index=PAD)
        loss.backward()
        nn.utils.clip_grad_norm_(model.parameters(), 1.0, error_if_nonfinite=True)
        optimizer.step()
        if (step + 1) % 100 == 0 or step + 1 == steps:
            print(f"GRU {step + 1}/{steps} loss={loss.item():.4f}", flush=True)
            pending = checkpoint.with_suffix(".tmp")
            torch.save({"step": step + 1, "model": model.state_dict(),
                        "optimizer": optimizer.state_dict()}, pending)
            pending.replace(checkpoint)

    model.eval().cpu()
    filepath = output / "context-gru-pl.safetensors"
    pending = filepath.with_suffix(".tmp")
    save_file(model.half().state_dict(), pending, metadata={"format": "sputnik-context-gru-v1"})
    pending.replace(filepath)
    write_json(output / "lexicon.json", frequencies)
    corrector = load_corrector(output)
    return evaluate(corrector, rows["eval"], 16 if smoke else 400)


def load_corrector(output):
    model = ContextGRU().eval()
    model.load_state_dict(load_file(output / "context-gru-pl.safetensors"))
    frequencies = json.loads((output / "lexicon.json").read_text(encoding="utf-8"))
    return Corrector(model, frequencies, ValidForms(output / "valid-forms.gz"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Wypisz sugestie literówek dla tekstu.")
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("text")
    args = parser.parse_args()
    torch.set_num_threads(1)
    print(json.dumps(list(load_corrector(args.model).edits(args.text)), ensure_ascii=False, indent=2))
