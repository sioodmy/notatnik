import os
from pathlib import Path
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

import ocr_runtime as rt


def _gguf_with_arch(path, arch):
    key = b"general.architecture"
    value = arch.encode()
    blob = b"GGUF" + struct.pack("<I", 3) + struct.pack("<QQ", 0, 1)
    blob += struct.pack("<Q", len(key)) + key + struct.pack("<I", 8)
    blob += struct.pack("<Q", len(value)) + value
    path.write_bytes(blob)


class RuntimeTests(unittest.TestCase):
    def test_choose_lighter_quant_on_small_machines(self):
        present = ["GLM-OCR-Q8_0.gguf", "GLM-OCR.Q5_K_M.gguf"]
        self.assertEqual(rt.choose_installed_name(present, True), "GLM-OCR.Q5_K_M.gguf")
        self.assertEqual(rt.choose_installed_name(present, False), "GLM-OCR-Q8_0.gguf")

    def test_gguf_architecture(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "model.gguf"
            _gguf_with_arch(path, "glm4")
            self.assertEqual(rt.gguf_architecture(path), "glm4")
            path.write_bytes(b"not a model")
            self.assertEqual(rt.gguf_architecture(path), "")

    def test_server_command_stays_on_cpu(self):
        command = rt.build_server_command("llama-server", "m.gguf", "mm.gguf", 9, 4, False)
        self.assertIn("--mmproj", command)
        self.assertEqual(command[command.index("--flash-attn") + 1], "off")
        self.assertEqual(command[command.index("--fit") + 1], "off")
        self.assertIn("--no-mmproj-offload", command)
        self.assertEqual(command[command.index("-ngl") + 1], "0")
        self.assertEqual(command[command.index("-c") + 1], "2048")

    def test_glm_ocr_adapter_matches_base_rotary_layout(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "model.gguf"
            key = b"glm4.rope.dimension_count"
            for rotary in (64, 128):
                blob = b"GGUF" + struct.pack("<IQQ", 3, 0, 1)
                blob += struct.pack("<Q", len(key)) + key + struct.pack("<II", 4, rotary)
                path.write_bytes(blob)
                lora = rt.gguf_lora_path(path)
                self.assertEqual(lora.name, f"glm-ocr-pl-lora-rope{rotary}.gguf")
                command = rt.build_server_command("llama-server", path, "mm.gguf", 9, 4, False, lora)
                self.assertEqual(command[command.index("--lora") + 1], str(lora))

    def test_release_asset_for_this_platform_shape(self):
        self.assertEqual(
            rt.release_asset_name("linux", "aarch64"),
            f"llama-{rt.RELEASE}-bin-ubuntu-arm64.tar.gz",
        )
        self.assertEqual(
            rt.release_asset_name("linux", "x86_64"),
            f"llama-{rt.RELEASE}-bin-ubuntu-x64.tar.gz",
        )
        self.assertIsNone(rt.release_asset_name("linux", "riscv64"))

    def test_memory_error_is_plain_language(self):
        self.assertIn("pamięci", rt.friendly_server_error("ggml: failed to allocate buffer"))
        self.assertIn("nie rozpoznaje", rt.friendly_server_error("unknown model architecture: glmocr"))

    def test_version_gate_accepts_a_current_binary(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "llama-server"
            binary.write_text("#!/bin/sh\necho 'version: 1.1.0 (build 12774, commit test)'\n", encoding="utf-8")
            if os.name == "posix":
                binary.chmod(binary.stat().st_mode | stat.S_IEXEC)
            version = subprocess.CompletedProcess(
                [str(binary), "--version"],
                0,
                stdout=b"version: 1.1.0 (build 12774, commit test)\n",
            )
            old = os.environ.get("NOTATNIK_LLAMA_SERVER")
            os.environ["NOTATNIK_LLAMA_SERVER"] = str(binary)
            rt._usable_cache.pop(str(binary), None)
            try:
                with mock.patch.object(rt.subprocess, "run", return_value=version):
                    self.assertGreaterEqual(rt.llama_build_number(binary), rt.MIN_BUILD)
                    self.assertEqual(rt.find_llama_server(), str(binary))
            finally:
                if old is None:
                    os.environ.pop("NOTATNIK_LLAMA_SERVER", None)
                else:
                    os.environ["NOTATNIK_LLAMA_SERVER"] = old

    def test_supervised_child_survives_the_caller_thread(self):
        # PR_SET_PDEATHSIG kills a child when its creating thread exits.
        # The OCR server has to be spawned from a thread that stays alive.
        box = {}

        def caller():
            box["proc"] = rt.spawn_supervised(
                [sys.executable, "-c", "import time; time.sleep(30)"],
                subprocess.DEVNULL,
                subprocess.DEVNULL,
            )

        thread = threading.Thread(target=caller)
        thread.start()
        thread.join(timeout=5)
        proc = box["proc"]
        try:
            time.sleep(0.4)
            self.assertIsNone(proc.poll())
        finally:
            proc.kill()
            proc.wait(timeout=3)

    def test_mlx_ocr_command_and_validation(self):
        cmd = rt.build_mlx_server_command("/run/current-system/sw/bin/mlx-omarchy", "/tmp/glm", 9999)
        self.assertEqual(cmd[0], "/run/current-system/sw/bin/mlx-omarchy")
        self.assertTrue(cmd[1].endswith("ocr_mlx_server.py"))
        self.assertEqual(cmd[cmd.index("--port") + 1], "9999")
        self.assertTrue(cmd[cmd.index("--lora") + 1].endswith("glm-ocr-pl-lora.safetensors"))
        self.assertEqual(
            rt.parse_safetensors_index_files(
                '{"weight_map":{"a":"model.safetensors","bad":"../evil.safetensors"}}'
            ),
            ["model.safetensors"],
        )
        with tempfile.TemporaryDirectory() as tmp:
            self.assertFalse(rt.valid_mlx_ocr_dir(tmp))

    def test_mlx_cache_rejects_truncated_weight_and_missing_shard(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(rt, "MLX_OCR_MIN_BYTES", 1):
            root = Path(tmp)
            (root / "config.json").write_text('{"model_type":"glm_ocr"}', encoding="utf-8")
            (root / "tokenizer.json").write_text("{}", encoding="utf-8")
            header = b'{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}'
            weight = root / "model.safetensors"
            weight.write_bytes(len(header).to_bytes(8, "little") + header + bytes(3))
            self.assertFalse(rt.valid_mlx_ocr_dir(root))
            with weight.open("ab") as file:
                file.write(bytes(1))
            self.assertTrue(rt.valid_mlx_ocr_dir(root))
            (root / "model.safetensors.index.json").write_text(
                '{"weight_map":{"a":"model.safetensors","b":"missing.safetensors"}}', encoding="utf-8"
            )
            self.assertFalse(rt.valid_mlx_ocr_dir(root))

    def test_local_cache_is_used_when_present(self):
        root = Path.home() / ".cache/notatnik/models/glm-ocr"
        model_file = root / "GLM-OCR.Q5_K_M.gguf"
        if not model_file.is_file():
            self.skipTest("no cached GLM-OCR weights")
        model, _projector, ready, size_mb = rt.weights_status(root)
        self.assertTrue(ready)
        self.assertEqual(model.name, "GLM-OCR.Q5_K_M.gguf")
        self.assertGreater(size_mb, 800)


if __name__ == "__main__":
    unittest.main()
