"""Built-in GLM-OCR runtime.

The sheet window downloads weights on first use and starts the inference
process itself. Nothing has to be installed or pointed at with an env var.
"""

import hashlib
import json
import os
from pathlib import Path
import platform
import queue
import re
import shutil
import signal
import struct
import subprocess
import sys
import tarfile
import threading
import zipfile

# GLM-OCR support landed in llama.cpp b8093 (glm4 vision arch).
MIN_BUILD = 8093
RELEASE = "b13171"
RELEASE_BASE = f"https://github.com/ggml-org/llama.cpp/releases/download/{RELEASE}/"

MODEL_DOWNLOAD_NAME = "GLM-OCR-Q8_0.gguf"
GGUF_BASE_URL = "https://huggingface.co/ggml-org/GLM-OCR-GGUF/resolve/65a42de1148dbed2297e922b5dbc7d9b70c36578"
MODEL_DOWNLOAD_URL = f"{GGUF_BASE_URL}/{MODEL_DOWNLOAD_NAME}"
MODEL_DOWNLOAD_MB = 907

MMPROJ_FILENAME = "mmproj-GLM-OCR-Q8_0.gguf"
MMPROJ_ALT_FILENAME = "GLM-OCR.mmproj-Q8_0.gguf"
MMPROJ_URL = f"{GGUF_BASE_URL}/{MMPROJ_FILENAME}"
MMPROJ_MB = 462
DOWNLOAD_TOTAL_MB = MODEL_DOWNLOAD_MB + MMPROJ_MB

MLX_OCR_DEFAULT_REPO = "mlx-community/GLM-OCR-4bit"
MLX_OCR_DEFAULT_REVISION = "97f587506984cc92fa69b2694b4128e53db6b081"
MLX_OCR_DOWNLOAD_MB = 1196
MLX_OCR_MIN_BYTES = 500 * 1024 * 1024
MLX_OCR_FILES = {
    "config.json": (2080, "c5c23ce928b8ccd72468c36de821a4132091e7bfc8dc3011e4349acafa63b72a"),
    "tokenizer.json": (6838609, "aa0fd058c73a5718bb191f6672dc16d122ee0147b20c123d1726514298f9968a"),
    "model.safetensors.index.json": (55990, "191dea2bf69e8d0ec156ce87be21044ae28a1dd6a3418a35b2df4b36478daa39"),
    "model.safetensors": (1247191941, "089e0339fcbc0fbf2225c3bd1cd94c6b4d49fdb3b1adfbb35ea22eb60b2afc95"),
}

# Prefer a quant that is already on disk. Small laptops keep the lighter file.
LOW_RAM_NAMES = (
    "GLM-OCR.Q5_K_M.gguf",
    "GLM-OCR.Q4_K_M.gguf",
    "GLM-OCR-Q8_0.gguf",
    "GLM-OCR-f16.gguf",
)
HIGH_RAM_NAMES = (
    "GLM-OCR-Q8_0.gguf",
    "GLM-OCR.Q5_K_M.gguf",
    "GLM-OCR-f16.gguf",
    "GLM-OCR.Q4_K_M.gguf",
)

_usable_cache = {}
_model_choice_cache = {}


def model_cache_dir():
    env = os.environ.get("NOTATNIK_OCR_MODEL_DIR")
    if env:
        return Path(env).expanduser()
    if sys.platform == "win32":
        base = Path(os.environ.get("LOCALAPPDATA") or Path.home() / "AppData/Local")
        return base / "Notatnik" / "models" / "glm-ocr"
    base = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    return base / "notatnik" / "models" / "glm-ocr"


def runtime_dir():
    return model_cache_dir().parent / "ocr-runtime"


def runtime_log_path():
    return runtime_dir() / "server.log"


def mlx_log_path():
    return runtime_dir() / "mlx-server.log"


def mlx_ocr_repo():
    env = (os.environ.get("NOTATNIK_OCR_MLX_MODEL") or "").strip()
    return env or MLX_OCR_DEFAULT_REPO


def mlx_ocr_download_url(repo):
    revision = MLX_OCR_DEFAULT_REVISION if repo == MLX_OCR_DEFAULT_REPO else "main"
    return f"https://huggingface.co/{repo}/resolve/{revision}"


def mlx_ocr_cache_dir(repo=None):
    repo = repo or mlx_ocr_repo()
    slug = repo.replace("/", "--")
    return model_cache_dir().parent / "glm-ocr-mlx" / slug


def mlx_ocr_server_script():
    return Path(__file__).resolve().parent / "ocr_mlx_server.py"


def adapter_path(filename):
    path = Path(__file__).resolve().parent / "ocr_data" / filename
    if not path.is_file():
        raise FileNotFoundError(f"Brak polskiego adaptera OCR: {path.name}")
    return path


def find_mlx_omarchy():
    env = (os.environ.get("NOTATNIK_MLX_BIN") or "").strip()
    if env:
        p = Path(env)
        if p.is_file() and os.access(p, os.X_OK):
            return str(p)
    which = shutil.which("mlx-omarchy")
    if which and os.access(which, os.X_OK):
        return which
    nix_sys = Path("/run/current-system/sw/bin/mlx-omarchy")
    if nix_sys.is_file() and os.access(nix_sys, os.X_OK):
        return str(nix_sys)
    return None


def matches_mlx_download(path, size, sha256):
    try:
        if path.stat().st_size != size:
            return False
        with path.open("rb") as file:
            return hashlib.file_digest(file, "sha256").hexdigest() == sha256
    except OSError:
        return False


def safetensors_complete(path):
    try:
        size = path.stat().st_size
        with path.open("rb") as file:
            length = int.from_bytes(file.read(8), "little")
            if not 2 <= length <= min(size - 8, 16 * 1024 * 1024):
                return False
            header = json.loads(file.read(length))
        offsets = [tensor["data_offsets"][1] for key, tensor in header.items() if key != "__metadata__"]
        return bool(offsets) and max(offsets) == size - length - 8
    except (OSError, ValueError, AttributeError, IndexError, KeyError, TypeError):
        return False


def valid_mlx_ocr_dir(directory):
    d = Path(directory)
    try:
        if json.loads((d / "config.json").read_text(encoding="utf-8")).get("model_type") != "glm_ocr":
            return False
        if not (d / "tokenizer.json").is_file() or (d / "tokenizer.json").stat().st_size == 0:
            return False
        index = d / "model.safetensors.index.json"
        if index.is_file():
            names = parse_safetensors_index_files(index.read_text(encoding="utf-8"))
            if not names:
                return False
        else:
            names = [path.name for path in d.glob("*.safetensors")]
        shards = [d / name for name in names]
        return sum(path.stat().st_size for path in shards) >= MLX_OCR_MIN_BYTES and all(
            safetensors_complete(path) for path in shards
        )
    except (OSError, ValueError, AttributeError):
        return False


def find_existing_mlx_ocr_model(repo=None):
    env = (os.environ.get("NOTATNIK_OCR_MLX_MODEL_PATH") or "").strip()
    if env and valid_mlx_ocr_dir(env):
        return Path(env)
    repo = repo or mlx_ocr_repo()
    local = mlx_ocr_cache_dir(repo)
    if valid_mlx_ocr_dir(local):
        return local
    slug = repo.replace("/", "--")
    snapshots = Path.home() / ".cache" / "huggingface" / "hub" / f"models--{slug}" / "snapshots"
    if repo == MLX_OCR_DEFAULT_REPO:
        pinned = snapshots / MLX_OCR_DEFAULT_REVISION
        return pinned if valid_mlx_ocr_dir(pinned) else None
    if snapshots.is_dir():
        try:
            for p in snapshots.iterdir():
                if p.is_dir() and valid_mlx_ocr_dir(p):
                    return p
        except OSError:
            pass
    return None


def parse_safetensors_index_files(index_text):
    try:
        data = json.loads(index_text)
    except Exception:
        return []
    weight_map = data.get("weight_map") if isinstance(data, dict) else None
    if not isinstance(weight_map, dict):
        return []
    files = sorted(
        {
            v
            for v in weight_map.values()
            if isinstance(v, str) and v.endswith(".safetensors") and "/" not in v and "\\" not in v and ".." not in v
        }
    )
    return files


def build_mlx_server_command(mlx_bin, model_dir, port):
    return [
        str(mlx_bin),
        str(mlx_ocr_server_script()),
        "--model",
        str(model_dir),
        "--lora",
        str(adapter_path("glm-ocr-pl-lora.safetensors")),
        "--host",
        "127.0.0.1",
        "--port",
        str(port),
    ]


def exe_name():
    return "llama-server.exe" if sys.platform == "win32" else "llama-server"


def machine_is_small():
    total, _avail = _ram_mb()
    return total <= 0 or total <= 10240


def _ram_mb():
    total = avail = 0
    if sys.platform.startswith("linux"):
        try:
            with open("/proc/meminfo", encoding="utf-8") as handle:
                for line in handle:
                    if line.startswith("MemTotal:"):
                        total = int(line.split()[1]) // 1024
                    elif line.startswith("MemAvailable:"):
                        avail = int(line.split()[1]) // 1024
        except OSError:
            pass
    return total, avail


def choose_installed_name(present_names, small_machine):
    order = LOW_RAM_NAMES if small_machine else HIGH_RAM_NAMES
    present = set(present_names)
    for name in order:
        if name in present:
            return name
    return None


def gguf_metadata(path, field):
    """Read scalar metadata. A missing GGUF signature returns an empty string."""
    try:
        with open(path, "rb") as handle:
            if handle.read(4) != b"GGUF":
                return ""
            handle.read(4)  # version
            _tensor_count, kv_count = struct.unpack("<QQ", handle.read(16))

            def read_string():
                (length,) = struct.unpack("<Q", handle.read(8))
                if length > 1_000_000:
                    raise ValueError("string too long")
                return handle.read(length)

            def skip_value(value_type):
                sizes = {0: 1, 1: 1, 2: 2, 3: 2, 4: 4, 5: 4, 6: 4, 7: 1, 10: 8, 11: 8, 12: 8}
                if value_type in sizes:
                    handle.read(sizes[value_type])
                    return
                if value_type == 8:
                    read_string()
                    return
                if value_type == 9:
                    (element_type,) = struct.unpack("<I", handle.read(4))
                    (count,) = struct.unpack("<Q", handle.read(8))
                    if count > 1_000_000:
                        raise ValueError("array too long")
                    for _ in range(count):
                        skip_value(element_type)
                    return
                raise ValueError(f"unknown gguf type {value_type}")

            for _ in range(min(kv_count, 64)):
                key = read_string().decode("utf-8", "replace")
                (value_type,) = struct.unpack("<I", handle.read(4))
                if key == field:
                    if value_type == 8:
                        return read_string().decode("utf-8", "replace")
                    if value_type == 4:
                        return struct.unpack("<I", handle.read(4))[0]
                    return None
                skip_value(value_type)
    except (OSError, ValueError, struct.error):
        return None
    return None


def gguf_architecture(path):
    return gguf_metadata(path, "general.architecture")


def gguf_lora_path(model_path):
    rotary = gguf_metadata(model_path, "glm4.rope.dimension_count")
    if rotary not in (64, 128):
        raise ValueError(f"Nieobsługiwany układ RoPE modelu GLM-OCR: {rotary}")
    return adapter_path(f"glm-ocr-pl-lora-rope{rotary}.gguf")


def _plausible_model(path):
    try:
        if not path.is_file() or path.stat().st_size < 40_000_000:
            return False
    except OSError:
        return False
    arch = gguf_architecture(path)
    # Empty string means the file is not GGUF. None means the header was odd;
    # the server will reject it with a normal error if it cannot load.
    return arch in (None, "glm4")


def installed_model(root=None):
    root = Path(root) if root is not None else model_cache_dir()
    try:
        signature = tuple(
            sorted((path.name, path.stat().st_size) for path in root.glob("*.gguf"))
        ) if root.is_dir() else ()
    except OSError:
        signature = ()
    cached = _model_choice_cache.get(str(root))
    if cached and cached[0] == signature:
        return cached[1]
    names = [name for name, _size in signature]
    chosen_name = choose_installed_name(names, machine_is_small())
    chosen = None
    if chosen_name:
        candidate = root / chosen_name
        if _plausible_model(candidate):
            chosen = candidate
        else:
            for name in (LOW_RAM_NAMES if machine_is_small() else HIGH_RAM_NAMES):
                candidate = root / name
                if _plausible_model(candidate):
                    chosen = candidate
                    break
    _model_choice_cache[str(root)] = (signature, chosen)
    return chosen


def mmproj_path(root=None):
    root = Path(root) if root is not None else model_cache_dir()
    official = root / MMPROJ_FILENAME
    alt = root / MMPROJ_ALT_FILENAME
    if official.is_file():
        return official
    if alt.is_file():
        return alt
    return official


def weights_status(root=None):
    root = Path(root) if root is not None else model_cache_dir()
    model = installed_model(root)
    projector = mmproj_path(root)
    projector_ok = False
    try:
        projector_ok = projector.is_file() and projector.stat().st_size > 1_000_000
    except OSError:
        projector_ok = False
    ready = model is not None and projector_ok
    if ready:
        size_mb = (model.stat().st_size + projector.stat().st_size) // (1024 * 1024)
    else:
        size_mb = DOWNLOAD_TOTAL_MB
    return model, projector, ready, size_mb


def llama_build_number(binary):
    try:
        result = subprocess.run(
            [str(binary), "--version"],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=8,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return 0
    text = result.stdout.decode("utf-8", "replace")
    match = re.search(r"build\s+(\d+)", text)
    if match:
        return int(match.group(1))
    match = re.search(r"\bb(\d{4,6})\b", text)
    if match:
        return int(match.group(1))
    return 0


def usable_binary(binary):
    path = str(binary)
    cached = _usable_cache.get(path)
    if cached is not None:
        return cached
    ok = False
    file_path = Path(path)
    try:
        ok = file_path.is_file() and os.access(file_path, os.X_OK) and llama_build_number(file_path) >= MIN_BUILD
    except OSError:
        ok = False
    _usable_cache[path] = ok
    return ok


def bundled_candidates():
    found = []
    if getattr(sys, "frozen", False):
        exe_dir = Path(sys.executable).resolve().parent
        found.extend((exe_dir / exe_name(), exe_dir / "bin" / exe_name()))
    here = Path(__file__).resolve().parent
    found.extend((here / exe_name(), here / "bin" / exe_name()))
    return found


def find_llama_server():
    env = os.environ.get("NOTATNIK_LLAMA_SERVER")
    if env and usable_binary(env):
        return env
    for candidate in bundled_candidates():
        if usable_binary(candidate):
            return str(candidate)
    linked = runtime_dir() / "llama-cpp" / "bin" / exe_name()
    if usable_binary(linked):
        return str(linked)
    marker = runtime_dir() / "binary.txt"
    if marker.is_file():
        recorded = marker.read_text(encoding="utf-8").strip()
        if recorded and usable_binary(recorded):
            return recorded
    which = shutil.which(exe_name())
    if which and usable_binary(which):
        return which
    return None


def can_provision():
    if find_mlx_omarchy() and mlx_ocr_server_script().is_file():
        return True
    if find_llama_server():
        return True
    if os.environ.get("NOTATNIK_LLAMA_SERVER"):
        return True
    if shutil.which("nix"):
        return True
    return release_asset_name() is not None


def release_asset_name(system=None, machine=None):
    system = system if system is not None else sys.platform
    machine = (machine if machine is not None else platform.machine()).lower()
    if machine in ("amd64", "x86_64"):
        machine = "x86_64"
    elif machine in ("arm64", "aarch64"):
        machine = "aarch64"
    table = {
        ("linux", "x86_64"): f"llama-{RELEASE}-bin-ubuntu-x64.tar.gz",
        ("linux", "aarch64"): f"llama-{RELEASE}-bin-ubuntu-arm64.tar.gz",
        ("darwin", "x86_64"): f"llama-{RELEASE}-bin-macos-x64.tar.gz",
        ("darwin", "aarch64"): f"llama-{RELEASE}-bin-macos-arm64.tar.gz",
        ("win32", "x86_64"): f"llama-{RELEASE}-bin-win-cpu-x64.zip",
        ("win32", "aarch64"): f"llama-{RELEASE}-bin-win-cpu-arm64.zip",
    }
    return table.get((system, machine))


def child_preexec():
    """Die with the sheet host, and be the first process the OOM killer takes."""
    if sys.platform.startswith("linux"):
        try:
            import ctypes

            libc = ctypes.CDLL("libc.so.6")
            libc.prctl(1, signal.SIGTERM)  # PR_SET_PDEATHSIG
        except Exception:
            pass
        try:
            with open("/proc/self/oom_score_adj", "w", encoding="utf-8") as handle:
                handle.write("800")
        except OSError:
            pass


def popen_kwargs():
    kwargs = {}
    if sys.platform.startswith("linux"):
        kwargs["preexec_fn"] = child_preexec
    elif sys.platform == "win32":
        kwargs["creationflags"] = 0x08000000  # CREATE_NO_WINDOW
    return kwargs


class _RuntimeThread:
    """Owns llama-server's parent thread.

    Linux delivers PR_SET_PDEATHSIG when the thread that called fork exits,
    even if the rest of the process is still running. Spawning from the
    short-lived loader thread therefore SIGTERMs the server the moment load
    finishes, and the next recognition gets connection refused.
    """

    def __init__(self):
        self._queue = queue.Queue()
        self._thread = threading.Thread(target=self._loop, name="notatnik-ocr", daemon=True)
        self._thread.start()

    def _loop(self):
        while True:
            job = self._queue.get()
            if job is None:
                return
            fn, reply = job
            try:
                reply.put((True, fn()))
            except Exception as exc:
                reply.put((False, exc))

    def call(self, fn):
        reply = queue.Queue(1)
        self._queue.put((fn, reply))
        ok, value = reply.get()
        if not ok:
            raise value
        return value


_runtime_thread = None
_runtime_thread_lock = threading.Lock()


def _runtime_thread_get():
    global _runtime_thread
    with _runtime_thread_lock:
        if _runtime_thread is None or not _runtime_thread._thread.is_alive():
            _runtime_thread = _RuntimeThread()
        return _runtime_thread


def spawn_supervised(command, stdout, stderr):
    """Start a child whose parent thread outlives the caller."""

    def launch():
        return subprocess.Popen(command, stdout=stdout, stderr=stderr, **popen_kwargs())

    return _runtime_thread_get().call(launch)


def build_server_command(binary, model_path, mmproj_path, port, threads, use_gpu, lora=None):
    command = [
        str(binary),
        "-m",
        str(model_path),
        "--mmproj",
        str(mmproj_path),
        "--host",
        "127.0.0.1",
        "--port",
        str(port),
        "-c",
        "2048",
        "-np",
        "1",
        "-t",
        str(threads),
        "--flash-attn",
        "off",
        "--fit",
        "off",
        "--verbosity",
        "1",
    ]
    if use_gpu:
        command.extend(["-ngl", "99"])
    else:
        command.extend(["-ngl", "0", "--no-mmproj-offload"])
    if lora is not None:
        command.extend(["--lora", str(lora)])
    return command


def cores_label(count):
    count = int(count)
    if count == 1:
        return "1 rdzeń"
    if 2 <= count <= 4:
        return f"{count} rdzenie"
    return f"{count} rdzeni"


def friendly_server_error(log_text):
    text = log_text or ""
    lowered = text.lower()
    if (
        "out of memory" in lowered
        or "out_of_device_memory" in lowered
        or "failed to allocate" in lowered
        or "cannot allocate" in lowered
    ):
        return "Za mało wolnej pamięci. Zamknij inne programy i włącz OCR jeszcze raz."
    if "unknown model architecture" in lowered:
        return "Wbudowany silnik nie rozpoznaje tego pliku modelu."
    for line in reversed(text.splitlines()):
        stripped = line.strip()
        if stripped and "log_disable" not in stripped:
            return stripped[:220]
    return "Nie udało się uruchomić wbudowanego silnika OCR."


def _kill_group(proc):
    if proc.poll() is not None:
        return
    try:
        if sys.platform.startswith("linux"):
            os.killpg(proc.pid, signal.SIGTERM)
        else:
            proc.terminate()
        proc.wait(timeout=3)
    except Exception:
        try:
            proc.kill()
        except Exception:
            pass


def _nix_env():
    env = os.environ.copy()
    if not env.get("NIX_PATH"):
        env["NIX_PATH"] = "nixpkgs=flake:nixpkgs"
    return env


def _cancelled(cancel_event):
    return cancel_event is not None and cancel_event.is_set()


def provision_nix(cancel_event=None):
    link = runtime_dir() / "llama-cpp"
    runtime_dir().mkdir(parents=True, exist_ok=True)
    binary = link / "bin" / exe_name()
    if usable_binary(binary):
        return str(binary)
    proc = subprocess.Popen(
        [
            "nix",
            "build",
            "--impure",
            "--out-link",
            str(link),
            "--expr",
            "with import <nixpkgs> {}; llama-cpp",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=_nix_env(),
        start_new_session=True,
    )
    while True:
        try:
            proc.wait(timeout=0.4)
            break
        except subprocess.TimeoutExpired:
            if _cancelled(cancel_event):
                _kill_group(proc)
                return None
    if proc.returncode != 0:
        raise RuntimeError("nix build failed")
    if _cancelled(cancel_event):
        return None
    if usable_binary(binary):
        return str(binary)
    raise RuntimeError("nix build failed")


def _safe_tar_members(archive):
    for member in archive.getmembers():
        parts = Path(member.name).parts
        if member.name.startswith("/") or ".." in parts:
            continue
        yield member


def _extract_archive(archive_path, dest):
    dest.mkdir(parents=True, exist_ok=True)
    if archive_path.suffix == ".zip":
        with zipfile.ZipFile(archive_path) as archive:
            for info in archive.infolist():
                parts = Path(info.filename).parts
                if info.filename.startswith("/") or ".." in parts:
                    continue
                archive.extract(info, dest)
        return
    with tarfile.open(archive_path) as archive:
        members = list(_safe_tar_members(archive))
        kwargs = {"members": members}
        if sys.version_info >= (3, 12):
            kwargs["filter"] = "data"
        archive.extractall(dest, **kwargs)


def provision_release(cancel_event=None, on_status=None):
    asset = release_asset_name()
    if not asset:
        raise RuntimeError("Nie udało się przygotować wbudowanego silnika OCR.")
    if on_status:
        on_status("Pobieranie wbudowanego silnika…")
    runtime_dir().mkdir(parents=True, exist_ok=True)
    archive_path = runtime_dir() / asset
    if not archive_path.is_file() or archive_path.stat().st_size < 1_000_000:
        import urllib.request

        tmp = archive_path.with_suffix(archive_path.suffix + ".part")
        if _cancelled(cancel_event):
            return None
        urllib.request.urlretrieve(RELEASE_BASE + asset, tmp)
        if _cancelled(cancel_event):
            tmp.unlink(missing_ok=True)
            return None
        os.replace(tmp, archive_path)
    dest = runtime_dir() / "dist"
    if dest.exists():
        shutil.rmtree(dest)
    _extract_archive(archive_path, dest)
    matches = [path for path in dest.rglob(exe_name()) if path.is_file()]
    if not matches:
        raise RuntimeError("Nie udało się przygotować wbudowanego silnika OCR.")
    binary = matches[0]
    binary.chmod(binary.stat().st_mode | 0o755)
    if not usable_binary(binary):
        raise RuntimeError("Nie udało się przygotować wbudowanego silnika OCR.")
    (runtime_dir() / "binary.txt").write_text(str(binary), encoding="utf-8")
    return str(binary)


def ensure_llama_server(cancel_event=None, on_status=None):
    found = find_llama_server()
    if found:
        return found
    if _cancelled(cancel_event):
        return None
    if on_status:
        on_status("Przygotowuję wbudowany silnik…")
    nix_failed = False
    if shutil.which("nix"):
        try:
            binary = provision_nix(cancel_event)
            if binary or _cancelled(cancel_event):
                return binary
        except Exception:
            nix_failed = True
            if Path("/etc/NIXOS").exists():
                raise RuntimeError("Nie udało się przygotować wbudowanego silnika OCR.") from None
    try:
        binary = provision_release(cancel_event, on_status)
    except Exception:
        raise RuntimeError("Nie udało się przygotować wbudowanego silnika OCR.") from None
    if binary:
        return binary
    if nix_failed:
        raise RuntimeError("Nie udało się przygotować wbudowanego silnika OCR.")
    return None


def read_log_tail(path, limit=4000):
    try:
        data = Path(path).read_bytes()
    except OSError:
        return ""
    return data[-limit:].decode("utf-8", "replace")
