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


def launch(executable: Path, root: Path):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = dict(os.environ)
    env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
        f"--remote-debugging-port={port} --remote-debugging-address=127.0.0.1"
    )
    if env.get("GITHUB_ACTIONS") == "true":
        # The hosted Windows desktop may not offer a hardware graphics context.
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] += " --disable-gpu"
    env["WEBVIEW2_USER_DATA_FOLDER"] = str(root.parent / "profile")
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 0
    proc = subprocess.Popen([str(executable.resolve()), "--scan", str(root)],
                            env=env, startupinfo=startup)
    return proc, port


def attach(pw, proc, port):
    endpoint = f"http://127.0.0.1:{port}"
    local = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"Unexpected exit {proc.returncode}")
        try:
            with local.open(endpoint + "/json/version", timeout=0.4):
                break
        except (OSError, TimeoutError):
            time.sleep(0.1)
    else:
        if os.environ.get("GITHUB_ACTIONS") == "true":
            from windows_tray_smoke import own_windows
            print("Visible test handles", sorted(own_windows(proc.pid)))
        raise TimeoutError("The test WebView2 instance did not start. Check runtime installation and desktop access.")
    browser = pw.chromium.connect_over_cdp(endpoint, timeout=15000)
    context = browser.contexts[0]
    page = context.pages[0] if context.pages else context.wait_for_event("page")
    page.set_default_timeout(12000)
    return browser, page


def run(executable: Path, recycle: bool) -> None:
    with tempfile.TemporaryDirectory(prefix="luma-smoke-", ignore_cleanup_errors=True) as tmp:
        root = Path(tmp) / "测试库"
        corpus(root)
        proc, port = launch(executable, root)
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

                entry = p.locator(".map-entry .entry-main").filter(has_text="工作目录")
                entry.click(button="right")
                menu = p.locator("#context")
                expect(menu).to_be_visible()
                expect(menu.locator(":focus")).to_contain_text("进入目录")
                p.keyboard.press("ArrowDown")
                p.keyboard.press("Enter")
                expect(p.locator("#dialog-title")).to_have_text("目录详情")
                expect(menu).not_to_be_visible()
                p.keyboard.press("Escape")
                entry.focus()
                p.keyboard.press("Shift+F10")
                expect(menu).to_be_visible()
                p.keyboard.press("End")
                expect(menu.locator(":focus")).to_contain_text("加入清理清单")
                p.keyboard.press("Escape")
                expect(entry).to_be_focused()
                p.set_viewport_size({"width": 880, "height": 610})
                p.locator(".map-entry").last.click(button="right", position={"x": 2, "y": 10})
                expect(menu).to_be_visible()
                assert menu.evaluate("""el => {
                    const r = el.getBoundingClientRect()
                    return r.left >= 0 && r.top >= 0 && r.bottom <= innerHeight && r.right <= innerWidth
                }""")
                menu.locator('[data-action="ai-item"]').click()
                expect(p.locator("#context-preview")).to_contain_text("empty")
                expect(p.locator("#ai-send")).to_be_disabled()
                expect(p.locator(".ai-welcome h3")).to_have_text("empty")
                p.locator("#ai-preview summary").click()
                expect(p.locator("#context-preview")).to_be_visible()
                p.keyboard.press("Escape")
                expect(p.locator("#context-preview")).not_to_be_visible()
                go("ai-prompt", 0)
                assert "用途" in p.locator("#ai-question").input_value()
                for selector in ("#ai-question", "#ai-send", ".ai-prompts"):
                    expect(p.locator(selector)).to_be_in_viewport()
                p.keyboard.press("Escape")
                go("preferences")
                expect(p.locator(".dlg-bottom")).to_be_in_viewport()
                go("ai-config")
                expect(button("ai-save")).to_be_in_viewport()
                p.keyboard.press("Escape")
                p.set_viewport_size({"width": 1220, "height": 810})
                step("Context menu, keyboard focus, edge placement and compact windows")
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
                p.locator(".ask-group").click()
                preview = p.locator("#context-preview")
                for value in ("下列项目内容相同", "same-0.bin", "same-1.bin"):
                    expect(preview).to_contain_text(value)
                p.locator("#ai-context").select_option("page")
                expect(p.locator("#ai-names")).to_be_visible()
                expect(preview).not_to_contain_text("下列项目内容相同")
                p.locator("#ai-names").uncheck()
                expect(preview).not_to_contain_text("same-")
                expect(p.locator(".ai-welcome h3")).to_contain_text("已隐藏名称")
                expect(preview).to_contain_text("逻辑字节")
                p.keyboard.press("Escape")
                step("Per-group and per-page AI previews with optional file names")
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
                expect(p.locator(".confirm-list")).to_contain_text("same-1.bin")
                expect(p.locator(".dlg-bottom [data-action=close]")).to_be_focused()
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
