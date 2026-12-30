"""Build payloads only on fresh hosted runners, separately from instrumented QA."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import zipfile

import native_ci as ci
from predecessor import append_history, check_distribution_history
from install import ARCH, OS, ROOT, VERSION, PREVIEW, fingerprint, probe, require, target_payload

FEATURES = ("--features", "live-preview")
EXT = ".exe" if OS == "windows" else ""
INSTALLER = "Serylane-Install" + EXT
DASH = ROOT / "src-gpui/target/release" / (PREVIEW + EXT)
OUT = ROOT / "overlay"
WORK = Path(os.environ.get("RUNNER_TEMP", ".")) / "origin-015"
NAME = f"serylane-gpui-preview-{VERSION}-{OS}-{ARCH}"


def clean(binary):
    raw = binary.read_bytes()
    for marker in (b"QA_FRAME", b"QA_STARTED", b"QA_CONTINUE", b"QA_RESULT", b"qa_finish",
                   b"--visible-smoke", b"--simulate-open-error", b"navigation and theme passed"):
        require(marker not in raw)


def windows_baselines(nsis):
    # Read the MSI administrative image separately, without changing the
    # installed NSIS copy. Acceptance independently installs each via /i or /S.
    require(OS == "windows" and os.environ["QA_INSTALLER"] == "default")
    source = WORK / "msi"
    source.mkdir()
    suffix = "arm64" if ARCH == "aarch64" else "x64"
    msi = ci.fetch(source, ci.STABLE, f"Serylane_0.7.54_{suffix}_en-US.msi")
    image = source / "image"
    image.mkdir()
    subprocess.run(["msiexec.exe", "/a", msi, "/qn", "/norestart", f"TARGETDIR={image}"],
                   check=True, timeout=240)
    binary, = image.rglob("serylane.exe")
    for path in (nsis, binary):
        require(not path.is_symlink() and path.is_file())
        identity = json.loads(subprocess.check_output([path, "--serylane-update-probe"], timeout=60))
        require(identity == dict(version="0.7.54", identifier="com.cmmuu.mihomodesktop",
                                 os=OS, arch=ARCH))
    require(fingerprint(nsis) != fingerprint(binary))
    print("PASS verified independent NSIS and MSI host baselines", ARCH, flush=True)
    return [nsis, binary]


def build():
    WORK.mkdir()
    old, previews = ci.old_packages(WORK)
    if OS == "macos":
        clean(DASH)
        digest = hashlib.sha256(DASH.read_bytes()).hexdigest()
        subprocess.run(["npm", "run", "build"], check=True,
                       env=dict(os.environ, SERYLANE_PREVIEW_EDITION="atlas"))
        subprocess.run(["cargo", "build", "--locked", "--release", "--manifest-path",
                        "src-tauri/Cargo.toml", "--features", "tauri/custom-protocol",
                        "--bin", "serylane"], check=True,
                       env=dict(os.environ, SERYLANE_DASHBOARD_SHA256=digest))
        ci.qa_mac.build(WORK, "release")
        OUT.mkdir()
        for ch in ("stable", "preview"):
            dest = OUT / ch
            dest.mkdir()
            for name in ("direct.json", target_payload(ch == "stable")):
                (WORK / ch / name).rename(dest / name)
    else:
        baselines = windows_baselines(old) if OS == "windows" else [old]
        ci.build_portable.build(OUT, baselines, previews, FEATURES)
    clean(DASH)
    clean(ROOT / "src-tauri/target/release" / ("serylane" + EXT))
    tool = WORK / "tool"
    (tool / "src-tauri").mkdir(parents=True)
    shutil.copy2(ROOT / "src-tauri/tauri.conf.json", tool / "src-tauri")
    ci.build_installer(tool, OUT / "stable")
    shutil.copy2(OUT / "stable" / INSTALLER, OUT / "preview" / INSTALLER)


def previous(root):
    # 0.1.2 shipped BOTH overlays in one signed archive. Fingerprint only the
    # actual application, never the installer or an arbitrary local target.
    tag = "gpui-preview-0.1.2"
    archive = ci.fetch(root, tag, f"serylane-{tag}-{OS}-{ARCH}.zip")
    extracted = root / "previous"
    extracted.mkdir()
    if OS == "macos":
        subprocess.run(["ditto", "-x", "-k", archive, extracted], check=True)
    elif OS == "linux":
        subprocess.run(["unzip", "-q", archive, "-d", extracted], check=True)
    else:
        with zipfile.ZipFile(archive) as z:
            z.extractall(extracted)
    for channel in ("stable", "preview"):
        src = extracted / archive.stem / channel
        path = src / "direct.json"
        subprocess.run(["node", ROOT / "scripts/verify-update-signature.mjs",
                        ROOT / "src-tauri/tauri.conf.json", path, src / "direct.json.sig"], check=True)
        old = json.loads(path.read_bytes())
        require(old["identity"] == [OS, ARCH, channel, "0.1.2"])
        require(list(fingerprint(src / target_payload(channel == "stable"))) == old["new"])
    return extracted / archive.stem


def include_previous():
    base = previous(WORK)
    for channel in ("stable", "preview"):
        old = json.loads((base / channel / "direct.json").read_bytes())
        dest = OUT / channel / "direct.json"
        current = json.loads(dest.read_bytes())
        append_history(current, channel, old["new"])
        dest.write_text(json.dumps(current, indent=2))


def pack():
    include_previous()
    for ch in ("stable", "preview"):
        stable = ch == "stable"
        folder = OUT / ch
        payload = folder / target_payload(stable)
        path = folder / "direct.json"
        manifest = json.loads(path.read_bytes())
        expected = {payload.name, INSTALLER, path.name}
        if OS == "windows" and stable:
            expected.add("serylane-dashboard-" + manifest["dashboard"] + ".exe")
        require({p.name for p in folder.iterdir()} == expected)
        require(manifest["identity"] == [OS, ARCH, ch, VERSION])
        probe(payload, stable)
        manifest["new"] = fingerprint(payload)
        check_distribution_history(manifest, ch, OS, ARCH)
        path.write_bytes(json.dumps(manifest, indent=2).encode())
    with tarfile.open(ROOT / (NAME + ".tar"), "w") as tar:
        tar.add(OUT, arcname=NAME)


if __name__ == "__main__":
    ci.runner()
    if sys.argv[1] == "dashboard":
        require(OS == "macos")
        subprocess.run(["cargo", "build", "--locked", "--release", *FEATURES],
                       cwd=ROOT / "src-gpui", check=True)
        clean(DASH)
    elif sys.argv[1] == "build":
        build()
    elif sys.argv[1] == "pack":
        pack()
    else:
        sys.exit(2)
