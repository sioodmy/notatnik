"""Build the bundled Polish proofreading tables from the sources in assets/proofreading."""
import collections
import gzip
import pathlib
import sys
import xml.etree.ElementTree as ET


def save(name, lines):
    path = pathlib.Path(__file__).resolve().parents[1] / "assets" / "proofreading"
    with (path / (name + ".tsv.gz")).open("wb") as file:
        with gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0) as out:
            for line in sorted(lines):
                out.write((line + "\n").encode())


def word(value):
    return value.isalpha() and value.islower() and len(value) <= 35


def synsets(source):
    members = collections.defaultdict(set)
    with gzip.open(source, "rb") as file:
        for event, elem in ET.iterparse(file, events=("end",)):
            if elem.tag == "LexicalEntry":
                lemma = elem.find("Lemma")
                text = lemma.attrib["writtenForm"]
                pos = lemma.attrib["partOfSpeech"]
                if word(text) and pos in ("n", "a", "s", "v", "r"):
                    for sense in elem.findall("Sense"):
                        members[sense.attrib["synset"]].add((text, pos.replace("s", "a")))
                elem.clear()
            elif elem.tag == "Synset":
                group = sorted(members.pop(elem.attrib["id"], ()))
                if 2 <= len(group) <= 30:
                    gloss = " ".join((elem.findtext("Definition") or "").split())[:220]
                    yield group, gloss
                elem.clear()


def build(sgjp, wordnet, kwjp):
    groups = list(synsets(wordnet))
    wanted = {item for group, _ in groups for item in group}
    poses = {"subst": "n", "adj": "a", "adv": "r", "inf": "v", "fin": "v",
             "praet": "v", "impt": "v", "imps": "v", "bedzie": "v", "winien": "v"}
    forms = collections.defaultdict(set)
    valid = set()
    with gzip.open(sgjp, "rt") as file:
        header = []
        for line in file:
            if not header or header[-1] != "#</COPYRIGHT>\n":
                header.append(line)
                continue
            if not line.strip():
                continue
            form, lemma, tag, label, _ = line.rstrip("\r\n").split("\t")
            flexeme = tag.split(":")[0]
            key = (lemma.split(":")[0], poses.get(flexeme))
            if word(form):
                if len(form) <= 24:
                    valid.add(form)
                if key in wanted and label in ("", "nazwa_pospolita"):
                    forms[key].add((form, tag))

    # Full SGJP spelling list is unnecessary for autocomplete. Store only valid
    # forms that are one supported edit away from plausible KWJP corrections.
    # This still protects uncommon dictionary words against those corrections.
    freq = {}
    with gzip.open(kwjp, "rt") as file:
        for line in file:
            if not line.startswith("#"):
                form, count = line.rstrip().split("\t")
                freq[form] = int(count)
    # Store known corpus forms and any SGJP forms that could be mistaken for a typo.
    plain = str.maketrans("ąćęłńóśźż", "acelnoszz")
    protected = set(freq)
    for form, count in freq.items():
        if count < 90 or not 4 <= len(form) <= 24:
            continue
        variants = [form.translate(plain)]
        for i in range(len(form)):
            variants.extend((form[:i] + form[i+1:], form[:i] + form[i] + form[i:]))
            if i:
                variants.append(form[:i-1] + form[i] + form[i-1] + form[i+1:])
        protected.update(v for v in variants if v in valid)
    save("spelling", (f"{form}\t{freq.get(form, 0)}" for form in protected))

    lemmata = set()
    senses = []
    for group, gloss in groups:
        group = [key for key in group if key in forms]
        if len(group) < 2:
            continue
        names = " ".join(key[0] for key in group)
        for key in group:
            lemmata.add(key)
            senses.append(f"{key[0]}\t{key[1]}\t{names}\t{gloss}")
    save("senses", set(senses))
    rows = [(form, lemma, tag) for lemma, pos in lemmata for form, tag in forms[(lemma, pos)]]
    save("analysis", {"\t".join(row) for row in rows})
    save("inflection", {"\t".join((lemma, tag, form)) for form, lemma, tag in rows})
    license = "".join(header).split("#<COPYRIGHT>\n", 1)[1].split("#</COPYRIGHT>", 1)[0]
    target = pathlib.Path(__file__).resolve().parents[1] / "assets" / "proofreading"
    (target / "SGJP-LICENSE.txt").write_text(license, encoding="utf-8")


if __name__ == "__main__":
    build(*sys.argv[1:])
