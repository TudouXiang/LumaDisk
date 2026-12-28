"""Exercise the Windows package even on hosted desktops without a CDP endpoint.

Always require the real tray, a visible WebView2 renderer, native restore and
a clean WM_CLOSE. Run the full interactive suite when WebView2 exposes CDP.
"""
from __future__ import annotations

import argparse
import ctypes
import json
from pathlib import Path
import tempfile
import time
import urllib.request

import advisor_smoke
import windows_smoke
import windows_tray_smoke as tray

user = tray.user
user.EnumChildWindows.argtypes = [tray.wt.HWND, tray.callback, tray.wt.LPARAM]
user.IsIconic.argtypes = [tray.wt.HWND]
WM_SYSCOMMAND, SC_MINIMIZE = 0x0112, 0xF020


def wait_minimized(main, expected):
    for _ in range(100):
        if bool(user.IsIconic(main)) == expected:
            return
        time.sleep(0.05)
    raise TimeoutError(f"Window did not change minimized state to {expected}")


def visible_children(main):
    result = {}

    @tray.callback
    def collect(hwnd, _):
        if user.IsWindowVisible(hwnd):
            name = ctypes.create_unicode_buffer(200)
            user.GetClassNameW(hwnd, name, len(name))
            result[name.value] = tray.owner(hwnd)
        return True

    user.EnumChildWindows(main, collect, 0)
    return result


def native(executable: Path):
    local = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with tempfile.TemporaryDirectory(prefix="luma-native-", ignore_cleanup_errors=True) as tmp:
        root = Path(tmp) / "example"
        windows_smoke.corpus(root)
        proc, port = windows_smoke.launch(executable, root)

        def owned(handle):
            if proc.poll() is not None or tray.owner(handle) != proc.pid:
                raise RuntimeError("Unexpected test window owner")
            return handle

        try:
            end = time.monotonic() + 35
            while time.monotonic() < end:
                if proc.poll() is not None:
                    raise RuntimeError(f"Unexpected application exit {proc.returncode}")
                handles = tray.own_windows(proc.pid)
                main = handles.get("main")
                children = visible_children(main) if main else {}
                if (main and user.IsWindowVisible(main) and "tray" in handles
                        and children.get("WRY_WEBVIEW") == proc.pid
                        and children.get("Chrome_RenderWidgetHostHWND") not in (None, 0, proc.pid)):
                    break
                time.sleep(0.2)
            else:
                raise RuntimeError(f"Missing test windows: {sorted(handles)}, {sorted(children)}")
            # Browser policies on some hosts prevent a loopback CDP listener.
            # Never change system policies or the shipped application's settings.
            ready = False
            for _ in range(20):
                try:
                    with local.open(f"http://127.0.0.1:{port}/json/version", timeout=0.5) as f:
                        ready = bool(json.load(f).get("webSocketDebuggerUrl"))
                    if ready:
                        break
                except (OSError, ValueError):
                    pass
                time.sleep(0.2)
            if not user.PostMessageW(owned(main), WM_SYSCOMMAND, SC_MINIMIZE, 0):
                raise ctypes.WinError(ctypes.get_last_error())
            wait_minimized(main, True)
            if not user.PostMessageW(owned(handles["tray"]), tray.TRAY_CALLBACK, 0, tray.WM_LBUTTONUP):
                raise ctypes.WinError(ctypes.get_last_error())
            wait_minimized(main, False)
            tray.wait_visible(main, True)
            if not user.PostMessageW(owned(main), tray.WM_CLOSE, 0, 0):
                raise ctypes.WinError(ctypes.get_last_error())
            if proc.wait(timeout=12) != 0:
                raise RuntimeError(f"Unexpected exit {proc.returncode}")
            print("Visible WebView2 renderer, native tray restore and clean exit passed")
            return ready
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    binary = parser.parse_args().executable
    if native(binary):
        windows_smoke.run(binary, recycle=False)
        advisor_smoke.run(binary)
        tray.run(binary)
    else:
        print("::notice::No WebView2 debugging endpoint. Interactive tests require a CDP-enabled desktop.")
