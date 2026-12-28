"""Check release binaries using a generated, disposable library.

The optional GUI probe runs only on a CI desktop. Linux uses a private Xvfb
display, macOS checks for an on-screen window belonging to the test process.
Windows uses windows_smoke.py, advisor_smoke.py and windows_tray_smoke.py.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def check_nsis(installed: Path, portable: Path):
    """Compare in memory. Never alter an executable on disk."""
    binary = portable.read_bytes()
    plain = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
    nsis = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
    if binary.count(plain) != 1 or installed.read_bytes() != binary.replace(plain, nsis, 1):
        raise RuntimeError("The NSIS payload differs beyond its required package type marker")
    print("NSIS payload exactly matches the portable build except for its package type")


def check_cli(cli: Path, root: Path):
    result = subprocess.run(
        [str(cli.resolve()), "--duplicates", "--min-bytes", "1", "--repeat", "2", "--", str(root)],
        check=True, stdout=subprocess.PIPE, timeout=30,
    )
    passes = [json.loads(line) for line in result.stdout.splitlines()]
    assert len(passes) == 2
    for r in passes:
        assert r["files"] == 3 and r["folders"] == 1 and not r["errors"]
        assert r["duplicates"]["groups"] == r["duplicates"]["extraFiles"] == 1
        assert r["peakResidentBytes"] > 0
    assert passes[1]["duplicates"]["cached"] >= 2
    print("CLI scan, duplicate check and cache reuse passed")


def check_x11(proc):
    # Run only on the isolated Xvfb display created for this CI step.
    from PIL import ImageChops, ImageGrab, ImageStat

    def capture():
        return ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")

    for _ in range(100):
        if proc.poll() is not None:
            raise RuntimeError(f"Desktop exited with code {proc.returncode}")
        windows = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--all", "--pid", str(proc.pid), "--name", "^LumaDisk$"],
            stdout=subprocess.PIPE, text=True, timeout=5,
        ).stdout.splitlines()
        if windows and ImageStat.Stat(capture()).stddev[0] > 12:
            break
        time.sleep(0.2)
    else:
        raise RuntimeError("Could not find a rendered LumaDisk window")
    subprocess.run(["xdotool", "windowfocus", "--sync", windows[0]], check=True, timeout=10)
    time.sleep(2)
    base = capture()
    subprocess.run(["xdotool", "key", "ctrl+comma"], check=True, timeout=10)
    time.sleep(1)
    delta = ImageStat.Stat(ImageChops.difference(base, capture()))
    if max(delta.mean) < 1.0:
        raise RuntimeError("Opening preferences did not change the desktop")
    subprocess.run(["xdotool", "key", "Escape"], check=True, timeout=10)
    time.sleep(1)
    if sum(ImageStat.Stat(ImageChops.difference(base, capture())).mean) >= sum(delta.mean):
        raise RuntimeError("Escape did not dismiss the dialog")
    print("Linux rendered window and preferences open/close passed")


def check_macos(proc):
    script = """
        import Foundation
        import CoreGraphics
        let pid = Int(CommandLine.arguments[1])!
        for _ in 0..<40 {
            if let rows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                     kCGNullWindowID) as? [[String:Any]] {
                for row in rows {
                    if row[kCGWindowOwnerPID as String] as? Int == pid,
                       row[kCGWindowLayer as String] as? Int == 0,
                       let rect = row[kCGWindowBounds as String] as? [String:Double],
                       (rect["Width"] ?? 0) >= 600, (rect["Height"] ?? 0) >= 400 {
                        print("Native macOS application window is visible")
                        exit(0)
                    }
                }
            }
            Thread.sleep(forTimeInterval:0.25)
        }
        exit(1)
    """
    subprocess.run(["swift", "-", str(proc.pid)], input=script, text=True, check=True, timeout=120)


def check_gui(executable: Path, root: Path):
    if os.environ.get("GITHUB_ACTIONS") != "true" or sys.platform not in ("darwin", "linux"):
        raise RuntimeError("--desktop requires the dedicated macOS or Xvfb packaging environment")
    proc = subprocess.Popen([str(executable.resolve()), "--scan", str(root)])
    try:
        if sys.platform == "linux":
            check_x11(proc)
        else:
            check_macos(proc)
        if proc.poll() is not None:
            raise RuntimeError(f"Desktop exited with code {proc.returncode}")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--nsis", nargs=2, type=Path, metavar=("INSTALLED", "PORTABLE"))
    args = parser.parse_args()
    if args.nsis:
        check_nsis(*args.nsis)
    with tempfile.TemporaryDirectory(prefix="lumadisk-package-") as tmp:
        root = Path(tmp) / "示例"
        (root / "archive").mkdir(parents=True)
        (root / "text-a.txt").write_bytes(b"same content")
        (root / "archive" / "text-b.txt").write_bytes(b"same content")
        (root / "other.txt").write_bytes(b"diff content")
        check_cli(args.cli, root)
        if args.desktop:
            check_gui(args.desktop, root)
        assert (root / "text-a.txt").read_bytes() == b"same content"
        assert (root / "archive" / "text-b.txt").read_bytes() == b"same content"


if __name__ == "__main__":
    main()
