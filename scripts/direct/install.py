"""Install only the explicitly selected Serylane payload. No data paths or network."""
import argparse
import contextlib
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
ARCH = {"AMD64": "x86_64", "arm64": "aarch64", "ARM64": "aarch64"}.get(
    platform.machine(), platform.machine())
OS = {"win32": "windows", "darwin": "macos", "linux": "linux"}[sys.platform]
PREVIEW = "serylane-gpui-preview"
VERSION = "0.1.4"
STABLE = "serylane"


def require(condition):
    if not condition:
        raise ValueError("installation precondition failed")


def fingerprint(path):
    # Bind relative names, sizes, executable bits and bytes. Reject links and devices.
    digest = hashlib.sha256()
    total = 0
    def visit(item):
        nonlocal total
        require(not item.is_symlink() and not getattr(item, "is_junction", lambda: False)())
        name = item.relative_to(path).as_posix().encode()
        if item.is_dir():
            digest.update(b"D" + name + b"\0")
            for child in sorted(item.iterdir(), key=lambda f: f.name):
                visit(child)
            return
        require(item.is_file())
        stat = item.stat()
        total += stat.st_size
        digest.update(b"F" + name + b"\0" + str(stat.st_size).encode() + b"\0")
        digest.update(bytes([int(bool(stat.st_mode & 0o111))]))
        with item.open("rb") as f:
            for chunk in iter(lambda: f.read(1048576), b""):
                digest.update(chunk)
    visit(path)
    return [total, digest.hexdigest()]


class BusyError(ValueError):
    pass


def idle(stable):
    # Inspect names only. Never stop the other channel or collect command lines.
    if OS == "windows":
        rows = subprocess.check_output(["tasklist.exe", "/FO", "CSV", "/NH"], timeout=15)
        names = [r[0].lower().removesuffix(".exe") for r in csv.reader(
            rows.decode(errors="replace").splitlines()) if r]
    elif OS == "linux":
        names = []
        for entry in Path("/proc").glob("[0-9]*/comm"):
            try:
                names.append(entry.read_bytes().decode(errors="replace").strip())
            except (FileNotFoundError, ProcessLookupError):
                continue
    else:
        output = subprocess.check_output(["/bin/ps", "-axo", "comm="], timeout=15)
        names = [Path(line.strip()).name for line in os.fsdecode(output).splitlines()]
    require(names)
    for name in names:
        if stable:
            busy = name in {STABLE, "mihomo"} or name.startswith(
                ("mihomo-tun-help", "serylane-login-", "serylane-dash"))
        else:
            busy = name.startswith(PREVIEW[:15])
        if busy:
            raise BusyError()


@contextlib.contextmanager
def lock(directory):
    directory.mkdir(mode=0o700, exist_ok=True)
    require(not directory.is_symlink() and directory.resolve() == directory)
    if OS != "windows":
        require(directory.stat().st_uid == os.getuid() and not directory.stat().st_mode & 0o077)
    file = directory / "lock"
    require(not file.is_symlink())
    with file.open("a+b") as handle:
        if OS == "windows":
            import msvcrt
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield


def probe(target, stable, *, version=VERSION):
    binary = target / "Contents/MacOS" / (STABLE if stable else PREVIEW) if OS == "macos" else target
    if OS == "macos":
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", target],
                       check=True, capture_output=True, timeout=30)
    def run(flag):
        command = [binary, "--appimage-extract-and-run"] if stable and OS == "linux" else [binary]
        return subprocess.run([*command, flag], check=True, capture_output=True,
                              timeout=30, stdin=subprocess.DEVNULL).stdout.strip()
    if stable:
        require(json.loads(run("--serylane-update-probe")) == {
            "version": "0.7.54", "identifier": "com.cmmuu.mihomodesktop", "os": OS, "arch": ARCH})
        require(run("--serylane-dashboard-probe") == f"serylane-0.7.54 gpui-{version}".encode())
    else:
        require(run("--serylane-update-probe") == f"gpui-{version} {OS} {ARCH}".encode())


def replace(src, dst):
    os.replace(src, dst)
    if OS != "windows":
        for parent in {src.parent, dst.parent}:
            fd = os.open(parent, os.O_RDONLY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)


def backup_path(work):
    # Windows derives execute bits from the filename. Keep .exe on the
    # renamed backup so we can check identical bytes AND mode after rename.
    return work / ("previous.exe" if OS == "windows" else "previous")


def workspace(target):
    return target.with_name("." + target.name + ".gpui-" + VERSION.replace(".", ""))


def install(target, package, manifest, channel):
    stable = channel == "stable"
    require([OS, ARCH, channel, VERSION] == manifest["identity"])
    require(ARCH in ("aarch64", "x86_64"))
    target = target.parent.resolve(strict=True) / target.name
    require(not target.is_symlink())
    if OS == "macos":
        require(target.suffix == ".app")
    elif OS == "windows":
        require(target.name.lower() == (STABLE if stable else PREVIEW) + ".exe")
    else:
        require(target.suffix == ".AppImage" if stable else target.name == PREVIEW)
    work = workspace(target)
    backup = backup_path(work)
    old, new = manifest["old"], manifest["new"]
    require(new not in old)
    with lock(work):
        require(not backup.is_symlink())
        if backup.exists():
            require(fingerprint(backup) in old)
            if not target.exists():
                idle(stable)
                replace(backup, target)
        current = fingerprint(target)
        if current == new:
            idle(stable)
            try:
                probe(target, stable)
            except Exception:
                if backup.exists():
                    idle(stable)
                    restore(target, backup, work)
                raise
            return "already installed"
        require(current in old and not backup.exists())
        source = package / target_payload(stable)
        require(fingerprint(source) == new)
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            stage = Path(tmp) / source.name
            (shutil.copytree if source.is_dir() else shutil.copy2)(source, stage)
            require(fingerprint(stage) == new)
            idle(stable)
            if stable and OS == "windows":
                # Publish immutable dependency first. The previous exe never references it.
                digest = manifest["dashboard"]
                require(len(digest) == 64 and all(c in "0123456789abcdef" for c in digest))
                side = target.with_name(f"serylane-dashboard-{digest}.exe")
                require(not side.is_symlink())
                if not side.exists():
                    copy = Path(tmp) / side.name
                    shutil.copy2(package / side.name, copy)
                    require(hashlib.sha256(copy.read_bytes()).hexdigest() == digest)
                    os.rename(copy, side)
                require(hashlib.sha256(side.read_bytes()).hexdigest() == digest)
            require(fingerprint(target) == current)
            idle(stable)
            try:
                replace(target, backup)
                require(fingerprint(backup) == current)
                idle(stable)
                replace(stage, target)
                require(fingerprint(target) == new)
                probe(target, stable)
            except BaseException:
                if backup.exists():
                    restore(target, backup, work)
                raise
    return "installed"


def restore(target, backup, work):
    if target.exists():
        failed = Path(tempfile.mkdtemp(dir=work)) / "failed"
        replace(target, failed)
    replace(backup, target)


def target_payload(stable):
    if OS == "macos":
        return "Serylane.app" if stable else "Serylane GPUI Preview.app"
    if OS == "windows":
        return (STABLE if stable else PREVIEW) + ".exe"
    return "Serylane.AppImage" if stable else PREVIEW


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("channel", choices=["stable", "preview"])
    parser.add_argument("target", type=Path)
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    path = args.package / "direct.json"
    raw = path.read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        frozen = Path(tmp) / "direct.json"
        frozen.write_bytes(raw)
        verified = subprocess.run(["node", (ROOT / "scripts/verify-update-signature.mjs").resolve(),
                        ROOT / "src-tauri/tauri.conf.json", frozen, path.with_suffix(".json.sig")],
                       check=True, capture_output=True, timeout=30)
        require(verified.stdout.strip() == b"Updater signature verified")
    print(install(args.target, args.package, json.loads(raw), args.channel))


def run():
    try:
        main()
    except BusyError:
        sys.exit("Target busy. Close the selected application and its services before retrying.")
    except Exception as exc:
        sys.exit("Installation stopped. Check signature, target, permissions and running services. "
                 + type(exc).__name__)


if __name__ == "__main__":
    run()
