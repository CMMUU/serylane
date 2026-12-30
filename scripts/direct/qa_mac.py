"""Build disposable macOS QA payloads only, using verified downloaded baselines."""
import hashlib
import json
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
from install import VERSION, ROOT, ARCH, OS, fingerprint, require, target_payload, PREVIEW, STABLE, probe


def build(root, profile="debug"):
    require(OS == "macos" and ARCH in ("aarch64", "x86_64"))
    host_arch, preview_arch = ("aarch64", "arm64") if ARCH == "aarch64" else ("x64", "x86_64")
    gpui = ROOT / "src-gpui/target" / profile / PREVIEW
    digest = hashlib.sha256(gpui.read_bytes()).hexdigest()
    for channel, tags in [("preview", ["gpui-preview-0.1.0", "gpui-preview-0.1.1"]),
                          ("stable", ["v0.7.54"])]:
        stable = channel == "stable"
        name = target_payload(stable)
        old = []
        package = root / channel
        package.mkdir(mode=0o700)
        for tag in tags:
            source = root / tag
            asset = source / (f"Serylane_0.7.54_{host_arch}.app.tar.gz" if stable else
                              f"serylane-{tag}-darwin-{preview_arch}.zip")
            subprocess.run(["node", ROOT / "scripts/verify-update-signature.mjs",
                            ROOT / "src-tauri/tauri.conf.json", asset, str(asset)+".sig"], check=True)
            metadata = json.loads((root / (tag+".json")).read_bytes())
            entry, = [a for a in metadata["assets"] if a["name"] == asset.name]
            require(entry["size"] == asset.stat().st_size and
                    entry["digest"] == "sha256:"+hashlib.sha256(asset.read_bytes()).hexdigest())
            base = package / tag
            base.mkdir()
            subprocess.run(["tar", "xf", asset, "-C", base] if stable else
                           ["ditto", "-x", "-k", asset, base], check=True)
            old.append(fingerprint(base / name))
        app = package / name
        shutil.copytree(base / name, app)
        contents = app / "Contents"
        (contents / "CodeResources").unlink(missing_ok=True)
        binaries = contents / "MacOS"
        if stable:
            shutil.copy2(gpui, binaries / ("serylane-dashboard-"+digest))
            shutil.copy2(ROOT / "src-tauri/target" / profile / STABLE, binaries / STABLE)
        else:
            shutil.copy2(gpui, binaries / PREVIEW)
            plist = contents / "Info.plist"
            info = plistlib.loads(plist.read_bytes())
            resources = contents / "Resources"
            resources.mkdir(exist_ok=True)
            shutil.copy2(ROOT / "src-tauri/icons/icon.icns", resources / "Serylane.icns")
            info.update(CFBundleShortVersionString=VERSION, CFBundleVersion="6",
                        CFBundleName="Serylane Atlas", CFBundleDisplayName="Serylane Atlas",
                        CFBundleIconFile="Serylane.icns")
            plist.write_bytes(plistlib.dumps(info))
        subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
        probe(app, stable)
        manifest = dict(identity=[OS, ARCH, channel, VERSION], old=old, new=fingerprint(app))
        (package / "direct.json").write_text(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    build(Path(sys.argv[1]).resolve())
