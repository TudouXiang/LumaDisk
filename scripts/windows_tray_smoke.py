"""Windows tray integration for a disposable instance, no external UI driver.

Only dispatch messages to handles owned by the child. TRAY_CALLBACK and
the message window class follow the tray-icon version pinned in Cargo.lock.
Requires the same Python Playwright setup as windows_smoke.py.
"""
from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as wt
import json
from pathlib import Path
import tempfile
import time

from playwright.sync_api import Error as PlaywrightError, expect, sync_playwright

from windows_smoke import attach, corpus, launch

WM_CLOSE, TRAY_CALLBACK, WM_LBUTTONUP = 0x10, 6002, 0x0202
user = ctypes.WinDLL("user32", use_last_error=True)
callback = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user.EnumWindows.argtypes = [callback, wt.LPARAM]
user.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
user.IsWindowVisible.argtypes = [wt.HWND]


def owner(hwnd):
    pid = wt.DWORD()
    user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    return pid.value


def own_windows(pid):
    items = {}

    @callback
    def collect(hwnd, _):
        if owner(hwnd) == pid:
            name = ctypes.create_unicode_buffer(200)
            label = ctypes.create_unicode_buffer(200)
            user.GetClassNameW(hwnd, name, 200)
            user.GetWindowTextW(hwnd, label, 200)
            if name.value == "tray_icon_app":
                items["tray"] = hwnd
            elif label.value == "LumaDisk":
                items["main"] = hwnd
        return True

    user.EnumWindows(collect, 0)
    return items


def wait_visible(main, visible):
    for _ in range(125):
        if bool(user.IsWindowVisible(main)) == visible:
            return
        time.sleep(0.04)
    raise TimeoutError(f"Window did not change visibility to {visible}")


def run(executable: Path):
    checks = []

    def ok(name):
        checks.append({"name": name, "status": "passed"})

    with tempfile.TemporaryDirectory(prefix="luma-tray-", ignore_cleanup_errors=True) as tmp:
        root = Path(tmp) / "tray"
        corpus(root)
        proc, port = launch(executable, root)

        def post(handle, msg, code=0):
            if proc.poll() is not None or owner(handle) != proc.pid:
                raise RuntimeError("Refusing to send a message to a different instance")
            if not user.PostMessageW(handle, msg, 0, code):
                raise ctypes.WinError(ctypes.get_last_error())

        try:
            with sync_playwright() as pw:
                _, p = attach(pw, proc, port)
                expect(p.locator(".map-entry")).to_have_count(4, timeout=20000)
                handles = own_windows(proc.pid)
                main, tray = handles["main"], handles["tray"]

                def click(action):
                    p.locator(f'[data-action="{action}"]').first.click()

                def restore():
                    wait_visible(main, False)
                    post(tray, TRAY_CALLBACK, WM_LBUTTONUP)
                    wait_visible(main, True)

                click("preferences")
                p.locator("#pref-close").select_option("tray")
                click("close")
                p.wait_for_timeout(250)
                post(main, WM_CLOSE)
                restore()
                expect(p.locator(".map-entry")).to_have_count(4)
                ok("Close to native tray, restore with left click and retain scan")

                p.keyboard.press("Control+,")
                p.locator("#pref-close").select_option("exit")
                click("hide-window")
                restore()
                expect(p.locator("#modal")).not_to_be_visible()
                ok("Manual hide and restore independently of close preference")

                p.locator(".map-entry .toggle-item").first.click()
                expect(p.locator("#nav-count")).to_have_text("1")
                p.wait_for_timeout(200)
                post(main, WM_CLOSE)
                expect(p.locator("#dialog-title")).to_contain_text("退出")
                p.keyboard.press("Escape")
                expect(p.locator("#nav-count")).to_have_text("1")
                ok("Cancel exit and preserve pending selection")

                post(main, WM_CLOSE)
                expect(p.locator("#dialog-title")).to_contain_text("退出")
                try:
                    click("quit-app")
                except PlaywrightError:
                    # The process can close the CDP connection before the click returns.
                    pass
                assert proc.wait(timeout=8) == 0
                ok("Explicit exit stops process")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
    print(json.dumps(checks, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    run(parser.parse_args().executable)
