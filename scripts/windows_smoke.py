"""Exercise a real LumaDisk WebView2 instance using a private CDP profile.

Requires Python 3.10+, playwright and Windows. No separate browser download.
Only the opt-in --recycle flag moves one generated fixture to the Recycle Bin.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.request

from playwright.sync_api import expect, sync_playwright


def corpus(root: Path) -> None:
    root.mkdir()
    work, archive = root / "工作目录", root / "历史备份"
    work.mkdir()
    archive.mkdir()
    for i in range(92):
        (work / f"文字记录 {i:03d}.txt").write_text("plain text <b>safe</b> " + str(i), encoding="utf-8")
    data = b"disposable UI test\n" * 70000
    for i, folder in enumerate([work, archive]):
        copy = folder / f"same-{i}.bin"
        copy.write_bytes(data)
        stamp = time.time() - 86400 * (400 if i else 5)
        os.utime(copy, (stamp, stamp))
    distinct = root / "different.bin"
    distinct.write_bytes(data[:-1] + b"*")
    (root / "empty").mkdir()


def attach(pw, proc, port):
    endpoint = f"http://127.0.0.1:{port}"
    for _ in range(300):
        if proc.poll() is not None:
            raise RuntimeError(f"Unexpected exit {proc.returncode}")
        try:
            with urllib.request.urlopen(endpoint + "/json/version", timeout=0.4):
                break
        except (OSError, TimeoutError):
            time.sleep(0.1)
    browser = pw.chromium.connect_over_cdp(endpoint, timeout=15000)
    context = browser.contexts[0]
    page = context.pages[0] if context.pages else context.wait_for_event("page")
    page.set_default_timeout(12000)
    return browser, page


def run(executable: Path, recycle: bool) -> None:
    with tempfile.TemporaryDirectory(prefix="luma-smoke-", ignore_cleanup_errors=True) as tmp:
        root = Path(tmp) / "测试库"
        corpus(root)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = dict(os.environ)
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
            f"--remote-debugging-port={port} --remote-debugging-address=127.0.0.1"
        )
        env["WEBVIEW2_USER_DATA_FOLDER"] = str(Path(tmp) / "profile")
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = 0
        proc = subprocess.Popen([str(executable.resolve()), "--scan", str(root)],
                                env=env, startupinfo=startup)
        checks = []
        try:
            with sync_playwright() as pw:
                browser, p = attach(pw, proc, port)
                errors = []
                p.on("pageerror", lambda err: errors.append(str(err)))

                def step(title):
                    checks.append({"name": title, "status": "passed"})

                def button(a, value=None):
                    arg = "" if value is None else f'[data-value="{value}"]'
                    return p.locator(f'[data-action="{a}"]{arg}').first

                def go(a, value=None):
                    button(a, value).click()

                expect(p.locator(".map-entry")).to_have_count(4, timeout=20000)
                expect(p.locator(".scope-info")).to_contain_text("95")
                step("Native scan with Unicode paths")
                p.locator(".map-entry .entry-main").filter(has_text="工作目录").click()
                expect(p.locator(".map-entry")).to_have_count(80)
                go("page", 80)
                expect(p.locator(".map-entry")).to_have_count(13)
                p.locator("#search").fill("文字记录 064")
                expect(p.locator(".map-entry")).to_have_count(1)
                p.locator(".map-entry .entry-main").click()
                expect(p.locator(".preview pre")).to_contain_text("<b>safe</b>")
                assert p.locator(".preview b").count() == 0
                go("close")
                p.keyboard.press("Alt+ArrowUp")
                expect(p.locator(".crumbs button")).to_have_count(1)
                step("Folder paging, search, text-only preview and keyboard navigation")

                for mode in ("grid", "donut", "list", "sunburst"):
                    go("mode", mode)
                    expect(button("mode", mode)).to_have_attribute("aria-pressed", "true")
                p.locator("#space").select_option("allocated")
                expect(p.locator("#space")).to_have_value("allocated")
                go("theme")
                expect(p.locator("html")).to_have_attribute("data-theme", "light")
                go("theme")
                step("Chart modes, allocated size and color themes")

                go("nav", "idle")
                p.locator("#min-size").fill("1")
                expect(p.locator(".file-entry")).to_have_count(1)
                expect(p.locator(".file-entry")).to_contain_text("same-1.bin")
                p.locator("#days").fill("0")
                p.locator("#kind").select_option("file")
                expect(p.locator(".file-entry")).to_have_count(3)
                step("Idle-item age, size and file-only filters")
                go("nav", "copies")
                go("find-duplicates")
                expect(p.locator(".group .file-entry")).to_have_count(2)
                expect(p.locator(".group .keep")).to_contain_text("same-0.bin")
                go("suggest")
                expect(p.locator("#nav-count")).to_have_text("1")
                p.locator("#keep").select_option("oldest")
                expect(p.locator(".group .keep")).to_contain_text("same-1.bin")
                go("suggest")
                expect(p.locator(".group .chosen")).to_have_count(1)
                expect(p.locator(".group .keep .chosen")).to_have_count(0)
                step("Duplicate selection changes keepers without selecting all copies")

                p.locator(".group .keep .toggle-item").click()
                go("nav", "tray")
                expect(p.locator(".explanation.warning")).to_contain_text("至少保留")
                expect(button("confirm")).to_be_disabled()
                p.locator(".file-entry").filter(has_text="same-0.bin").locator(".toggle-item").click()
                expect(button("confirm")).to_be_enabled()
                go("confirm")
                expect(p.locator("#dialog-title")).to_contain_text("回收站")
                p.keyboard.press("Escape")
                expect(p.locator("dialog")).not_to_be_visible()
                assert (root / "历史备份" / "same-1.bin").exists()
                step("All-copy protection and cancelling a cleanup")
                if recycle:
                    expect(p.locator(".file-entry")).to_have_count(1)
                    expect(p.locator(".file-entry")).to_contain_text(str(root / "历史备份" / "same-1.bin"))
                    go("confirm")
                    go("apply")
                    expect(p.locator("#dialog-title")).to_contain_text("已移入回收站", timeout=20000)
                    assert not (root / "历史备份" / "same-1.bin").exists()
                    assert (root / "工作目录" / "same-0.bin").exists()
                    step("Windows Recycle Bin, exactly one disposable copy")
                    go("scan-again")
                    expect(p.locator(".scope-info")).to_contain_text("94")
                else:
                    go("clear-selection")
                go("preferences")
                go("clear-index")
                go("do-clear")
                expect(p.locator("#scope")).to_contain_text("本地扫描")
                step("Clearing session data")
                assert not errors, errors
                browser.close()
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
        print(json.dumps(checks, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--recycle", action="store_true")
    opts = parser.parse_args()
    run(opts.executable, opts.recycle)
