"""Save only the synthetic GPUI client area on hosted Windows CI."""
import ctypes
from ctypes import wintypes as w
import os
from pathlib import Path

from install import OS, ROOT, require
from native_ci import runner


def client_bounds(pid):
    user = ctypes.windll.user32
    user.SetProcessDPIAware()
    callback = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.EnumWindows.argtypes = [callback, w.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [w.HWND, ctypes.POINTER(w.DWORD)]
    user.IsWindowVisible.argtypes = [w.HWND]
    user.GetClientRect.argtypes = [w.HWND, ctypes.POINTER(w.RECT)]
    user.ClientToScreen.argtypes = [w.HWND, ctypes.POINTER(w.POINT)]
    matches = []

    @callback
    def visit(hwnd, _):
        owner, rect, origin = w.DWORD(), w.RECT(), w.POINT()
        if (user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
                and owner.value == pid and user.IsWindowVisible(hwnd)
                and user.GetClientRect(hwnd, ctypes.byref(rect))
                and rect.right >= 800 and rect.bottom >= 600
                and user.ClientToScreen(hwnd, ctypes.byref(origin))):
            matches.append((origin.x, origin.y, origin.x + rect.right, origin.y + rect.bottom))
        return True

    require(user.EnumWindows(visit, 0) and len(matches) == 1)
    return matches[0]


def capture():
    runner()
    require(OS == "windows" and os.environ["QA_PASS"] == "4")
    dest = ROOT / "isolated-gpui.png"
    require(Path(os.environ["QA_SCREEN"]).resolve() == dest.resolve() and not dest.exists())
    pid = int(os.environ["QA_WINDOW_PID"])
    require(0 < pid <= 0xffffffff)
    bounds = client_bounds(pid)
    print("GPUI client bounds", bounds, flush=True)
    from PIL import ImageGrab
    with ImageGrab.grab(bbox=bounds, all_screens=True) as image:
        require(any(low != high for low, high in image.getextrema()))
        with dest.open("xb") as output:
            image.save(output, format="PNG")


if __name__ == "__main__":
    capture()
