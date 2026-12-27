"""ios_sim_check의 타임아웃 기록과 복구, 정리 동작을 시험한다."""

import contextlib
import io
import pathlib
import signal
import subprocess
import tempfile
import unittest
from unittest import mock

import ios_sim_check


class FakeProcess:
    def __init__(self, args, behavior):
        self.args = args
        self.behavior = behavior
        self.pid = 4321
        self.returncode = None
        self.wait_calls = []
        self.kill_calls = 0

    def kill(self):
        self.kill_calls += 1
        if "kill_error" in self.behavior:
            raise self.behavior["kill_error"]

    def wait(self, timeout=None):
        self.wait_calls.append(timeout)
        if len(self.wait_calls) <= self.behavior.get("wait_timeouts", 1 if self.behavior.get("timeout") else 0):
            raise subprocess.TimeoutExpired(self.args, timeout)
        self.returncode = self.behavior.get("returncode", 0)
        return self.returncode


class FakeSubprocess:
    """subprocess.Popen 대역. 호출별 동작과 파일 캡처 기록을 남긴다."""

    def __init__(self, handler=None):
        self.handler = handler or (lambda args, kwargs: {})
        self.calls = []
        self.processes = []

    def __call__(self, args, **kwargs):
        behavior = self.handler(list(args), kwargs) or {}
        self.calls.append((list(args), kwargs))
        process = FakeProcess(list(args), behavior)
        self.processes.append(process)
        for stream in ("stdout", "stderr"):
            payload = behavior.get(stream)
            if payload:
                kwargs[stream].write(payload)
        return process

    def commands(self):
        return [args for args, _ in self.calls]

    def timeouts(self):
        return [process.wait_calls[0] for process in self.processes]


class RunTests(unittest.TestCase):
    def test_starts_new_session_and_captures_to_files(self):
        fake = FakeSubprocess()
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake):
            result = ios_sim_check.run("xcrun", "simctl", "list")
        args, kwargs = fake.calls[0]
        self.assertEqual(args, ["xcrun", "simctl", "list"])
        self.assertTrue(kwargs["start_new_session"])
        self.assertIsNot(kwargs["stdout"], subprocess.PIPE)
        self.assertIsNot(kwargs["stderr"], subprocess.PIPE)
        self.assertEqual(fake.timeouts(), [ios_sim_check.run.__kwdefaults__["timeout"]])
        self.assertEqual(result.returncode, 0)

    def test_timeout_kills_process_group_and_raises_when_checking(self):
        def handler(args, kwargs):
            return {"timeout": True, "stdout": "부분 출력".encode(), "stderr": "부분 오류".encode()}

        fake = FakeSubprocess(handler)
        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg") as killpg, \
                contextlib.redirect_stderr(stderr):
            with self.assertRaises(ios_sim_check.CommandTimeoutError):
                ios_sim_check.run("xcrun", "simctl", "launch", timeout=7)
        self.assertEqual(fake.timeouts(), [7])
        killpg.assert_called_once_with(4321, signal.SIGKILL)
        text = stderr.getvalue()
        self.assertIn("타임아웃", text)
        self.assertIn("부분 출력", text)
        self.assertIn("부분 오류", text)

    def test_timeout_with_check_false_returns_124_result(self):
        def handler(args, kwargs):
            return {"timeout": True, "stdout": "남은 출력".encode(), "stderr": "남은 오류".encode()}

        fake = FakeSubprocess(handler)
        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                contextlib.redirect_stderr(stderr):
            result = ios_sim_check.run("xcrun", "simctl", "log", check=False, timeout=5)
        self.assertEqual(result.returncode, 124)
        self.assertTrue(result.timed_out)
        self.assertEqual(result.stdout, "남은 출력")
        self.assertIn("타임아웃", stderr.getvalue())

    def test_timeout_when_process_survives_kill_wait_still_returns(self):
        def handler(args, kwargs):
            return {"timeout": True, "wait_timeouts": 2, "stdout": "덜 끝난 출력".encode()}

        fake = FakeSubprocess(handler)
        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg") as killpg, \
                contextlib.redirect_stderr(stderr):
            with self.assertRaises(ios_sim_check.CommandTimeoutError) as caught:
                ios_sim_check.run("xcrun", "simctl", "install", "UDID", timeout=8)
        killpg.assert_called_once_with(4321, signal.SIGKILL)
        self.assertEqual(fake.processes[0].wait_calls, [8, ios_sim_check.KILL_WAIT])
        self.assertIn("끝나지 않았습니다", stderr.getvalue())
        self.assertIn("덜 끝난 출력", caught.exception.stdout)

    def test_timeout_falls_back_to_process_kill_when_group_kill_is_denied(self):
        for extra in ({}, {"kill_error": PermissionError(1, "거부")}):
            fake = FakeSubprocess(lambda args, kwargs: {"timeout": True, **extra})
            stderr = io.StringIO()
            with self.subTest(extra=extra), \
                    mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                    mock.patch.object(ios_sim_check.os, "killpg", side_effect=PermissionError(1, "거부")), \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(stderr):
                result = ios_sim_check.run("xcrun", "simctl", "launch", check=False, timeout=5)
                self.assertEqual(result.returncode, 124)
                self.assertEqual(fake.processes[0].kill_calls, 1)
                self.assertEqual(fake.processes[0].wait_calls, [5, ios_sim_check.KILL_WAIT])
                self.assertIn("타임아웃", stderr.getvalue())

    def test_nonzero_exit_raises_when_checking(self):
        def handler(args, kwargs):
            return {"returncode": 3, "stdout": b"out", "stderr": b"err"}

        fake = FakeSubprocess(handler)
        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                contextlib.redirect_stderr(stderr):
            with self.assertRaises(subprocess.CalledProcessError) as caught:
                ios_sim_check.run("xcrun", "simctl", "bad", timeout=9)
        self.assertEqual(caught.exception.returncode, 3)
        self.assertEqual(caught.exception.stdout, "out")
        self.assertIn("실패", stderr.getvalue())


class RecoveryTests(unittest.TestCase):
    def test_boot_device_recovers_once_after_bootstatus_timeout(self):
        status_calls = []

        def handler(args, kwargs):
            if "bootstatus" in args:
                status_calls.append(args)
                if len(status_calls) == 1:
                    return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                mock.patch.object(ios_sim_check.time, "sleep"), \
                contextlib.redirect_stderr(io.StringIO()):
            ios_sim_check.boot_device("UDID", "작은 iPad")
        commands = fake.commands()
        self.assertEqual(len(status_calls), 2)
        self.assertIn(["xcrun", "simctl", "shutdown", "UDID"], commands)
        self.assertIn(["xcrun", "simctl", "erase", "UDID"], commands)
        timeouts = dict(zip((tuple(args) for args in commands), fake.timeouts()))
        self.assertEqual(timeouts[("xcrun", "simctl", "boot", "UDID")], 60)
        self.assertEqual(timeouts[("xcrun", "simctl", "bootstatus", "UDID", "-b")], 240)
        self.assertEqual(timeouts[("xcrun", "simctl", "shutdown", "UDID")], 60)
        self.assertEqual(timeouts[("xcrun", "simctl", "erase", "UDID")], 60)

    def test_boot_device_exits_after_two_bootstatus_timeouts(self):
        def handler(args, kwargs):
            if "bootstatus" in args:
                return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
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
                    return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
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
                    return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            ios_sim_check.launch_app("UDID", "작은 iPad")
        self.assertEqual(len(launch_calls), 2)
        self.assertIn(["xcrun", "simctl", "terminate", "UDID", ios_sim_check.BUNDLE_ID], fake.commands())

    def test_launch_app_retries_when_group_kill_is_denied(self):
        launch_calls = []

        def handler(args, kwargs):
            if "launch" in args:
                launch_calls.append(args)
                if len(launch_calls) == 1:
                    return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg", side_effect=PermissionError(1, "거부")), \
                contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            ios_sim_check.launch_app("UDID", "작은 iPad")
        commands = fake.commands()
        terminate = commands.index(["xcrun", "simctl", "terminate", "UDID", ios_sim_check.BUNDLE_ID])
        self.assertEqual(len(launch_calls), 2)
        self.assertEqual(commands[terminate + 1], ["xcrun", "simctl", "launch", "UDID", ios_sim_check.BUNDLE_ID])

    def test_launch_app_exits_after_two_timeouts(self):
        def handler(args, kwargs):
            if "launch" in args:
                return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaises(SystemExit):
                ios_sim_check.launch_app("UDID", "작은 iPad")
        self.assertEqual(len([args for args in fake.commands() if "launch" in args]), 2)

    def test_app_log_warns_on_timeout_and_keeps_partial_output(self):
        def partial(args, kwargs):
            return {"timeout": True, "stdout": "일부 로그".encode()}

        def empty(args, kwargs):
            return {"timeout": True}

        stderr = io.StringIO()
        with mock.patch.object(ios_sim_check.subprocess, "Popen", FakeSubprocess(partial)), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                contextlib.redirect_stderr(stderr):
            self.assertEqual(ios_sim_check.app_log("UDID"), "일부 로그")
        self.assertIn("경고", stderr.getvalue())
        with mock.patch.object(ios_sim_check.subprocess, "Popen", FakeSubprocess(empty)), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(ios_sim_check.app_log("UDID"), "")

    def test_screenshot_retries_once_after_timeout(self):
        shots = []

        def handler(args, kwargs):
            if "screenshot" in args:
                shots.append(args)
                if len(shots) == 1:
                    return {"timeout": True}
            return {}

        fake = FakeSubprocess(handler)
        raw = pathlib.Path(tempfile.mkdtemp(prefix="ios-sim-test-"))
        with mock.patch.object(ios_sim_check.subprocess, "Popen", fake), \
                mock.patch.object(ios_sim_check.os, "killpg"), \
                mock.patch.object(ios_sim_check, "RAW", raw), \
                contextlib.redirect_stderr(io.StringIO()):
            shot, bmp = ios_sim_check.screenshot("UDID", "ipad-small.png")
        self.assertEqual(len(shots), 2)
        self.assertEqual(shot.name, "ipad-small.png.png")
        self.assertEqual(bmp.name, "ipad-small.png.bmp")
        timeouts = dict(zip((tuple(args) for args in fake.commands()), fake.timeouts()))
        self.assertEqual(timeouts[("sips", "-s", "format", "bmp", str(shot), "--out", str(bmp))],
                         ios_sim_check.TIMEOUT_FILE)


class ChooseRuntimeTests(unittest.TestCase):
    def runtimes(self, **suffixes):
        return {ios_sim_check.IOS27 + suffix.lstrip("v"): [{"name": name} for name in names]
                for suffix, names in suffixes.items()}

    def test_prefers_newer_runtime_when_ipad_counts_tie(self):
        six = ["iPad mini", "iPad (A16)", "iPad Air 11-inch", "iPad Air 13-inch",
               "iPad Pro 11-inch", "iPad Pro 13-inch"]
        by_runtime = self.runtimes(v0=six, v2=six)
        self.assertEqual(ios_sim_check.choose_runtime(by_runtime), ios_sim_check.IOS27 + "2")

    def test_compares_versions_as_numbers(self):
        pair = ["iPad mini", "iPad Pro 13-inch"]
        by_runtime = self.runtimes(v2=pair, v10=pair)
        self.assertEqual(ios_sim_check.choose_runtime(by_runtime), ios_sim_check.IOS27 + "10")

    def test_skips_newer_runtime_with_only_one_ipad_size(self):
        by_runtime = self.runtimes(v1=["iPad mini", "iPad Pro 13-inch"],
                                   v2=["iPad Pro 11-inch", "iPad Pro 11-inch (2)"])
        self.assertEqual(ios_sim_check.choose_runtime(by_runtime), ios_sim_check.IOS27 + "1")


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
        fake = FakeSubprocess()
        patches = self.capture_patches() + [
            mock.patch.object(ios_sim_check.subprocess, "Popen", fake),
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
        timeouts = dict(zip((tuple(args) for args in fake.commands()), fake.timeouts()))
        self.assertEqual(timeouts[("xcrun", "simctl", "shutdown", "UDID")], 60)
        self.assertNotIn(["xcrun", "simctl", "shutdown", "all"], fake.commands())

    def test_capture_shuts_down_all_devices_when_shutdown_times_out_or_fails(self):
        for behavior in ({"timeout": True}, {"returncode": 1}):
            fake = FakeSubprocess(lambda args, kwargs: behavior if args[-2:] == ["shutdown", "UDID"] else {})
            patches = self.capture_patches() + [
                mock.patch.object(ios_sim_check.subprocess, "Popen", fake),
                mock.patch.object(ios_sim_check.os, "killpg"),
                mock.patch.object(ios_sim_check, "boot_device", side_effect=RuntimeError("부팅 실패")),
            ]
            with self.subTest(behavior=behavior), contextlib.ExitStack() as stack:
                for item in patches:
                    stack.enter_context(item)
                stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                stack.enter_context(contextlib.redirect_stderr(io.StringIO()))
                with self.assertRaises(RuntimeError):
                    ios_sim_check.capture(self.device, "ipad-small.png")
                timeouts = dict(zip((tuple(args) for args in fake.commands()), fake.timeouts()))
                self.assertEqual(timeouts[("xcrun", "simctl", "shutdown", "all")], 30)

    def test_install_and_launch_limits(self):
        self.assertEqual(ios_sim_check.TIMEOUT_INSTALL, 300)
        self.assertEqual(ios_sim_check.TIMEOUT_LAUNCH, 180)

    def test_capture_shuts_down_device_on_exception(self):
        fake = FakeSubprocess()
        patches = self.capture_patches() + [
            mock.patch.object(ios_sim_check.subprocess, "Popen", fake),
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
