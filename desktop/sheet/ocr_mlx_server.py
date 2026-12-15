"""Pure-MLX GLM-OCR OpenAI-compatible HTTP server for Notatnik (runs under `mlx-omarchy`).

Serves the same `/health` and `/v1/chat/completions` endpoints as `llama-server` so
`ocr_engine.py` can use Apple Silicon GPU acceleration seamlessly with zero extra packages.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import math
from pathlib import Path
import struct
import sys
import threading
import zlib

import mlx.core as mx
import mlx.nn as nn
from mlx.utils import tree_unflatten
import numpy as np
from tokenizers import Tokenizer

CLIP_MEAN = np.array([0.48145466, 0.4578275, 0.40821073], dtype=np.float32)
CLIP_STD = np.array([0.26862954, 0.26130258, 0.27577711], dtype=np.float32)


# ---------------------------------------------------------------------------
# Pure-Python + NumPy PNG decoder & bicubic resizer (no PIL / scipy required)
# ---------------------------------------------------------------------------


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def _unfilter_scanlines(raw: bytes, height: int, width: int, bpp: int) -> np.ndarray:
    stride = width * bpp
    expected = height * (stride + 1)
    if len(raw) < expected:
        raise ValueError(f"Truncated PNG image data ({len(raw)} < {expected})")
    out = np.zeros((height, stride), dtype=np.uint8)
    pos = 0
    for y in range(height):
        flt = raw[pos]
        pos += 1
        row = np.frombuffer(raw, dtype=np.uint8, count=stride, offset=pos).astype(np.int32)
        pos += stride
        prev = out[y - 1].astype(np.int32) if y > 0 else np.zeros(stride, dtype=np.int32)
        if flt == 0:
            cur = row
        elif flt == 1:
            cur = row.copy()
            for x in range(bpp, stride):
                cur[x] = (cur[x] + cur[x - bpp]) & 0xFF
        elif flt == 2:
            cur = (row + prev) & 0xFF
        elif flt == 3:
            cur = row.copy()
            for x in range(stride):
                left = int(cur[x - bpp]) if x >= bpp else 0
                cur[x] = (cur[x] + ((left + int(prev[x])) >> 1)) & 0xFF
        elif flt == 4:
            cur = row.copy()
            for x in range(stride):
                a = int(cur[x - bpp]) if x >= bpp else 0
                b = int(prev[x])
                c = int(prev[x - bpp]) if x >= bpp else 0
                cur[x] = (cur[x] + _paeth(a, b, c)) & 0xFF
        else:
            raise ValueError(f"Unsupported PNG filter type: {flt}")
        out[y] = cur.astype(np.uint8)
    return out


def decode_png_rgb(data: bytes) -> np.ndarray:
    """Decode an 8-bit PNG into an (H, W, 3) uint8 RGB array (compositing alpha over white)."""
    if len(data) < 24 or data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("Invalid PNG header")
    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    palette = None
    idat = bytearray()
    while pos + 8 <= len(data):
        length, ctype = struct.unpack(">I4s", data[pos : pos + 8])
        pos += 8
        chunk = data[pos : pos + length]
        pos += length + 4  # skip CRC
        if ctype == b"IHDR":
            width, height, bit_depth, color_type, _comp, _flt, interlace = struct.unpack(">IIBBBBB", chunk)
        elif ctype == b"PLTE":
            palette = np.frombuffer(chunk, dtype=np.uint8).reshape(-1, 3)
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    if bit_depth != 8 or interlace != 0:
        raise ValueError(f"Unsupported PNG format (depth={bit_depth}, interlace={interlace})")
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(color_type)
    if channels is None:
        raise ValueError(f"Unsupported PNG color type: {color_type}")
    raw = zlib.decompress(bytes(idat))
    grid = _unfilter_scanlines(raw, height, width, channels).reshape(height, width, channels)
    if color_type == 2:
        return grid
    if color_type == 6:
        alpha = grid[:, :, 3:4].astype(np.float32) / 255.0
        rgb = grid[:, :, :3].astype(np.float32) * alpha + 255.0 * (1.0 - alpha)
        return np.clip(np.round(rgb), 0, 255).astype(np.uint8)
    if color_type == 0:
        return np.repeat(grid, 3, axis=2)
    if color_type == 4:
        alpha = grid[:, :, 1:2].astype(np.float32) / 255.0
        gray = grid[:, :, 0:1].astype(np.float32) * alpha + 255.0 * (1.0 - alpha)
        return np.repeat(np.clip(np.round(gray), 0, 255).astype(np.uint8), 3, axis=2)
    if color_type == 3 and palette is not None:
        return palette[grid[:, :, 0]]
    raise ValueError("Could not decode PNG color channels")


def _cubic_weights(t: np.ndarray, a: float = -0.5) -> np.ndarray:
    x = np.abs(t)
    w = np.zeros_like(x, dtype=np.float32)
    m1 = x < 1.0
    m2 = (x >= 1.0) & (x < 2.0)
    x1 = x[m1]
    w[m1] = (a + 2.0) * (x1 ** 3) - (a + 3.0) * (x1 ** 2) + 1.0
    x2 = x[m2]
    w[m2] = a * (x2 ** 3) - 5.0 * a * (x2 ** 2) + 8.0 * a * x2 - 4.0 * a
    return w


def resize_bicubic(img: np.ndarray, out_h: int, out_w: int) -> np.ndarray:
    """Separable Catmull-Rom bicubic resize for (H, W, 3) float32 image."""
    in_h, in_w, ch = img.shape
    if in_h == out_h and in_w == out_w:
        return img

    def _axis_resize(arr: np.ndarray, src_n: int, dst_n: int) -> np.ndarray:
        scale = src_n / float(dst_n)
        coords = (np.arange(dst_n, dtype=np.float32) + 0.5) * scale - 0.5
        base = np.floor(coords).astype(np.int32)
        offsets = np.array([-1, 0, 1, 2], dtype=np.int32)
        idx = np.clip(base[:, None] + offsets[None, :], 0, src_n - 1)
        weights = _cubic_weights(coords[:, None] - (base[:, None] + offsets[None, :]))
        weights /= np.maximum(weights.sum(axis=1, keepdims=True), 1e-6)
        return np.einsum("dkc,dk->dc", arr[idx], weights)

    # Resize rows (width) then columns (height)
    tmp = np.empty((in_h, out_w, ch), dtype=np.float32)
    for y in range(in_h):
        tmp[y] = _axis_resize(img[y], in_w, out_w)
    res = np.empty((out_h, out_w, ch), dtype=np.float32)
    for x in range(out_w):
        res[:, x] = _axis_resize(tmp[:, x], in_h, out_h)
    return np.clip(res, 0.0, 255.0)


def smart_resize(
    height: int,
    width: int,
    temporal_factor: int = 2,
    factor: int = 28,
    min_pixels: int = 12544,
    max_pixels: int = 14 * 14 * 2 * 2 * 2 * 1024,
) -> tuple[int, int]:
    """Match Glm46VImageProcessor smart_resize (capped safely for 8 GB unified memory)."""
    if height < factor or width < factor:
        scale = max(factor / max(1, height), factor / max(1, width))
        height = max(factor, int(height * scale))
        width = max(factor, int(width * scale))
    h_bar = max(factor, round(height / factor) * factor)
    w_bar = max(factor, round(width / factor) * factor)
    t_bar = temporal_factor
    if t_bar * h_bar * w_bar > max_pixels:
        beta = math.sqrt((temporal_factor * height * width) / max_pixels)
        h_bar = max(factor, math.floor(height / beta / factor) * factor)
        w_bar = max(factor, math.floor(width / beta / factor) * factor)
    elif t_bar * h_bar * w_bar < min_pixels:
        beta = math.sqrt(min_pixels / max(1, temporal_factor * height * width))
        h_bar = max(factor, math.ceil(height * beta / factor) * factor)
        w_bar = max(factor, math.ceil(width * beta / factor) * factor)
    return int(h_bar), int(w_bar)


def preprocess_image_rgb(
    rgb: np.ndarray,
    patch_size: int = 14,
    temporal_patch_size: int = 2,
    merge_size: int = 2,
    min_pixels: int = 12544,
    max_pixels: int = 14 * 14 * 2 * 2 * 2 * 1024,
) -> tuple[np.ndarray, tuple[int, int, int]]:
    """Return patches `(N, temporal_patch_size, patch_size, patch_size, 3)` and `(1, grid_h, grid_w)`."""
    h, w, _ = rgb.shape
    rh, rw = smart_resize(
        h,
        w,
        temporal_factor=temporal_patch_size,
        factor=patch_size * merge_size,
        min_pixels=min_pixels,
        max_pixels=max_pixels,
    )
    img = resize_bicubic(rgb.astype(np.float32), rh, rw)
    img = (img / 255.0 - CLIP_MEAN[None, None, :]) / CLIP_STD[None, None, :]  # (H, W, 3)

    grid_h = rh // patch_size
    grid_w = rw // patch_size
    patches = img.reshape(
        grid_h // merge_size,
        merge_size,
        patch_size,
        grid_w // merge_size,
        merge_size,
        patch_size,
        3,
    )
    # Block-major order matching Glm46VImageProcessor: (gh//m, gw//m, m, m, ph, pw, C)
    patches = np.transpose(patches, (0, 3, 1, 4, 2, 5, 6))
    patches = patches.reshape(grid_h * grid_w, 1, patch_size, patch_size, 3)
    patches = np.repeat(patches, temporal_patch_size, axis=1)  # (N, T=2, 14, 14, 3)
    return patches.astype(np.float32), (1, grid_h, grid_w)


# ---------------------------------------------------------------------------
# Pure-MLX GLM-OCR Vision + M-RoPE + Text Decoder
# ---------------------------------------------------------------------------


def _rotate_half_vision(x: mx.array) -> mx.array:
    half = x.shape[-1] // 2
    return mx.concatenate([-x[..., half:], x[..., :half]], axis=-1)


def _apply_vision_rope(q: mx.array, k: mx.array, cos: mx.array, sin: mx.array):
    # q, k: (seq, heads, head_dim); cos, sin: (seq, head_dim)
    orig_dtype = q.dtype
    qf, kf = q.astype(mx.float32), k.astype(mx.float32)
    c = cos[:, None, :].astype(mx.float32)
    s = sin[:, None, :].astype(mx.float32)
    qe = (qf * c + _rotate_half_vision(qf) * s).astype(orig_dtype)
    ke = (kf * c + _rotate_half_vision(kf) * s).astype(orig_dtype)
    return qe, ke


def _rotate_half_interleaved(x: mx.array) -> mx.array:
    x1 = x[..., 0::2]
    x2 = x[..., 1::2]
    stacked = mx.stack([-x2, x1], axis=-1)
    return stacked.reshape(*x.shape[:-1], x.shape[-1])


def _apply_mrope(q: mx.array, k: mx.array, cos: mx.array, sin: mx.array):
    # q, k: (B, H, L, D); cos, sin: (B, L, D)
    c = cos[:, None, :, :]
    s = sin[:, None, :, :]
    half = c.shape[-1] // 2
    c = mx.repeat(c[..., :half], 2, axis=-1)
    s = mx.repeat(s[..., :half], 2, axis=-1)
    qe = (q * c) + (_rotate_half_interleaved(q) * s)
    ke = (k * c) + (_rotate_half_interleaved(k) * s)
    return qe.astype(q.dtype), ke.astype(k.dtype)


class VisionPatchEmbed(nn.Module):
    def __init__(self, vcfg: dict):
        super().__init__()
        ps = int(vcfg.get("patch_size", 14))
        tps = int(vcfg.get("temporal_patch_size", 2))
        in_ch = int(vcfg.get("in_channels", 3))
        dim = int(vcfg.get("hidden_size", 1024))
        self.proj = nn.Conv3d(in_ch, dim, kernel_size=(tps, ps, ps), stride=(tps, ps, ps), bias=True)

    def __call__(self, x: mx.array) -> mx.array:
        # x: (N, T=2, 14, 14, 3)
        return self.proj(x).reshape(x.shape[0], -1)


class VisionAttention(nn.Module):
    def __init__(self, vcfg: dict):
        super().__init__()
        dim = int(vcfg["hidden_size"])
        self.num_heads = int(vcfg["num_heads"])
        self.head_dim = dim // self.num_heads
        self.scale = self.head_dim ** -0.5
        bias = bool(vcfg.get("attention_bias", True))
        eps = float(vcfg.get("rms_norm_eps", 1e-5))
        self.qkv = nn.Linear(dim, dim * 3, bias=bias)
        self.proj = nn.Linear(dim, dim, bias=bias)
        self.q_norm = nn.RMSNorm(self.head_dim, eps=eps)
        self.k_norm = nn.RMSNorm(self.head_dim, eps=eps)

    def __call__(self, x: mx.array, cos: mx.array, sin: mx.array) -> mx.array:
        seq_len, dim = x.shape
        qkv = self.qkv(x).reshape(seq_len, 3, self.num_heads, self.head_dim)
        q, k, v = qkv[:, 0], qkv[:, 1], qkv[:, 2]
        q = self.q_norm(q)
        k = self.k_norm(k)
        q, k = _apply_vision_rope(q, k, cos, sin)
        q = q.transpose(1, 0, 2)[None, ...]
        k = k.transpose(1, 0, 2)[None, ...]
        v = v.transpose(1, 0, 2)[None, ...]
        out = mx.fast.scaled_dot_product_attention(q, k, v, scale=self.scale)
        out = out[0].transpose(1, 0, 2).reshape(seq_len, dim)
        return self.proj(out)


class VisionMLP(nn.Module):
    def __init__(self, vcfg: dict):
        super().__init__()
        dim = int(vcfg["hidden_size"])
        inter = int(vcfg["intermediate_size"])
        bias = bool(vcfg.get("attention_bias", True))
        self.gate_proj = nn.Linear(dim, inter, bias=bias)
        self.up_proj = nn.Linear(dim, inter, bias=bias)
        self.down_proj = nn.Linear(inter, dim, bias=bias)

    def __call__(self, x: mx.array) -> mx.array:
        return self.down_proj(nn.silu(self.gate_proj(x)) * self.up_proj(x))


class VisionBlock(nn.Module):
    def __init__(self, vcfg: dict):
        super().__init__()
        dim = int(vcfg["hidden_size"])
        eps = float(vcfg.get("rms_norm_eps", 1e-5))
        self.norm1 = nn.RMSNorm(dim, eps=eps)
        self.norm2 = nn.RMSNorm(dim, eps=eps)
        self.attn = VisionAttention(vcfg)
        self.mlp = VisionMLP(vcfg)

    def __call__(self, x: mx.array, cos: mx.array, sin: mx.array) -> mx.array:
        x = x + self.attn(self.norm1(x), cos, sin)
        x = x + self.mlp(self.norm2(x))
        return x


class VisionPatchMerger(nn.Module):
    def __init__(self, dim: int, context_dim: int):
        super().__init__()
        self.proj = nn.Linear(dim, dim, bias=False)
        self.post_projection_norm = nn.LayerNorm(dim)
        self.gate_proj = nn.Linear(dim, context_dim, bias=False)
        self.up_proj = nn.Linear(dim, context_dim, bias=False)
        self.down_proj = nn.Linear(context_dim, dim, bias=False)

    def __call__(self, x: mx.array) -> mx.array:
        x = nn.gelu(self.post_projection_norm(self.proj(x)))
        return self.down_proj(nn.silu(self.gate_proj(x)) * self.up_proj(x))


class VisionTower(nn.Module):
    def __init__(self, vcfg: dict):
        super().__init__()
        self.hidden_size = int(vcfg["hidden_size"])
        self.out_hidden_size = int(vcfg["out_hidden_size"])
        self.spatial_merge_size = int(vcfg.get("spatial_merge_size", 2))
        head_dim = self.hidden_size // int(vcfg["num_heads"])
        self._rot_dim = head_dim // 2
        self._inv_freq = 1.0 / (10000.0 ** (np.arange(0, self._rot_dim, 2, dtype=np.float32) / self._rot_dim))

        self.patch_embed = VisionPatchEmbed(vcfg)
        self.blocks = [VisionBlock(vcfg) for _ in range(int(vcfg["depth"]))]
        self.post_layernorm = nn.RMSNorm(self.hidden_size, eps=float(vcfg.get("rms_norm_eps", 1e-5)))
        self.downsample = nn.Conv2d(
            self.hidden_size,
            self.out_hidden_size,
            kernel_size=self.spatial_merge_size,
            stride=self.spatial_merge_size,
            bias=True,
        )
        in_ch = int(vcfg.get("in_channels", 3))
        self.merger = VisionPatchMerger(self.out_hidden_size, self.out_hidden_size * in_ch)

    def _rot_pos_emb(self, grid_thw: tuple[int, int, int]) -> tuple[mx.array, mx.array]:
        t, h, w = grid_thw
        m = self.spatial_merge_size
        hpos, wpos = np.meshgrid(np.arange(h, dtype=np.int32), np.arange(w, dtype=np.int32), indexing="ij")
        shape = (h // m, m, w // m, m)
        hpos = hpos.reshape(shape).transpose(0, 2, 1, 3).reshape(-1)
        wpos = wpos.reshape(shape).transpose(0, 2, 1, 3).reshape(-1)
        pos_ids = np.stack([hpos, wpos], axis=-1)
        if t > 1:
            pos_ids = np.tile(pos_ids, (t, 1))
        freqs = (pos_ids[:, :, None].astype(np.float32) * self._inv_freq[None, None, :]).reshape(pos_ids.shape[0], -1)
        emb = np.concatenate([freqs, freqs], axis=-1)
        return mx.array(np.cos(emb), dtype=mx.float32), mx.array(np.sin(emb), dtype=mx.float32)

    def __call__(self, patches: mx.array, grid_thw: tuple[int, int, int]) -> mx.array:
        x = self.patch_embed(patches)
        cos, sin = self._rot_pos_emb(grid_thw)
        for blk in self.blocks:
            x = blk(x, cos, sin)
        x = self.post_layernorm(x)
        m = self.spatial_merge_size
        x = x.reshape(-1, m, m, self.hidden_size)
        x = self.downsample(x).reshape(-1, self.out_hidden_size)
        return self.merger(x)


class TextAttention(nn.Module):
    def __init__(self, tcfg: dict):
        super().__init__()
        dim = int(tcfg["hidden_size"])
        self.num_heads = int(tcfg["num_attention_heads"])
        self.num_kv_heads = int(tcfg["num_key_value_heads"])
        self.head_dim = int(tcfg.get("head_dim", dim // self.num_heads))
        self.scale = self.head_dim ** -0.5
        bias = bool(tcfg.get("attention_bias", False))
        self.q_proj = nn.Linear(dim, self.num_heads * self.head_dim, bias=bias)
        self.k_proj = nn.Linear(dim, self.num_kv_heads * self.head_dim, bias=bias)
        self.v_proj = nn.Linear(dim, self.num_kv_heads * self.head_dim, bias=bias)
        self.o_proj = nn.Linear(self.num_heads * self.head_dim, dim, bias=bias)

    def __call__(self, x: mx.array, cos: mx.array, sin: mx.array, mask=None, kv_cache=None):
        bsz, seq_len, _ = x.shape
        q = self.q_proj(x).reshape(bsz, seq_len, self.num_heads, self.head_dim).transpose(0, 2, 1, 3)
        k = self.k_proj(x).reshape(bsz, seq_len, self.num_kv_heads, self.head_dim).transpose(0, 2, 1, 3)
        v = self.v_proj(x).reshape(bsz, seq_len, self.num_kv_heads, self.head_dim).transpose(0, 2, 1, 3)
        q, k = _apply_mrope(q, k, cos, sin)
        if kv_cache is not None:
            k = mx.concatenate([kv_cache[0], k], axis=2)
            v = mx.concatenate([kv_cache[1], v], axis=2)
        out = mx.fast.scaled_dot_product_attention(q, k, v, scale=self.scale, mask=mask)
        out = out.transpose(0, 2, 1, 3).reshape(bsz, seq_len, self.num_heads * self.head_dim)
        return self.o_proj(out), (k, v)


class TextMLP(nn.Module):
    def __init__(self, tcfg: dict):
        super().__init__()
        dim = int(tcfg["hidden_size"])
        inter = int(tcfg["intermediate_size"])
        self.gate_up_proj = nn.Linear(dim, 2 * inter, bias=False)
        self.down_proj = nn.Linear(inter, dim, bias=False)

    def __call__(self, x: mx.array) -> mx.array:
        gu = self.gate_up_proj(x)
        gate, up = mx.split(gu, 2, axis=-1)
        return self.down_proj(nn.silu(gate) * up)


class TextDecoderLayer(nn.Module):
    def __init__(self, tcfg: dict):
        super().__init__()
        dim = int(tcfg["hidden_size"])
        eps = float(tcfg.get("rms_norm_eps", 1e-5))
        self.self_attn = TextAttention(tcfg)
        self.mlp = TextMLP(tcfg)
        self.input_layernorm = nn.RMSNorm(dim, eps=eps)
        self.post_self_attn_layernorm = nn.RMSNorm(dim, eps=eps)
        self.post_attention_layernorm = nn.RMSNorm(dim, eps=eps)
        self.post_mlp_layernorm = nn.RMSNorm(dim, eps=eps)

    def __call__(self, x: mx.array, cos: mx.array, sin: mx.array, mask=None, kv_cache=None):
        h, kv_cache = self.self_attn(self.input_layernorm(x), cos, sin, mask=mask, kv_cache=kv_cache)
        x = x + self.post_self_attn_layernorm(h)
        h = self.mlp(self.post_attention_layernorm(x))
        x = x + self.post_mlp_layernorm(h)
        return x, kv_cache


class TextInnerModel(nn.Module):
    def __init__(self, tcfg: dict):
        super().__init__()
        self.embed_tokens = nn.Embedding(int(tcfg["vocab_size"]), int(tcfg["hidden_size"]))
        self.layers = [TextDecoderLayer(tcfg) for _ in range(int(tcfg["num_hidden_layers"]))]
        self.norm = nn.RMSNorm(int(tcfg["hidden_size"]), eps=float(tcfg.get("rms_norm_eps", 1e-5)))


class LanguageModel(nn.Module):
    def __init__(self, tcfg: dict):
        super().__init__()
        self.model = TextInnerModel(tcfg)
        self.lm_head = nn.Linear(int(tcfg["hidden_size"]), int(tcfg["vocab_size"]), bias=False)
        rope = tcfg.get("rope_parameters") or {}
        base = float(rope.get("rope_theta", 10000.0))
        partial = float(rope.get("partial_rotary_factor", 1.0))
        head_dim = int(tcfg.get("head_dim", int(tcfg["hidden_size"]) // int(tcfg["num_attention_heads"])))
        dim = int(head_dim * partial)
        self._inv_freq = 1.0 / (base ** (np.arange(0, dim, 2, dtype=np.float32) / dim))
        self._mrope_section = list(rope.get("mrope_section", [16, 24, 24]))

    def _mrope_cos_sin(self, position_ids: np.ndarray, dtype) -> tuple[mx.array, mx.array]:
        # position_ids: (3, 1, L)
        freqs = np.einsum("f,dbl->dblf", self._inv_freq, position_ids.astype(np.float32))
        splits = []
        offset = 0
        for i, sec in enumerate(self._mrope_section):
            splits.append(freqs[i % 3, :, :, offset : offset + sec])
            offset += sec
        merged = np.concatenate(splits, axis=-1)  # (1, L, dim/2)
        emb = np.concatenate([merged, merged], axis=-1)  # (1, L, dim)
        return mx.array(np.cos(emb), dtype=dtype), mx.array(np.sin(emb), dtype=dtype)

    def forward_embeds(self, embeds: mx.array, position_ids: np.ndarray, kv_cache=None):
        cos, sin = self._mrope_cos_sin(position_ids, embeds.dtype)
        seq_len = embeds.shape[1]
        mask = "causal" if seq_len > 1 else None
        if kv_cache is None:
            kv_cache = [None] * len(self.model.layers)
        h = embeds
        for i, layer in enumerate(self.model.layers):
            h, kv_cache[i] = layer(h, cos, sin, mask=mask, kv_cache=kv_cache[i])
        h = self.model.norm(h)
        logits = self.lm_head(h[:, -1:, :])
        return logits, kv_cache


class GlmOcrModel(nn.Module):
    def __init__(self, cfg: dict):
        super().__init__()
        self.cfg = cfg
        self.image_token_id = int(cfg.get("image_token_id", 59280))
        self.image_start_token_id = int(cfg.get("image_start_token_id", 59256))
        self.image_end_token_id = int(cfg.get("image_end_token_id", 59257))
        eos = cfg.get("eos_token_id", [59246, 59253])
        self.eos_token_ids = set(eos if isinstance(eos, list) else [eos])
        self.spatial_merge_size = int(cfg["vision_config"].get("spatial_merge_size", 2))
        self.vision_tower = VisionTower(cfg["vision_config"])
        self.language_model = LanguageModel(cfg["text_config"])


def compute_mrope_positions(
    input_ids: list[int],
    image_token_id: int,
    grid_thw: tuple[int, int, int],
    spatial_merge_size: int,
) -> tuple[np.ndarray, int]:
    """Compute (3, 1, L) M-RoPE position_ids and next decode position."""
    seq_len = len(input_ids)
    pos = np.zeros((3, 1, seq_len), dtype=np.int32)
    cur_pos = 0
    i = 0
    llm_t = grid_thw[0]
    llm_h = grid_thw[1] // spatial_merge_size
    llm_w = grid_thw[2] // spatial_merge_size
    while i < seq_len:
        if input_ids[i] != image_token_id:
            j = i
            while j < seq_len and input_ids[j] != image_token_id:
                j += 1
            rng = np.arange(j - i, dtype=np.int32) + cur_pos
            pos[:, 0, i:j] = rng[None, :]
            cur_pos += j - i
            i = j
        else:
            j = i
            while j < seq_len and input_ids[j] == image_token_id:
                j += 1
            n_img = j - i
            t_grid, h_grid, w_grid = np.meshgrid(
                np.arange(llm_t, dtype=np.int32) + cur_pos,
                np.arange(llm_h, dtype=np.int32) + cur_pos,
                np.arange(llm_w, dtype=np.int32) + cur_pos,
                indexing="ij",
            )
            vis = np.stack([t_grid, h_grid, w_grid], axis=0).reshape(3, -1)[:, :n_img]
            pos[:, 0, i:j] = vis
            cur_pos += max(llm_h, llm_w)
            i = j
    next_pos = int(pos.max()) + 1
    return pos, next_pos


def load_glm_ocr(model_dir: Path) -> tuple[GlmOcrModel, Tokenizer]:
    cfg = json.loads((model_dir / "config.json").read_text(encoding="utf-8"))
    model = GlmOcrModel(cfg)
    quant = cfg.get("quantization") or cfg.get("quantization_config")
    if isinstance(quant, dict):
        nn.quantize(
            model.language_model,
            group_size=int(quant.get("group_size", 64)),
            bits=int(quant.get("bits", 4)),
        )
    weight_files = sorted(model_dir.glob("*.safetensors"))
    if not weight_files:
        raise FileNotFoundError(f"No safetensors weights found in {model_dir}")
    weights = {}
    for wf in weight_files:
        weights.update(mx.load(str(wf)))
    # Filter out MTP layer 16 if present in a checkpoint
    num_layers = int(cfg["text_config"]["num_hidden_layers"])
    extra_prefix = f"language_model.model.layers.{num_layers}."
    weights = {k: v for k, v in weights.items() if not k.startswith(extra_prefix)}
    model.update(tree_unflatten(list(weights.items())))
    mx.eval(model.parameters())
    tokenizer = Tokenizer.from_file(str(model_dir / "tokenizer.json"))
    return model, tokenizer


class LoraLinear(nn.Module):
    def __init__(self, base, a, b):
        super().__init__()
        self.base = base
        self.a = a
        self.b = b

    def __call__(self, x):
        original = self.base(x)
        delta = ((x.astype(mx.float32) @ self.a.T) @ self.b.T) * 2.0  # alpha 16 / rank 8
        return original + delta.astype(original.dtype)


def apply_polish_lora(model, path):
    tensors = mx.load(str(path))
    hidden_size = int(model.cfg["text_config"]["hidden_size"])
    for index, layer in enumerate(model.language_model.model.layers):
        attention = layer.self_attn
        for projection in ("q_proj", "k_proj", "v_proj", "o_proj"):
            key = f"base_model.model.model.language_model.layers.{index}.self_attn.{projection}"
            a = tensors.pop(f"{key}.lora_A.weight")
            b = tensors.pop(f"{key}.lora_B.weight")
            base = getattr(attention, projection)
            input_size = attention.num_heads * attention.head_dim if projection == "o_proj" else hidden_size
            if a.shape != (8, input_size) or b.shape != (base.weight.shape[0], 8):
                raise ValueError(f"Niezgodny adapter GLM-OCR: {projection}, warstwa {index}")
            setattr(attention, projection, LoraLinear(base, a, b))
    if tensors:
        raise ValueError("Adapter GLM-OCR zawiera nieużyte wagi.")
    mx.eval(model.parameters())


class GlmOcrEngine:
    def __init__(self, model_dir: Path, adapter: Path | None = None):
        self.model, self.tokenizer = load_glm_ocr(model_dir)
        if adapter is not None:
            apply_polish_lora(self.model, adapter)
        self._lock = threading.Lock()
        self._cached_img_key: str | None = None
        self._cached_img_feats: mx.array | None = None
        self._cached_grid: tuple[int, int, int] | None = None

        # Precompute fixed prompt prefix/suffix IDs from tokenizer
        def tok(s: str) -> int:
            tid = self.tokenizer.token_to_id(s)
            if tid is None:
                raise RuntimeError(f"Missing special token {s} in GLM-OCR tokenizer")
            return int(tid)

        self._gmask = tok("[gMASK]")
        self._sop = tok("<sop>")
        self._user = tok("<|user|>")
        self._assistant = tok("<|assistant|>")
        self._img_start = self.model.image_start_token_id
        self._img_tok = self.model.image_token_id
        self._img_end = self.model.image_end_token_id
        self._nl_ids = self.tokenizer.encode("\n", add_special_tokens=False).ids

    def _encode_image(self, png_bytes: bytes) -> tuple[mx.array, tuple[int, int, int]]:
        digest = hashlib.sha256(png_bytes).hexdigest()
        if digest == self._cached_img_key and self._cached_img_feats is not None and self._cached_grid is not None:
            return self._cached_img_feats, self._cached_grid
        rgb = decode_png_rgb(png_bytes)
        vcfg = self.model.cfg["vision_config"]
        patches, grid_thw = preprocess_image_rgb(
            rgb,
            patch_size=int(vcfg.get("patch_size", 14)),
            temporal_patch_size=int(vcfg.get("temporal_patch_size", 2)),
            merge_size=int(vcfg.get("spatial_merge_size", 2)),
        )
        feats = self.model.vision_tower(mx.array(patches, dtype=mx.bfloat16), grid_thw)
        mx.eval(feats)
        self._cached_img_key = digest
        self._cached_img_feats = feats
        self._cached_grid = grid_thw
        return feats, grid_thw

    def recognize(self, prompt_text: str, png_bytes: bytes, max_tokens: int = 256) -> str:
        with self._lock:
            img_feats, grid_thw = self._encode_image(png_bytes)
            n_img = int(img_feats.shape[0])
            prompt_ids = self.tokenizer.encode(prompt_text, add_special_tokens=False).ids

            input_ids = (
                [self._gmask, self._sop, self._user]
                + self._nl_ids
                + [self._img_start]
                + [self._img_tok] * n_img
                + [self._img_end]
                + list(prompt_ids)
                + [self._assistant]
                + self._nl_ids
            )
            img_offset = 3 + len(self._nl_ids) + 1  # right after <|begin_of_image|>

            ids_mx = mx.array([input_ids], dtype=mx.int32)
            embeds = self.model.language_model.model.embed_tokens(ids_mx)
            # Splice vision features directly into image placeholder positions
            prefix = embeds[:, :img_offset, :]
            suffix = embeds[:, img_offset + n_img :, :]
            embeds = mx.concatenate([prefix, img_feats[None, :, :].astype(embeds.dtype), suffix], axis=1)

            pos_ids, next_pos = compute_mrope_positions(
                input_ids,
                self._img_tok,
                grid_thw,
                self.model.spatial_merge_size,
            )
            logits, kv_cache = self.model.language_model.forward_embeds(embeds, pos_ids)
            mx.eval(logits)

            generated: list[int] = []
            cur_pos = next_pos
            for _ in range(max_tokens):
                tok = int(mx.argmax(logits[0, -1]).item())
                if tok in self.model.eos_token_ids:
                    break
                generated.append(tok)
                if len(generated) >= 24 and generated[-8:] == generated[-16:-8] == generated[-24:-16]:
                    generated = generated[:-8]
                    break
                step_emb = self.model.language_model.model.embed_tokens(mx.array([[tok]], dtype=mx.int32))
                step_pos = np.full((3, 1, 1), cur_pos, dtype=np.int32)
                cur_pos += 1
                logits, kv_cache = self.model.language_model.forward_embeds(step_emb, step_pos, kv_cache=kv_cache)
                mx.eval(logits)

            mx.clear_cache()
            return self.tokenizer.decode(generated, skip_special_tokens=True).strip()


def _extract_prompt_and_image(messages: list[dict]) -> tuple[str, bytes]:
    prompt_parts: list[str] = []
    image_bytes: bytes | None = None
    for msg in messages:
        content = msg.get("content")
        if isinstance(content, str):
            prompt_parts.append(content)
        elif isinstance(content, list):
            for part in content:
                if not isinstance(part, dict):
                    continue
                ptype = part.get("type")
                if ptype == "text" and isinstance(part.get("text"), str):
                    prompt_parts.append(part["text"])
                elif ptype == "image_url":
                    url = (part.get("image_url") or {}).get("url") or ""
                    if "," in url:
                        b64 = url.split(",", 1)[1]
                        image_bytes = base64.b64decode(b64)
    if image_bytes is None:
        raise ValueError("Missing image_url data URI in chat/completions request")
    return ("\n".join(prompt_parts).strip() or "Text Recognition:"), image_bytes


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--lora", type=Path)
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, required=True)
    args = parser.parse_args()

    engine = GlmOcrEngine(Path(args.model), args.lora)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *a):
            sys.stderr.write((fmt % a) + "\n")
            sys.stderr.flush()

        def _send_json(self, code: int, obj: dict):
            body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/health":
                self._send_json(200, {"status": "ok", "backend": "mlx", "device": str(mx.default_device())})
                return
            self._send_json(404, {"error": "not found"})

        def do_POST(self):
            if self.path != "/v1/chat/completions":
                self._send_json(404, {"error": "not found"})
                return
            try:
                length = int(self.headers.get("Content-Length") or 0)
                payload = json.loads(self.rfile.read(length).decode("utf-8"))
                prompt_text, img_bytes = _extract_prompt_and_image(payload.get("messages") or [])
                max_tokens = int(payload.get("max_tokens") or 256)
                text = engine.recognize(prompt_text, img_bytes, max_tokens=max_tokens)
                self._send_json(
                    200,
                    {
                        "id": "glm-ocr-mlx",
                        "object": "chat.completion",
                        "model": "glm-ocr-mlx",
                        "choices": [
                            {
                                "index": 0,
                                "message": {"role": "assistant", "content": text},
                                "finish_reason": "stop",
                            }
                        ],
                    },
                )
            except Exception as exc:
                self._send_json(500, {"error": str(exc)})

    server = ThreadingHTTPServer((args.host, args.port), Handler)
    sys.stderr.write(f"GLM-OCR MLX server ready on http://{args.host}:{args.port} ({mx.default_device()})\n")
    sys.stderr.flush()
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
