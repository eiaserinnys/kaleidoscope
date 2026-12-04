import atexit
import io
import json
import os
import re
import socket
import subprocess
import time
import urllib.request
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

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

    def drag_ready(page, ctx):
        app = visit(page, ctx)
        row = strip(page)
        image = row.get_by_role("option", name="그림 3", exact=True)
        image.locator("img").wait_for()
        assert row.evaluate("el => el.scrollWidth > el.clientWidth")
        assert image.locator("img").evaluate("el => el.draggable === false")
        assert image.locator("img").evaluate("el => !el.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true }))")
        return app, row, image

    def drag_start(page, ctx):
        app, row, image = drag_ready(page, ctx)
        image.hover()
        assert image.evaluate("el => getComputedStyle(el).cursor") == "grab", "넘치는 띠 커서가 grab이어야 합니다"
        return app

    def drag_move(page, ctx):
        app, row, image = drag_ready(page, ctx)
        box = image.bounding_box()
        page.mouse.move(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
        page.mouse.down()
        page.mouse.move(box["x"] + box["width"] / 2 - 120, box["y"] + box["height"] / 2, steps=6)
        assert row.evaluate("el => getComputedStyle(el).cursor") == "grabbing", "끄는 중 커서가 grabbing이어야 합니다"
        assert row.evaluate("el => el.scrollLeft") > 0, "끌면 띠가 가로로 이동해야 합니다"
        return app

    def drag_release(page, ctx):
        app, row, image = drag_ready(page, ctx)
        box = image.bounding_box()
        page.mouse.move(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
        page.mouse.down()
        page.mouse.move(box["x"] + box["width"] / 2 - 120, box["y"] + box["height"] / 2, steps=6)
        page.mouse.up()
        assert row.evaluate("el => el.scrollLeft") > 0, "끌고 놓으면 띠가 가로로 이동해야 합니다"
        assert page.get_by_role("dialog").count() == 0, "끌고 놓을 때 미리보기가 열리면 안 됩니다"
        row.evaluate("el => { el.scrollLeft = 0; }")
        image.click()
        page.get_by_role("dialog", name="그림 3").wait_for()
        page.keyboard.press("Escape")
        return app

    def drag_click(page, ctx):
        app, row, image = drag_ready(page, ctx)
        image.click()
        page.get_by_role("dialog", name="그림 3").wait_for()
        return app

    def drag_threshold(page, ctx):
        app, row, image = drag_ready(page, ctx)
        box = image.bounding_box()
        x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        page.mouse.move(x, y)
        page.mouse.down()
        page.mouse.move(x - 6, y)
        page.mouse.up()
        assert row.evaluate("el => el.scrollLeft") == 0
        page.get_by_role("dialog", name="그림 3").wait_for()
        return app

    def drag_default(page, ctx):
        app = visit(page, ctx)
        row = page.locator(".ks-list.is-strip:not(.is-small)")
        row.scroll_into_view_if_needed()
        image = row.get_by_role("option", name="그림 2", exact=True)
        image.locator("img").wait_for()
        assert row.evaluate("el => el.scrollWidth > el.clientWidth")
        box = image.bounding_box()
        x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        page.mouse.move(x, y)
        page.mouse.down()
        page.mouse.move(x - 120, y, steps=6)
        page.mouse.up()
        assert row.evaluate("el => el.scrollLeft") > 0
        assert page.get_by_role("dialog").count() == 0
        return app

    def drag_fits(page, ctx):
        def one_image(route):
            response = route.fetch()
            body = response.text()
            changed = body.replace('layout: "strip", size: "small", items: evidence', 'layout: "strip", size: "small", items: evidence.slice(0, 1)')
            assert changed != body
            route.fulfill(response=response, body=changed)
        page.route(re.compile(r".*/data-views-app\.ts.*"), one_image)
        app = visit(page, ctx)
        row = strip(page)
        image = row.get_by_role("option", name="그림 1", exact=True)
        image.locator("img").wait_for()
        assert row.evaluate("el => el.scrollWidth <= el.clientWidth")
        assert image.evaluate("el => getComputedStyle(el).cursor") == "pointer"
        return app

    def expanded(page, ctx):
        app = visit(page, ctx)
        video = strip(page).get_by_role("option", name="영상", exact=True)
        video.locator("img").wait_for()
        assert video.locator(".ks-list-image-icon svg").count() == 1
        assert video.get_by_text("0:12").count() == 1
        assert app.get_by_text("증거 6건").count() == 1
        image = strip(page).get_by_role("option", name="그림 1", exact=True).locator(".ks-media-thumbnail").bounding_box()
        poster = video.locator(".ks-media-thumbnail").bounding_box()
        assert abs(image["width"] - 112) <= 1 and abs(image["height"] - 72) <= 1
        assert abs(poster["width"] - 72) <= 1 and abs(poster["height"] - 72) <= 1
        head = app.get_by_text("증거 6건", exact=True).bounding_box()
        assert abs(image["x"] - head["x"]) <= 1, (image, head)
        bounds = strip(page).bounding_box()
        assert image["y"] >= bounds["y"] and image["y"] + image["height"] <= bounds["y"] + bounds["height"], (image, bounds)
        assert strip(page).get_by_role("option", name="그림 1", exact=True).locator(".ks-media-thumbnail").evaluate("el => { const s = getComputedStyle(el); return s.borderTopLeftRadius === s.borderTopRightRadius && s.borderTopLeftRadius === s.borderBottomLeftRadius && s.borderTopLeftRadius === s.borderBottomRightRadius; }")
        icon = video.locator(".ks-list-image-icon svg").bounding_box()
        badge = video.locator(".ks-list-image-badge .ks-badge").bounding_box()
        assert icon["y"] + icon["height"] <= badge["y"], (icon, badge)
        assert video.locator(".ks-list-image-icon svg").evaluate("el => getComputedStyle(el).fill === getComputedStyle(el).color"), "재생 삼각형 채움"
        colors = video.evaluate("el => { const a = getComputedStyle(el.querySelector('.ks-list-image-icon svg')); const b = getComputedStyle(el.querySelector('.ks-list-image-badge .ks-badge')); return [a.color, b.color, a.backgroundColor, b.backgroundColor]; }")
        assert colors[0] == colors[1] == "rgb(255, 255, 255)" and colors[2] == colors[3] and "0.75" in colors[2], colors
        if ctx["width"] > 900:
            link = strip(page).get_by_role("option", name="아주 긴 외부 링크 제목을 말줄임으로 보여 주는 견본입니다")
            file = strip(page).get_by_role("option", name="파일", exact=True)
            a, b = link.bounding_box(), file.bounding_box()
            assert abs(a["x"] - b["x"]) <= 1 and abs(a["width"] - b["width"]) <= 1, (a, b)
            assert abs(b["y"] - (a["y"] + a["height"]) - 8) <= 1
            assert abs(a["height"] - 32) <= 1 and abs(b["height"] - 32) <= 1
            assert link.locator(".ks-list-external-icon svg").count() == 1
            assert file.locator(".ks-list-external-icon").count() == 0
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
        thumbs = pile.locator(".ks-media-thumbnail")
        first, second = thumbs.nth(0).bounding_box(), thumbs.nth(1).bounding_box()
        assert abs(first["width"] - 24) <= 1 and abs(first["height"] - 24) <= 1, first
        assert abs(first["x"] + first["width"] - second["x"] - 8) <= 1, (first, second)
        title = app.get_by_text("증거 6건", exact=True).bounding_box()
        assert abs(first["y"] + first["height"] / 2 - title["y"] - title["height"] / 2) <= 1, (first, title)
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
        assert title.locator(".ks-list-strip-chip > span:not(.ks-list-external-icon)").evaluate("el => el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow === 'ellipsis'")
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
        assert dialog.locator("video").evaluate("el => el === document.activeElement")
        page.keyboard.press("Tab")
        assert dialog.get_by_role("button", name="저장").evaluate("el => el === document.activeElement")
        page.keyboard.press("Tab")
        assert dialog.get_by_role("button", name="닫기").evaluate("el => el === document.activeElement")
        page.keyboard.press("Shift+Tab")
        assert dialog.get_by_role("button", name="저장").evaluate("el => el === document.activeElement")
        page.keyboard.press("Shift+Tab")
        assert dialog.locator("video").evaluate("el => el === document.activeElement")
        page.keyboard.press("Shift+Tab")
        assert dialog.get_by_role("button", name="닫기").evaluate("el => el === document.activeElement")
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

    def hover_chip(page, ctx):
        app = expanded(page, ctx)
        item = strip(page).get_by_role("option", name="파일", exact=True)
        item.scroll_into_view_if_needed()
        normal = item.evaluate("el => getComputedStyle(el).backgroundColor")
        item.hover()
        assert item.evaluate("el => getComputedStyle(el).backgroundColor") != normal
        assert item.evaluate("el => parseFloat(getComputedStyle(el).borderRadius) >= el.offsetHeight / 2")
        return app

    def hover_thumb(page, ctx):
        app = expanded(page, ctx)
        item = strip(page).get_by_role("option", name="그림 2", exact=True)
        item.hover()
        assert item.evaluate("el => getComputedStyle(el, '::after').content") != "none"
        box, image = item.bounding_box(), item.locator(".ks-media-thumbnail").bounding_box()
        assert abs(box["x"] - image["x"]) <= 1 and abs(box["width"] - image["width"]) <= 1
        return app

    def press_thumb(page, ctx):
        app = expanded(page, ctx)
        results = {}
        for name in ("그림 2", "영상"):
            item = strip(page).get_by_role("option", name=name, exact=True)
            item.scroll_into_view_if_needed()
            page.mouse.move(0, 0)
            page.wait_for_timeout(150)
            images = []
            for state in ("rest", "hover", "press"):
                if state == "hover":
                    item.hover()
                elif state == "press":
                    page.mouse.down()
                page.wait_for_timeout(150)
                image = item.screenshot(path=str(ctx["out"] / f"thumb-{name}-{state}-{ctx['theme']}.png"))
                images.append(Image.open(io.BytesIO(image)).convert("RGB"))
            if name == "영상":
                origin = item.bounding_box()
                for selector in (".ks-list-image-icon svg", ".ks-list-image-badge .ks-badge"):
                    box = item.locator(selector).bounding_box()
                    area = images[2].crop((round(box["x"] - origin["x"]), round(box["y"] - origin["y"]), round(box["x"] - origin["x"] + box["width"]), round(box["y"] - origin["y"] + box["height"])))
                    assert sum(1 for pixel in area.getdata() if min(pixel) > 220) >= 3, selector
            page.mouse.move(0, 0)
            page.mouse.up()
            differences = [sum(ImageStat.Stat(ImageChops.difference(a, b)).mean) / 3 for a, b in zip(images, images[1:])]
            results[name] = differences
        (ctx["out"] / f"thumb-differences-{ctx['theme']}.json").write_text(json.dumps(results, ensure_ascii=False, indent=2))
        for name, differences in results.items():
            assert min(differences) >= 10, (name, differences)
        video = strip(page).get_by_role("option", name="영상", exact=True)
        page.keyboard.press("Tab")
        video.focus()
        video.hover()
        page.mouse.down()
        assert video.evaluate("el => el.matches(':focus-visible') && ['Top','Right','Bottom','Left'].every(side => getComputedStyle(el, '::after')['border' + side + 'Style'] === 'dashed')")
        assert video.locator(".ks-list-image-icon svg").evaluate("el => getComputedStyle(el).color") == "rgb(255, 255, 255)"
        assert video.locator(".ks-list-image-badge .ks-badge").evaluate("el => getComputedStyle(el).color") == "rgb(255, 255, 255)"
        page.screenshot(path=str(ctx["out"] / f"thumb-focus-press-{ctx['theme']}.png"))
        page.mouse.move(0, 0)
        page.mouse.up()
        return app

    def focus_stack(page, ctx):
        app = expanded(page, ctx)
        first = strip(page).get_by_role("option", name="그림 1", exact=True)
        page.keyboard.press("Tab")
        first.focus()
        expected = ["그림 1", "그림 2", "그림 3", "영상", "아주 긴 외부 링크 제목을 말줄임으로 보여 주는 견본입니다", "파일", "포스터 없는 영상"]
        for name in expected:
            assert page.evaluate("document.activeElement?.getAttribute('aria-label')") == name
            if name == expected[4]:
                page.screenshot(path=str(ctx["out"] / f"focus-stack-top-{ctx['width']}-{ctx['theme']}.png"))
            if name == "파일":
                page.screenshot(path=str(ctx["out"] / f"focus-stack-bottom-{ctx['width']}-{ctx['theme']}.png"))
            page.keyboard.press("ArrowRight")
        for name in reversed(expected[-4:-1]):
            page.keyboard.press("ArrowLeft")
            assert page.evaluate("document.activeElement?.getAttribute('aria-label')") == name
        file = strip(page).get_by_role("option", name="파일", exact=True)
        file.hover()
        hover = file.evaluate("el => getComputedStyle(el).backgroundColor")
        page.mouse.down()
        assert file.evaluate("el => getComputedStyle(el).backgroundColor") != hover
        page.screenshot(path=str(ctx["out"] / f"press-chip-{ctx['width']}-{ctx['theme']}.png"))
        page.mouse.move(0, 0)
        page.mouse.up()
        return app

    def focus_chip(page, ctx):
        app = expanded(page, ctx)
        first = strip(page).get_by_role("option", name="그림 1", exact=True)
        page.keyboard.press("Tab")
        first.focus()
        box, bounds = first.bounding_box(), strip(page).bounding_box()
        assert first.evaluate("el => getComputedStyle(el).outlineOffset") == "-2px", first.evaluate("el => getComputedStyle(el).outlineOffset")
        assert box["x"] >= bounds["x"] and box["y"] >= bounds["y"] and box["y"] + box["height"] <= bounds["y"] + bounds["height"], (box, bounds)
        video = strip(page).get_by_role("option", name="영상", exact=True)
        video.focus()
        page.keyboard.press("ArrowRight")
        link = strip(page).get_by_role("option", name="아주 긴 외부 링크 제목을 말줄임으로 보여 주는 견본입니다")
        assert link.evaluate("el => el === document.activeElement")
        page.keyboard.press("ArrowDown")
        file = strip(page).get_by_role("option", name="파일", exact=True)
        assert file.evaluate("el => el === document.activeElement")
        assert file.evaluate("el => getComputedStyle(el).outlineOffset") == "-2px"
        page.keyboard.press("ArrowRight")
        last = strip(page).get_by_role("option", name="포스터 없는 영상")
        assert last.evaluate("el => el === document.activeElement")
        last.scroll_into_view_if_needed()
        box, bounds = last.bounding_box(), strip(page).bounding_box()
        assert box["y"] >= bounds["y"] and box["y"] + box["height"] <= bounds["y"] + bounds["height"]
        assert box["x"] >= bounds["x"] and box["x"] + box["width"] <= bounds["x"] + bounds["width"] + 1
        return app

    def focus_thumb_end(page, ctx):
        def append_image(route):
            response = route.fetch()
            body = response.text()
            marker = '  { key: "missing", title: "포스터 없는 영상"'
            start = body.index(marker)
            end = body.index("\n];", start)
            changed = body[:end] + ',\n  { key: "extra-image-1", title: "추가 그림 1", image: { permission: "media", path: "shapes.png" } },\n  { key: "extra-image-2", title: "추가 그림 2", image: { permission: "media", path: "landscape.png" } },\n  { key: "last-image", title: "마지막 그림", image: { permission: "media", path: "shapes.png" } }' + body[end:]
            route.fulfill(response=response, body=changed)
        page.route(re.compile(r".*/data-views-app\.ts.*"), append_image)
        app = expanded(page, ctx)
        first = strip(page).get_by_role("option", name="그림 1", exact=True)
        page.keyboard.press("Tab")
        first.focus()
        assert first.evaluate("el => el.matches(':focus-visible') && getComputedStyle(el, '::after').borderTopStyle === 'dashed'")
        page.screenshot(path=str(ctx["out"] / f"focus-thumb-start-{ctx['width']}-{ctx['theme']}.png"))
        strip(page).evaluate("el => { el.scrollLeft = el.scrollWidth; }")
        last = strip(page).get_by_role("option", name="마지막 그림", exact=True)
        last.scroll_into_view_if_needed()
        last.focus()
        page.wait_for_function("document.querySelector('.ks-list.is-small.fade-start:not(.fade-end)') !== null")
        box, bounds = last.bounding_box(), strip(page).bounding_box()
        assert last.evaluate("el => getComputedStyle(el).outlineOffset") == "-2px"
        assert last.evaluate("el => el.matches(':focus-visible') && ['Top','Right','Bottom','Left'].every(side => getComputedStyle(el, '::after')['border' + side + 'Style'] === 'dashed')")
        assert box["x"] >= bounds["x"] and box["x"] + box["width"] <= bounds["x"] + bounds["width"] + 1
        assert box["y"] >= bounds["y"] and box["y"] + box["height"] <= bounds["y"] + bounds["height"]
        return app

    def loading(page, ctx):
        actual = page.context.new_page()
        expanded(actual, ctx)
        expected = [strip(actual).get_by_role("option", name=f"그림 {n}").locator(".ks-media-thumbnail").bounding_box() for n in (1, 2, 3)]
        page.add_init_script("window.dataSampleGate = { wait: () => new Promise(() => {}) };")
        def rewrite(route):
            response = route.fetch()
            body = response.text()
            changed = re.sub(r'layout:\s*"pile",\s*items:\s*evidence', 'layout: "pile", items: { expr: "$data.sample.items" }', body)
            changed = re.sub(r'layout:\s*"strip",\s*size:\s*"small",\s*items:\s*evidence', 'layout: "strip", size: "small", items: { expr: "$data.sample.items" }', changed)
            assert changed != body
            route.fulfill(response=response, body=changed)
        page.route(re.compile(r".*/data-views-app\.ts.*"), rewrite)
        app = visit(page, ctx)
        skeleton = page.locator(".ks-list-strip-loading .ks-media-thumbnail")
        skeleton.first.wait_for()
        for index, reference in enumerate(expected):
            box = skeleton.nth(index).bounding_box()
            for key in ("x", "y", "width", "height"):
                assert abs(box[key] - reference[key]) <= 1, (index, key, box, reference)
        page.screenshot(path=str(ctx["out"] / f"loading-open-{ctx['width']}-{ctx['theme']}.png"))
        page.get_by_role("button", name="접기", exact=True).click()
        pile = page.locator(".ks-list-pile[role=status] .ks-media-thumbnail").first
        pile.wait_for()
        assert abs(pile.bounding_box()["width"] - 24) <= 1
        actual.close()
        return app

    probe.state("drag-start", drag_start, widths=[390], themes=["dark"])
    probe.state("drag-move", drag_move, widths=[390], themes=["dark"])
    probe.state("drag-release", drag_release, widths=[390], themes=["dark"])
    probe.state("drag-click", drag_click, widths=[390], themes=["dark"])
    probe.state("drag-threshold", drag_threshold, widths=[390], themes=["dark"])
    probe.state("drag-default", drag_default, widths=[390], themes=["dark"])
    probe.state("drag-fits", drag_fits, widths=[1440], themes=["dark"])
    probe.state("expanded", expanded, widths=[1440, 390], themes=["dark", "light"])
    probe.state("folded", folded, widths=[390], themes=["dark", "light"])
    probe.state("folded-wide", folded, widths=[1440], themes=["dark", "light"])
    probe.state("hover-chip", hover_chip, widths=[1440, 390], themes=["dark", "light"])
    probe.state("hover-thumb", hover_thumb, widths=[390], themes=["dark", "light"])
    probe.state("press-thumb", press_thumb, widths=[1440], themes=["dark", "light"])
    probe.state("focus-stack", focus_stack, widths=[1440, 360], themes=["dark", "light"])
    probe.state("focus-chip", focus_chip, widths=[1440, 390], themes=["dark", "light"])
    probe.state("focus-thumb-end", focus_thumb_end, widths=[390], themes=["dark", "light"])
    probe.state("loading", loading, widths=[1440, 390], themes=["dark", "light"])
    probe.state("legacy", visit, widths=[1440, 390], themes=["dark"])
    probe.state("focus-video", video_open, widths=[390], themes=["dark"])
    probe.state("keyboard-escape", keyboard, widths=[390], themes=["dark"])
    probe.state("narrow-overflow", long_title, widths=[360], themes=["dark"])
    probe.state("image-failure", failed_image, widths=[390], themes=["dark"])
    probe.state("resize", resized, widths=[1440], themes=["dark"])
