"""Local SigLIP2 encoders. Requests and embeddings travel over stdio."""

import base64
import importlib
import io
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import venv
import warnings

def select_runtime(cache):
    # Reuse an interpreter with the dependencies installed, including nix-shell.
    try:
        for module in ("numpy", "onnxruntime", "PIL", "tokenizers"):
            importlib.import_module(module)
        emit("ready")
        return
    except ImportError:
        pass

    runtime = cache / f"python-v1-{sys.implementation.cache_tag}"
    if not runtime.is_dir():
        with tempfile.TemporaryDirectory(dir=cache, prefix="install-") as directory:
            staging = Path(directory) / "runtime"
            venv.EnvBuilder(with_pip=True).create(staging)
            python = staging / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
            install = subprocess.run(
                [str(python), "-m", "pip", "install", "--disable-pip-version-check",
                 "--only-binary=:all:", "--no-cache-dir", "numpy>=1.26,<3",
                 "onnxruntime>=1.20,<2", "Pillow>=11,<13", "tokenizers>=0.21,<1"],
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=300,
                creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
            )
            if install.returncode:
                details = install.stdout.strip().splitlines()[-3:]
                raise RuntimeError("Could not install SigLIP2 dependencies. " + " ".join(details))
            try:
                staging.rename(runtime)
            except OSError:
                if not runtime.is_dir():
                    raise
    python = runtime / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    emit("interpreter", path=str(python))


def emit(kind, **fields):
    print(json.dumps({"kind": kind, **fields}, allow_nan=False), flush=True)


def serve(cache):
    import numpy as np
    import onnxruntime as ort
    from PIL import Image, ImageOps
    from tokenizers import Tokenizer

    tokenizer = Tokenizer.from_file(str(cache / "tokenizer.json"))
    # The checkpoint pools the final token and was trained on sequences padded to 64.
    tokenizer.enable_truncation(max_length=64)
    tokenizer.enable_padding(length=64, pad_id=tokenizer.token_to_id("<pad>"), pad_token="<pad>")

    options = ort.SessionOptions()
    options.intra_op_num_threads = min(2, os.cpu_count() or 1)
    options.enable_cpu_mem_arena = False
    options.log_severity_level = 3

    providers = ["CPUExecutionProvider"]
    if (sys.platform == "darwin" and platform.machine() == "arm64"
            and "CoreMLExecutionProvider" in ort.get_available_providers()):
        model_cache = cache / "coreml"
        model_cache.mkdir(exist_ok=True)
        providers.insert(0, ("CoreMLExecutionProvider", {
            "ModelFormat": "MLProgram",
            "MLComputeUnits": "ALL",
            "ModelCacheDirectory": str(model_cache),
        }))

    def session(name):
        return ort.InferenceSession(
            str(cache / f"{name}_model_quantized.onnx"),
            sess_options=options,
            providers=providers,
        )

    text = session("text")
    vision = session("vision")
    Image.MAX_IMAGE_PIXELS = 32_000_000
    warnings.simplefilter("error", Image.DecompressionBombWarning)
    emit("ready")

    for line in sys.stdin:
        request = json.loads(line)
        if request["kind"] == "text":
            query = " ".join(request["value"].split()).lower()
            ids = np.asarray([tokenizer.encode(query).ids], dtype=np.int64)
            vector = text.run(["pooler_output"], {"input_ids": ids})[0][0]
        else:
            try:
                with Image.open(io.BytesIO(base64.b64decode(request["value"], validate=True))) as image:
                    rgb = ImageOps.exif_transpose(image).convert("RGB")
                    resized = rgb.resize((384, 384), Image.Resampling.BILINEAR)
            except (OSError, ValueError, Image.DecompressionBombError, Image.DecompressionBombWarning):
                emit("invalid_image")
                continue
            pixels = np.asarray(resized, dtype=np.float32) / np.float32(127.5) - 1
            pixels = np.ascontiguousarray(pixels.transpose(2, 0, 1)[None])
            vector = vision.run(["pooler_output"], {"pixel_values": pixels})[0][0]
        length = np.linalg.norm(vector)
        if vector.shape != (1152,) or not np.isfinite(length) or length <= 0:
            raise ValueError("Invalid SigLIP2 embedding")
        emit("embedding", values=(vector / length).tolist())


if __name__ == "__main__":
    try:
        directory = Path(sys.argv[1])
        if sys.argv[2] == "bootstrap":
            select_runtime(directory)
        else:
            serve(directory)
    except Exception as error:
        emit("error", message=str(error))
