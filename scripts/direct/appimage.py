"""Finalize unsigned QA AppImages before computing the installer manifest."""
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile

from install import require


def finalize(image, dashboard, digest):
    # linuxdeploy may rewrite ELF RPATHs or strip binaries. The host pins the
    # exact original companion, including its name. Never relax that check.
    require(hashlib.sha256(dashboard.read_bytes()).hexdigest() == digest)
    with tempfile.TemporaryDirectory(dir=image.parent) as tmp:
        work = Path(tmp)
        subprocess.run([image, "--appimage-extract"], cwd=work, check=True,
                       stdout=subprocess.DEVNULL, timeout=120)
        app = work / "squashfs-root"
        host = app / "usr/bin/serylane"
        require(host.is_file() and not host.is_symlink())
        path = host.with_name("serylane-dashboard-" + digest)
        require(not path.is_symlink())
        if path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == digest:
            print("AppImage companion byte identity preserved", flush=True)
            return
        print("AppImage companion", "rewritten" if path.exists() else "absent",
              "after packaging, restoring pinned build before signing", flush=True)
        path.unlink(missing_ok=True)
        shutil.copy2(dashboard, path)
        require(hashlib.sha256(path.read_bytes()).hexdigest() == digest)
        offset = int(subprocess.check_output([image, "--appimage-offset"], timeout=20))
        require(0 < offset < image.stat().st_size)
        with image.open("rb") as original:
            runtime = original.read(offset)
            require(original.read(4) == b"hsqs")
        filesystem = work / "payload.squashfs"
        subprocess.run(["mksquashfs", app, filesystem, "-noappend", "-all-root",
                        "-no-progress", "-processors", "2"], check=True)
        result = work / image.name
        with result.open("xb") as out, filesystem.open("rb") as payload:
            out.write(runtime)
            shutil.copyfileobj(payload, out)
        result.chmod(0o755)
        result.replace(image)
