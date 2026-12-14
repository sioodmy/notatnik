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

from PySide6.QtCore import (
    QBuffer,
    QByteArray,
    QIODevice,
    QObject,
    QProcess,
    QRect,
    QSize,
    QTimer,
    QUrl,
    Qt,
    Signal,
    Slot,
)
from PySide6.QtGui import QColor, QImage, QPainter, QWindow
from PySide6.QtPdf import QPdfDocument, QPdfDocumentRenderOptions
from PySide6.QtWebChannel import QWebChannel
from PySide6.QtWebEngineCore import (
    QWebEnginePage,
    QWebEngineProfile,
    QWebEngineSettings,
    QWebEngineUrlRequestInterceptor,
)
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWidgets import QApplication, QFileDialog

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


def _image_to_data_url(image: QImage, prefer_png: bool = False, max_png_bytes: int = 380_000):
    """Composite QImage onto opaque white paper and encode cleanly to data URL."""
    w, h = image.width(), image.height()
    if w <= 0 or h <= 0:
        raise ValueError("Pusty obraz PDF.")
    canvas = QImage(w, h, QImage.Format_RGB32)
    canvas.fill(QColor(255, 255, 255))
    painter = QPainter(canvas)
    painter.drawImage(0, 0, image)
    painter.end()

    if prefer_png:
        ba = QByteArray()
        buf = QBuffer(ba)
        buf.open(QIODevice.WriteOnly)
        canvas.save(buf, "PNG")
        buf.close()
        raw = bytes(ba)
        if len(raw) <= max_png_bytes:
            return (
                "data:image/png;base64," + base64.b64encode(raw).decode("ascii"),
                "image/png",
            )

    ba = QByteArray()
    buf = QBuffer(ba)
    buf.open(QIODevice.WriteOnly)
    canvas.save(buf, "JPEG", 92)
    buf.close()
    raw = bytes(ba)
    return (
        "data:image/jpeg;base64," + base64.b64encode(raw).decode("ascii"),
        "image/jpeg",
    )


class PdfSession:
    """In-memory PDFium renderer backed by PySide6.QtPdf (never writes plaintext to disk)."""

    def __init__(self, parent=None):
        self.doc = QPdfDocument(parent)
        self._bytes = None
        self._buffer = None
        self.title = ""

    def close(self):
        self.doc.close()
        if self._buffer is not None:
            self._buffer.close()
        self._buffer = None
        self._bytes = None
        self.title = ""

    def load_bytes(self, title: str, raw: bytes):
        if not raw or b"%PDF-" not in raw[:1024]:
            raise ValueError("Wybrany plik nie jest poprawnym dokumentem PDF.")
        if len(raw) > 64 * 1024 * 1024:
            raise ValueError("Plik PDF przekracza limit 64 MiB.")
        self.close()
        self._bytes = QByteArray(raw)
        self._buffer = QBuffer(self._bytes)
        self._buffer.open(QIODevice.ReadOnly)
        err = self.doc.load(self._buffer)
        if err not in (None, QPdfDocument.Error.None_) or self.doc.pageCount() <= 0:
            self.close()
            raise ValueError("Nie udało się wczytać pliku PDF.")
        self.title = title or "Lista zadań.pdf"
        pages = []
        for i in range(self.doc.pageCount()):
            sz = self.doc.pagePointSize(i)
            pages.append(
                {
                    "w": round(max(1.0, float(sz.width())), 1),
                    "h": round(max(1.0, float(sz.height())), 1),
                }
            )
        return {
            "ok": True,
            "title": self.title,
            "pageCount": self.doc.pageCount(),
            "pages": pages,
        }

    def render_page(self, page_index: int, target_width: int):
        count = self.doc.pageCount()
        if count <= 0 or page_index < 0 or page_index >= count:
            raise ValueError("Nieprawidłowy numer strony PDF.")
        pt = self.doc.pagePointSize(page_index)
        pt_w = max(1.0, float(pt.width()))
        pt_h = max(1.0, float(pt.height()))
        w = max(240, min(1800, int(target_width)))
        h = max(240, min(2600, int(round(w * (pt_h / pt_w)))))
        img = self.doc.render(page_index, QSize(w, h))
        if img.isNull():
            raise ValueError("Nie udało się wyrenderować strony PDF.")
        data_url, mime = _image_to_data_url(img, prefer_png=False)
        return {
            "ok": True,
            "pageIndex": page_index,
            "dataURL": data_url,
            "mimeType": mime,
            "width": img.width(),
            "height": img.height(),
            "ptWidth": pt_w,
            "ptHeight": pt_h,
        }

    def crop_region(
        self, page_index: int, nx: float, ny: float, nw: float, nh: float
    ):
        count = self.doc.pageCount()
        if count <= 0 or page_index < 0 or page_index >= count:
            raise ValueError("Nieprawidłowy numer strony PDF.")
        nx = max(0.0, min(0.995, float(nx)))
        ny = max(0.0, min(0.995, float(ny)))
        nw = max(0.01, min(1.0 - nx, float(nw)))
        nh = max(0.01, min(1.0 - ny, float(nh)))

        pt = self.doc.pagePointSize(page_index)
        pt_w = max(1.0, float(pt.width()))
        pt_h = max(1.0, float(pt.height()))

        # Render the clipped crop at crisp high DPI so tiny subscripts stay sharp
        scale = min(3.0, max(2.0, 1450.0 / max(pt_w * nw, 180.0)))
        full_w = max(400, min(4200, int(round(pt_w * scale))))
        full_h = max(400, min(5800, int(round(pt_h * scale))))

        cx = max(0, min(full_w - 2, int(round(nx * full_w))))
        cy = max(0, min(full_h - 2, int(round(ny * full_h))))
        cw = max(8, min(full_w - cx, int(round(nw * full_w))))
        ch = max(8, min(full_h - cy, int(round(nh * full_h))))

        # Cap output crop dimensions to keep notebook media compact
        max_dim = 1800
        if cw > max_dim or ch > max_dim:
            shrink = min(max_dim / cw, max_dim / ch)
            full_w = max(200, int(round(full_w * shrink)))
            full_h = max(200, int(round(full_h * shrink)))
            cx = max(0, min(full_w - 2, int(round(nx * full_w))))
            cy = max(0, min(full_h - 2, int(round(ny * full_h))))
            cw = max(8, min(full_w - cx, int(round(nw * full_w))))
            ch = max(8, min(full_h - cy, int(round(nh * full_h))))

        opts = QPdfDocumentRenderOptions()
        opts.setScaledSize(QSize(full_w, full_h))
        opts.setScaledClipRect(QRect(cx, cy, cw, ch))
        img = self.doc.render(page_index, QSize(cw, ch), opts)
        if img.isNull():
            raise ValueError("Nie udało się wyciąć fragmentu PDF.")
        data_url, mime = _image_to_data_url(img, prefer_png=True)
        return {
            "ok": True,
            "pageIndex": page_index,
            "dataURL": data_url,
            "mimeType": mime,
            "width": img.width(),
            "height": img.height(),
        }


class Bridge(QObject):
    mathResult = Signal(str)
    requestClose = Signal(bool)
    ocrStateChanged = Signal(str)
    ocrResult = Signal(str)
    pdfLoaded = Signal(str)
    pdfPageRendered = Signal(str)
    pdfCropResult = Signal(str)
    parentCommand = Signal(str)

    def __init__(self, data, app, window, reveal_fn):
        super().__init__(window)
        self.data, self.app, self.window = data, app, window
        self._reveal_fn = reveal_fn
        self.loaded = self.locking = self.finished = False
        self.dialog_open = False
        self.embedded = False
        self.worker = None
        self.pulse = None
        self.pdf = PdfSession(self)
        self.ocr = OcrManager(
            lambda st: self.ocrStateChanged.emit(json.dumps(st, ensure_ascii=True)),
            lambda res: self.ocrResult.emit(json.dumps(res, ensure_ascii=True)),
        )
        self.deadline = QTimer(self, singleShot=True)
        self.deadline.timeout.connect(self.lock)
        self.deadline.start(300000)
        self._embed_blur_timer = QTimer(self, singleShot=True)
        self._embed_blur_timer.timeout.connect(self.lock)
        app.applicationStateChanged.connect(self.focus_changed)
        self.parentCommand.connect(self._handle_parent_command)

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

    @Slot(str)
    def _handle_parent_command(self, raw):
        if self.finished:
            return
        try:
            cmd = json.loads(raw)
        except ValueError:
            return
        kind = cmd.get("type")
        if kind == "resize":
            self._embed_blur_timer.stop()
            w = int(cmd.get("width") or 0)
            h = int(cmd.get("height") or 0)
            if w >= 200 and h >= 160:
                if self.embedded:
                    self.window.setGeometry(0, 0, w, h)
                else:
                    self.window.resize(w, h)
        elif kind == "reveal":
            self._reveal_fn()
        elif kind == "focus":
            self._embed_blur_timer.stop()
            self.window.raise_()
            self.window.activateWindow()
            self.window.setFocus()
        elif kind == "close":
            if self.loaded and not self.finished:
                self.requestClose.emit(False)
            else:
                self.end({"lock": False})
        elif kind == "notePdfData":
            err = cmd.get("error")
            if err:
                self.pdfLoaded.emit(json.dumps({"ok": False, "error": err}, ensure_ascii=True))
                return
            try:
                raw_bytes = base64.b64decode(cmd.get("data") or "")
                info = self.pdf.load_bytes(cmd.get("title") or "Dokument PDF", raw_bytes)
                info["sourceId"] = cmd.get("id")
                self.pdfLoaded.emit(json.dumps(info, ensure_ascii=True))
            except Exception as exc:
                self.pdfLoaded.emit(
                    json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=True)
                )

    @Slot()
    def activity(self):
        self.deadline.start(300000)

    def focus_changed(self, state):
        if self.dialog_open:
            return
        if state == Qt.ApplicationActive:
            self._embed_blur_timer.stop()
            return
        if self.loaded:
            if self.embedded:
                self._embed_blur_timer.start(450)
            else:
                self.lock()

    def lock(self):
        if self.data["guardVault"] and not self.locking and not self.finished:
            self.locking = True
            self.ocr.shutdown()
            self.pdf.close()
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
        self.emit("ready")
        if self.data.get("waitReveal"):
            # Reveal promptly if parent already finished its morph (with safety cap)
            QTimer.singleShot(260, self._reveal_fn)
        if self.app.applicationState() != Qt.ApplicationActive:
            QTimer.singleShot(
                1000, lambda: self.focus_changed(self.app.applicationState())
            )

    @Slot()
    def pdfOpenDialog(self):
        if self.finished:
            return
        self.dialog_open = True
        try:
            path, _ = QFileDialog.getOpenFileName(
                self.window,
                "Wybierz plik PDF z zadaniami",
                str(Path.home()),
                "Dokumenty PDF (*.pdf)",
            )
        finally:
            self.dialog_open = False
            self.deadline.start(300000)
            self.window.activateWindow()
        if not path:
            self.pdfLoaded.emit(json.dumps({"ok": False, "cancelled": True}, ensure_ascii=True))
            return
        try:
            p = Path(path)
            raw = p.read_bytes()
            info = self.pdf.load_bytes(p.name, raw)
            self.pdfLoaded.emit(json.dumps(info, ensure_ascii=True))
        except Exception as exc:
            self.pdfLoaded.emit(
                json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=True)
            )

    @Slot(str)
    def pdfOpenNoteAttachment(self, media_id):
        if self.finished or not media_id:
            return
        self.emit(
            json.dumps({"requestNotePdf": media_id}, ensure_ascii=True, separators=(",", ":"))
        )

    @Slot(str, str)
    def pdfLoadBase64(self, title, b64):
        if self.finished:
            return
        try:
            raw = base64.b64decode(b64)
            info = self.pdf.load_bytes(title or "Lista zadań.pdf", raw)
            self.pdfLoaded.emit(json.dumps(info, ensure_ascii=True))
        except Exception as exc:
            self.pdfLoaded.emit(
                json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=True)
            )

    @Slot(int, int)
    def pdfRenderPage(self, page_index, target_width):
        if self.finished:
            return
        try:
            res = self.pdf.render_page(int(page_index), int(target_width))
            self.pdfPageRendered.emit(json.dumps(res, ensure_ascii=True))
        except Exception as exc:
            self.pdfPageRendered.emit(
                json.dumps(
                    {"ok": False, "pageIndex": int(page_index), "error": str(exc)},
                    ensure_ascii=True,
                )
            )

    @Slot(int, float, float, float, float)
    def pdfCropRegion(self, page_index, nx, ny, nw, nh):
        if self.finished:
            return
        try:
            res = self.pdf.crop_region(int(page_index), nx, ny, nw, nh)
            self.pdfCropResult.emit(json.dumps(res, ensure_ascii=True))
        except Exception as exc:
            self.pdfCropResult.emit(
                json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=True)
            )

    @Slot()
    def pdfClose(self):
        self.pdf.close()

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
        self.pdf.close()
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
        else {"version": 1, "elements": [], "files": {}, "markers": []}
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

    state = {"revealed": False, "embedded": False, "parent_qwin": None}

    def reveal_window():
        if state["revealed"] or bridge.finished:
            return
        state["revealed"] = True
        if state["embedded"]:
            w = int(data.get("windowWidth") or 1100)
            h = int(data.get("windowHeight") or 780)
            window.setGeometry(0, 0, w, h)
            window.show()
            window.raise_()
            window.activateWindow()
            window.setFocus()
        else:
            if data.get("isFullscreen"):
                window.showFullScreen()
            elif data.get("isMaximized"):
                window.showMaximized()
            elif data.get("windowWidth") and data.get("windowHeight"):
                window.resize(int(data["windowWidth"]), int(data["windowHeight"]))
                window.show()
            else:
                window.resize(app.primaryScreen().availableGeometry().size())
                window.showFullScreen()
            window.raise_()
            window.activateWindow()

    bridge = Bridge(data, app, window, reveal_window)

    # Try native parent-window embedding on X11 / Windows so canvas occupies 100%
    # of the Rust GPUI window without opening a separate OS window.
    parent_win_id = data.get("parentWinId")
    platform = data.get("platform")
    if parent_win_id and platform in ("xcb", "windows"):
        try:
            parent_qwin = QWindow.fromWinId(int(parent_win_id))
            if parent_qwin is not None:
                window.setWindowFlags(Qt.FramelessWindowHint)
                window.winId()
                child_handle = window.windowHandle()
                if child_handle is not None:
                    child_handle.setParent(parent_qwin)
                    w = int(data.get("windowWidth") or 1100)
                    h = int(data.get("windowHeight") or 780)
                    window.setGeometry(0, 0, w, h)
                    state["embedded"] = True
                    state["parent_qwin"] = parent_qwin
                    bridge.embedded = True
        except Exception:
            state["embedded"] = False
            bridge.embedded = False

    if data.get("waitReveal"):
        bridge.emit(json.dumps({"embedded": state["embedded"]}, separators=(",", ":")))

    # The parent holds the pipe until this window exits. Read newline-delimited
    # control commands (resize, reveal, focus, close, notePdfData); EOF means
    # abnormal parent exit, so tear down plaintext state immediately.
    def read_parent():
        stream = sys.stdin.buffer
        while True:
            line = stream.readline()
            if not line:
                if not bridge.finished:
                    bridge.ocr.shutdown()
                    os._exit(1)
                return
            try:
                text = line.decode("utf-8").strip()
            except UnicodeDecodeError:
                continue
            if text:
                bridge.parentCommand.emit(text)

    threading.Thread(target=read_parent, daemon=True).start()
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
    window.load(QUrl.fromLocalFile(str(ASSETS / "index.html")))
    if not data.get("waitReveal"):
        reveal_window()
    else:
        # Safety net: never leave the window hidden if parent reveal is delayed
        QTimer.singleShot(650, reveal_window)
    app.exec()


if __name__ == "__main__":
    main()
