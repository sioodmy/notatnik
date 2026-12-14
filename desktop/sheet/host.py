"""Private, offline sheet window. Document bytes travel through inherited pipes."""

import base64
import json
import os
from pathlib import Path
import sys
import threading

if "--math" in sys.argv:
    from math_engine import main

    main()
    sys.exit()

from PySide6.QtCore import QObject, QProcess, QTimer, QUrl, Qt, Signal, Slot
from PySide6.QtWebChannel import QWebChannel
from PySide6.QtWebEngineCore import (
    QWebEnginePage,
    QWebEngineProfile,
    QWebEngineSettings,
    QWebEngineUrlRequestInterceptor,
)
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWidgets import QApplication

from ocr_engine import OcrManager

ASSETS = Path(__file__).resolve().parent / "dist"


class LocalResources(QWebEngineUrlRequestInterceptor):
    def interceptRequest(self, request):
        url = request.requestUrl()
        local = url.isLocalFile() and Path(url.toLocalFile()).resolve().is_relative_to(
            ASSETS
        )
        request.block(
            not local and url.scheme() not in ("data", "blob", "qrc", "about")
        )


class SheetPage(QWebEnginePage):
    def acceptNavigationRequest(self, url, kind, main_frame):
        return main_frame and url == QUrl.fromLocalFile(str(ASSETS / "index.html"))


class Window(QWebEngineView):
    def closeEvent(self, event):
        if self.bridge.loaded and not self.bridge.finished:
            event.ignore()
            self.bridge.requestClose.emit(False)
        else:
            super().closeEvent(event)


class Bridge(QObject):
    mathResult = Signal(str)
    requestClose = Signal(bool)
    ocrStateChanged = Signal(str)
    ocrResult = Signal(str)

    def __init__(self, data, app, window):
        super().__init__(window)
        self.data, self.app, self.window = data, app, window
        self.loaded = self.locking = self.finished = False
        self.worker = None
        self.pulse = None
        self.ocr = OcrManager(
            lambda st: self.ocrStateChanged.emit(json.dumps(st, ensure_ascii=True)),
            lambda res: self.ocrResult.emit(json.dumps(res, ensure_ascii=True)),
        )
        self.deadline = QTimer(self, singleShot=True)
        self.deadline.timeout.connect(self.lock)
        self.deadline.start(300000)
        app.applicationStateChanged.connect(self.focus_changed)

    def emit(self, line):
        try:
            print(line, flush=True)
        except BrokenPipeError:
            self.finished = True
            self.deadline.stop()
            if self.pulse is not None:
                self.pulse.stop()
            self.window.hide()
            QTimer.singleShot(0, self.app.quit)

    def heartbeat(self):
        if self.loaded and not self.finished:
            self.emit("ready")

    @Slot()
    def activity(self):
        self.deadline.start(300000)

    def focus_changed(self, state):
        if state != Qt.ApplicationActive and self.loaded:
            self.lock()

    def lock(self):
        if self.data["guardVault"] and not self.locking and not self.finished:
            self.locking = True
            self.ocr.shutdown()
            self.window.hide()
            self.requestClose.emit(True)
            QTimer.singleShot(
                30000,
                lambda: (
                    self.lockFailed("Nie udało się zapisać kartki przed blokadą.")
                    if not self.finished
                    else None
                ),
            )

    @Slot(result=str)
    def initial(self):
        return json.dumps(self.data, ensure_ascii=True)

    @Slot()
    def ready(self):
        self.loaded = True
        if self.app.applicationState() != Qt.ApplicationActive:
            QTimer.singleShot(
                1000, lambda: self.focus_changed(self.app.applicationState())
            )

    @Slot(str)
    def calculate(self, raw):
        if self.worker or self.data["readOnly"]:
            return
        proc = QProcess(self)
        self.worker = proc
        args = [] if getattr(sys, "frozen", False) else [__file__]
        timer = QTimer(proc, singleShot=True)
        timer.timeout.connect(proc.kill)

        def completed(*_):
            if self.worker is not proc:
                return
            self.worker = None
            timer.stop()
            output = bytes(proc.readAllStandardOutput())
            try:
                result = json.loads(output) if proc.exitCode() == 0 else None
            except ValueError:
                result = None
            if not isinstance(result, list):
                result = {"error": "Obliczenie przekroczyło limit czasu lub pamięci."}
            self.mathResult.emit(json.dumps(result, ensure_ascii=True))
            proc.deleteLater()

        proc.finished.connect(completed)
        proc.errorOccurred.connect(
            lambda err: completed() if err == QProcess.FailedToStart else None
        )
        proc.start(sys.executable, args + ["--math"])
        proc.write(raw.encode("utf-8"))
        proc.closeWriteChannel()
        timer.start(15000)

    def packet(self, raw):
        if not raw or self.data["readOnly"]:
            return {}
        result = json.loads(raw)
        scene = json.dumps(
            result["scene"], ensure_ascii=False, separators=(",", ":")
        ).encode()
        files = [
            {
                "mime": "application/vnd.notatnik.sheet+json",
                "data": base64.b64encode(scene).decode(),
            }
        ]
        files.extend(
            {"mime": "image/jpeg", "page": page["page"], "data": page["data"]}
            for page in result["pages"]
        )
        return {"title": result["title"], "files": files}

    @Slot()
    def ocrQueryState(self):
        self.ocr.query_state()

    @Slot(str)
    def ocrEnable(self, preset):
        if self.data["readOnly"] or self.finished:
            return
        self.ocr.enable(preset or None)

    @Slot()
    def ocrDisable(self):
        self.ocr.disable()

    @Slot(str)
    def ocrRecognize(self, raw):
        if self.data["readOnly"] or self.finished:
            return
        try:
            req = json.loads(raw)
        except ValueError:
            return
        self.ocr.recognize(req)

    @Slot(str)
    def ocrCancel(self, job_id):
        self.ocr.cancel(job_id or "")

    @Slot(str)
    def checkpoint(self, raw):
        if not self.finished and not self.locking:
            self.emit(
                json.dumps(
                    {**self.packet(raw), "checkpoint": True, "lock": False},
                    separators=(",", ":"),
                )
            )

    @Slot(str, bool)
    def finish(self, raw, lock):
        self.end({**self.packet(raw), "lock": self.locking or lock})

    @Slot(str)
    def lockFailed(self, message):
        self.end({"lock": True, "error": message})

    def end(self, packet):
        if self.finished:
            return
        self.finished = True
        self.deadline.stop()
        if self.pulse is not None:
            self.pulse.stop()
        self.ocr.shutdown()
        self.emit(json.dumps(packet, ensure_ascii=True, separators=(",", ":")))
        self.window.hide()
        self.window.close()
        QTimer.singleShot(0, self.app.quit)


def main():
    data = json.loads(sys.stdin.buffer.readline())
    encoded = data.pop("document")
    data["isNew"] = not encoded
    data["scene"] = (
        json.loads(base64.b64decode(encoded))
        if encoded
        else {"version": 1, "elements": [], "files": {}}
    )
    if data["scene"].get("version") != 1 or not (ASSETS / "app.js").is_file():
        raise ValueError("Brakuje edytora lub format kartki jest nieobsługiwany")

    app = QApplication(sys.argv)
    app.setApplicationName("Notatnik")
    app.setQuitOnLastWindowClosed(False)
    window = Window()
    profile = QWebEngineProfile(window)
    policy = LocalResources(profile)
    profile.setUrlRequestInterceptor(policy)
    page = SheetPage(profile, window)
    window.setPage(page)
    page.settings().setAttribute(
        QWebEngineSettings.LocalContentCanAccessRemoteUrls, False
    )
    page.settings().setAttribute(QWebEngineSettings.JavascriptCanOpenWindows, False)
    channel = QWebChannel(page)
    bridge = Bridge(data, app, window)
    # The parent holds the pipe until this window exits. An abnormal parent exit
    # must also close any plaintext sheet and its off-the-record browser profile.
    def watch_parent():
        if not os.read(sys.stdin.fileno(), 1) and not bridge.finished:
            bridge.ocr.shutdown()
            os._exit(1)

    threading.Thread(target=watch_parent, daemon=True).start()
    pulse = QTimer(window)
    pulse.timeout.connect(bridge.heartbeat)
    pulse.start(2000)
    bridge.pulse = pulse
    window.bridge = bridge
    channel.registerObject("sheet", bridge)
    page.setWebChannel(channel)
    page.renderProcessTerminated.connect(
        lambda *_: bridge.end(
            {"error": "Proces kartki został przerwany.", "lock": data["guardVault"]}
        )
    )
    page.loadFinished.connect(
        lambda ok: None if ok else bridge.lockFailed("Nie udało się uruchomić kartki.")
    )
    QTimer.singleShot(
        25000,
        lambda: (
            bridge.lockFailed("Edytor kartki nie odpowiedział.")
            if not bridge.loaded
            else None
        ),
    )
    window.setWindowTitle("Kartka · Notatnik")
    window.resize(app.primaryScreen().availableGeometry().size())
    window.showFullScreen()
    window.load(QUrl.fromLocalFile(str(ASSETS / "index.html")))
    app.exec()


if __name__ == "__main__":
    main()
