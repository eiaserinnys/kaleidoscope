"""iOS 27 iPad 시뮬레이터 두 대에서 앱을 띄워 화면을 찍고 판정한다."""
import contextlib
import json
import os
import pathlib
import signal
import struct
import subprocess
import sys
import tempfile
import time
BUNDLE_ID = "me.eiaserinnys.kaleidoscope"
APP = ""
OUT = pathlib.Path("ios-sim")
RAW = pathlib.Path(tempfile.mkdtemp(prefix="ios-sim-raw-"))
CRASH_DIR = pathlib.Path.home() / "Library" / "Logs" / "DiagnosticReports"
IOS27 = "com.apple.CoreSimulator.SimRuntime.iOS-27-"
TIMEOUT_SIMCTL_LIST = 60
TIMEOUT_BOOT = 60
TIMEOUT_BOOTSTATUS = 240
TIMEOUT_INSTALL = 300
TIMEOUT_LAUNCH = 180
TIMEOUT_TERMINATE = 30
TIMEOUT_SHUTDOWN = 60
TIMEOUT_SHUTDOWN_ALL = 30
TIMEOUT_ERASE = 60
TIMEOUT_LAUNCHCTL_LIST = 45
TIMEOUT_LOG_SHOW = 60
TIMEOUT_SCREENSHOT = 60
TIMEOUT_FILE = 60
TIMEOUT_DIAGNOSTIC = 20
KILL_WAIT = 5
class CommandTimeoutError(Exception):
    def __init__(self, cmd, timeout, stdout, stderr):
        super().__init__(f"명령이 {timeout}초 안에 끝나지 않았습니다: {cmd}")
        self.cmd, self.timeout, self.stdout, self.stderr = cmd, timeout, stdout, stderr
class TimedOutResult:
    returncode = 124
    timed_out = True
    def __init__(self, stdout, stderr):
        self.stdout, self.stderr = stdout, stderr
def timed_out(result):
    return getattr(result, "timed_out", False)
def text_of(value):
    if value is None:
        return ""
    return value.decode("utf-8", errors="replace") if isinstance(value, bytes) else str(value)
def stamp():
    return time.strftime("%H:%M:%S")
def run(*args, check=True, timeout=120):
    cmd = " ".join(str(arg) for arg in args)
    print(f"[{stamp()}] 실행: {cmd} (제한 {timeout}초)", flush=True)
    started = time.monotonic()
    with tempfile.TemporaryFile() as out_file, tempfile.TemporaryFile() as err_file:
        proc = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=out_file, stderr=err_file,
                                start_new_session=True)
        try:
            proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            with contextlib.suppress(ProcessLookupError):
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except PermissionError:
                    print(f"[{stamp()}] 경고: {cmd} 프로세스 그룹 종료가 거부돼 프로세스만 끝냅니다", file=sys.stderr, flush=True)
                    with contextlib.suppress(PermissionError):
                        proc.kill()
            try:
                proc.wait(timeout=KILL_WAIT)
            except subprocess.TimeoutExpired:
                print(f"[{stamp()}] 경고: {cmd} 프로세스가 SIGKILL 뒤 {KILL_WAIT}초 안에 끝나지 않았습니다",
                      file=sys.stderr, flush=True)
            out_file.seek(0)
            err_file.seek(0)
            out = text_of(out_file.read())[-4000:]
            err = text_of(err_file.read())[-4000:]
            seconds = time.monotonic() - started
            print(f"[{stamp()}] 타임아웃: {cmd} (제한 {timeout}초, {seconds:.1f}초 경과)\n"
                  f"부분 stdout:\n{out}\n부분 stderr:\n{err}", file=sys.stderr, flush=True)
            if check:
                raise CommandTimeoutError(cmd, timeout, out, err)
            return TimedOutResult(out, err)
        out_file.seek(0)
        err_file.seek(0)
        stdout = text_of(out_file.read())
        stderr = text_of(err_file.read())
    seconds = time.monotonic() - started
    if proc.returncode != 0:
        print(f"[{stamp()}] 실패: {cmd} (종료 코드 {proc.returncode}, {seconds:.1f}초 경과)", file=sys.stderr, flush=True)
        if check:
            print(f"stdout:\n{stdout[-4000:]}", file=sys.stderr, flush=True)
            print(f"stderr:\n{stderr[-4000:]}", file=sys.stderr, flush=True)
            raise subprocess.CalledProcessError(proc.returncode, args, stdout, stderr)
    else:
        print(f"[{stamp()}] 완료: {cmd} (종료 코드 0, {seconds:.1f}초 경과)", flush=True)
    return subprocess.CompletedProcess(args, proc.returncode, stdout, stderr)
def dump_sim_diagnostics(udid):
    print(f"[{stamp()}] 진단: 시뮬레이터 상태 {udid}", file=sys.stderr, flush=True)
    for args in (("xcrun", "simctl", "list", "devices", "booted"), ("xcrun", "simctl", "list", "devices", udid)):
        try:
            result = run(*args, check=False, timeout=TIMEOUT_DIAGNOSTIC)
            print(f"진단 {' '.join(args)}:\n{(result.stdout or '')[-4000:]}", file=sys.stderr, flush=True)
        except Exception as exc:
            print(f"진단 명령 실패 {' '.join(args)}: {exc}", file=sys.stderr, flush=True)
def rank(name, identifier):
    """iPad 화면 크기 순서. 작을수록 작은 화면이다."""
    text = f"{name} {identifier}".lower()
    if "mini" in text:
        return 1
    if "13-inch" in text or "12.9-inch" in text:
        return 5
    if "11-inch" in text:
        return 3
    if "10." in text or "10th" in text or "9.7" in text or "a16" in text:
        return 2
    if "air" in text:
        return 4
    return 3
def runtime_version(runtime):
    return tuple(int(part) if part.isdecimal() else 0 for part in runtime.removeprefix(IOS27).split("-"))
def choose_runtime(by_runtime):
    sized = [runtime for runtime, entries in by_runtime.items()
             if len({rank(entry["name"], entry.get("deviceTypeIdentifier", "")) for entry in entries}) >= 2]
    return max(sized or by_runtime, key=lambda item: (runtime_version(item), len(by_runtime[item]), item))
def image_size(path):
    values = {}
    for line in run("sips", "-g", "pixelWidth", "-g", "pixelHeight", str(path), timeout=TIMEOUT_FILE).stdout.splitlines():
        key, _, value = line.strip().partition(":")
        if key in ("pixelWidth", "pixelHeight"):
            values[key] = int(value.strip())
    return values["pixelWidth"], values["pixelHeight"]
def read_bmp(path):
    """BMP의 머리와 화소 줄, 색 차례를 읽는다. 24/32비트, 위/아래 어느 쪽부터 저장해도 읽는다.
    sips는 32비트에 BI_BITFIELDS(압축 3)를 쓰므로 그때는 머리의 색 가림값에서 차례를 구한다.
    """
    data = path.read_bytes()
    if data[:2] != b"BM":
        sys.exit(f"{path}: BMP가 아닙니다")
    offset = struct.unpack_from("<I", data, 10)[0]
    header_size = struct.unpack_from("<I", data, 14)[0]
    width, raw_height = struct.unpack_from("<ii", data, 18)
    planes, bits = struct.unpack_from("<HH", data, 26)
    compression = struct.unpack_from("<I", data, 30)[0]
    if header_size < 40 or planes != 1 or bits not in (24, 32) or compression not in (0, 3):
        sys.exit(f"{path}: 다루지 않는 BMP입니다(머리 {header_size}, 비트 {bits}, 압축 {compression})")
    if compression == 3 and (bits != 32 or len(data) < 66):
        sys.exit(f"{path}: 다루지 않는 BMP입니다(비트 {bits}, 압축 {compression})")
    top_down = raw_height < 0
    height = abs(raw_height)
    step = bits // 8
    stride = ((width * step + 3) // 4) * 4
    channels = (0, 1, 2)
    if compression == 3:
        red, green, blue = struct.unpack_from("<III", data, 54)
        indexes = []
        for mask in (blue, green, red):
            if mask == 0:
                sys.exit(f"{path}: 색 가림값이 비어 있습니다")
            indexes.append(((mask & -mask).bit_length() - 1) // 8)
        if sorted(indexes) != [0, 1, 2]:
            sys.exit(f"{path}: 이해하지 못하는 색 차례입니다 {tuple(indexes)}")
        channels = tuple(indexes)
    def line(y):
        start = offset + (y if top_down else height - 1 - y) * stride
        if start + width * step > len(data):
            sys.exit(f"{path}: BMP 화소가 모자랍니다")
        return data[start:start + width * step]
    return width, height, step, channels, line
def is_blank_bmp(path):
    """BMP의 모든 화소가 한 색이면 참이다. 줄 끝 채움 바이트는 보지 않는다."""
    width, height, step, _, line = read_bmp(path)
    expected = line(0)[:step] * width
    return all(line(y) == expected for y in range(height))
def scene_rect(path):
    """검은 바탕 위에 그려진 앱 장면의 경계를 찾는다.
    simctl에는 기기를 돌리는 명령이 없어 세로로 든 시뮬레이터 화면을 찍게 된다.
    iPadOS 26은 그 화면의 가로 장면을 줄여 가운데에 그리므로 바탕을 걷어 내야 한다.
    """
    width, height, step, channels, line = read_bmp(path)
    bright = bytes(1 if value > 8 else 0 for value in range(256))
    rows = []
    for y in range(height):
        pixels = line(y)
        if any(1 in pixels[channel::step].translate(bright) for channel in channels):
            rows.append(y)
    if not rows:
        sys.exit(f"{path}: 앱 장면을 찾지 못했습니다")
    top, bottom = rows[0], rows[-1]
    left, right = width, -1
    for y in range(top, bottom + 1):
        pixels = line(y)
        for channel in channels:
            marked = pixels[channel::step].translate(bright)
            first, last = marked.find(1), marked.rfind(1)
            if first != -1:
                left = min(left, first)
                right = max(right, last)
    if right < left:
        sys.exit(f"{path}: 앱 장면의 좌우 경계를 찾지 못했습니다")
    return left, top, right - left + 1, bottom - top + 1
def white_edge_ratios(path, left, top, width, height):
    """장면 네 가장자리 4줄에서 순백(모든 채널 250 이상) 화소 비율을 잰다."""
    _, _, step, channels, line = read_bmp(path)
    def is_white(pixels, x):
        base = x * step
        return all(pixels[base + channel] >= 250 for channel in channels)
    counts = {side: [0, 0] for side in ("위", "아래", "왼쪽", "오른쪽")}
    for y in range(top, top + 4):
        pixels = line(y)
        for x in range(left, left + width):
            counts["위"][0] += 1
            counts["위"][1] += is_white(pixels, x)
    for y in range(top + height - 4, top + height):
        pixels = line(y)
        for x in range(left, left + width):
            counts["아래"][0] += 1
            counts["아래"][1] += is_white(pixels, x)
    for y in range(top, top + height):
        pixels = line(y)
        for x in list(range(left, left + 4)) + list(range(left + width - 4, left + width)):
            side = "왼쪽" if x < left + 4 else "오른쪽"
            counts[side][0] += 1
            counts[side][1] += is_white(pixels, x)
    return {side: white / total for side, (total, white) in counts.items()}
def check_scene_edges(path, left, top, width, height, filename):
    """장면 가장자리에 흰 띠가 남았는지 본다(기준본 4번 「띠 없음」)."""
    ratios = white_edge_ratios(path, left, top, width, height)
    print(f"{filename}: 가장자리 순백 비율 " + ", ".join(f"{side} {ratio:.2f}" for side, ratio in ratios.items()), flush=True)
    for side, ratio in ratios.items():
        if ratio >= 0.5:
            sys.exit(f"{filename}: {side} 가장자리 4줄이 순백 {ratio:.0%}입니다(띠가 남았습니다)")
def taskbar_edges(path, left, top, width, height):
    """아래 30%에서 폭을 거의 다 덮는 가로 경계 두 줄(작업 표시줄 위와 아래)의 가운데 y를 찾는다.
    작업 표시줄 경계는 장면 폭을 거의 다 덮어 창 아래 끝 같은 다른 경계와 구별된다.
    안티에일리어싱으로 여러 줄에 걸치므로 이어진 줄을 한 묶음으로 본다.
    경계 두 줄을 못 찾으면 None을 돌려준다.
    """
    _, _, step, channels, line = read_bmp(path)
    margin = max(8, width // 40)
    columns = list(range(left + margin, left + width - margin, max(4, width // 300)))
    start = top + int(height * 0.7)
    hits = []
    for y in range(start, top + height):
        current, previous = line(y), line(y - 3)
        changed = 0
        for x in columns:
            base = x * step
            if max(abs(current[base + channel] - previous[base + channel]) for channel in channels) > 12:
                changed += 1
        if changed >= len(columns) * 0.9:
            hits.append(y)
    bands = []
    for y in hits:
        if bands and y - bands[-1][-1] <= 2:
            bands[-1].append(y)
        else:
            bands.append([y])
    if len(bands) < 2:
        return None
    return (bands[0][0] + bands[0][-1]) / 2, (bands[1][0] + bands[1][-1]) / 2
def write_crop(path, source, left, top, width, height):
    """장면 경계만큼 잘라 BMP로 다시 쓴다. 아래 줄부터 저장하는 보통 BMP다."""
    _, _, step, channels, line = read_bmp(source)
    stride = ((width * step + 3) // 4) * 4
    rows = []
    for y in range(top, top + height):
        source_row = line(y)[left * step:(left + width) * step]
        if channels != (0, 1, 2):
            ordered = bytearray(width * step)
            for position, channel in enumerate(channels):
                ordered[position::step] = source_row[channel::step]
            source_row = bytes(ordered)
        pixels = bytearray(source_row)
        if step == 4:
            # 알파가 0으로 저장돼 있어도 PNG에서 투명해지지 않게 채운다.
            pixels[3::4] = b"\xff" * width
        rows.append(bytes(pixels) + b"\x00" * (stride - len(pixels)))
    header = (
        b"BM"
        + struct.pack("<IHHI", 54 + stride * height, 0, 0, 54)
        + struct.pack("<IiiHHIIiiII", 40, width, height, 1, step * 8, 0, stride * height, 2835, 2835, 0, 0)
    )
    with open(path, "wb") as output:
        output.write(header)
        for row in reversed(rows):
            output.write(row)
def is_app_report(name):
    """앱 본체(kaleidoscope-...)의 크래시 리포트 파일 이름인지 본다. 시스템 확장(KaleidoscopePoster-...)은 아니다."""
    return name.endswith(".ips") and name.startswith("kaleidoscope-")
def crash_reports():
    """이 기기에서 방금 난 앱 크래시 리포트 파일 이름을 모은다."""
    if not CRASH_DIR.is_dir():
        return set()
    return {path.name for path in CRASH_DIR.iterdir() if is_app_report(path.name)}
def app_log(udid):
    result = run("xcrun", "simctl", "spawn", udid, "log", "show", "--last", "5m", "--style", "compact",
                 "--predicate", 'processImagePath CONTAINS "kaleidoscope"', check=False, timeout=TIMEOUT_LOG_SHOW)
    if timed_out(result):
        print(f"경고: {udid} 시스템 로그 조회가 {TIMEOUT_LOG_SHOW}초 안에 끝나지 않아 확보한 부분만 씁니다", file=sys.stderr, flush=True)
    return result.stdout or ""
def launch_app(udid, name):
    for attempt in (1, 2):
        result = run("xcrun", "simctl", "launch", udid, BUNDLE_ID, check=False, timeout=TIMEOUT_LAUNCH)
        if not timed_out(result) and result.returncode == 0:
            return
        print(result.stderr, file=sys.stderr, flush=True)
        dump_sim_diagnostics(udid)
        if attempt == 1:
            print(f"{name}: simctl launch가 실패해({result.returncode}) 앱을 한 번 다시 띄웁니다", flush=True)
            run("xcrun", "simctl", "terminate", udid, BUNDLE_ID, check=False, timeout=TIMEOUT_TERMINATE)
    sys.exit(f"{name}: simctl launch가 두 번 실패했습니다")
def boot_device(udid, name):
    for attempt in (1, 2):
        boot = run("xcrun", "simctl", "boot", udid, check=False, timeout=TIMEOUT_BOOT)
        status = run("xcrun", "simctl", "bootstatus", udid, "-b", check=False, timeout=TIMEOUT_BOOTSTATUS)
        if not timed_out(boot) and not timed_out(status) and status.returncode == 0:
            return
        dump_sim_diagnostics(udid)
        if attempt == 2:
            break
        print(f"{name}: 시뮬레이터 부팅이 실패해 지우고 다시 부팅합니다", flush=True)
        run("xcrun", "simctl", "shutdown", udid, check=False, timeout=TIMEOUT_SHUTDOWN)
        run("xcrun", "simctl", "erase", udid, check=False, timeout=TIMEOUT_ERASE)
        time.sleep(5)
    sys.exit(f"{name}: 시뮬레이터 부팅을 두 번 시도했지만 실패했습니다")
def install_app(udid, name, app_path):
    for attempt in (1, 2):
        result = run("xcrun", "simctl", "install", udid, str(app_path), check=False, timeout=TIMEOUT_INSTALL)
        if not timed_out(result) and result.returncode == 0:
            return
        print(f"{name}: 앱 설치가 실패했습니다(종료 코드 {result.returncode})", file=sys.stderr, flush=True)
        print(result.stderr, file=sys.stderr, flush=True)
        dump_sim_diagnostics(udid)
        if attempt == 1:
            print(f"{name}: 앱 설치를 한 번 다시 시도합니다", flush=True)
    sys.exit(f"{name}: 앱 설치를 두 번 시도했지만 실패했습니다")
def list_processes(udid, name):
    for attempt in (1, 2):
        result = run("xcrun", "simctl", "spawn", udid, "launchctl", "list", check=False, timeout=TIMEOUT_LAUNCHCTL_LIST)
        if not timed_out(result):
            return result.stdout or ""
        dump_sim_diagnostics(udid)
        if attempt == 1:
            print(f"{name}: launchctl list가 시간 제한을 넘어 한 번 다시 부릅니다", flush=True)
    sys.exit(f"{name}: launchctl list가 두 번 모두 시간 제한을 넘었습니다")
def check_launch(device, filename, before_reports, relaunch=True):
    """앱이 떠 있고 새 앱 크래시 리포트와 NoSceneLifecycleAdoption이 없는지 본다."""
    _, name, udid, runtime = device
    listing = list_processes(udid, name)
    logs = app_log(udid)
    if BUNDLE_ID not in listing:
        print(logs[-8000:], file=sys.stderr, flush=True)
        new_reports = sorted(crash_reports() - before_reports)
        for report in new_reports:
            head = "\n".join(
                (CRASH_DIR / report).read_text(encoding="utf-8", errors="replace").splitlines()[:40])
            print(f"{name}: 새 크래시 리포트 {report} 앞 40줄:\n{head}", file=sys.stderr, flush=True)
        if new_reports:
            sys.exit(f"{name}: 앱이 죽고 크래시 리포트가 생겼습니다: {', '.join(new_reports)}")
        if relaunch:
            print(f"{name}: 앱이 떠 있지 않고 새 크래시 리포트도 없어 앱을 한 번 다시 띄웁니다", flush=True)
            run("xcrun", "simctl", "terminate", udid, BUNDLE_ID, check=False, timeout=TIMEOUT_TERMINATE)
            launch_app(udid, name)
            time.sleep(25)
            check_launch(device, filename, before_reports, relaunch=False)
            return
        sys.exit(f"{name}: 앱이 실행 중에 종료되었습니다")
    new_reports = sorted(crash_reports() - before_reports)
    if new_reports:
        print(logs[-8000:], file=sys.stderr, flush=True)
        sys.exit(f"{name}: 새 크래시 리포트가 생겼습니다: {', '.join(new_reports)}")
    adoption = [line for line in logs.splitlines() if "NoSceneLifecycleAdoption" in line]
    if adoption:
        print("\n".join(adoption[-40:]), file=sys.stderr, flush=True)
        sys.exit(f"{name}: 시스템 로그에 NoSceneLifecycleAdoption이 있습니다")
    print(f"{filename}: 기동 판정 통과: {name} {runtime}, 프로세스 생존, 크래시 리포트 없음, NoSceneLifecycleAdoption 없음", flush=True)
def screenshot(udid, filename):
    shot = RAW / f"{filename}.png"
    bmp = RAW / f"{filename}.bmp"
    for attempt in (1, 2):
        result = run("xcrun", "simctl", "io", udid, "screenshot", str(shot), check=False, timeout=TIMEOUT_SCREENSHOT)
        if not timed_out(result) and result.returncode == 0:
            break
        print(result.stderr, file=sys.stderr, flush=True)
        dump_sim_diagnostics(udid)
        if attempt == 2:
            sys.exit(f"{filename}: simctl io screenshot를 두 번 시도했지만 실패했습니다")
    run("sips", "-s", "format", "bmp", str(shot), "--out", str(bmp), timeout=TIMEOUT_FILE)
    return shot, bmp
def shoot_until_filled(udid, filename, attempts, first_delay):
    """한 색이 아닌 화면을 얻을 때까지 20초 간격으로 최대 attempts번 찍는다. 못 얻으면 None."""
    for attempt in range(attempts):
        time.sleep(first_delay if attempt == 0 else 20)
        shot, bmp = screenshot(udid, filename)
        if not is_blank_bmp(bmp):
            return shot, bmp
    return None
def capture(device, filename):
    _, name, udid, runtime = device
    before_reports = crash_reports()
    try:
        boot_device(udid, name)
        install_app(udid, name, APP)
        launch_app(udid, name)
        time.sleep(25)
        check_launch(device, filename, before_reports)
        shot, bmp = screenshot(udid, filename)
        if is_blank_bmp(bmp):
            print(f"{filename}: 화면이 한 색뿐입니다. 원본을 raw-blank-{filename}로 남기고 20초 간격으로 다시 찍습니다", flush=True)
            run("cp", str(shot), str(OUT / f"raw-blank-{filename}"), timeout=TIMEOUT_FILE)
            print(app_log(udid)[-8000:], file=sys.stderr, flush=True)
            filled = shoot_until_filled(udid, filename, 3, 20)
            if filled is None:
                print(f"{filename}: 다시 찍어도 한 색뿐입니다. 앱을 다시 띄웁니다", flush=True)
                run("xcrun", "simctl", "terminate", udid, BUNDLE_ID, check=False, timeout=TIMEOUT_TERMINATE)
                launch_app(udid, name)
                time.sleep(25)
                check_launch(device, filename, before_reports, relaunch=False)
                filled = shoot_until_filled(udid, filename, 3, 0)
            if filled is None:
                print(app_log(udid)[-8000:], file=sys.stderr, flush=True)
                sys.exit(f"{filename}: 앱을 다시 띄워도 화면이 한 색뿐입니다")
            shot, bmp = filled
        # 분석이 실패해도 화면을 볼 수 있게 원본을 산출물 폴더에도 둔다.
        run("cp", str(shot), str(OUT / f"raw-{filename}"), timeout=TIMEOUT_FILE)
        left, top, scene_width, scene_height = scene_rect(bmp)
        print(f"{filename}: 장면 {scene_width}x{scene_height} at {left},{top}", flush=True)
        scene = RAW / f"{filename}-scene.bmp"
        write_crop(scene, bmp, left, top, scene_width, scene_height)
        if scene_width < scene_height:
            # 세로로 찍힌 장면은 앱이 옆으로 누워 그려진 것이다. 작업 표시줄이 아래로 오도록
            # 두 방향으로 돌려 보고, 경계를 찾은 쪽을 장면으로 쓴다.
            for degrees in (90, 270):
                rotated = RAW / f"{filename}-rotated-{degrees}.bmp"
                run("sips", "-r", str(degrees), str(scene), "--out", str(rotated), timeout=TIMEOUT_FILE)
                rotated_width, rotated_height, _, _, _ = read_bmp(rotated)
                if taskbar_edges(rotated, 0, 0, rotated_width, rotated_height) is not None:
                    scene, scene_width, scene_height = rotated, rotated_width, rotated_height
                    print(f"{filename}: 세로 장면을 {degrees}도 돌려 가로로 맞췄다", flush=True)
                    break
            else:
                sys.exit(f"{filename}: 세로 장면을 돌려도 작업 표시줄 경계를 찾지 못했습니다")
        left, top = 0, 0
        check_scene_edges(scene, left, top, scene_width, scene_height, filename)
        bands = taskbar_edges(scene, left, top, scene_width, scene_height)
        if bands is None:
            sys.exit(f"{filename}: 작업 표시줄의 위와 아래 경계를 찾지 못했습니다")
        taskbar_top, taskbar_bottom = bands
        # 작업 표시줄 높이는 안전 영역과 무관하게 40pt다. 그 높이로 이 장면의 축척을 구하고,
        # 작업 표시줄 아래 끝에서 장면 아래 끝까지를 pt로 잰다.
        gap_pt = (top + scene_height - 1 - taskbar_bottom) * 40 / (taskbar_bottom - taskbar_top)
        print(f"{filename}: 작업 표시줄 높이 {taskbar_bottom - taskbar_top:.1f}px, 아래 끝에서 장면 아래 끝까지 {gap_pt:.1f}pt", flush=True)
        path = OUT / filename
        run("sips", "-s", "format", "png", str(scene), "--out", str(path), timeout=TIMEOUT_FILE)
        width, height = image_size(path)
        if width <= height:
            sys.exit(f"{filename}: 가로 PNG가 아닙니다({width}x{height})")
        print(f"{filename}: {name} {width}x{height} (장면 {scene_width}x{scene_height} at {left},{top})", flush=True)
        return gap_pt
    finally:
        shutdown_result = run("xcrun", "simctl", "shutdown", udid, check=False, timeout=TIMEOUT_SHUTDOWN)
        if timed_out(shutdown_result) or shutdown_result.returncode != 0:
            run("xcrun", "simctl", "shutdown", "all", check=False, timeout=TIMEOUT_SHUTDOWN_ALL)
def main():
    global APP
    if len(sys.argv) < 2:
        sys.exit("사용법: ios_sim_check.py <앱 번들 경로>")
    APP = sys.argv[1]
    OUT.mkdir(parents=True, exist_ok=True)
    raw = json.loads(run("xcrun", "simctl", "list", "devices", "available", "-j", timeout=TIMEOUT_SIMCTL_LIST).stdout)
    by_runtime = {}
    for runtime, entries in raw["devices"].items():
        if not runtime.startswith(IOS27):
            continue
        for entry in entries:
            if entry.get("isAvailable") and "iPad" in entry.get("name", ""):
                by_runtime.setdefault(runtime, []).append(entry)
    if not by_runtime:
        print("iOS 27 런타임의 iPad 시뮬레이터를 찾지 못했습니다. 런타임과 기기 종류를 남긴다.", file=sys.stderr, flush=True)
        print(run("xcrun", "simctl", "list", "runtimes", check=False, timeout=TIMEOUT_DIAGNOSTIC).stdout, file=sys.stderr, flush=True)
        print(run("xcrun", "simctl", "list", "devicetypes", check=False, timeout=TIMEOUT_DIAGNOSTIC).stdout, file=sys.stderr, flush=True)
        print(run("xcrun", "simctl", "list", "devices", "available", check=False, timeout=TIMEOUT_DIAGNOSTIC).stdout, file=sys.stderr, flush=True)
        sys.exit("iOS 27 iPad 시뮬레이터를 찾지 못했습니다")
    runtime = choose_runtime(by_runtime)
    devices = [(rank(entry["name"], entry.get("deviceTypeIdentifier", "")), entry["name"], entry["udid"], runtime)
               for entry in by_runtime[runtime]]
    print("iOS 27 iPad 후보:", ", ".join(f"{item[1]} ({item[3]})" for item in devices), flush=True)
    print("고른 런타임:", runtime, f"(iPad {len(devices)}대)", flush=True)
    devices.sort(key=lambda item: item[0])
    small, large = devices[0], devices[-1]
    print("가장 작은 iPad:", small[1], small[2], small[3], flush=True)
    print("가장 큰 iPad:", large[1], large[2], large[3], flush=True)
    if small[2] == large[2]:
        sys.exit("크기가 다른 iPad 시뮬레이터가 둘 이상 필요합니다:\n" + "\n".join(f"- {item[1]}" for item in devices))
    small_gap = capture(small, "ipad-small.png")
    large_gap = capture(large, "ipad-large.png")
    print(f"작업 표시줄 아래 여백: 작은 iPad {small_gap:.1f}pt, 큰 iPad {large_gap:.1f}pt", flush=True)
    if abs(small_gap - large_gap) > 2:
        sys.exit(f"작업 표시줄 아래 여백이 기기마다 다릅니다({small_gap:.1f}pt != {large_gap:.1f}pt)")
if __name__ == "__main__":
    main()
