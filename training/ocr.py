"""GLM-OCR Polish LoRA training and evaluation at bounded image sizes."""
import argparse
from contextlib import nullcontext
from functools import lru_cache
import io
import os
from pathlib import Path
import random
import time
import unicodedata
from urllib.parse import quote
from urllib.request import urlretrieve

os.environ.setdefault("HF_HUB_DISABLE_XET", "1")
os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")

import torch
from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps
from peft import LoraConfig, PeftModel, get_peft_model, get_peft_model_state_dict, set_peft_model_state_dict
from transformers import AutoProcessor, GlmOcrForConditionalGeneration

from corpus import DIACRITICS, write_json
from math_data import FORMULA_KINDS, FORMULA_TASK, MATRIX_KINDS, canonical, example, matrix_metrics, render_formula
from technical import TECHNICAL_EVAL

MODEL_ID = "zai-org/GLM-OCR"
REVISION = "ca5d8b3e287e52589e37c28385d9655ee4372f9d"
FONTS_REVISION = "99c71a05dd6b9e1224bd42d3ecef52ad91f72f65"
FONTS = (
    ("ofl/notosans/NotoSans[wdth,wght].ttf", "print"),
    ("ofl/notoserif/NotoSerif[wdth,wght].ttf", "print"),
    ("ofl/caveat/Caveat[wght].ttf", "cursive"),
    ("ofl/marckscript/MarckScript-Regular.ttf", "cursive"),
)
TASK = "Text Recognition:"
FORMULA_WEIGHTS = (52, 12, 14, 22)


def fonts(directory):
    directory.mkdir(parents=True, exist_ok=True)
    for source, _ in FONTS:
        for relative in (source, str(Path(source).parent.as_posix() + "/OFL.txt")):
            path = directory / relative.removeprefix("ofl/")
            path.parent.mkdir(parents=True, exist_ok=True)
            if path.exists():
                continue
            url = f"https://raw.githubusercontent.com/google/fonts/{FONTS_REVISION}/{quote(relative)}"
            pending = path.with_suffix(".tmp")
            for attempt in range(3):
                try:
                    urlretrieve(url, pending)
                    pending.replace(path)
                    break
                except OSError:
                    if attempt == 2:
                        raise
                    time.sleep(attempt + 1)
    return [(directory / source.removeprefix("ofl/"), style) for source, style in FONTS]


def wrap_text(text, font, max_width):
    lines = []
    words = []
    for word in text.split():
        trial = " ".join([*words, word])
        if words and font.getlength(trial) > max_width:
            lines.append(" ".join(words))
            words.clear()
        words.append(word)
    if words:
        lines.append(" ".join(words))
    return "\n".join(lines)


@lru_cache(maxsize=256)
def supports_char(font_path, char):
    font = ImageFont.truetype(str(font_path), 32)
    return bytes(font.getmask(char)) != bytes(font.getmask("\U0010ffff"))


def compatible_fonts(text, available_fonts):
    special = set(text) & set("Ωµ²±Δτ")
    compatible = [(font, style) for font, style in available_fonts
                  if all(supports_char(font, char) for char in special)]
    if not compatible:
        raise ValueError(f"Brak fontu do tekstu: {text}")
    return compatible


def render(text, font_path, rng, low_vram):
    font = ImageFont.truetype(str(font_path), rng.randint(27, 38))
    text = wrap_text(text, font, rng.randint(460, 710))
    probe = ImageDraw.Draw(Image.new("L", (1, 1)))
    spacing = rng.randint(6, 14)
    x0, y0, x1, y1 = probe.multiline_textbbox((0, 0), text, font=font, spacing=spacing)
    margin = rng.randint(14, 23)
    paper = (rng.randint(239, 255), rng.randint(235, 250), rng.randint(220, 249))
    ink = (rng.randint(6, 56), rng.randint(12, 55), rng.randint(15, 85))
    image = Image.new("RGB", (x1 - x0 + margin * 2, y1 - y0 + margin * 2), paper)
    draw = ImageDraw.Draw(image)
    if rng.random() < 0.30:
        for y in range(margin, image.height, rng.choice((20, 25, 30))):
            draw.line((0, y, image.width, y), fill=(200, 206, 214))
    draw.multiline_text((margin - x0, margin - y0), text, font=font, spacing=spacing, fill=ink)
    return degrade(image, paper, rng, low_vram), text


def degrade(image, paper, rng, low_vram):
    image = image.rotate(rng.uniform(-2.2, 2.2), resample=Image.Resampling.BICUBIC,
                         expand=True, fillcolor=paper)
    if rng.random() < 0.4:
        image = image.filter(ImageFilter.GaussianBlur(radius=rng.uniform(0.25, 0.75)))
    if rng.random() < 0.4:
        buffer = io.BytesIO()
        image.save(buffer, "JPEG", quality=rng.randint(43, 82))
        image = Image.open(buffer).convert("RGB")
    image.thumbnail((560, 196) if low_vram else (812, 280), Image.Resampling.LANCZOS)
    return image


def math_image(formula, available_fonts, rng, low_vram, handwriting):
    cursive = [font for font, style in available_fonts if style == "cursive"]
    font = rng.choice(cursive) if handwriting else None
    image, paper = render_formula(formula, rng, font)
    return degrade(image, paper, rng, low_vram)


def load_base(device):
    dtype = torch.bfloat16 if device.type == "cuda" else torch.float32
    if device.type == "cuda" and not torch.cuda.is_bf16_supported():
        raise SystemExit("Ten profil GLM-OCR wymaga GPU z obsługą BF16, np. RTX 4060.")
    processor = AutoProcessor.from_pretrained(MODEL_ID, revision=REVISION)
    model = GlmOcrForConditionalGeneration.from_pretrained(
        MODEL_ID, revision=REVISION, dtype=dtype, use_kernels=False, attn_implementation="sdpa",
    ).to(device=device, dtype=dtype)
    return processor, model


def prompt(processor, image, model, task):
    messages = [{"role": "user", "content": [{"type": "image"}, {"type": "text", "text": task}]}]
    template = processor.apply_chat_template(messages, tokenize=False, add_generation_prompt=True)
    inputs = processor(text=template, images=image.convert("RGB"), add_special_tokens=False,
                       return_tensors="pt")
    inputs.pop("token_type_ids", None)
    return inputs.to(device=model.device, dtype=model.dtype)


def training_inputs(processor, model, image, text, task):
    inputs = prompt(processor, image, model, task)
    prefix = inputs["input_ids"]
    suffix = processor.tokenizer("\n" + text, add_special_tokens=False)["input_ids"]
    eos = model.generation_config.eos_token_id
    suffix = torch.tensor([suffix + [eos[0] if isinstance(eos, list) else eos]], device=model.device)
    inputs["input_ids"] = torch.cat((prefix, suffix), dim=1)
    inputs["attention_mask"] = torch.ones_like(inputs["input_ids"])
    if "mm_token_type_ids" in inputs:
        inputs["mm_token_type_ids"] = torch.cat((inputs["mm_token_type_ids"], torch.zeros_like(suffix)), dim=1)
    # GLM-OCR's LM head only needs logits for the last prompt token and the answer.
    inputs["labels"] = torch.cat((torch.full_like(prefix[:, -1:], -100), suffix), dim=1)
    inputs["logits_to_keep"] = inputs["labels"].shape[-1]
    return inputs


@torch.inference_mode()
def recognize(processor, model, image, task, max_new_tokens):
    inputs = prompt(processor, image, model, task)
    tokens = model.generate(**inputs, do_sample=False, max_new_tokens=max_new_tokens, use_cache=True)
    answer = tokens[0, inputs["input_ids"].size(1):]
    return processor.decode(answer, skip_special_tokens=True).strip()


def distance(a, b):
    row = list(range(len(b) + 1))
    for index, first in enumerate(a, 1):
        next_row = [index]
        for j, second in enumerate(b, 1):
            next_row.append(min(next_row[-1] + 1, row[j] + 1, row[j - 1] + (first != second)))
        row = next_row
    return row[-1]


def normalized(text):
    return " ".join(unicodedata.normalize("NFC", text).split())


def error_rates(predictions, name):
    results = {}
    for style in ("all", "print", "cursive"):
        selected = [p for p in predictions if style == "all" or style == p["style"]]
        if not selected:
            continue
        pairs = [(normalized(row["reference"]), normalized(row[name])) for row in selected]
        chars = sum(len(reference) for reference, _ in pairs)
        words = sum(len(reference.split()) for reference, _ in pairs)
        results[style] = {
            "samples": len(pairs),
            "cer": sum(distance(ref, pred) for ref, pred in pairs) / chars,
            "wer": sum(distance(ref.split(), pred.split()) for ref, pred in pairs) / words,
            "cer_without_diacritics": sum(
                distance(ref.lower().translate(DIACRITICS), pred.lower().translate(DIACRITICS))
                for ref, pred in pairs
            ) / chars,
        }
    return results


def formula_rates(rows, name, kind):
    pairs = [(canonical(row["reference"]), canonical(row[name])) for row in rows]
    samples = len(pairs)
    result = {
        "samples": samples,
        "latex_exact_match": sum(ref == pred for ref, pred in pairs) / samples,
        "latex_cer": sum(distance(ref, pred) for ref, pred in pairs) / sum(len(ref) for ref, _ in pairs),
    }
    if kind in MATRIX_KINDS:
        result.update(matrix_metrics(rows, name))
    return result


def validate(processor, model, splits, available_fonts, output, low_vram, smoke):
    model.eval()
    rng = random.Random(924)
    examples = []
    sets = {
        "wikipedia": rng.sample(splits["eval"], 4 if smoke else 48),
        "technical": [TECHNICAL_EVAL[3]] if smoke else [
            *TECHNICAL_EVAL, *rng.sample(splits["technical_eval"], 12),
        ],
    }
    for dataset, lines in sets.items():
        for index, text in enumerate(lines):
            eligible = compatible_fonts(text, available_fonts)
            font, style = eligible[index % len(eligible)]
            image, reference = render(text, font, rng, low_vram)
            examples.append((image, {"reference": reference, "style": style,
                                     "font": font.stem, "dataset": dataset}))
    for kind, count in zip(FORMULA_KINDS, (20, 8, 8, 16)):
        seen = set()
        while len(seen) < (1 if smoke else count):
            formula = example(kind, rng, heldout=True)
            if formula.latex in seen:
                continue
            handwriting = bool(formula.cells and len(seen) % 2 == 0)
            seen.add(formula.latex)
            image = math_image(formula, available_fonts, rng, low_vram, handwriting)
            examples.append((image, {"reference": formula.latex, "dataset": kind,
                                     "style": "cursive" if handwriting else "print"}))
    if model.device.type == "cuda":
        torch.cuda.empty_cache()
    for name in ("base", "lora"):
        context = model.disable_adapter() if name == "base" else nullcontext()
        with context:
            for index, (image, row) in enumerate(examples, 1):
                is_formula = row["dataset"] in FORMULA_KINDS
                task, limit = (FORMULA_TASK, 320) if is_formula else (TASK, 128)
                row[name] = recognize(processor, model, image, task, limit)
                if index % 8 == 0 or index == len(examples):
                    print(f"OCR ewaluacja {name}: {index}/{len(examples)}", flush=True)
    predictions = [row for _, row in examples]
    write_json(output / "predictions.json", predictions)
    datasets = {kind: [row for row in predictions if row["dataset"] == kind]
                for kind in (*sets, *FORMULA_KINDS)}
    metrics = {}
    for name in ("base", "lora"):
        text = {kind: error_rates(datasets[kind], name) for kind in sets}
        formulas = {kind: formula_rates(datasets[kind], name, kind) for kind in FORMULA_KINDS}
        metrics[name] = {"text": text, "formulas": formulas}
        for kind, rates in text.items():
            print(f"OCR {name} {kind}: CER={rates['all']['cer']:.2%} WER={rates['all']['wer']:.2%}",
                  flush=True)
        for kind, rates in formulas.items():
            print(f"OCR {name} {kind}: dokładny LaTeX={rates['latex_exact_match']:.2%}, "
                  f"CER={rates['latex_cer']:.2%}", flush=True)
    return metrics


def train(splits, output, font_dir, device, smoke, size):
    low_vram = size == "low-vram"
    available_fonts = fonts(font_dir)
    print(f"Ładuję {MODEL_ID} ({REVISION[:8]})...", flush=True)
    processor, base = load_base(device)
    model = get_peft_model(base, LoraConfig(
        r=8, lora_alpha=16, bias="none", lora_dropout=0.0,
        target_modules=r"model\.language_model\.layers\.\d+\.self_attn\.(q_proj|k_proj|v_proj|o_proj)",
        revision=REVISION,
    ))
    model.print_trainable_parameters()
    model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
    parameters = [param for param in model.parameters() if param.requires_grad]
    optimizer = torch.optim.AdamW(parameters, lr=1e-4)
    checkpoint = output / "checkpoint.pt"
    steps, accumulate = (2, 1) if smoke else (1200, 4)
    start = 0
    if checkpoint.exists():
        state = torch.load(checkpoint, map_location="cpu", weights_only=True)
        set_peft_model_state_dict(model, state["adapter"])
        optimizer.load_state_dict(state["optimizer"])
        start = state["step"]
        print(f"Wznawiam OCR od kroku {start}/{steps}.", flush=True)

    model.train()
    for step in range(start, steps):
        rng = random.Random(815 + step)
        optimizer.zero_grad(set_to_none=True)
        running_loss = torch.zeros((), device=device)
        for _ in range(accumulate):
            is_formula = step == 1 if smoke else rng.random() < 0.45
            if is_formula:
                kind = "augmented" if smoke else rng.choices(FORMULA_KINDS, weights=FORMULA_WEIGHTS)[0]
                formula = example(kind, rng)
                image = math_image(formula, available_fonts, rng, low_vram, bool(formula.cells and rng.random() < 0.4))
                text, task = formula.latex, FORMULA_TASK
            else:
                pool = splits["technical_train"] if rng.random() < 0.35 else splits["train"]
                reference = rng.choice(pool)
                font, _ = rng.choice(compatible_fonts(reference, available_fonts))
                image, text = render(reference, font, rng, low_vram)
                task = TASK
            loss = model(**training_inputs(processor, model, image, text, task), use_cache=False).loss
            (loss / accumulate).backward()
            running_loss += loss.detach() / accumulate
        torch.nn.utils.clip_grad_norm_(parameters, 1.0, error_if_nonfinite=True)
        optimizer.step()
        if (step + 1) % 10 == 0 or step + 1 == steps:
            print(f"OCR {step + 1}/{steps} loss={running_loss.item():.4f}", flush=True)
        if (step + 1) % 25 == 0 or step + 1 == steps:
            pending = checkpoint.with_suffix(".tmp")
            torch.save({"step": step + 1, "adapter": get_peft_model_state_dict(model),
                        "optimizer": optimizer.state_dict()}, pending)
            pending.replace(checkpoint)

    model.gradient_checkpointing_disable()
    model.eval()
    adapter = output / "glm-ocr-pl-lora"
    model.save_pretrained(adapter)
    processor.save_pretrained(adapter)
    return validate(processor, model, splits, available_fonts, output, low_vram, smoke)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Uruchom polski GLM-OCR na obrazie.")
    parser.add_argument("--adapter", type=Path, required=True)
    parser.add_argument("--device", choices=("cuda", "cpu"), default="cuda")
    parser.add_argument("--formula", action="store_true", help="Rozpoznaj wzór do LaTeX.")
    parser.add_argument("--max-new-tokens", type=int, default=768)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    from train import choose_device

    processor, model = load_base(choose_device(args.device))
    model = PeftModel.from_pretrained(model, args.adapter).eval()
    with Image.open(args.image) as image:
        task = FORMULA_TASK if args.formula else TASK
        print(recognize(processor, model, ImageOps.exif_transpose(image), task, args.max_new_tokens))
