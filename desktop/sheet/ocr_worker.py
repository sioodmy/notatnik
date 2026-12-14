"""Headless JSONL stdio bridge around OcrManager for the native GPUI canvas."""

import json
import sys
import threading

from ocr_engine import OcrManager

_OUT_LOCK = threading.Lock()


def _emit(payload: dict) -> None:
    line = json.dumps(payload, ensure_ascii=True, separators=(",", ":"))
    with _OUT_LOCK:
        try:
            sys.stdout.write(line + "\n")
            sys.stdout.flush()
        except BrokenPipeError:
            pass


def main() -> None:
    manager = OcrManager(
        emit_state=lambda state: _emit({"type": "state", "state": state}),
        emit_result=lambda result: _emit({"type": "result", "result": result}),
    )
    try:
        for raw in sys.stdin:
            text = raw.strip()
            if not text:
                continue
            try:
                cmd = json.loads(text)
            except ValueError:
                continue
            op = cmd.get("type")
            if op == "query":
                manager.query_state()
            elif op == "enable":
                manager.enable(cmd.get("preset"))
            elif op == "disable":
                manager.disable()
            elif op == "recognize":
                manager.recognize(cmd)
            elif op == "cancel":
                manager.cancel(cmd.get("jobId") or "")
            elif op == "shutdown":
                break
    finally:
        manager.shutdown()


if __name__ == "__main__":
    main()
