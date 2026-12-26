"""ios_sim_check의 타임아웃 기록과 복구, 정리 동작을 시험한다."""

import contextlib
import io
import pathlib
import subprocess
import tempfile
import unittest
from unittest import mock

import ios_sim_check


def completed(returncode=0, stdout="", stderr=""):
    return subprocess.CompletedProcess(args=(), returncode=returncode, stdout=stdout, stderr=stderr)


class FakeRun:
    """subprocess.run 대역. 호출 인자와 타임아웃을 기록한다."""

    def __init__(self, handler=None):
        self.handler = handler or (lambda args, kwargs: completed())
        self.calls = []

    def __call__(self, args, **kwargs):
        self.calls.append((list(args), kwargs))
        result = self.handler(list(args), kwargs)
        if isinstance(result, BaseException):
            raise result
        return result

    def commands(self):
        return [args for args, _ in self.calls]


def timeout_expired(args, kwargs, output=b"", stderr=b""):
    return subprocess.TimeoutExpired(args, kwargs["timeout"], output=output, stderr=stderr)


class RunTests(unittest.TestCase):
    def test_passes_timeout_and_raises_command_timeout_error_when_checking(self):
        def handler(args, kwargs):
            if "fail" in args:
                return timeout_expired(args, kwargs, output="부분 출력".encode(), stderr="부분 오류".encode())
            return completed()

        fake = FakeRun(handler)
        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "run", fake):
            ios_sim_check.run("xcrun", "simctl", "list")
            with contextlib.redirect_stderr(stderr):
                with self.assertRaises(ios_sim_check.CommandTimeoutError):
                    ios_sim_check.run("xcrun", "simctl", "fail", timeout=7)
        timeouts = [kwargs["timeout"] for _, kwargs in fake.calls]
        self.assertTrue(all(isinstance(value, int) and value > 0 for value in timeouts))
        self.assertEqual(timeouts[0], ios_sim_check.run.__kwdefaults__["timeout"])
        self.assertEqual(timeouts[1], 7)
        text = stderr.getvalue()
        self.assertIn("타임아웃", text)
        self.assertIn("부분 출력", text)
        self.assertIn("부분 오류", text)

    def test_timeout_with_check_false_returns_124_result(self):
        def handler(args, kwargs):
            return timeout_expired(args, kwargs, output="남은 출력".encode(), stderr="남은 오류".encode())

        fake = FakeRun(handler)
        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "run", fake):
            with contextlib.redirect_stderr(stderr):
                result = ios_sim_check.run("xcrun", "simctl", "log", check=False, timeout=5)
        self.assertEqual(result.returncode, 124)
        self.assertTrue(result.timed_out)
        self.assertEqual(result.stdout, "남은 출력")
        self.assertIn("타임아웃", stderr.getvalue())


class RecoveryTests(unittest.TestCase):
    def test_boot_device_recovers_once_after_bootstatus_timeout(self):
        status_calls = []

        def handler(args, kwargs):
            if "bootstatus" in args:
                status_calls.append(args)
                if len(status_calls) == 1:
                    return timeout_expired(args, kwargs)
            return completed()

        fake = FakeRun(handler)
        with mock.patch.object(ios_sim_check.subprocess, "run", fake), \
                mock.patch.object(ios_sim_check.time, "sleep"), \
                contextlib.redirect_stderr(io.StringIO()):
            ios_sim_check.boot_device("UDID", "작은 iPad")
        commands = fake.commands()
        self.assertEqual(len(status_calls), 2)
        self.assertIn(["xcrun", "simctl", "shutdown", "UDID"], commands)
        self.assertIn(["xcrun", "simctl", "erase", "UDID"], commands)
        for _, kwargs in fake.calls:
            if kwargs["timeout"] == ios_sim_check.TIMEOUT_BOOTSTATUS:
                self.assertEqual(kwargs["timeout"], 240)
        timeouts = {tuple(args): kwargs["timeout"] for args, kwargs in fake.calls}
        self.assertEqual(timeouts[("xcrun", "simctl", "boot", "UDID")], 60)
        self.assertEqual(timeouts[("xcrun", "simctl", "shutdown", "UDID")], 60)
        self.assertEqual(timeouts[("xcrun", "simctl", "erase", "UDID")], 60)

    def test_boot_device_exits_after_two_bootstatus_timeouts(self):
        def handler(args, kwargs):
            if "bootstatus" in args:
                return timeout_expired(args, kwargs)
            return completed()

        fake = FakeRun(handler)
        with mock.patch.object(ios_sim_check.subprocess, "run", fake), \
                mock.patch.object(ios_sim_check.time, "sleep"), \
                contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit):
                ios_sim_check.boot_device("UDID", "작은 iPad")
        statuses = [args for args in fake.commands() if "bootstatus" in args]
        self.assertEqual(len(statuses), 2)

    def test_install_app_retries_once_after_timeout(self):
        install_calls = []

        def handler(args, kwargs):
            if "install" in args:
                install_calls.append(args)
                if len(install_calls) == 1:
                    return timeout_expired(args, kwargs)
            return completed()

        fake = FakeRun(handler)
        with mock.patch.object(ios_sim_check.subprocess, "run", fake), \
                contextlib.redirect_stderr(io.StringIO()):
            ios_sim_check.install_app("UDID", "작은 iPad", "/tmp/App.app")
        self.assertEqual(len(install_calls), 2)
        self.assertTrue(any("list" in args for args in fake.commands()))

    def test_launch_app_terminates_and_retries_once_after_timeout(self):
        launch_calls = []

        def handler(args, kwargs):
            if "launch" in args:
                launch_calls.append(args)
                if len(launch_calls) == 1:
                    return timeout_expired(args, kwargs)
            return completed()

        fake = FakeRun(handler)
        with mock.patch.object(ios_sim_check.subprocess, "run", fake), \
                contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            ios_sim_check.launch_app("UDID", "작은 iPad")
        self.assertEqual(len(launch_calls), 2)
        self.assertIn(["xcrun", "simctl", "terminate", "UDID", ios_sim_check.BUNDLE_ID], fake.commands())

    def test_launch_app_exits_after_two_timeouts(self):
        def handler(args, kwargs):
            if "launch" in args:
                return timeout_expired(args, kwargs)
            return completed()

        fake = FakeRun(handler)
        with mock.patch.object(ios_sim_check.subprocess, "run", fake), \
                contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaises(SystemExit):
                ios_sim_check.launch_app("UDID", "작은 iPad")
        self.assertEqual(len([args for args in fake.commands() if "launch" in args]), 2)

    def test_app_log_warns_on_timeout_and_keeps_partial_output(self):
        def partial(args, kwargs):
            return timeout_expired(args, kwargs, output="일부 로그".encode())

        def empty(args, kwargs):
            return timeout_expired(args, kwargs)

        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "run", FakeRun(partial)), \
                contextlib.redirect_stderr(stderr):
            self.assertEqual(ios_sim_check.app_log("UDID"), "일부 로그")
        self.assertIn("경고", stderr.getvalue())
        with mock.patch.object(ios_sim_check.subprocess, "run", FakeRun(empty)), \
                contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(ios_sim_check.app_log("UDID"), "")

    def test_screenshot_retries_once_after_timeout(self):
        shots = []

        def handler(args, kwargs):
            if "screenshot" in args:
                shots.append(args)
                if len(shots) == 1:
                    return timeout_expired(args, kwargs)
            return completed()

        fake = FakeRun(handler)
        raw = pathlib.Path(tempfile.mkdtemp(prefix="ios-sim-test-"))
        with mock.patch.object(ios_sim_check.subprocess, "run", fake), \
                mock.patch.object(ios_sim_check, "RAW", raw), \
                contextlib.redirect_stderr(io.StringIO()):
            shot, bmp = ios_sim_check.screenshot("UDID", "ipad-small.png")
        self.assertEqual(len(shots), 2)
        self.assertEqual(shot.name, "ipad-small.png.png")
        self.assertEqual(bmp.name, "ipad-small.png.bmp")
        sips = [kwargs for args, kwargs in fake.calls if args and args[0] == "sips"]
        self.assertEqual(sips[0]["timeout"], ios_sim_check.TIMEOUT_FILE)


class CaptureShutdownTests(unittest.TestCase):
    def setUp(self):
        self.raw = pathlib.Path(tempfile.mkdtemp(prefix="ios-sim-test-"))
        self.out = pathlib.Path(tempfile.mkdtemp(prefix="ios-sim-out-"))
        self.device = (1, "작은 iPad", "UDID", "iOS-27")

    def capture_patches(self):
        return [
            mock.patch.object(ios_sim_check, "RAW", self.raw),
            mock.patch.object(ios_sim_check, "OUT", self.out),
            mock.patch.object(ios_sim_check, "APP", "/tmp/App.app"),
            mock.patch.object(ios_sim_check.time, "sleep"),
        ]

    def test_capture_shuts_down_device_on_success(self):
        fake = FakeRun()
        patches = self.capture_patches() + [
            mock.patch.object(ios_sim_check.subprocess, "run", fake),
            mock.patch.object(ios_sim_check, "boot_device"),
            mock.patch.object(ios_sim_check, "install_app"),
            mock.patch.object(ios_sim_check, "launch_app"),
            mock.patch.object(ios_sim_check, "check_launch"),
            mock.patch.object(ios_sim_check, "screenshot", return_value=(self.raw / "s.png", self.raw / "s.bmp")),
            mock.patch.object(ios_sim_check, "is_blank_bmp", return_value=False),
            mock.patch.object(ios_sim_check, "scene_rect", return_value=(0, 0, 200, 100)),
            mock.patch.object(ios_sim_check, "write_crop"),
            mock.patch.object(ios_sim_check, "check_scene_edges"),
            mock.patch.object(ios_sim_check, "taskbar_edges", return_value=(80.0, 90.0)),
            mock.patch.object(ios_sim_check, "image_size", return_value=(200, 100)),
        ]
        with contextlib.ExitStack() as stack:
            for item in patches:
                stack.enter_context(item)
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            gap = ios_sim_check.capture(self.device, "ipad-small.png")
        self.assertAlmostEqual(gap, 36.0)
        shutdowns = [(args, kwargs) for args, kwargs in fake.calls if args == ["xcrun", "simctl", "shutdown", "UDID"]]
        self.assertEqual(len(shutdowns), 1)
        self.assertEqual(shutdowns[0][1]["timeout"], 60)

    def test_capture_shuts_down_device_on_exception(self):
        fake = FakeRun()
        patches = self.capture_patches() + [
            mock.patch.object(ios_sim_check.subprocess, "run", fake),
            mock.patch.object(ios_sim_check, "boot_device", side_effect=RuntimeError("부팅 실패")),
        ]
        with contextlib.ExitStack() as stack:
            for item in patches:
                stack.enter_context(item)
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            with self.assertRaises(RuntimeError):
                ios_sim_check.capture(self.device, "ipad-small.png")
        self.assertIn(["xcrun", "simctl", "shutdown", "UDID"], fake.commands())


if __name__ == "__main__":
    unittest.main()
