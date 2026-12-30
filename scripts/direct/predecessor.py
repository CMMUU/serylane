"""Recreate the last public, signed installer result in a disposable runner.

The 0.1.3 and 0.1.4 wizards embed their Windows payloads. Exercise both
on copies of the verified 0.1.2 apps, retaining every original backup.
"""
import json
from pathlib import Path
import re
import shutil
import subprocess

from install import (ARCH, OS, backup_path, fingerprint, probe, require,
                     target_payload)
from native_gate import invoke_installer

PRIOR = "0.1.3"
LATEST = "0.1.4"
CHANNELS = ("stable", "preview")


def filename(system=OS, arch=ARCH, version=PRIOR):
    suffix = {"windows": "exe", "macos": "dmg", "linux": "deb"}[system]
    cpu = {"x86_64": "x64", "aarch64": "arm64"}[arch]
    return f"Serylane-Preview-{version}-{system}-{cpu}.{suffix}"


def installed_fingerprint(channel, system=OS, arch=ARCH, version=PRIOR):
    # The "new" pair in each platform/channel's project-signed
    # direct.json. Verified against an actual installation twice in CI.
    baseline = json.loads(Path(__file__).with_name("baselines.json").read_bytes())
    pair = baseline[filename(system, arch, version)]["installed"][channel]
    require(isinstance(pair, list) and len(pair) == 2 and
            type(pair[0]) is int and pair[0] > 0 and
            isinstance(pair[1], str) and re.fullmatch("[0-9a-f]{64}", pair[1]))
    return pair


def append_history(manifest, channel, older):
    require(channel in CHANNELS)
    history = [older, installed_fingerprint(channel), installed_fingerprint(channel, version=LATEST)]
    require(len({pair[1] for pair in history}) == len(history))
    for pair in history:
        require(pair != manifest["new"] and pair not in manifest["old"])
    manifest["old"].extend(history)


def check_distribution_history(manifest, channel, system, arch):
    # Distribution includes BOTH Windows host installations (NSIS, MSI).
    # In contrast, the earlier per-installer rehearsal only has one of them.
    require(channel in CHANNELS and system in ("macos", "windows", "linux"))
    require(arch in ("aarch64", "x86_64"))
    originals = 2 if channel == "preview" or system == "windows" else 1
    history = manifest["old"]
    require(len(history) == originals + 3)  # original installs plus 0.1.2 through 0.1.4
    require(history[-2:] == [installed_fingerprint(channel, system, arch, v)
                             for v in (PRIOR, LATEST)])
    require(len({pair[1] for pair in [*history, manifest["new"]]}) == len(history) + 1)


def wizard(root, asset, version=PRIOR):
    if OS == "windows":
        return asset
    if OS == "linux":
        image = root / "prior-deb"
        subprocess.run(["dpkg-deb", "-x", asset, image], check=True)
        return image / "opt" / ("serylane-preview-installer-" + version) / "AppRun"
    require(OS == "macos")
    volume = root / "prior-volume"
    volume.mkdir()
    bundle = root / ("Serylane Installer " + version + ".app")
    subprocess.run(["hdiutil", "attach", asset, "-readonly", "-nobrowse",
                    "-mountpoint", volume], check=True)
    try:
        subprocess.run(["ditto", volume / "Serylane Installer.app", bundle], check=True)
    finally:
        subprocess.run(["hdiutil", "detach", volume], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", bundle], check=True)
    return bundle / "Contents/MacOS/Serylane-Install"


def legacy_backup(target, version=PRIOR):
    return backup_path(target.with_name("." + target.name + ".gpui-" + version.replace(".", "")))


def install_prior(root, older):
    # No signed-release build step runs this installer. Only the two
    # disposable jobs call it; signing reads the pins, not local programs.
    import native_ci as ci
    ci.runner()
    tool = wizard(root, ci.fetch(root, "gpui-preview-" + PRIOR, filename()))
    require(tool.is_file() and not tool.is_symlink())
    dest = root / "prior-013"
    dest.mkdir()
    targets = {}
    for channel in CHANNELS:
        stable = channel == "stable"
        src = older / channel
        base = json.loads((src / "direct.json").read_bytes())
        require(base["identity"] == [OS, ARCH, channel, "0.1.2"])
        target = dest / channel / target_payload(stable)
        target.parent.mkdir()
        (shutil.copytree if OS == "macos" else shutil.copy2)(src / target.name, target)
        if OS == "windows" and stable:
            digest = base["dashboard"]
            require(re.fullmatch("[0-9a-f]{64}", digest))
            companion = src / ("serylane-dashboard-" + digest + ".exe")
            shutil.copy2(companion, target.parent / companion.name)
        require(fingerprint(target) == base["new"])
        result = invoke_installer([tool, channel, target], success=True)
        require(result.stdout.strip() == b"installed")
        require(fingerprint(target) == installed_fingerprint(channel))
        require(fingerprint(legacy_backup(target)) == base["new"])
        probe(target, stable, version=PRIOR)
        targets[channel] = target
        print("PASS signed 0.1.3 installation and pinned payload", channel, flush=True)
    return tool, targets


def restore_prior(tool, targets, older):
    # The new installer has already restored 0.1.3. Only the 0.1.3 wizard
    # may consume its own still-intact backup and return the user to 0.1.2.
    for channel in CHANNELS:
        target = targets[channel]
        original = fingerprint(older / channel / target.name)
        require(fingerprint(target) == installed_fingerprint(channel))
        require(fingerprint(legacy_backup(target)) == original)
        probe(target, channel == "stable", version=PRIOR)
        result = invoke_installer([tool, "restore-" + channel, target], success=True)
        require(result.stdout.strip() == b"restored")
        require(fingerprint(target) == original and not legacy_backup(target).exists())
        print("PASS chained restore to 0.1.3 and 0.1.2", channel, flush=True)


def install_latest(root, targets):
    """Exercise 0.1.4 over the real, still reversible 0.1.3 installation."""
    import native_ci as ci
    ci.runner()
    dest = root / "prior-014"
    dest.mkdir()
    asset = ci.fetch(dest, "gpui-preview-" + LATEST, filename(version=LATEST))
    tool = wizard(dest, asset, LATEST)
    require(tool.is_file() and not tool.is_symlink())
    for channel, target in targets.items():
        require(fingerprint(target) == installed_fingerprint(channel))
        backup = fingerprint(legacy_backup(target))
        result = invoke_installer([tool, channel, target], success=True)
        require(result.stdout.strip() == b"installed")
        require(fingerprint(target) == installed_fingerprint(channel, version=LATEST))
        require(fingerprint(legacy_backup(target, LATEST)) == installed_fingerprint(channel))
        require(fingerprint(legacy_backup(target)) == backup)
        probe(target, channel == "stable", version=LATEST)
        print("PASS signed 0.1.4 over 0.1.3", channel, flush=True)
    return tool


def restore_latest(tool, targets):
    for channel, target in targets.items():
        require(fingerprint(target) == installed_fingerprint(channel, version=LATEST))
        require(fingerprint(legacy_backup(target, LATEST)) == installed_fingerprint(channel))
        backup = fingerprint(legacy_backup(target))
        result = invoke_installer([tool, "restore-" + channel, target], success=True)
        require(result.stdout.strip() == b"restored")
        require(fingerprint(target) == installed_fingerprint(channel))
        require(fingerprint(legacy_backup(target)) == backup)
        require(not legacy_backup(target, LATEST).exists())
        probe(target, channel == "stable", version=PRIOR)
        print("PASS 0.1.4 restore to 0.1.3", channel, flush=True)
