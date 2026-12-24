"""Called from Rust's reopen_storage test. Only synthetic data and temporary copies."""
import json
import os
from pathlib import Path
import shutil
import sys
from unittest.mock import patch
import install as tx


def snapshot(data):
    return tx.fingerprint(data), {p.relative_to(data): p.stat().st_mode for p in data.rglob("*")}


def main():
    work = Path(sys.argv[1]).resolve()
    data = work / "com.cmmuu.mihomodesktop"
    before = snapshot(data)
    root = Path(os.environ["SERYLANE_QA_PACKAGES"])
    stable = work / tx.target_payload(True)
    shutil.copytree(root / "stable/v0.7.54" / stable.name, stable)
    original = tx.fingerprint(stable)
    for channel, tag in [("preview", "gpui-preview-0.1.0"), ("preview", "gpui-preview-0.1.1"),
                         ("stable", "v0.7.54")]:
        package = root / channel
        manifest = json.loads((package / "direct.json").read_bytes())
        if channel == "preview":
            dest = work / tag / tx.target_payload(False)
            shutil.copytree(package / tag / dest.name, dest)
            other = stable
        else:
            other, dest = dest, stable
        untouched = tx.fingerprint(other)
        old = tx.fingerprint(dest)
        def apply():
            return tx.install(dest, package, manifest, channel)
        with patch.object(tx.subprocess, "check_output", return_value=b"serylane\nserylane-gpui-preview\n"):
            try:
                apply()
            except ValueError:
                pass
            else:
                raise AssertionError("busy")
        assert tx.fingerprint(dest) == old
        backup = dest.with_name("." + dest.name + ".gpui-013") / "previous"
        with patch.object(tx.subprocess, "check_output", return_value=b"isolated\n"):
            with patch.object(tx, "probe", side_effect=RuntimeError("probe failure")):
                try:
                    apply()
                except RuntimeError:
                    pass
                else:
                    raise AssertionError("rollback")
            assert tx.fingerprint(dest) == old and not backup.exists()
            tx.replace(dest, backup)  # simulate death between renames
            assert apply() == "installed"
            assert apply() == "already installed"
        assert tx.fingerprint(backup) == old and tx.fingerprint(other) == untouched
        assert snapshot(data) == before
        if channel == "preview":
            assert tx.fingerprint(stable) == original
        print(tag, "busy rollback resume probe repeat coexist permissions OK")


if __name__ == "__main__":
    main()
