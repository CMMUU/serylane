"""Build and check an isolated portable preview archive. No publisher, updater or network client."""
import hashlib
import os
import platform
import plistlib
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

NAME = "Serylane GPUI Preview"
BINARY = "serylane-gpui-preview" + (".exe" if sys.platform == "win32" else "")
IDENTIFIER = "com.cmmuu.serylane.gpui.preview"
OUT = Path("target/preview")
ARCHIVE = OUT / f"{Path(BINARY).stem}-0.1.5-{sys.platform}-{platform.machine()}.zip"


def package():
    OUT.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        executable = root / BINARY
        if sys.platform == "darwin":
            app = root / (NAME + ".app")
            executable = app / "Contents/MacOS" / BINARY
            executable.parent.mkdir(parents=True)
            resources = app / "Contents/Resources"
            resources.mkdir()
            shutil.copy2(Path("../src-tauri/icons/icon.icns"), resources / "Serylane.icns")
            info = dict(CFBundleName="Serylane Atlas", CFBundleDisplayName="Serylane Atlas",
                        CFBundleIconFile="Serylane.icns",
                        CFBundleIdentifier=IDENTIFIER, CFBundleExecutable=BINARY,
                        CFBundlePackageType="APPL", CFBundleShortVersionString="0.1.5",
                        CFBundleVersion="6", NSHighResolutionCapable=True)
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
        shutil.copy2(Path("target/release") / BINARY, executable)
        if sys.platform == "darwin":
            subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
        for file in ("../LICENSE", "README.md"):
            shutil.copy(file, root)
        with zipfile.ZipFile(ARCHIVE, "w", zipfile.ZIP_DEFLATED) as archive:
            for file in root.rglob("*"):
                if file.is_file():
                    archive.write(file, file.relative_to(root))
    checksum = hashlib.sha256(ARCHIVE.read_bytes()).hexdigest()
    ARCHIVE.with_suffix(".zip.sha256").write_text(f"{checksum}  {ARCHIVE.name}\n")
    print(checksum, ARCHIVE)


def smoke(visible=False):
    # Avoid AppKit sandbox-extension warnings for bundles under /var/folders.
    mac = sys.platform == "darwin"
    base = Path.home() / "Library/Caches" if mac else None
    checksum = hashlib.sha256(ARCHIVE.read_bytes()).hexdigest()
    if ARCHIVE.with_suffix(".zip.sha256").read_text() != f"{checksum}  {ARCHIVE.name}\n":
        raise RuntimeError("QA archive checksum mismatch")
    with tempfile.TemporaryDirectory(dir=base, prefix="serylane-preview-") as temp:
        root = Path(temp)
        if mac:
            subprocess.run(["ditto", "-x", "-k", ARCHIVE, root], check=True)
        else:
            with zipfile.ZipFile(ARCHIVE) as archive:
                archive.extractall(root)
        executable, = root.rglob(BINARY)
        if mac:
            app = executable.parents[2]
            gate = "release" if os.environ.get("CHECK_STAPLED") == "1" else "qa"
            subprocess.run(["bash", "verify-preview-macos.sh", app, gate], check=True)
        elif sys.platform != "win32":
            with zipfile.ZipFile(ARCHIVE) as archive:
                mode = archive.getinfo(BINARY).external_attr >> 16
            if not mode & 0o111:
                raise RuntimeError("Archive lacks executable bit")
            executable.chmod(mode & 0o777)
        mode = "--visible-smoke" if visible else "--smoke"
        frame = "visible frame" if visible else "frame"
        for option, expected, markers in [
            ("--simulate-open-error", 1, ["window failed: injected"]),
            (mode, 0, ["first frame", f"{frame} after down", f"{frame} after t",
                       "navigation and theme passed"]),
        ]:
            launch = visible and mac and option == mode
            log_path = root / "launch.log"
            command = (["open", "-n", "-W", "--stderr", log_path, app, "--args", option]
                       if launch else [executable, option])
            result = subprocess.run(command, cwd=root, stderr=subprocess.PIPE, timeout=30)
            log = log_path.read_text() if launch else result.stderr.decode(errors="replace")
            print(option, "launcher" if launch else "process", result.returncode, log, flush=True)
            if sys.platform == "linux" and option == mode:
                backend = {"wayland": "Wayland", "x11": "X11"}[os.environ["XDG_SESSION_TYPE"]]
                markers.append(f"compositor {backend}")
            if result.returncode != expected or any(marker not in log for marker in markers):
                raise RuntimeError(f"Unexpected exit or missing evidence for {option}")
            if expected and "first frame" in log:
                raise RuntimeError("Opened a window after failure")


if __name__ == "__main__":
    if sys.argv[1:] == ["package"]:
        package()
    elif sys.argv[1:] in (["smoke"], ["visible"]):
        smoke(sys.argv[1] == "visible")
    else:
        sys.exit("Run preview.py package, smoke or visible from src-gpui")
