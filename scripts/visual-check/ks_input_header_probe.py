import atexit
import json
import os
import socket
import subprocess
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def scenario(probe):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    server = subprocess.Popen(["node", "harness/e2e-server.mjs"], cwd=ROOT / "ui", env={**os.environ, "KS_E2E_PORT": str(port)}, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    atexit.register(lambda: (server.terminate(), server.wait(timeout=10)) if server.poll() is None else None)
    url = f"http://127.0.0.1:{port}/?preview=client-chat-test&chat_header="
    for _ in range(100):
        try:
            urllib.request.urlopen(url + "band", timeout=1).close()
            break
        except OSError:
            time.sleep(0.1)
    else:
        raise RuntimeError("하네스 서버가 시작되지 않았습니다")

    def visit(page, mode):
        page.goto(url + mode)
        page.locator(".ks-agent-chat-input-area").wait_for()
        page.wait_for_function("window.clientChatHarness?.chatState()?.loading === false")
        return page.get_by_test_id("app-window-client-chat")

    def measure(page):
        return page.evaluate("""() => {
          const root = document.querySelector('[data-testid="app-window-client-chat"]');
          const rect = (selector) => {
            const el = root.querySelector(selector);
            if (!el) return null;
            const r = el.getBoundingClientRect();
            return {left:r.left, right:r.right, height:r.height};
          };
          const header = root.querySelector('.ks-agent-chat-input-header');
          const chat = root.querySelector('.ks-agent-chat');
          const h = getComputedStyle(header), c = getComputedStyle(chat);
          const sample = document.createElement('div');
          sample.style.background = 'var(--ks-color-surface)';
          chat.append(sample);
          const surface = getComputedStyle(sample).backgroundColor;
          sample.remove();
          return { panel:rect('.ks-data-tab-panel'), header:rect('.ks-agent-chat-input-header'),
            label:rect('.ks-agent-chat-input-header .ks-data-text'), history:rect('.ks-feed-entry'),
            input:rect('.ks-agent-chat-input-row'),
            headerBackground:h.backgroundColor, border:h.borderTopWidth, borderStyle:h.borderTopStyle,
            padding:[h.paddingTop,h.paddingRight,h.paddingBottom,h.paddingLeft], chatBackground:c.backgroundColor,
            surface,
            overflow:document.documentElement.scrollWidth - document.documentElement.clientWidth };
        }""")

    def near(a, b):
        return abs(a - b) <= 1

    def expanded(page, ctx):
        app = visit(page, "band")
        page.get_by_text("증거 3건", exact=True).wait_for()
        m = measure(page)
        page.screenshot(path=str(ctx["out"] / f"observed-{ctx['width']}-{ctx['theme']}.png"), animations="disabled")
        assert m["overflow"] == 0, m
        assert near(m["header"]["left"], m["panel"]["left"]) and near(m["header"]["right"], m["panel"]["right"]), m
        assert near(m["label"]["left"], m["history"]["left"]) and near(m["input"]["left"], m["history"]["left"]), m
        assert m["border"] == "1px" and m["borderStyle"] == "solid", m
        assert m["headerBackground"] == m["surface"] and m["chatBackground"] == "rgba(0, 0, 0, 0)", m
        (ctx["out"] / f"expanded-{ctx['width']}-{ctx['theme']}.json").write_text(json.dumps(m, ensure_ascii=False, indent=2), encoding="utf-8")
        return app

    def folded(page, ctx):
        app = expanded(page, ctx)
        page.get_by_role("button", name="접기", exact=True).click()
        page.get_by_role("button", name="펼치기", exact=True).wait_for()
        assert page.locator(".ks-list.is-strip").count() == 0
        return app

    def empty(page, ctx):
        visit(page, "band")
        page.get_by_text("증거 3건", exact=True).wait_for()
        band = measure(page)
        app = visit(page, "empty")
        m = measure(page)
        assert m["overflow"] == 0 and m["header"]["height"] == 0, m
        assert near(m["input"]["left"], band["input"]["left"]) and near(m["input"]["right"], band["input"]["right"]), (m, band)
        return app

    def agent(page, ctx):
        app = visit(page, "agent")
        page.get_by_text("상태 줄 · 사용량").wait_for()
        m = measure(page)
        assert m["overflow"] == 0, m
        assert m["headerBackground"] == "rgba(0, 0, 0, 0)" and m["border"] == "0px", m
        assert m["padding"] == ["4px", "12px", "4px", "12px"], m
        assert m["chatBackground"] == m["surface"], m
        return app

    def plain(page, ctx):
        app = visit(page, "plain")
        values = app.locator(".ks-agent-chat").evaluate("""el => {
          const chat = getComputedStyle(el), row = el.querySelector('.ks-agent-chat-input-area');
          const panel = el.closest('.ks-data-tab-panel');
          return {background:chat.backgroundColor, left:el.getBoundingClientRect().left,
            panelLeft:panel.getBoundingClientRect().left, inputPadding:getComputedStyle(row).paddingLeft,
            header:!!el.querySelector('.ks-agent-chat-input-header'),
            overflow:document.documentElement.scrollWidth - document.documentElement.clientWidth};
        }""")
        assert not values["header"] and near(values["left"] - values["panelLeft"], 12), values
        assert values["inputPadding"] == "0px" and values["background"] != "rgba(0, 0, 0, 0)" and values["overflow"] == 0, values
        return app

    def resized(page, ctx):
        app = expanded(page, ctx)
        page.set_viewport_size({"width": 390, "height": 844})
        m = measure(page)
        assert m["overflow"] == 0 and near(m["header"]["left"], m["panel"]["left"]) and near(m["header"]["right"], m["panel"]["right"]), m
        return app

    probe.state("expanded", expanded, widths=[1440, 390], themes=["light", "dark"])
    probe.state("folded", folded, widths=[390], themes=["light", "dark"])
    probe.state("empty", empty, widths=[1440, 390], themes=["light", "dark"])
    probe.state("agent", agent, widths=[1440, 390], themes=["light", "dark"])
    probe.state("plain", plain, widths=[1440, 390], themes=["light", "dark"])
    probe.state("resized", resized, widths=[1440], themes=["dark"])
