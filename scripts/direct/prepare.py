"""Prepare local unsigned direct.json from trusted, already verified native builds."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
from install import VERSION, ARCH, OS, fingerprint, probe, require, target_payload


def prepare(channel, output, candidate, baselines, dashboard=None):
    stable = channel == "stable"
    require(stable or len(baselines) == 2)
    require(bool(dashboard) == (stable and OS == "windows"))
    old = [fingerprint(path) for path in baselines]
    require(len(old) == len({v[1] for v in old}))
    output.mkdir(mode=0o700)
    dest = output / target_payload(stable)
    (shutil.copytree if candidate.is_dir() else shutil.copy2)(candidate, dest)
    manifest = dict(identity=[OS, ARCH, channel, VERSION], old=old, new=fingerprint(dest))
    require(manifest["new"] not in old)
    if dashboard:
        digest = hashlib.sha256(dashboard.read_bytes()).hexdigest()
        shutil.copy2(dashboard, output / f"serylane-dashboard-{digest}.exe")
        manifest["dashboard"] = digest
    probe(dest, stable)
    (output / "direct.json").write_text(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("channel", choices=["stable", "preview"])
    parser.add_argument("output", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("baselines", nargs="+", type=Path)
    parser.add_argument("--dashboard", type=Path)
    prepare(**vars(parser.parse_args()))
