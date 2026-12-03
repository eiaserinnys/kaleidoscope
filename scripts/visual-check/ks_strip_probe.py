import atexit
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
    env = {**os.environ, "KS_E2E_PORT": str(port)}
    server = subprocess.Popen(["node", "harness/e2e-server.mjs"], cwd=ROOT / "ui", env=env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    atexit.register(lambda: (server.terminate(), server.wait(timeout=10)) if server.poll() is None else None)
    url = f"http://127.0.0.1:{port}/?preview=data-views-test"
    for _ in range(100):
        try:
            urllib.request.urlopen(url, timeout=1).close()
            break
        except OSError:
            time.sleep(0.1)
    else:
        raise RuntimeError("하네스 서버가 시작되지 않았습니다")

    def visit(page, ctx):
        page.goto(url)
        tab = page.locator('[role="tab"]').filter(has_text="그림 띠")
        if tab.is_visible():
            tab.click()
        else:
            tab.locator("..").get_by_role("button", name="탭 더 보기").click()
            page.get_by_role("menuitem", name="그림 띠", exact=True).click()
        page.locator(".ks-list-strip").first.wait_for()
        return page.get_by_test_id("app-window-data-views-test")

    def strip(page):
        return page.locator(".ks-list.is-strip.is-small")

    def expanded(page, ctx):
        app = visit(page, ctx)
        video = strip(page).get_by_role("option", name="영상", exact=True)
        video.locator("img").wait_for()
        assert video.locator(".ks-list-image-icon svg").count() == 1
        assert video.get_by_text("0:12").count() == 1
        assert app.get_by_text("증거 6건").count() == 1
        if ctx["width"] < 500:
            page.wait_for_function("document.querySelector('.ks-list.is-small.fade-end') !== null")
            assert not strip(page).evaluate("el => el.classList.contains('fade-start')")
        return app

    def folded(page, ctx):
        app = expanded(page, ctx)
        page.get_by_role("button", name="접기", exact=True).click()
        pile = app.get_by_role("img", name="목록")
        pile.wait_for()
        assert pile.locator(".ks-media-thumbnail").count() == 3
        assert pile.locator("button, a, [tabindex]").count() == 0
        assert page.get_by_role("button", name="펼치기", exact=True).is_visible()
        return app

    def move_to_end(page):
        strip(page).evaluate("el => { el.scrollLeft = el.scrollWidth; }")
        page.get_by_role("option", name="포스터 없는 영상").wait_for()
        page.wait_for_function("document.querySelector('[aria-label=\"포스터 없는 영상\"] .ks-list-strip-chip') !== null")
        page.get_by_role("option", name="포스터 없는 영상").scroll_into_view_if_needed()
        assert strip(page).evaluate("el => el.scrollLeft > 0")
        page.wait_for_function("document.querySelector('.ks-list.is-small.fade-start:not(.fade-end)') !== null")

    def failed_image(page, ctx):
        app = expanded(page, ctx)
        move_to_end(page)
        item = page.get_by_role("option", name="포스터 없는 영상")
        assert item.locator(".ks-list-strip-chip").count() == 1
        item.click()
        dialog = page.get_by_role("dialog", name="포스터 없는 영상")
        dialog.locator("video[controls]").wait_for()
        page.wait_for_function("document.querySelector('video')?.readyState >= 2")
        page.keyboard.press("Escape")
        dialog.wait_for(state="hidden")
        return app

    def long_title(page, ctx):
        app = failed_image(page, ctx)
        title = page.get_by_role("option", name="아주 긴 외부 링크 제목을 말줄임으로 보여 주는 견본입니다")
        title.scroll_into_view_if_needed()
        assert title.locator(".ks-list-strip-chip > span").evaluate("el => el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow === 'ellipsis'")
        assert page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth")
        assert strip(page).evaluate("el => el.scrollWidth > el.clientWidth")
        return app

    def video_open(page, ctx):
        app = expanded(page, ctx)
        trigger = strip(page).get_by_role("option", name="영상", exact=True)
        trigger.click()
        dialog = page.get_by_role("dialog", name="영상")
        dialog.wait_for()
        player = dialog.locator("video[controls]")
        player.wait_for()
        assert dialog.locator(":focus").count() == 1
        player.evaluate("el => el.play()")
        page.wait_for_function("document.querySelector('video')?.currentTime > 0")
        page.keyboard.press("Escape")
        dialog.wait_for(state="hidden")
        page.wait_for_function("document.activeElement?.getAttribute('aria-label') === '영상'")
        trigger.click()
        page.get_by_role("dialog", name="영상").wait_for()
        return app

    def keyboard(page, ctx):
        app = expanded(page, ctx)
        trigger = strip(page).get_by_role("option", name="영상", exact=True)
        trigger.focus()
        page.keyboard.press("Enter")
        dialog = page.get_by_role("dialog", name="영상")
        dialog.wait_for()
        assert dialog.get_by_role("button", name="닫기").evaluate("el => el === document.activeElement")
        page.wait_for_function("document.querySelector('video')?.readyState >= 2")
        page.keyboard.press("Tab")
        assert dialog.get_by_role("button", name="저장").evaluate("el => el === document.activeElement")
        page.keyboard.press("Escape")
        dialog.wait_for(state="hidden")
        page.wait_for_function("document.activeElement?.getAttribute('aria-label') === '영상'")
        page.keyboard.press("Enter")
        dialog.wait_for()
        page.wait_for_function("document.querySelector('video')?.readyState >= 2")
        page.keyboard.press("Enter")
        dialog.wait_for(state="hidden")
        page.wait_for_function("document.activeElement?.getAttribute('aria-label') === '영상'")
        return app

    def resized(page, ctx):
        app = expanded(page, ctx)
        page.set_viewport_size({"width": 390, "height": 900})
        page.wait_for_timeout(300)
        assert strip(page).get_by_role("option", name="영상", exact=True).is_visible()
        assert page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth")
        return app

    probe.state("expanded", expanded, widths=[1440, 390], themes=["dark"])
    probe.state("folded", folded, widths=[390], themes=["dark"])
    probe.state("legacy", visit, widths=[1440, 390], themes=["dark"])
    probe.state("focus-video", video_open, widths=[390], themes=["dark"])
    probe.state("keyboard-escape", keyboard, widths=[390], themes=["dark"])
    probe.state("narrow-overflow", long_title, widths=[360], themes=["dark"])
    probe.state("image-failure", failed_image, widths=[390], themes=["dark"])
    probe.state("resize", resized, widths=[1440], themes=["dark"])
