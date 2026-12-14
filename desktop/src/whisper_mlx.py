"""Pure-MLX Whisper-Small persistent worker for Notatnik (runs under `mlx-omarchy`).

Protocol (JSON lines over stdin/stdout):
  Startup -> stdout: {"ready": true, "device": "..."}
  Request <- stdin:  {"wav": "/path/to/16k_mono.wav", "language": "pl"}
  Reply   -> stdout: {"ok": true, "text": "..."} | {"ok": false, "error": "..."}
  Shutdown <- stdin: {"cmd": "quit"} or EOF
"""

from __future__ import annotations

import json
import math
import sys
import wave
from pathlib import Path

import mlx.core as mx
import mlx.nn as nn
from mlx.utils import tree_unflatten
import numpy as np
from tokenizers import Tokenizer

SAMPLE_RATE = 16000
N_FFT = 400
HOP_LENGTH = 160
CHUNK_LENGTH = 30
N_SAMPLES = CHUNK_LENGTH * SAMPLE_RATE  # 480000
N_FRAMES = N_SAMPLES // HOP_LENGTH  # 3000

EOT_TOKEN = 50257
SOT_TOKEN = 50258
TRANSCRIBE_TOKEN = 50359
NO_SPEECH_TOKEN = 50362
NO_TIMESTAMPS_TOKEN = 50363


def _hz_to_mel_slaney(freq: np.ndarray) -> np.ndarray:
    f_sp = 200.0 / 3.0
    min_log_hz = 1000.0
    min_log_mel = min_log_hz / f_sp
    logstep = math.log(6.4) / 27.0
    mel = freq / f_sp
    above = freq >= min_log_hz
    mel = np.where(above, min_log_mel + np.log(np.maximum(freq, 1e-10) / min_log_hz) / logstep, mel)
    return mel


def _mel_to_hz_slaney(mel: np.ndarray) -> np.ndarray:
    f_sp = 200.0 / 3.0
    min_log_hz = 1000.0
    min_log_mel = min_log_hz / f_sp
    logstep = math.log(6.4) / 27.0
    hz = mel * f_sp
    above = mel >= min_log_mel
    hz = np.where(above, min_log_hz * np.exp(logstep * (mel - min_log_mel)), hz)
    return hz


def build_mel_filters(n_mels: int = 80) -> np.ndarray:
    """Slaney-normalized mel filterbank identical to librosa/OpenAI Whisper."""
    n_freqs = N_FFT // 2 + 1
    fftfreqs = np.linspace(0.0, SAMPLE_RATE / 2.0, n_freqs, dtype=np.float64)
    min_mel = float(_hz_to_mel_slaney(np.array([0.0]))[0])
    max_mel = float(_hz_to_mel_slaney(np.array([SAMPLE_RATE / 2.0]))[0])
    mels = np.linspace(min_mel, max_mel, n_mels + 2, dtype=np.float64)
    mel_f = _mel_to_hz_slaney(mels)
    fdiff = np.diff(mel_f)
    ramps = mel_f[:, None] - fftfreqs[None, :]
    weights = np.zeros((n_mels, n_freqs), dtype=np.float64)
    for i in range(n_mels):
        lower = -ramps[i] / fdiff[i]
        upper = ramps[i + 2] / fdiff[i + 1]
        weights[i] = np.maximum(0.0, np.minimum(lower, upper))
    enorm = 2.0 / (mel_f[2 : n_mels + 2] - mel_f[:n_mels])
    weights *= enorm[:, None]
    return weights.astype(np.float32)


def log_mel_spectrogram(audio: np.ndarray, mel_filters: np.ndarray) -> np.ndarray:
    """Compute (3000, n_mels) log-mel spectrogram matching OpenAI Whisper."""
    audio = np.asarray(audio, dtype=np.float32)
    if audio.shape[0] < N_SAMPLES:
        audio = np.pad(audio, (0, N_SAMPLES - audio.shape[0]))
    else:
        audio = audio[:N_SAMPLES]
    pad = N_FFT // 2
    padded = np.pad(audio, (pad, pad), mode="reflect")
    n_frames = 1 + (padded.shape[0] - N_FFT) // HOP_LENGTH
    stride = padded.strides[0]
    frames = np.lib.stride_tricks.as_strided(
        padded,
        shape=(n_frames, N_FFT),
        strides=(HOP_LENGTH * stride, stride),
    )
    window = np.hanning(N_FFT + 1)[:-1].astype(np.float32)
    spec = np.fft.rfft(frames * window[None, :], axis=1)
    magnitudes = (spec.real * spec.real + spec.imag * spec.imag)[:-1]  # (3000, 201)
    mel_spec = magnitudes @ mel_filters.T  # (3000, n_mels)
    log_spec = np.log10(np.maximum(mel_spec, 1e-10))
    log_spec = np.maximum(log_spec, log_spec.max() - 8.0)
    log_spec = (log_spec + 4.0) / 4.0
    return log_spec.astype(np.float32)


def read_wav_16k(path: str) -> np.ndarray:
    with wave.open(path, "rb") as wf:
        ch = wf.getnchannels()
        sw = wf.getsampwidth()
        raw = wf.readframes(wf.getnframes())
    if sw == 2:
        data = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    else:
        raise ValueError(f"Unsupported WAV sample width: {sw}")
    if ch > 1:
        data = data.reshape(-1, ch).mean(axis=1)
    return data


def sinusoids(length: int, channels: int, max_timescale: float = 10000.0) -> mx.array:
    log_timescale_increment = math.log(max_timescale) / (channels // 2 - 1)
    inv_timescales = mx.exp(-log_timescale_increment * mx.arange(channels // 2))
    scaled_time = mx.arange(length)[:, None] * inv_timescales[None, :]
    return mx.concatenate([mx.sin(scaled_time), mx.cos(scaled_time)], axis=1)


class MultiHeadAttention(nn.Module):
    def __init__(self, n_state: int, n_head: int):
        super().__init__()
        self.n_head = n_head
        self.query = nn.Linear(n_state, n_state)
        self.key = nn.Linear(n_state, n_state, bias=False)
        self.value = nn.Linear(n_state, n_state)
        self.out = nn.Linear(n_state, n_state)

    def __call__(self, x: mx.array, xa: mx.array | None = None, mask: mx.array | None = None, kv_cache=None):
        q = self.query(x)
        if xa is None:
            k = self.key(x)
            v = self.value(x)
            if kv_cache is not None:
                k = mx.concatenate([kv_cache[0], k], axis=1)
                v = mx.concatenate([kv_cache[1], v], axis=1)
        elif kv_cache is None:
            k = self.key(xa)
            v = self.value(xa)
        else:
            k, v = kv_cache

        bsz, q_len, dim = q.shape
        head_dim = dim // self.n_head
        scale = head_dim ** -0.5

        qh = q.reshape(bsz, q_len, self.n_head, head_dim).transpose(0, 2, 1, 3)
        kh = k.reshape(bsz, k.shape[1], self.n_head, head_dim).transpose(0, 2, 1, 3)
        vh = v.reshape(bsz, v.shape[1], self.n_head, head_dim).transpose(0, 2, 1, 3)

        attn_mask = None
        if mask is not None:
            attn_mask = mask[:q_len, : k.shape[1]] if q_len == k.shape[1] else None
        wv = mx.fast.scaled_dot_product_attention(qh, kh, vh, scale=scale, mask=attn_mask)
        wv = wv.transpose(0, 2, 1, 3).reshape(bsz, q_len, dim)
        return self.out(wv), (k, v)


class ResidualAttentionBlock(nn.Module):
    def __init__(self, n_state: int, n_head: int, cross_attention: bool = False):
        super().__init__()
        self.attn = MultiHeadAttention(n_state, n_head)
        self.attn_ln = nn.LayerNorm(n_state)
        self.cross_attn = MultiHeadAttention(n_state, n_head) if cross_attention else None
        self.cross_attn_ln = nn.LayerNorm(n_state) if cross_attention else None
        n_mlp = n_state * 4
        self.mlp1 = nn.Linear(n_state, n_mlp)
        self.mlp2 = nn.Linear(n_mlp, n_state)
        self.mlp_ln = nn.LayerNorm(n_state)

    def __call__(self, x: mx.array, xa: mx.array | None = None, mask: mx.array | None = None, kv_cache=None):
        kv, cross_kv = kv_cache if kv_cache is not None else (None, None)
        y, kv = self.attn(self.attn_ln(x), mask=mask, kv_cache=kv)
        x = x + y
        if self.cross_attn is not None and self.cross_attn_ln is not None:
            y, cross_kv = self.cross_attn(self.cross_attn_ln(x), xa, kv_cache=cross_kv)
            x = x + y
        x = x + self.mlp2(nn.gelu(self.mlp1(self.mlp_ln(x))))
        return x, (kv, cross_kv)


class AudioEncoder(nn.Module):
    def __init__(self, n_mels: int, n_ctx: int, n_state: int, n_head: int, n_layer: int):
        super().__init__()
        self.conv1 = nn.Conv1d(n_mels, n_state, kernel_size=3, padding=1)
        self.conv2 = nn.Conv1d(n_state, n_state, kernel_size=3, stride=2, padding=1)
        self._positional_embedding = sinusoids(n_ctx, n_state).astype(mx.float16)
        self.blocks = [ResidualAttentionBlock(n_state, n_head) for _ in range(n_layer)]
        self.ln_post = nn.LayerNorm(n_state)

    def __call__(self, x: mx.array) -> mx.array:
        x = nn.gelu(self.conv1(x))
        x = nn.gelu(self.conv2(x))
        x = x + self._positional_embedding[: x.shape[1]].astype(x.dtype)
        for block in self.blocks:
            x, _ = block(x)
        return self.ln_post(x)


class TextDecoder(nn.Module):
    def __init__(self, n_vocab: int, n_ctx: int, n_state: int, n_head: int, n_layer: int):
        super().__init__()
        self.token_embedding = nn.Embedding(n_vocab, n_state)
        self.positional_embedding = mx.zeros((n_ctx, n_state))
        self.blocks = [
            ResidualAttentionBlock(n_state, n_head, cross_attention=True)
            for _ in range(n_layer)
        ]
        self.ln = nn.LayerNorm(n_state)
        self._mask = nn.MultiHeadAttention.create_additive_causal_mask(n_ctx).astype(mx.float16)

    def __call__(self, x: mx.array, xa: mx.array, kv_cache=None):
        offset = kv_cache[0][0][0].shape[1] if kv_cache is not None else 0
        pos = self.positional_embedding[offset : offset + x.shape[-1]]
        h = self.token_embedding(x) + pos.astype(self.token_embedding.weight.dtype)
        if kv_cache is None:
            kv_cache = [None] * len(self.blocks)
        mask = self._mask.astype(h.dtype) if x.shape[-1] > 1 else None
        for i, block in enumerate(self.blocks):
            h, kv_cache[i] = block(h, xa, mask=mask, kv_cache=kv_cache[i])
        h = self.ln(h)
        logits = self.token_embedding.as_linear(h)
        return logits, kv_cache


class Whisper(nn.Module):
    def __init__(self, cfg: dict):
        super().__init__()
        self.n_mels = int(cfg.get("n_mels", 80))
        self.n_vocab = int(cfg.get("n_vocab", 51865))
        self.encoder = AudioEncoder(
            n_mels=self.n_mels,
            n_ctx=int(cfg.get("n_audio_ctx", 1500)),
            n_state=int(cfg.get("n_audio_state", 768)),
            n_head=int(cfg.get("n_audio_head", 12)),
            n_layer=int(cfg.get("n_audio_layer", 12)),
        )
        self.decoder = TextDecoder(
            n_vocab=self.n_vocab,
            n_ctx=int(cfg.get("n_text_ctx", 448)),
            n_state=int(cfg.get("n_text_state", 768)),
            n_head=int(cfg.get("n_text_head", 12)),
            n_layer=int(cfg.get("n_text_layer", 12)),
        )


def load_whisper(model_dir: Path) -> tuple[Whisper, Tokenizer, np.ndarray]:
    cfg = json.loads((model_dir / "config.json").read_text(encoding="utf-8"))
    model = Whisper(cfg)
    quant = cfg.get("quantization")
    if isinstance(quant, dict):
        nn.quantize(
            model,
            group_size=int(quant.get("group_size", 64)),
            bits=int(quant.get("bits", 8)),
            class_predicate=lambda _p, m: isinstance(m, nn.Linear),
        )
    weights_path = model_dir / "weights.npz"
    if not weights_path.is_file():
        weights_path = model_dir / "weights.safetensors"
    raw_weights = dict(mx.load(str(weights_path)))
    raw_weights.pop("alignment_heads", None)
    model.update(tree_unflatten(list(raw_weights.items())))
    mx.eval(model.parameters())
    tokenizer = Tokenizer.from_file(str(model_dir / "tokenizer.json"))
    mel_filters = build_mel_filters(model.n_mels)
    return model, tokenizer, mel_filters


def _has_repetition_loop(tokens: list[int]) -> bool:
    if len(tokens) < 16:
        return False
    for n in (1, 2, 3, 4, 6):
        if len(tokens) >= n * 4:
            tail = tokens[-n:]
            if all(tokens[-n * (k + 1) : -n * k] == tail for k in range(1, 4)):
                return True
    return False


def decode_chunk(
    model: Whisper,
    tokenizer: Tokenizer,
    mel_filters: np.ndarray,
    chunk: np.ndarray,
    language: str,
) -> str:
    if chunk.size == 0 or float(np.sqrt(np.mean(chunk * chunk))) < 1e-4:
        return ""
    mel = log_mel_spectrogram(chunk, mel_filters)
    mel_mx = mx.array(mel[None, :, :], dtype=mx.float16)
    audio_features = model.encoder(mel_mx)

    lang_id = tokenizer.token_to_id(f"<|{language}|>")
    if lang_id is None:
        lang_id = tokenizer.token_to_id("<|pl|>") or 50269
    prompt = [SOT_TOKEN, lang_id, TRANSCRIBE_TOKEN, NO_TIMESTAMPS_TOKEN]

    logits, kv_cache = model.decoder(mx.array([prompt], dtype=mx.int32), audio_features)
    mx.eval(logits)

    # Check no-speech probability at the SOT position.
    sot_logits = logits[0, 0].astype(mx.float32)
    sot_probs = mx.softmax(sot_logits, axis=-1)
    no_speech_prob = float(sot_probs[NO_SPEECH_TOKEN].item())
    if no_speech_prob > 0.75:
        return ""

    # Suppress special tokens (> EOT) so decoder only emits text tokens or EOT.
    suppress = np.zeros((model.n_vocab,), dtype=np.float32)
    suppress[EOT_TOKEN + 1 :] = -1e9
    # Also suppress common Whisper blank/music markers at first token.
    suppress_mx = mx.array(suppress)

    generated: list[int] = []
    next_logits = logits[0, -1].astype(mx.float32) + suppress_mx
    for _ in range(224):
        tok = int(mx.argmax(next_logits).item())
        if tok == EOT_TOKEN:
            break
        generated.append(tok)
        if _has_repetition_loop(generated):
            generated = generated[:-4]
            break
        step_logits, kv_cache = model.decoder(
            mx.array([[tok]], dtype=mx.int32),
            audio_features,
            kv_cache=kv_cache,
        )
        next_logits = step_logits[0, -1].astype(mx.float32) + suppress_mx
        mx.eval(next_logits)

    text = tokenizer.decode(generated, skip_special_tokens=True)
    return text.strip()


def transcribe_wav(
    model: Whisper,
    tokenizer: Tokenizer,
    mel_filters: np.ndarray,
    wav_path: str,
    language: str,
) -> str:
    audio = read_wav_16k(wav_path)
    if audio.size == 0:
        return ""
    parts: list[str] = []
    pos = 0
    while pos < audio.shape[0]:
        chunk = audio[pos : pos + N_SAMPLES]
        pos += N_SAMPLES
        seg = decode_chunk(model, tokenizer, mel_filters, chunk, language)
        if seg:
            parts.append(seg)
    mx.clear_cache()
    return " ".join(parts).strip()


def main() -> int:
    if len(sys.argv) < 2:
        sys.stderr.write("Usage: whisper_mlx.py <model_dir>\n")
        return 2
    model_dir = Path(sys.argv[1])
    model, tokenizer, mel_filters = load_whisper(model_dir)
    sys.stdout.write(json.dumps({"ready": True, "device": str(mx.default_device())}) + "\n")
    sys.stdout.flush()

    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except json.JSONDecodeError as exc:
            sys.stdout.write(json.dumps({"ok": False, "error": str(exc)}) + "\n")
            sys.stdout.flush()
            continue
        if req.get("cmd") == "quit":
            break
        try:
            wav_path = str(req["wav"])
            language = str(req.get("language") or "pl")
            text = transcribe_wav(model, tokenizer, mel_filters, wav_path, language)
            sys.stdout.write(json.dumps({"ok": True, "text": text}, ensure_ascii=False) + "\n")
        except Exception as exc:
            sys.stdout.write(json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=False) + "\n")
        sys.stdout.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
