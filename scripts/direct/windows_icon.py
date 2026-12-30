"""Validate the actual Win32 icon resources, not bytes inside a wizard payload."""
import ctypes
from ctypes import wintypes
from pathlib import Path
import struct

ICON = Path(__file__).resolve().parents[2] / "src-tauri/icons/icon.ico"


def check_frames(read, group_id=1):
    icon = ICON.read_bytes()
    group = read(14, group_id)  # RT_GROUP_ICON
    count = struct.unpack_from("<H", icon, 4)[0]
    if not count or icon[:6] != group[:6] or len(group) < 6 + 14 * count:
        raise ValueError("unexpected Serylane icon group")
    expected = []
    actual = []
    for index in range(count):
        length, start = struct.unpack_from("<II", icon, 6 + 16 * index + 8)
        expected.append(icon[start:start+length])
        resource = struct.unpack_from("<H", group, 6 + 14 * index + 12)[0]
        actual.append(read(3, resource))  # RT_ICON
    if sorted(actual) != sorted(expected):
        raise ValueError("Windows icon frames differ from the desktop S")


def check_windows_icon(path, *, tauri=False):
    # Map resources as data, without running the installer or resolving imports.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    ptr, uint = ctypes.c_void_p, wintypes.DWORD

    def bind(name, result, *args):
        f = getattr(kernel, name)
        f.argtypes, f.restype = args, result
        return f

    load = bind("LoadLibraryExW", ptr, wintypes.LPCWSTR, ptr, uint)
    find = bind("FindResourceW", ptr, ptr, ptr, ptr)
    size = bind("SizeofResource", uint, ptr, ptr)
    fetch = bind("LoadResource", ptr, ptr, ptr)
    lock = bind("LockResource", ptr, ptr)
    release = bind("FreeLibrary", wintypes.BOOL, ptr)
    module = load(str(path.resolve(strict=True)), None, 0x00000002)  # LOAD_LIBRARY_AS_DATAFILE
    if not module:
        raise ctypes.WinError(ctypes.get_last_error())

    def read(kind, entry):
        info = find(module, entry, kind)
        if not info:
            raise ctypes.WinError(ctypes.get_last_error())
        n = size(module, info)
        data = lock(fetch(module, info))
        if not data or not 0 < n <= ICON.stat().st_size:
            raise ValueError("missing or invalid icon resource")
        return ctypes.string_at(data, n)

    try:
        # Tauri uses IDI_APPLICATION, the GPUI and wizard .rc files use 1.
        check_frames(read, 32512 if tauri else 1)
    finally:
        release(module)
