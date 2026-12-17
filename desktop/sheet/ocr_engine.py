"""Lazy, laptop-friendly GLM-OCR. The runtime and weights are managed in-process."""

import http.client
import json
import os
import re
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request

from latex_to_math import classify_and_parse, is_unit_conversion_suffix, looks_like_math_candidate
from ocr_runtime import (
    MLX_OCR_DEFAULT_REPO,
    MLX_OCR_DOWNLOAD_MB,
    MLX_OCR_FILES,
    MMPROJ_FILENAME,
    MMPROJ_MB,
    MMPROJ_URL,
    MODEL_DOWNLOAD_MB,
    MODEL_DOWNLOAD_NAME,
    MODEL_DOWNLOAD_URL,
    build_mlx_server_command,
    build_server_command,
    can_provision,
    cores_label,
    ensure_llama_server,
    find_existing_mlx_ocr_model,
    find_mlx_omarchy,
    gguf_lora_path,
    friendly_server_error,
    matches_mlx_download,
    mlx_log_path,
    mlx_ocr_cache_dir,
    mlx_ocr_download_url,
    mlx_ocr_repo,
    mlx_ocr_server_script,
    model_cache_dir,
    parse_safetensors_index_files,
    read_log_tail,
    runtime_log_path,
    safetensors_complete,
    spawn_supervised,
    valid_mlx_ocr_dir,
    weights_status,
)
from polish_ocr import correct_polish

IDLE_STANDBY_SECONDS = 480  # 8 min idle -> unload weights cleanly to 0 MB RAM


def _detect_ram_mb():
    total = avail = 0
    if sys.platform.startswith("linux"):
        try:
            with open("/proc/meminfo", encoding="utf-8") as f:
                for line in f:
                    if line.startswith("MemTotal:"):
                        total = int(line.split()[1]) // 1024
                    elif line.startswith("MemAvailable:"):
                        avail = int(line.split()[1]) // 1024
        except OSError:
            pass
    return total, avail


def _detect_optimal_threads():
    """Pick fast P-cores on hybrid ARM/x86 laptops (e.g. 4 Firestorm cores on Apple M1)."""
    env = os.environ.get("NOTATNIK_OCR_THREADS")
    if env and env.isdigit():
        return max(1, min(16, int(env)))
    if sys.platform.startswith("linux"):
        freqs = []
        cpu_root = Path("/sys/devices/system/cpu")
        try:
            for cpu_dir in sorted(cpu_root.glob("cpu[0-9]*")):
                freq_file = cpu_dir / "cpufreq/cpuinfo_max_freq"
                if freq_file.is_file():
                    freqs.append(int(freq_file.read_text().strip()))
        except (OSError, ValueError):
            freqs = []
        if freqs:
            hi = max(freqs)
            lo = min(freqs)
            if hi > lo * 1.15:
                p_cores = sum(1 for f in freqs if f >= hi * 0.92)
                if p_cores >= 2:
                    return max(2, min(6, p_cores))
    count = os.cpu_count() or 4
    return max(2, min(6, count // 2 if count >= 4 else count))


def _process_rss_mb(pid):
    if not pid or not sys.platform.startswith("linux"):
        return 0
    try:
        with open(f"/proc/{pid}/status", encoding="utf-8") as f:
            for line in f:
                if line.startswith("VmRSS:"):
                    return round(int(line.split()[1]) / 1024)
    except (OSError, ValueError):
        pass
    return 0


def _pick_free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def _run_sandboxed_math(lines):
    """Run math_engine.py inside an isolated short-lived subprocess with CPU/RAM limits."""
    math_script = Path(__file__).resolve().parent / "math_engine.py"
    args = [sys.executable, str(math_script)]
    try:
        res = subprocess.run(
            args,
            input=json.dumps(lines, ensure_ascii=True).encode("utf-8"),
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=6,
            check=False,
        )
        if res.returncode == 0:
            parsed = json.loads(res.stdout)
            if isinstance(parsed, list):
                return parsed
    except Exception:
        pass
    return [{"error": "Błąd walidacji"} for _ in lines]


class OcrManager:
    """Thread-safe lazy lifecycle and abortable inference for the built-in GLM-OCR model."""

    def __init__(self, emit_state, emit_result):
        self._emit_state = emit_state
        self._emit_result = emit_result
        self._lock = threading.RLock()
        self._mock = os.environ.get("NOTATNIK_OCR_MOCK") == "1"

        self._enabled = False
        self._status = "off"  # off | downloading | loading | ready | standby | error
        self._progress = 0
        self._detail = ""
        self._error = ""
        self._backend = ""

        self._proc = None
        self._port = 0
        self._last_activity = 0.0
        self._download_cancel = threading.Event()
        self._active_job_id = None
        self._cancelled_jobs = set()
        self._active_conn = None
        self._shutting_down = False
        self._load_gen = 0
        pref = (os.environ.get("NOTATNIK_OCR_BACKEND") or "").strip().lower()
        self._prefer_llama = pref == "llama"
        self._mlx_disabled = self._prefer_llama
        self._force_mlx = pref == "mlx"

        self._idle_stop = threading.Event()
        self._idle_thread = threading.Thread(target=self._idle_loop, daemon=True)
        self._idle_thread.start()

    def snapshot(self):
        with self._lock:
            _model, _projector, weights_ready, size_mb = weights_status()
            mlx_ready = (
                not self._mlx_disabled
                and bool(find_mlx_omarchy())
                and find_existing_mlx_ocr_model() is not None
            )
            model_ready = self._mock or weights_ready or mlx_ready
            if not weights_ready and not mlx_ready and not self._mlx_disabled and find_mlx_omarchy():
                size_mb = MLX_OCR_DOWNLOAD_MB
            ram_mb = _process_rss_mb(self._proc.pid) if self._proc and self._proc.poll() is None else 0
            return {
                "enabled": self._enabled,
                "status": self._status,
                "progress": self._progress,
                "detail": self._detail,
                "error": self._error,
                "ramMb": ram_mb,
                "preset": "builtin",
                "presetLabel": "Wbudowany",
                "presetSizeMb": size_mb,
                "modelReady": model_ready,
                "installedPresets": ["builtin"] if model_ready else [],
                "hasBinary": self._mock or can_provision(),
                "backend": self._backend,
                "presets": [],
            }

    def _publish(self):
        if not self._shutting_down:
            self._emit_state(self.snapshot())

    def query_state(self):
        self._publish()

    def enable(self, preset=None):
        # `preset` remains so the Qt slot stays stable. The engine always uses one built-in model.
        del preset
        with self._lock:
            self._enabled = True
            self._error = ""
            self._download_cancel.clear()
            self._load_gen += 1
            gen = self._load_gen
            if self._status == "ready" and (self._mock or (self._proc and self._proc.poll() is None)):
                self._publish()
                return
            self._mlx_disabled = self._prefer_llama
            self._status = "loading"
            self._detail = "Uruchamianie modelu…"
            self._publish()
        threading.Thread(target=self._start_worker, args=(gen,), daemon=True).start()

    def disable(self):
        with self._lock:
            self._enabled = False
            self._load_gen += 1
            self._download_cancel.set()
            self._abort_active_job_locked()
            self._stop_server_locked()
            self._status = "off"
            self._progress = 0
            self._detail = ""
            self._error = ""
            self._backend = ""
        self._publish()

    def cancel(self, job_id=""):
        with self._lock:
            if job_id:
                self._cancelled_jobs.add(job_id)
                if self._active_job_id == job_id:
                    self._abort_active_job_locked()
            else:
                if self._active_job_id:
                    self._cancelled_jobs.add(self._active_job_id)
                self._abort_active_job_locked()
                if self._status == "downloading":
                    self._download_cancel.set()

    def shutdown(self):
        with self._lock:
            self._shutting_down = True
            self._enabled = False
            self._load_gen += 1
            self._download_cancel.set()
            self._idle_stop.set()
            self._abort_active_job_locked()
            self._stop_server_locked()

    def _abort_active_job_locked(self):
        conn = self._active_conn
        self._active_conn = None
        if conn is not None:
            try:
                conn.close()
            except Exception:
                pass

    def _stop_server_locked(self):
        proc = self._proc
        self._proc = None
        self._port = 0
        if proc is not None:
            try:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=2.0)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait(timeout=2.0)
            except Exception:
                pass

    def _idle_loop(self):
        while not self._idle_stop.wait(15.0):
            with self._lock:
                if (
                    self._enabled
                    and self._status == "ready"
                    and self._proc is not None
                    and self._active_job_id is None
                    and self._last_activity > 0
                    and (time.monotonic() - self._last_activity) > IDLE_STANDBY_SECONDS
                ):
                    self._stop_server_locked()
                    self._status = "standby"
                    self._detail = "Uśpiony (0 MB RAM) · wybudzi się przy pisaniu"
                    self._publish()

    def _download_file(self, url, dest, label, gen, base_pct, span_pct, expected_size=None):
        dest.parent.mkdir(parents=True, exist_ok=True)
        part = dest.with_suffix(dest.suffix + ".part")
        existing = part.stat().st_size if part.is_file() else 0
        headers = {"User-Agent": "Sputnik-GLM-OCR/1.0", "Accept-Encoding": "identity"}
        if existing > 0:
            headers["Range"] = f"bytes={existing}-"
        req = urllib.request.Request(url, headers=headers)
        try:
            resp = urllib.request.urlopen(req, timeout=30)
        except urllib.error.HTTPError as err:
            if err.code == 416 and existing:
                size = expected_size
                match = re.fullmatch(r"bytes \*/(\d+)", err.headers.get("Content-Range", ""))
                if size is None and match:
                    size = int(match[1])
                if size == existing:
                    os.replace(part, dest)
                    return True
                part.unlink(missing_ok=True)
            raise

        status = getattr(resp, "status", 200)
        if status == 206:
            match = re.fullmatch(r"bytes (\d+)-(\d+)/(\d+)", resp.headers.get("Content-Range", ""))
            if not match or int(match[1]) != existing:
                resp.close()
                raise RuntimeError("Serwer zwrócił nieprawidłowy zakres pobierania.")
            total = int(match[3])
            mode = "ab"
            done = existing
        else:
            total = int(resp.headers.get("Content-Length") or 0)
            mode = "wb"
            done = 0

        if expected_size is not None and total not in (0, expected_size):
            resp.close()
            raise RuntimeError("Rozmiar pliku na serwerze nie zgadza się z manifestem GLM-OCR.")

        last_emit = 0.0
        with resp, open(part, mode) as out:
            while True:
                if self._download_cancel.is_set() or self._load_gen != gen or self._shutting_down:
                    return False
                chunk = resp.read(256 * 1024)
                if not chunk:
                    break
                out.write(chunk)
                done += len(chunk)
                now = time.monotonic()
                if now - last_emit > 0.25:
                    last_emit = now
                    frac = (done / total) if total > 0 else 0.0
                    pct = min(99, int(base_pct + frac * span_pct))
                    mb_done = done / (1024 * 1024)
                    mb_tot = total / (1024 * 1024) if total else 0
                    with self._lock:
                        if self._load_gen != gen:
                            return False
                        self._status = "downloading"
                        self._progress = pct
                        self._detail = (
                            f"Pobieranie {label}: {mb_done:.0f}/{mb_tot:.0f} MB"
                            if mb_tot
                            else f"Pobieranie {label}: {mb_done:.0f} MB"
                        )
                    self._publish()
        if (expected_size or total) and done != (expected_size or total):
            raise IOError("Pobieranie pliku zostało przerwane.")
        os.replace(part, dest)
        return True

    def _stop_if_cancelled(self, gen):
        with self._lock:
            if self._load_gen != gen or not self._enabled:
                return True
        return False

    def _mark_off(self, gen):
        with self._lock:
            if self._load_gen != gen:
                return
            self._enabled = False
            self._status = "off"
            self._progress = 0
            self._detail = ""
        self._publish()

    def _ensure_mlx_model(self, gen):
        repo = mlx_ocr_repo()
        existing = find_existing_mlx_ocr_model(repo)
        dest_dir = mlx_ocr_cache_dir(repo)
        if existing is not None and (repo != MLX_OCR_DEFAULT_REPO or existing != dest_dir):
            return existing
        dest_dir.mkdir(parents=True, exist_ok=True)
        base_url = mlx_ocr_download_url(repo)
        if repo == MLX_OCR_DEFAULT_REPO:
            files = list(MLX_OCR_FILES.items())
            needed = 0
            for name, (size, digest) in files:
                target = dest_dir / name
                if matches_mlx_download(target, size, digest):
                    continue
                target.unlink(missing_ok=True)
                part = target.with_suffix(target.suffix + ".part")
                partial = part.stat().st_size if part.is_file() else 0
                needed += size - min(partial, size)
            free = shutil.disk_usage(dest_dir).free
            if needed and free < needed + 32 * 1024 * 1024:
                raise RuntimeError(f"Za mało miejsca na dysku (wolne {free // (1024 * 1024)} MB).")
            for name, (size, digest) in files:
                target = dest_dir / name
                if target.is_file():
                    continue
                for attempt in range(3):
                    if self._stop_if_cancelled(gen):
                        return None
                    try:
                        if not self._download_file(f"{base_url}/{name}", target, "GLM-OCR MLX", gen, 1, 98, size):
                            return None
                        if matches_mlx_download(target, size, digest):
                            break
                        target.unlink(missing_ok=True)
                        raise RuntimeError(f"Błędna suma kontrolna GLM-OCR: {name}")
                    except (OSError, RuntimeError, http.client.HTTPException):
                        if attempt == 2:
                            raise
                        self._download_cancel.wait(attempt + 1)
            if not valid_mlx_ocr_dir(dest_dir):
                raise RuntimeError("Pobrany model GLM-OCR MLX jest niekompletny.")
            return dest_dir

        self._note_progress(gen, "downloading", "Pobieranie konfiguracji GLM-OCR MLX…", 1)
        if self._stop_if_cancelled(gen):
            return None

        for name, required in (
            ("config.json", True),
            ("tokenizer.json", True),
            ("tokenizer_config.json", True),
            ("preprocessor_config.json", False),
            ("processor_config.json", False),
            ("chat_template.jinja", False),
            ("generation_config.json", False),
        ):
            target = dest_dir / name
            if not target.is_file():
                try:
                    ok = self._download_file(f"{base_url}/{name}", target, name, gen, 1, 2)
                    if not ok:
                        return None
                except Exception:
                    if required:
                        raise

        index_path = dest_dir / "model.safetensors.index.json"
        if not index_path.is_file():
            try:
                self._download_file(f"{base_url}/model.safetensors.index.json", index_path, "indeks", gen, 2, 1)
            except Exception:
                pass
        shards = (
            parse_safetensors_index_files(index_path.read_text(encoding="utf-8", errors="replace"))
            if index_path.is_file()
            else []
        )
        if not shards:
            shards = ["model.safetensors"]

        span = max(1, 95 // len(shards))
        for idx, shard in enumerate(shards):
            target = dest_dir / shard
            if safetensors_complete(target):
                continue
            ok = self._download_file(
                f"{base_url}/{shard}",
                target,
                "GLM-OCR MLX",
                gen,
                4 + idx * span,
                span,
            )
            if not ok:
                return None

        if not valid_mlx_ocr_dir(dest_dir):
            raise RuntimeError("Pobrany model GLM-OCR MLX jest niekompletny.")
        return dest_dir

    def _launch_mlx_server(self, mlx_bin, model_dir):
        port = _pick_free_port()
        command = build_mlx_server_command(mlx_bin, model_dir, port)
        log_path = mlx_log_path()
        log_path.parent.mkdir(parents=True, exist_ok=True)
        log_handle = open(log_path, "wb")
        try:
            proc = spawn_supervised(command, log_handle, log_handle)
        finally:
            log_handle.close()
        deadline = time.monotonic() + 120.0
        while time.monotonic() < deadline:
            if proc.poll() is not None:
                return None, 0, friendly_server_error(read_log_tail(log_path))
            if self._shutting_down or self._download_cancel.is_set():
                proc.terminate()
                return None, 0, "cancelled"
            try:
                conn = http.client.HTTPConnection("127.0.0.1", port, timeout=0.5)
                conn.request("GET", "/health")
                resp = conn.getresponse()
                resp.read()
                conn.close()
                if resp.status == 200:
                    return proc, port, ""
            except Exception:
                time.sleep(0.15)
        proc.terminate()
        return None, 0, "Ładowanie modelu GLM-OCR MLX trwało zbyt długo."

    def _launch_server(self, binary, model_path, mmproj_path, use_gpu):
        port = _pick_free_port()
        threads = _detect_optimal_threads()
        command = build_server_command(
            binary, model_path, mmproj_path, port, threads, use_gpu, lora=gguf_lora_path(model_path)
        )
        log_path = runtime_log_path()
        log_path.parent.mkdir(parents=True, exist_ok=True)
        log_handle = open(log_path, "wb")
        try:
            proc = spawn_supervised(command, log_handle, log_handle)
        finally:
            log_handle.close()
        deadline = time.monotonic() + 90.0
        while time.monotonic() < deadline:
            if proc.poll() is not None:
                return None, 0, threads, friendly_server_error(read_log_tail(log_path))
            if self._shutting_down or self._download_cancel.is_set():
                proc.terminate()
                return None, 0, threads, "cancelled"
            try:
                conn = http.client.HTTPConnection("127.0.0.1", port, timeout=0.5)
                conn.request("GET", "/health")
                resp = conn.getresponse()
                resp.read()
                conn.close()
                if resp.status == 200:
                    return proc, port, threads, ""
            except Exception:
                time.sleep(0.15)
        proc.terminate()
        return None, 0, threads, "Ładowanie modelu trwało zbyt długo."

    def _start_worker(self, gen):
        try:
            if self._mock:
                time.sleep(0.08)
                with self._lock:
                    if self._load_gen != gen or not self._enabled:
                        return
                    self._status = "ready"
                    self._progress = 100
                    self._backend = "mock"
                    self._detail = "Gotowy"
                    self._last_activity = time.monotonic()
                self._publish()
                return

            # Prefer mlx-omarchy (Apple Silicon GPU via MLX) when installed, with automatic fallback to llama-server.
            mlx_bin = None if self._mlx_disabled else find_mlx_omarchy()
            if mlx_bin and mlx_ocr_server_script().is_file():
                try:
                    mlx_dir = self._ensure_mlx_model(gen)
                    if mlx_dir is None or self._stop_if_cancelled(gen):
                        self._mark_off(gen)
                        return
                    self._note_progress(gen, "loading", "Uruchamianie GLM-OCR na MLX GPU…", 100)
                    proc, port, err = self._launch_mlx_server(mlx_bin, mlx_dir)
                    if proc is None and err == "cancelled":
                        self._mark_off(gen)
                        return
                    if proc is not None:
                        with self._lock:
                            if self._load_gen != gen or not self._enabled or self._shutting_down:
                                try:
                                    proc.terminate()
                                    proc.wait(timeout=2)
                                except Exception:
                                    pass
                                return
                            self._stop_server_locked()
                            self._proc = proc
                            self._port = port
                            self._backend = "mlx"
                            self._status = "ready"
                            self._detail = "MLX GPU"
                            self._last_activity = time.monotonic()
                        self._publish()
                        return
                    if self._force_mlx:
                        raise RuntimeError(err or "Nie udało się uruchomić silnika GLM-OCR MLX.")
                except Exception as mlx_exc:
                    if self._force_mlx or self._download_cancel.is_set() or self._stop_if_cancelled(gen):
                        raise
                    self._mlx_disabled = True
                    self._note_progress(gen, "loading", "Przełączanie OCR na fallback llama.cpp…", 0)
                    del mlx_exc
                else:
                    self._mlx_disabled = True
                    self._note_progress(gen, "loading", "Przełączanie OCR na fallback llama.cpp…", 0)
            elif self._force_mlx:
                raise RuntimeError("Nie znaleziono mlx-omarchy w systemie.")

            binary = ensure_llama_server(
                self._download_cancel,
                lambda detail: self._note_progress(gen, "loading", detail, 0),
            )
            if not binary:
                self._mark_off(gen)
                return

            root = model_cache_dir()
            model_path, mmproj_path, _ready, _size = weights_status(root)
            need_model = model_path is None
            try:
                need_mmproj = not mmproj_path.is_file() or mmproj_path.stat().st_size < 1_000_000
            except OSError:
                need_mmproj = True

            if need_model or need_mmproj:
                root.mkdir(parents=True, exist_ok=True)
                need_bytes = 0
                if need_model:
                    need_bytes += MODEL_DOWNLOAD_MB * 1024 * 1024
                if need_mmproj:
                    need_bytes += MMPROJ_MB * 1024 * 1024
                free = shutil.disk_usage(root).free
                if free < int(need_bytes * 1.08):
                    raise RuntimeError(
                        f"Za mało miejsca na dysku (wolne {free // (1024 * 1024)} MB)."
                    )
                self._note_progress(gen, "downloading", "Pobieranie modelu…", 1)
                if self._stop_if_cancelled(gen):
                    return
                if need_model:
                    model_path = root / MODEL_DOWNLOAD_NAME
                    ok = self._download_file(
                        MODEL_DOWNLOAD_URL,
                        model_path,
                        "model",
                        gen,
                        0,
                        70 if need_mmproj else 100,
                    )
                    if not ok:
                        self._mark_off(gen)
                        return
                if need_mmproj:
                    mmproj_path = root / MMPROJ_FILENAME
                    ok = self._download_file(
                        MMPROJ_URL,
                        mmproj_path,
                        "enkoder obrazu",
                        gen,
                        70 if need_model else 0,
                        30 if need_model else 100,
                    )
                    if not ok:
                        self._mark_off(gen)
                        return

            if self._stop_if_cancelled(gen):
                return
            self._note_progress(gen, "loading", "Ładowanie modelu…", 100)

            total_ram, avail_ram = _detect_ram_mb()
            want_gpu = os.environ.get("NOTATNIK_OCR_GPU") == "1" or (
                os.environ.get("NOTATNIK_OCR_GPU") != "0" and total_ram > 12288 and avail_ram > 4096
            )

            proc, port, threads, err = self._launch_server(binary, model_path, mmproj_path, want_gpu)
            use_gpu = want_gpu
            if proc is None and err == "cancelled":
                self._mark_off(gen)
                return
            if proc is None and want_gpu:
                proc, port, threads, err = self._launch_server(binary, model_path, mmproj_path, False)
                use_gpu = False
                if proc is None and err == "cancelled":
                    self._mark_off(gen)
                    return

            if proc is None:
                raise RuntimeError(err or "Nie udało się uruchomić wbudowanego silnika OCR.")

            label = "GPU" if use_gpu else f"CPU · {cores_label(threads)}"
            with self._lock:
                if self._load_gen != gen or not self._enabled or self._shutting_down:
                    try:
                        proc.terminate()
                        proc.wait(timeout=2)
                    except Exception:
                        pass
                    return
                self._stop_server_locked()
                self._proc = proc
                self._port = port
                self._backend = "builtin"
                self._status = "ready"
                self._detail = label
                self._last_activity = time.monotonic()
            self._publish()
        except Exception as exc:
            with self._lock:
                if self._load_gen != gen:
                    return
                self._enabled = False
                self._status = "error"
                self._error = str(exc)[:220]
                self._detail = ""
            self._publish()

    def _note_progress(self, gen, status, detail, progress):
        with self._lock:
            if self._load_gen != gen or not self._enabled:
                return
            self._status = status
            self._detail = detail
            self._progress = progress
        self._publish()

    def _query_llama(self, port, prompt, image_b64, job_id):
        payload = json.dumps(
            {
                "model": "glm-ocr",
                "temperature": 0.0,
                "max_tokens": 384 if prompt == "Formula Recognition:" else 256,
                "cache_prompt": True,
                "messages": [
                    {
                        "role": "user",
                        "content": [
                            {
                                "type": "image_url",
                                "image_url": {"url": f"data:image/png;base64,{image_b64}"},
                            },
                            {"type": "text", "text": prompt},
                        ],
                    }
                ],
            }
        ).encode("utf-8")

        last_refused = None
        for attempt in range(2):
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
            with self._lock:
                if job_id in self._cancelled_jobs or not self._enabled or self._shutting_down:
                    conn.close()
                    return None
                self._active_conn = conn
            try:
                conn.request("POST", "/v1/chat/completions", body=payload, headers={"Content-Type": "application/json"})
                resp = conn.getresponse()
                raw = resp.read()
                if resp.status != 200:
                    raise RuntimeError(f"Rozpoznawanie nie powiodło się (HTTP {resp.status})")
                data = json.loads(raw)
                return data["choices"][0]["message"]["content"]
            except OSError as exc:
                # Nothing is listening: the server died between load and this request.
                refused = isinstance(exc, (ConnectionError, TimeoutError)) or getattr(exc, "errno", None) in (32, 104, 111)
                if not refused or attempt == 1:
                    raise RuntimeError("Silnik OCR przestał odpowiadać. Włącz go jeszcze raz.") from exc
                last_refused = exc
                if not self._relaunch_if_dead(job_id):
                    raise RuntimeError("Silnik OCR przestał odpowiadać. Włącz go jeszcze raz.") from exc
                with self._lock:
                    port = self._port
            finally:
                with self._lock:
                    if self._active_conn is conn:
                        self._active_conn = None
                try:
                    conn.close()
                except Exception:
                    pass
        raise RuntimeError("Silnik OCR przestał odpowiadać. Włącz go jeszcze raz.") from last_refused

    def _relaunch_if_dead(self, job_id):
        with self._lock:
            if job_id in self._cancelled_jobs or not self._enabled or self._shutting_down:
                return False
            proc = self._proc
            if proc is not None and proc.poll() is None:
                return True
            if self._backend == "mlx" and not self._force_mlx:
                self._mlx_disabled = True
            self._load_gen += 1
            gen = self._load_gen
            self._status = "loading"
            self._detail = "Uruchamianie modelu…"
            self._error = ""
        self._publish()
        self._start_worker(gen)
        with self._lock:
            return self._enabled and self._status == "ready" and self._port

    def recognize(self, request_data):
        job_id = str(request_data.get("jobId") or "")
        threading.Thread(target=self._recognize_worker, args=(request_data, job_id), daemon=True).start()

    def _recognize_worker(self, req, job_id):
        t0 = time.monotonic()
        try:
            with self._lock:
                if not self._enabled:
                    self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                    return
                # Wake cleanly from idle standby if needed
                if self._status == "standby":
                    gen = self._load_gen
                    self._status = "loading"
                    self._detail = "Wybudzanie modelu…"
                    self._publish()
                    needs_wake = True
                else:
                    needs_wake = False

            if needs_wake:
                self._start_worker(gen)

            with self._lock:
                if job_id in self._cancelled_jobs or not self._enabled or self._status != "ready":
                    self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                    return
                self._active_job_id = job_id
                self._last_activity = time.monotonic()
                port = self._port

            image_b64 = req.get("imageBase64") or ""
            mode = req.get("mode") or "auto"
            existing_formulas = req.get("existingFormulas") or []

            raw_text = ""
            raw_formula = ""

            if self._mock:
                delay_ms = int(os.environ.get("NOTATNIK_OCR_MOCK_DELAY_MS", "220"))
                steps = max(1, delay_ms // 25)
                for _ in range(steps):
                    time.sleep(0.025)
                    with self._lock:
                        if job_id in self._cancelled_jobs or not self._enabled:
                            self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                            return
                hint = req.get("mockText") or os.environ.get("NOTATNIK_OCR_MOCK_TEXT") or "2x + 3 = 11"
                raw_text = hint
                raw_formula = hint if looks_like_math_candidate(hint) else ""
            else:
                def run_prompt(prompt_text):
                    return self._query_llama(port, prompt_text, image_b64, job_id)

                if mode == "math":
                    raw_formula = run_prompt("Formula Recognition:")
                    if raw_formula is None:
                        self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                        return
                else:
                    raw_text = run_prompt("Text Recognition:")
                    if raw_text is None:
                        self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                        return
                    # Fast ~200ms KV-cached second pass for structured LaTeX when math is detected!
                    if (
                        mode == "auto"
                        and looks_like_math_candidate(raw_text)
                        and not is_unit_conversion_suffix(raw_text)
                    ):
                        with self._lock:
                            if job_id in self._cancelled_jobs or not self._enabled:
                                self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                                return
                        raw_formula = run_prompt("Formula Recognition:")
                        if raw_formula is None:
                            self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                            return

            with self._lock:
                if job_id in self._cancelled_jobs or not self._enabled:
                    self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                    return

            parsed = classify_and_parse(
                raw_text,
                raw_formula or None,
                mode=mode,
                existing_formulas=existing_formulas,
                calc_fn=_run_sandboxed_math,
            )
            for item in parsed["items"]:
                if item["kind"] == "text":
                    item["text"] = correct_polish(item["text"])

            with self._lock:
                if job_id in self._cancelled_jobs or not self._enabled:
                    self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
                    return
                self._last_activity = time.monotonic()

            elapsed_ms = round((time.monotonic() - t0) * 1000)
            self._emit_result(
                {
                    "jobId": job_id,
                    "ok": True,
                    "cancelled": False,
                    "decision": parsed["decision"],
                    "items": parsed["items"],
                    "rawText": raw_text,
                    "rawFormula": raw_formula,
                    "elapsedMs": elapsed_ms,
                }
            )
            # Refresh live RAM stat quietly
            self._publish()
        except Exception as exc:
            with self._lock:
                cancelled = job_id in self._cancelled_jobs or not self._enabled or self._shutting_down
            if cancelled:
                self._emit_result({"jobId": job_id, "ok": False, "cancelled": True})
            else:
                self._emit_result(
                    {
                        "jobId": job_id,
                        "ok": False,
                        "cancelled": False,
                        "error": str(exc)[:220],
                    }
                )
        finally:
            with self._lock:
                if self._active_job_id == job_id:
                    self._active_job_id = None
                self._cancelled_jobs.discard(job_id)
