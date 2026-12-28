"""Local-only integration check for the LumaDisk AI boundary, run on Windows.

Starts a fresh WebView2 profile, a temporary test directory and a loopback
server. No external API, credentials, or OS vault required.
"""
from __future__ import annotations

import argparse
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import tempfile
from threading import Event, Thread

from playwright.sync_api import expect, sync_playwright
from windows_smoke import attach, launch


class FakeProvider(BaseHTTPRequestHandler):
    requests: list[tuple] = []
    slow_started = Event()
    release_response = Event()

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.requests.append((self.path, self.headers["Authorization"], body))
        prompt = body["messages"][-1]["content"]
        content = '<button data-action="apply">回收</button><img src=x onerror="window.bad=true">'
        message = {"role": "assistant", "content": content}
        if "wait-now" in prompt:
            self.slow_started.set()
            self.release_response.wait(timeout=10)
        if "ask-tool" in prompt:
            message["tool_calls"] = [{"function": {"name": "recycle"}}]
        data = json.dumps({"choices": [{"message": message}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except (ConnectionError, OSError):
            pass


def run(exe: Path):
    results = []
    mock = ThreadingHTTPServer(("127.0.0.1", 0), FakeProvider)
    thread = Thread(target=mock.serve_forever, daemon=True)
    thread.start()
    local = f"http://127.0.0.1:{mock.server_port}/compat/v1"
    requests = FakeProvider.requests

    def ok(name):
        results.append({"name": name, "status": "passed"})

    try:
        with tempfile.TemporaryDirectory(prefix="lumadisk-ai-", ignore_cleanup_errors=True) as tmp:
            root = Path(tmp) / "NotPartOfThePrompt"
            root.mkdir()
            file = root / "private-项目.txt"
            file.write_text("never transmitted body", encoding="utf-8")
            proc, port = launch(exe, root)
            try:
                with sync_playwright() as pw:
                    browser, p = attach(pw, proc, port)
                    errors = []
                    p.on("pageerror", lambda ex: errors.append(str(ex)))

                    def click(action):
                        p.locator(f'[data-action="{action}"]').first.click()

                    def send(question):
                        p.locator("#ai-question").fill(question)
                        click("ai-send")

                    p.locator(".map-entry .entry-main").first.click()
                    expect(p.locator(".preview pre")).to_contain_text("never transmitted")
                    click("ai-item")
                    expect(p.locator("#context-preview")).to_contain_text(file.name)
                    expect(p.locator("#ai-send")).to_be_disabled()
                    click("ai-config")
                    p.locator("#ai-url").fill(local)
                    p.locator("#ai-model").fill("local-test")
                    p.locator("#ai-key").fill("test-example-key")
                    assert not requests
                    click("ai-test")
                    expect(p.locator("#connection-status")).to_contain_text("已连接", timeout=20000)
                    assert len(requests) == 1
                    route, auth, body = requests[-1]
                    assert route == "/compat/v1/chat/completions"
                    assert auth == "Bearer test-example-key"
                    assert body["model"] == "local-test" and "tools" not in body
                    assert "只读" in body["messages"][0]["content"]
                    assert file.name not in str(body) and "test-example-key" not in str(body)
                    assert "test-example-key" not in p.evaluate("JSON.stringify(localStorage)")
                    ok("Explicit loopback test, isolated key and read-only system prompt")
                    click("ai-save")
                    expect(p.locator("#ai-send")).to_be_enabled()
                    send("解释用途")
                    expect(p.locator(".ai-message.assistant")).to_contain_text("<button")
                    assert p.locator(".ai-message button,.ai-message img").count() == 0
                    assert not p.evaluate("Boolean(window.bad)")
                    assert file.name in str(requests[-1][2])
                    assert "扫描时距上次修改天数" in str(requests[-1][2])
                    assert "时间戳" not in str(requests[-1][2])
                    assert root.name not in str(requests[-1][2]) and "never transmitted" not in str(requests[-1][2])
                    expect(p.locator("#nav-count")).to_have_text("0")
                    ok("File context has no path or content, returned HTML stays text")
                    p.locator("#ai-names").uncheck()
                    expect(p.locator("#context-preview")).not_to_contain_text(file.name)
                    send("匿名分析")
                    expect(p.locator(".ai-message.assistant")).to_have_count(2)
                    expect(p.locator("#ai-send")).to_be_visible()
                    assert file.name not in str(requests[-1][2])
                    assert len(requests[-1][2]["messages"]) == 2
                    ok("Anonymized attributes and history disabled by default")
                    p.locator("#ai-history").check()
                    send("跟进问题")
                    expect(p.locator("#ai-send")).to_be_visible()
                    assert len(requests[-1][2]["messages"]) == 6
                    p.locator("#ai-context").select_option("none")
                    expect(p.locator("#ai-history")).not_to_be_checked()
                    send("ask-tool")
                    expect(p.locator("#ai-error")).to_contain_text("已拒绝工具调用")
                    assert requests[-1][2]["messages"][-1]["content"] == "ask-tool"
                    assert file.read_text(encoding="utf-8") == "never transmitted body"
                    ok("Opt-in history, no-data mode and rejected tool requests")
                    send("wait-now")
                    assert FakeProvider.slow_started.wait(timeout=5)
                    click("ai-stop")
                    expect(p.locator("#ai-error")).to_contain_text("已停止等待")
                    FakeProvider.release_response.set()
                    click("ai-config")
                    p.locator("#ai-url").fill(local + "/other")
                    click("ai-save")
                    expect(p.locator("#connection-status")).to_contain_text("接口地址已变化")
                    assert len(requests) == 6
                    click("ai-forget")
                    expect(p.locator("#connection-status")).to_contain_text("已清除")
                    assert p.evaluate("localStorage.getItem('luma.connection')") is None
                    ok("Cancellation, endpoint binding and forgetting a connection")

                    p.locator("#ai-url").fill(local)
                    p.locator("#ai-model").fill("local-test")
                    p.locator("#ai-key").fill("only-until-exit")
                    click("ai-save")
                    expect(p.locator("#ai-question")).to_be_visible()
                    p.reload()
                    expect(p.locator(".map-entry")).to_have_count(1)
                    click("ai-open")
                    expect(p.locator("#ai-error")).to_contain_text("临时密钥")
                    expect(p.locator("#ai-send")).to_be_disabled()
                    click("ai-config")
                    click("ai-test")
                    expect(p.locator("#connection-status")).to_contain_text("临时密钥")
                    assert len(requests) == 6
                    p.locator("#ai-nokey").check()
                    expect(p.locator("#ai-key")).to_be_disabled()
                    click("ai-test")
                    expect(p.locator("#connection-status")).to_contain_text("已连接")
                    assert len(requests) == 7 and requests[-1][1] is None
                    expect(p.locator("#ai-key")).to_be_enabled()
                    click("ai-forget")
                    expect(p.locator("#connection-status")).to_contain_text("已清除")
                    ok("Temporary credentials never persist or silently change to anonymous requests")
                    assert not errors, errors
                    browser.close()
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=10)
    finally:
        FakeProvider.release_response.set()
        mock.shutdown()
        mock.server_close()
    print(json.dumps(results, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    run(parser.parse_args().executable)
