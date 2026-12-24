"""Capture only a disposable GitHub runner's synthetic GPUI session."""
import os
from pathlib import Path
import struct
import subprocess
from native_ci import runner
from install import OS, ROOT, require


def capture():
    runner()
    require(os.environ["QA_PASS"] == "4")
    dest = ROOT / "isolated-gpui.png"
    require(not dest.exists())
    if OS == "linux":
        cmd = ["import", "-window", "root", dest]
    elif OS == "macos":
        cmd = ["/usr/sbin/screencapture", "-x", "-m", dest]
    else:
        cmd = ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", """
        $ErrorActionPreference = 'Stop'
        Add-Type -AssemblyName System.Drawing
        Add-Type -AssemblyName System.Windows.Forms
        $r = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $b = New-Object System.Drawing.Bitmap($r.Width, $r.Height)
        $g = [System.Drawing.Graphics]::FromImage($b)
        try {
            $g.CopyFromScreen($r.Location,[System.Drawing.Point]::Empty,$r.Size)
            $b.Save($env:QA_SCREEN,[System.Drawing.Imaging.ImageFormat]::Png)
        } finally { $g.Dispose(); $b.Dispose() }
        """]
    require(Path(os.environ["QA_SCREEN"]).resolve() == dest.resolve())
    subprocess.run(cmd, check=True, timeout=15)
    data = dest.read_bytes()
    require(data.startswith(b"\x89PNG\r\n\x1a\n") and len(data) > 8192)
    width, height = struct.unpack(">II", data[16:24])
    require(width >= 800 and height >= 600)


if __name__ == "__main__":
    capture()
