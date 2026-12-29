"""Save only the synthetic GPUI client area on hosted Windows CI."""
import ctypes
from ctypes import wintypes as w
import os
import time
from pathlib import Path

from install import OS, ROOT, require
from native_ci import runner


def client_window(pid):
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
            matches.append((hwnd, (origin.x, origin.y, origin.x + rect.right, origin.y + rect.bottom)))
        return True

    require(user.EnumWindows(visit, 0) and len(matches) == 1)
    return matches[0]


def dashboard_visible(image):
    # The compact and full-width Atlas shells share these five regions.
    # Require ONE complete system palette, not a mix of unrelated colours.
    width, height = image.size

    def coverage(box, matches):
        region = image.crop(tuple(round(v * scale) for v, scale in zip(box, (width, height) * 2)))
        pixels = region.width * region.height
        return sum(n for n, rgb in region.getcolors(pixels) if matches(rgb)) / pixels

    def near(color):
        return lambda rgb: all(abs(a - b) <= 3 for a, b in zip(color, rgb))

    palettes = (
        # Complete management, rail, hero, titlebar (Day and Dusk, respectively)
        ((101, 67, 191), (238, 236, 247), (242, 240, 254), (246, 245, 251)),
        ((193, 175, 255), (24, 23, 35), (32, 27, 49), (18, 17, 27)),
    )
    return (width >= 800 and height >= 600
            and any(coverage((.87, .027, .962, .077), near(control)) > .23
                    and coverage((.004, .34, .058, .79), near(rail)) > .65
                    and coverage((.34, .155, .435, .291), near(hero)) > .45
                    and coverage((.403, .016, .56, .088), near(canvas)) > .65
                    for control, rail, hero, canvas in palettes)
            and coverage((.70, .205, .835, .348), lambda rgb: rgb[2] - rgb[0] > 38) > .35)


def unobscured(hwnd, bounds):
    user = ctypes.windll.user32
    user.WindowFromPoint.argtypes = [w.POINT]
    user.WindowFromPoint.restype = w.HWND
    user.GetAncestor.argtypes = [w.HWND, w.UINT]
    user.GetAncestor.restype = w.HWND
    left, top, right, bottom = bounds
    return all(user.GetAncestor(user.WindowFromPoint(w.POINT(x, y)), 2) == hwnd
               for x in (left + 12, (left + right) // 2, right - 12)
               for y in (top + 12, (top + bottom) // 2, bottom - 12))


def capture():
    runner()
    require(OS == "windows" and os.environ["QA_PASS"] == "4")
    dest = ROOT / "isolated-gpui.png"
    require(Path(os.environ["QA_SCREEN"]).resolve() == dest.resolve() and not dest.exists())
    pid = int(os.environ["QA_WINDOW_PID"])
    require(0 < pid <= 0xffffffff)
    from PIL import ImageGrab
    user = ctypes.windll.user32
    user.SetWindowPos.argtypes = [w.HWND, w.HWND, ctypes.c_int, ctypes.c_int,
                                  ctypes.c_int, ctypes.c_int, w.UINT]
    hwnd, bounds = client_window(pid)
    print("GPUI client bounds", bounds, flush=True)
    # Raise only this disposable QA window. Never interact with system prompts.
    blocked = rejected = 0
    for _ in range(10):
        require(client_window(pid) == (hwnd, bounds))
        require(user.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040))
        time.sleep(0.35)
        if not unobscured(hwnd, bounds):
            blocked += 1
            continue
        with ImageGrab.grab(bbox=bounds, all_screens=True) as image:
            if not unobscured(hwnd, bounds):
                blocked += 1
                continue
            if not dashboard_visible(image):
                rejected += 1
                continue
            require(any(low != high for low, high in image.getextrema()))
            with dest.open("xb") as output:
                image.save(output, format="PNG")
            print("PASS unobscured GPUI dashboard", flush=True)
            return
    raise RuntimeError(f"GPUI obscured={blocked}, dashboard regions missing={rejected}")


if __name__ == "__main__":
    capture()
