import argparse
import os
import traceback
from pathlib import Path

os.environ.setdefault("HF_HUB_DISABLE_XET", "1")
os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")

import torch

from corpus import corpus, write_json
from technical import training_lines


def choose_device(name):
    if name == "cpu":
        torch.set_num_threads(min(4, os.cpu_count() or 1))
        return torch.device("cpu")
    if not torch.cuda.is_available():
        raise SystemExit("PyTorch nie widzi CUDA. Zaktualizuj sterownik NVIDIA i ponów uruchomienie.")
    device = torch.device("cuda")
    torch.ones(1, device=device).add_(1).cpu()
    print(f"GPU: {torch.cuda.get_device_name(device)} (PyTorch CUDA {torch.version.cuda})", flush=True)
    return device


def main():
    parser = argparse.ArgumentParser(description="Sputnik – trening modeli po polsku")
    parser.add_argument("stage", choices=("gru", "ocr"))
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--profile", choices=("full", "smoke"), default="full")
    parser.add_argument("--device", choices=("cuda", "cpu"), default="cuda")
    parser.add_argument("--ocr-size", choices=("standard", "low-vram"), default="standard")
    args = parser.parse_args()
    smoke = args.profile == "smoke"
    torch.manual_seed(1736)
    device = choose_device(args.device)
    output = args.root / "output" / args.profile / args.stage
    if args.stage == "ocr":
        name = "ocr-math-low-vram" if args.ocr_size == "low-vram" else "ocr-math"
        output = output.with_name(name)
    if (output / "metrics.json").is_file():
        print(f"Trening ukończony wcześniej: {output}", flush=True)
        return
    splits = corpus(args.root / "data", smoke)
    splits["technical_train"].extend(training_lines())
    output.mkdir(parents=True, exist_ok=True)
    if args.stage == "gru":
        from gru import train
        metrics = train(splits, output, args.root / "data", device, smoke)
    else:
        from ocr import train
        metrics = train(splits, output, args.root / "data" / "fonts", device, smoke, args.ocr_size)
    write_json(output / "metrics.json", metrics)
    (output / "checkpoint.pt").unlink(missing_ok=True)
    print(f"Wyniki: {output}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except torch.cuda.OutOfMemoryError:
        traceback.print_exc()
        raise SystemExit(22)
