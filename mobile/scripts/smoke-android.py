"""Verify an installed standalone build on an isolated Android emulator."""
import re
import subprocess
import time
import xml.etree.ElementTree as ET

PACKAGE = "pl.notatnik.app"


def adb(*args):
    return subprocess.check_output(["adb", *args], text=True, timeout=30)


def element(label, **attributes):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        try:
            adb("shell", "uiautomator", "dump", "/data/local/tmp/notatnik-screen.xml")
            root = ET.fromstring(adb("exec-out", "cat", "/data/local/tmp/notatnik-screen.xml"))
            for node in root.iter("node"):
                if label in (node.get("text"), node.get("content-desc")) and all(
                    node.get(name) == value for name, value in attributes.items()
                ):
                    return node
        except (ET.ParseError, subprocess.SubprocessError):
            pass
        time.sleep(0.4)
    raise SystemExit(f"Timed out waiting for {label!r}")


def tap(label, **attributes):
    bounds = element(label, **attributes).attrib["bounds"]
    left, top, right, bottom = map(int, re.findall(r"\d+", bounds))
    adb("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))


def launch():
    adb("shell", "am", "start", "-W", "-n", f"{PACKAGE}/.MainActivity")


def open_notes():
    tap("Biblioteka", clickable="true")
    tap("Wszystkie")


launch()
open_notes()
tap("Nowa notatka")
element("Gotowe")
element("Ukryj klawiaturę")
adb("shell", "input", "text", "NativeSmoke")
tap("Zadanie")
element("Zadanie", selected="true")
tap("Ukryj klawiaturę")
tap("Gotowe")
element("NativeSmoke")
adb("shell", "am", "force-stop", PACKAGE)
launch()
open_notes()
element("NativeSmoke")
