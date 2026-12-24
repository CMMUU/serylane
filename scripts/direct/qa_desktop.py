"""Run the fourth Windows ARM64 restart on its own hosted CI desktop."""
import ctypes
from ctypes import wintypes as w
from pathlib import Path
import subprocess
import sys
import uuid

import native_ci as ci
from install import OS, require


def guard():
    ci.runner()
    require(OS == "windows" and ci.ARM)


def restart(root, stable, cli):
    guard()
    import win32event
    import win32process

    user = ctypes.WinDLL("user32", use_last_error=True)
    user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID]
    user.CreateDesktopW.restype = w.HANDLE
    user.OpenInputDesktop.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    user.OpenInputDesktop.restype = w.HANDLE
    user.SwitchDesktop.argtypes = user.CloseDesktop.argtypes = [w.HANDLE]
    name = "SerylaneQA" + uuid.uuid4().hex
    original = user.OpenInputDesktop(0, False, 0x0100)  # DESKTOP_SWITCHDESKTOP
    if not original:
        raise ctypes.WinError(ctypes.get_last_error())
    desktop = None
    try:
        desktop = user.CreateDesktopW(name, None, None, 0, 0x01ff, None)
        if not desktop or not user.SwitchDesktop(desktop):
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            startup = win32process.STARTUPINFO()
            startup.lpDesktop = name
            args = [sys.executable, __file__, root, stable, *cli]
            process, thread, _, _ = win32process.CreateProcess(
                sys.executable, subprocess.list2cmdline(args), None, None, False,
                subprocess.CREATE_NO_WINDOW, None, None, startup)
            thread.Close()
            try:
                if win32event.WaitForSingleObject(process, 270000) != win32event.WAIT_OBJECT_0:
                    win32process.TerminateProcess(process, 1)
                    raise TimeoutError("isolated GPUI desktop restart timed out")
                log = root / "desktop.log"
                if log.exists():
                    print(log.read_text(encoding="utf-8"), flush=True)
                require(win32process.GetExitCodeProcess(process) == 0)
                require((root / "captured-4").read_bytes() == b"captured")
            finally:
                process.Close()
        finally:
            require(user.SwitchDesktop(original))
    finally:
        if desktop:
            user.CloseDesktop(desktop)
        user.CloseDesktop(original)


if __name__ == "__main__":
    guard()
    import os
    import traceback
    root = Path(sys.argv[1])
    require(root.resolve().parent == Path(os.environ["RUNNER_TEMP"]).resolve())
    with (root / "desktop.log").open("x", encoding="utf-8") as output:
        sys.stdout = sys.stderr = output
        try:
            ci.launch(root, Path(sys.argv[2]), 4, sys.argv[3:])
        except BaseException:
            traceback.print_exc()
            sys.exit(1)
