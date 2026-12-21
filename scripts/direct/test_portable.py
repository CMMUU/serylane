"""Exercise file replacement with authentic preview baselines and synthetic successors."""
import hashlib
import json
from pathlib import Path
import sys
import os
import stat
import tempfile
from unittest.mock import patch, Mock
import zipfile
import install as tx


native_stat = Path.stat


def windows_stat(path, *args, **kwargs):
    # CPython on Windows derives execute bits from the extension, including
    # after a same-volume rename. Preserve the other permission bits.
    value = native_stat(path, *args, **kwargs)
    if not stat.S_ISREG(value.st_mode):
        return value
    bits = 0o111 if path.suffix.lower() == ".exe" else 0
    return os.stat_result(((value.st_mode & ~0o111) | bits, *value[1:]))


def exercise(root, stable, tag):
    channel = "stable" if stable else "preview"
    with tempfile.TemporaryDirectory() as tmp:
        location = Path(tmp)
        package = location / "package"
        package.mkdir()
        target = location / tx.target_payload(stable)
        if stable:
            target.write_bytes(b"synthetic stable")
        else:
            suffix = "win32-AMD64" if tx.OS == "windows" else "linux-aarch64"
            archive = root / tag / f"serylane-{tag}-{suffix}.zip"
            with zipfile.ZipFile(archive) as f:
                target.write_bytes(f.read(target.name))
        target.chmod(0o700)
        payload = package / target.name
        line = ('if [ "$1" = "--appimage-extract-and-run" ]; then shift; fi\ncase "$1" in\n--serylane-update-probe) echo \''
                + json.dumps(dict(identifier="com.cmmuu.mihomodesktop", os=tx.OS,
                                  arch=tx.ARCH, version="0.7.54"))
                + "';;\n--serylane-dashboard-probe) echo 'serylane-0.7.54 gpui-0.1.2';;\nesac"
                if stable else f"echo 'gpui-0.1.2 {tx.OS} {tx.ARCH}'")
        payload.write_text("#!/bin/sh\n"+line+"\n")
        payload.chmod(0o700)
        old = tx.fingerprint(target)
        manifest = dict(identity=[tx.OS, tx.ARCH, channel, "0.1.2"], old=[old],
                        new=tx.fingerprint(payload))
        if tx.OS == "windows" and stable:
            digest = hashlib.sha256(b"test").hexdigest()
            manifest["dashboard"] = digest
            (package / f"serylane-dashboard-{digest}.exe").write_bytes(b"test")
        def apply():
            return tx.install(target, package, manifest, channel)
        payload.write_bytes(payload.read_bytes()+b" ")
        try:
            apply()
        except ValueError:
            pass
        else:
            raise AssertionError("tamper")
        payload.write_bytes(payload.read_bytes()[:-1])
        with patch.object(tx, "probe", side_effect=RuntimeError):
            try:
                apply()
            except RuntimeError:
                pass
            else:
                raise AssertionError("probe failure")
        assert tx.fingerprint(target) == old
        assert apply() == "installed"
        assert apply() == "already installed"
        assert tx.fingerprint(target) == manifest["new"]
        print(tx.OS, tag, "tamper rollback install repeat OK")


def run():
    for tag in ("gpui-preview-0.1.0", "gpui-preview-0.1.1", "synthetic stable"):
        exercise(Path(sys.argv[1]), tag == "synthetic stable", tag)


if __name__ == "__main__":
    if sys.argv[2] == "windows-model":
        with patch.object(tx, "OS", "windows"), patch.object(tx, "ARCH", "x86_64"), \
                patch.object(Path, "stat", windows_stat), patch.dict(sys.modules, msvcrt=Mock()), patch.object(tx, "probe"), \
                patch.object(tx.subprocess, "check_output", return_value=b'"System","4"'):
            run()
    else:
        assert tx.OS == "linux"
        run()
