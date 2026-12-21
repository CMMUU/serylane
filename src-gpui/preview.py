"""Build and check a local QA archive. No publisher, updater or network client."""
import hashlib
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
ARCHIVE = OUT / f"{Path(BINARY).stem}-{sys.platform}-{platform.machine()}.zip"


def package():
    OUT.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        executable = root / BINARY
        if sys.platform == "darwin":
            app = root / (NAME + ".app")
            executable = app / "Contents/MacOS" / BINARY
            executable.parent.mkdir(parents=True)
            info = dict(CFBundleName=NAME, CFBundleDisplayName=NAME,
                        CFBundleIdentifier=IDENTIFIER, CFBundleExecutable=BINARY,
                        CFBundlePackageType="APPL", CFBundleShortVersionString="0.1.0",
                        CFBundleVersion="1", NSHighResolutionCapable=True)
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
        shutil.copy2(Path("target/debug") / BINARY, executable)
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


def smoke():
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        with zipfile.ZipFile(ARCHIVE) as archive:
            archive.extractall(root)
        executable, = root.rglob(BINARY)
        executable.chmod(0o755)
        if sys.platform == "darwin":
            subprocess.run(["codesign", "--verify", "--strict", str(executable.parents[2])], check=True)
        for mode, markers in [
            ("--simulate-open-error", ["window failed: injected"]),
            ("--smoke", ["first frame", "frame after down", "frame after t", "navigation and theme passed"]),
        ]:
            result = subprocess.run([str(executable), mode], cwd=root,
                                    stderr=subprocess.PIPE, timeout=30)
            log = result.stderr.decode(errors="replace")
            print(mode, result.returncode, log, flush=True)
            result.check_returncode()
            if any(marker not in log for marker in markers):
                raise RuntimeError(f"Missing evidence for {mode}")
            if mode == "--simulate-open-error" and "first frame" in log:
                raise RuntimeError("Opened a window after failure")


if __name__ == "__main__":
    if sys.argv[1:] == ["package"]:
        package()
    elif sys.argv[1:] == ["smoke"]:
        smoke()
    else:
        sys.exit("Run preview.py package or preview.py smoke from src-gpui")
