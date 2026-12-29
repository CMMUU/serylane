"""Build unsigned QA packages on a disposable Linux or Windows runner. Never install."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from install import OS, PREVIEW, ROOT, require
from prepare import prepare
from appimage import finalize


def build(output, stable, preview, features=("--all-features",)):
    require(OS in ("windows", "linux") and not output.exists())
    output.mkdir(mode=0o700)
    subprocess.run(["cargo", "build", "--locked", "--release", *features],
                   cwd=ROOT / "src-gpui", check=True)
    dashboard = ROOT / "src-gpui/target/release" / (PREVIEW + (".exe" if OS == "windows" else ""))
    prepare("preview", output / "preview", dashboard, preview)
    digest = hashlib.sha256(dashboard.read_bytes()).hexdigest()
    env = dict(os.environ, SERYLANE_DASHBOARD_SHA256=digest, SERYLANE_PREVIEW_EDITION="atlas")
    release = ROOT / "src-tauri/target/release"
    if OS == "windows":
        subprocess.run(["npm.cmd", "run", "tauri", "build", "--", "--no-bundle"],
                       env=env, cwd=ROOT, check=True)
        prepare("stable", output / "stable", release / "serylane.exe", stable, dashboard)
        return
    triple, = [line.split()[1] for line in subprocess.check_output(
        ["rustc", "-vV"], text=True).splitlines() if line.startswith("host: ")]
    name = f"binaries/serylane-dashboard-{digest}"
    companion = ROOT / "src-tauri" / f"{name}-{triple}"
    require(not companion.exists() and not companion.is_symlink())
    config = {"bundle": {"externalBin": ["binaries/mihomo", name], "createUpdaterArtifacts": False}}
    try:
        shutil.copy2(dashboard, companion)
        subprocess.run(["npm", "run", "tauri", "build", "--", "--bundles", "appimage",
                        "--config", json.dumps(config)], env=env, cwd=ROOT, check=True)
        image, = (release / "bundle/appimage").glob("Serylane_*.AppImage")
        finalize(image, dashboard, digest)
        prepare("stable", output / "stable", image, stable)
    finally:
        companion.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--stable", nargs="+", type=Path, required=True)
    parser.add_argument("--preview", nargs=2, type=Path, required=True)
    build(**vars(parser.parse_args()))
