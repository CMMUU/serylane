"""Build a read-only installer volume using the same S artwork as the app."""
import plistlib
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

ICON = Path(__file__).resolve().parents[2] / "src-tauri/icons/icon.icns"


def check_bundle(app):
    contents = app / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    filename = info["CFBundleIconFile"]
    if not filename.endswith(".icns"):
        filename += ".icns"
    icon = contents / "Resources" / filename
    if (not filename or Path(filename).name != filename or icon.is_symlink()
            or icon.read_bytes() != ICON.read_bytes()):
        raise ValueError("macOS app icon differs from the desktop S")


def check_volume(mount):
    icon = mount / ".VolumeIcon.icns"
    if icon.is_symlink() or icon.read_bytes() != ICON.read_bytes():
        raise ValueError("incorrect installer volume icon")
    if subprocess.check_output(["xcrun", "GetFileInfo", "-aC", mount]).strip() != b"1":
        raise ValueError("installer volume lacks the custom icon flag")
    check_bundle(mount / "Serylane Installer.app")


def build(app, image):
    check_bundle(app)
    with tempfile.TemporaryDirectory(dir=app.parent.parent, prefix="icon-") as directory:
        work = Path(directory)
        rw = work / "installer.dmg"
        shutil.copy2(ICON, app.parent / ".VolumeIcon.icns")
        subprocess.run(["hdiutil", "create", "-format", "UDRW", "-fs", "HFS+",
                        "-volname", "Serylane Atlas", "-srcfolder", app.parent, rw], check=True)
        # Keep a live mount outside recursive temporary-directory cleanup.
        mount = Path(tempfile.mkdtemp(prefix="serylane-image-")).resolve()
        try:
            subprocess.run(["hdiutil", "attach", "-readwrite", "-nobrowse", "-noautoopen",
                            "-mountpoint", mount, rw], check=True)
            subprocess.run(["xcrun", "SetFile", "-a", "C", mount], check=True)
            check_volume(mount)
        finally:
            if mount.is_mount():
                for attempt in range(3):
                    if subprocess.run(["hdiutil", "detach", mount]).returncode == 0:
                        break
                    time.sleep(1)
                else:
                    raise RuntimeError("installer volume is busy")
            if mount.exists():
                mount.rmdir()
        subprocess.run(["hdiutil", "convert", rw, "-format", "UDZO", "-o", image], check=True)


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
