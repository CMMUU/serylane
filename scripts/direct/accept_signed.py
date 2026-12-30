"""Black-box acceptance on clean hosted runners. Never linked into the apps."""
import csv
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import time
import tarfile
from formats import name, FORMATS, run
from release_set import check
from distribute import NAME, INSTALLER, previous
import native_ci as ci
import predecessor
import mac_image
from install import OS, ROOT, backup_path, fingerprint, require, target_payload
from native_gate import invoke_installer, negative_cases


def verify(path):
    subprocess.run(["node", ROOT / "scripts/verify-update-signature.mjs",
                    ROOT / "src-tauri/tauri.conf.json", path, str(path)+".sig"], check=True)


def check_apple(app, stable):
    if OS != "macos":
        return
    mac_image.check_bundle(app)
    if stable:
        subprocess.run(["bash", "scripts/verify-macos-identity.sh", app], check=True)
        subprocess.run(["xcrun", "stapler", "validate", app], check=True)
        subprocess.run(["spctl", "--assess", "--type", "execute", app], check=True)
    else:
        subprocess.run(["bash", "src-gpui/verify-preview-macos.sh", app, "release"], check=True)


def check_service_continuity(host, incoming):
    # Preserve the resident launchd service only across the same signed host
    # contract. A change requires a different, explicit migration.
    definition = "Contents/Library/LaunchDaemons/com.cmmuu.mihomodesktop.tun-helper.plist"
    require((host / definition).read_bytes() == (incoming / definition).read_bytes())

    def identity(app, binary, prefixes):
        path = app / "Contents/MacOS" / binary
        report = subprocess.check_output(["codesign", "-d", "--verbose=4", "-r-", path],
                                         stderr=subprocess.STDOUT, text=True)
        results = []
        for prefix in prefixes:
            value, = (line[len(prefix):] for line in report.splitlines() if line.startswith(prefix))
            require(value and value != "not set")
            results.append(value)
        return results

    for binary, fields in [("serylane", ("designated => ", "TeamIdentifier=")),
                           ("mihomo-tun-helper", ("Identifier=", "TeamIdentifier=", "CandidateCDHashFull sha256="))]:
        require(identity(host, binary, fields) == identity(incoming, binary, fields))
    print("PASS macOS registered service and host signing continuity", flush=True)


def extract(root):
    packages = ROOT / "packages"
    check(packages)
    # Internal archive is used for tamper tests only. Successful transactions
    # run the executable from the publicly signed native container.
    with tarfile.open(ROOT / (NAME+".tar")) as archive:
        archive.extractall(root, filter="data")
    files = [packages / name(OS, ci.ARCH, ext) for ext in FORMATS[OS]]
    if OS == "windows":
        from windows_icon import check_windows_icon
        exe, msi = files
        check_windows_icon(exe)
        target = root / "image"
        run("msiexec.exe", "/a", msi, "/qn", f"TARGETDIR={target}")
        installed, = target.rglob("*.exe")
        require(installed.read_bytes() == exe.read_bytes())
        wizard = installed if os.environ["QA_INSTALLER"] == "msi" else exe
    elif OS == "macos":
        image, = files
        run("xcrun", "stapler", "validate", image)
        run("spctl", "--assess", "--type", "open", "--context", "context:primary-signature", image)
        volume = root / "volume"
        volume.mkdir()
        run("hdiutil", "attach", image, "-readonly", "-nobrowse", "-mountpoint", volume)
        try:
            mac_image.check_volume(volume)
            app = root / "Serylane Installer.app"
            run("ditto", volume / app.name, app)
        finally:
            run("hdiutil", "detach", volume)
        run("codesign", "--verify", "--deep", "--strict", app)
        run("spctl", "--assess", "--type", "execute", app)
        wizard = app / "Contents/MacOS" / INSTALLER
    else:
        image, deb, rpm = files
        image.chmod(0o755)
        run(image, "--appimage-extract", cwd=root, stdout=subprocess.DEVNULL)
        wizard = root / "squashfs-root/AppRun"
        brand = (ROOT / "src-tauri/icons/128x128@2x.png").read_bytes()
        require((wizard.parent / ".DirIcon").read_bytes() == brand)
        require((wizard.parent / "serylane-preview-installer.png").read_bytes() == brand)
        run("dpkg-deb", "-x", deb, root / "deb")
        (root / "rpm").mkdir()
        run("bash", "-o", "pipefail", "-c", 'rpm2cpio "$1" | cpio -id --quiet', "extract", rpm, cwd=root/"rpm")
        for fmt in ("deb", "rpm"):
            installed, = (root / fmt / "opt").glob("*/AppRun")
            require(fingerprint(installed.parent) == fingerprint(wizard.parent))
            require((root / fmt / "usr/share/pixmaps/serylane-preview-installer.png").read_bytes() == brand)
    for channel in ("stable", "preview"):
        package = root / NAME / channel
        verify(package / "direct.json")
        if OS == "windows":
            check_windows_icon(package / target_payload(channel == "stable"), tauri=channel == "stable")
            if channel == "stable":
                dashboard, = package.glob("serylane-dashboard-*.exe")
                check_windows_icon(dashboard)
        if OS == "macos":
            exe = package / INSTALLER
            subprocess.run(["codesign", "--verify", "--strict", "-R",
                            "=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists",
                            exe], check=True)
            details = subprocess.check_output(["codesign", "-dv", "--verbose=4", exe],
                                              stderr=subprocess.STDOUT, text=True)
            require("TeamIdentifier="+os.environ["APPLE_TEAM_ID"] in details.splitlines())
            require("(runtime)" in details and "Timestamp=" in details)
    return root / NAME, wizard


def processes():
    if OS == "windows":
        raw = subprocess.check_output(["tasklist.exe", "/FO", "CSV", "/NH"])
        return {int(row[1]): row[0].lower().removesuffix(".exe")
                for row in csv.reader(raw.decode(errors="replace").splitlines()) if row}
    raw = subprocess.check_output(["ps", "-axo", "pid=,comm="], text=True)
    return {int(pid): Path(name).name for pid, name in
            (line.split(None, 1) for line in raw.splitlines() if line.strip())}


def wait_until(predicate, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(0.5)
    raise RuntimeError("release acceptance timeout: " + str(predicate.__code__.co_firstlineno))


def state_time(state):
    stamp = datetime.fromisoformat(state["updatedAt"].replace("Z", "+00:00"))
    require(stamp.tzinfo == timezone.utc)
    return stamp


def check_started_state(old, new, previous):
    # AppStorage::mark_clean_shutdown(false) writes precisely these fields.
    # This gate terminates the host externally, so no graceful shutdown is expected.
    require(old["cleanShutdown"] is True and new["cleanShutdown"] is False)
    require(state_time(old) <= state_time(previous) < state_time(new))
    require(new == dict(old, cleanShutdown=False, updatedAt=new["updatedAt"]))


def check_data(data, previous=None):
    seed = ROOT / "seed"
    for source in seed.rglob("*"):
        if source.is_file():
            dest = data / source.relative_to(seed)
            if source.suffix == ".json":
                old, new = (json.loads(p.read_bytes()) for p in (source, dest))
                if source == seed / "state.json" and previous is not None:
                    check_started_state(old, new, previous)
                elif source.name == "settings.json":
                    require(old["manualOutbound"] and old["theme"] == "dark")
                    for key in ("manualOutbound", "theme"):
                        require(old[key] == new[key])
                elif source.name != "app-log-v1.json":
                    if old != new:
                        raise ValueError("Unexpected change in seed file: " + source.name)
            else:
                require(source.read_bytes() == dest.read_bytes())


def launch(target, stable, cli, data):
    # All process control is external to the release and scoped to a new hosted VM.
    initial_state = (data / "state.json").read_bytes()
    previous = json.loads(initial_state) if stable else None
    baseline = set(processes())
    with subprocess.Popen(ci.command(target, stable), stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as proc:
        try:
            if stable:
                def dashboard():
                    require(proc.poll() is None)
                    return next((pid for pid, name in processes().items()
                                 if pid not in baseline and name.startswith("serylane-dash")), None)
                child = wait_until(dashboard)
            time.sleep(5)
            require(proc.poll() is None)
            result = invoke_installer(cli)
            require(result.returncode == 1 and b"Target busy." in result.stderr)
            if stable:
                require(dashboard() == child)
                os.kill(child, signal.SIGTERM)
                wait_until(lambda: child not in processes())
                time.sleep(6)
                require(proc.poll() is None)
                check_data(data, previous)
                if OS == "linux":
                    tree = subprocess.check_output(["xwininfo", "-root", "-tree"])
                    require(b"Serylane" in tree or b"serylane" in tree)
                if OS == "windows":
                    subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                                    f"if ((Get-Process -Id {proc.pid}).MainWindowHandle -eq 0) {{exit 1}}"],
                                   check=True)
            require(proc.poll() is None)
        finally:
            if OS == "linux" and stable:
                # AppImage extract-and-run wraps the real executable.
                for pid, name in processes().items():
                    if name == "serylane" and pid not in baseline:
                        os.kill(pid, signal.SIGTERM)
            elif proc.poll() is None:
                proc.terminate()
            try:
                proc.wait(timeout=25)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
    wait_until(lambda: not any(pid not in baseline and name.startswith("serylane")
                               for pid, name in processes().items()))
    check_data(data, previous)
    if not stable:
        require((data / "state.json").read_bytes() == initial_state)
    print("PASS release launch, busy refusal, retained seed", cli[1], flush=True)


def exercise(package, target, stable, other, data, wizard, prior=False):
    channel = "stable" if stable else "preview"
    directory = package / channel
    cli = [directory / INSTALLER, channel, target]
    before, untouched, saved = map(fingerprint, (target, other, data))
    backup = backup_path(ci.tx.workspace(target))
    manifest = json.loads((directory / "direct.json").read_bytes())
    predecessor.check_distribution_history(manifest, channel, OS, ci.ARCH)
    require(before in manifest["old"])
    negative_cases(cli, directory, before, data, saved)
    cli[0] = wizard
    for cycle in range(2):
        saved = fingerprint(data)
        require(invoke_installer(cli, success=True).stdout.strip() == b"installed")
        require(fingerprint(target) == manifest["new"] and fingerprint(backup) == before)
        require(fingerprint(other) == untouched and fingerprint(data) == saved)
        check_apple(target, stable)
        if cycle == 0:
            launch(target, stable, cli, data)
            require(invoke_installer(cli, success=True).stdout.strip() == b"already installed")
            launch(target, stable, cli, data)
        else:
            ci.tx.probe(target, stable)
        saved = fingerprint(data)
        undo = [cli[0], "restore-"+channel, target]
        require(invoke_installer(undo, success=True).stdout.strip() == b"restored")
        require(fingerprint(target) == before and not backup.exists())
        require(fingerprint(other) == untouched and fingerprint(data) == saved)
        if stable:
            identity = json.loads(subprocess.check_output([*ci.command(target, True),
                                                          "--serylane-update-probe"], timeout=60))
            require(identity == dict(version="0.7.54", identifier="com.cmmuu.mihomodesktop",
                                     os=OS, arch=ci.ARCH))
        elif prior:
            require(fingerprint(target) == before)
        else:
            ci.smoke(target)
        print("PASS original restored, coexistence", channel, target.parent.name, cycle, flush=True)


def main(root):
    data = ci.data_directory()
    require(not data.exists() and not data.is_symlink())
    package, wizard = extract(root)
    old, previews = ci.old_packages(root)
    if OS == "macos":
        for asset in [old, *sorted(root.glob("gpui-preview-*/*.zip"))]:
            if asset == old:
                subprocess.run(["tar", "xf", asset, "-C", asset.parent], check=True)
            else:
                subprocess.run(["ditto", "-x", "-k", asset, asset.parent], check=True)
                previews.append(asset.parent / target_payload(False))
        old = old.parent / target_payload(True)
        check_service_continuity(old, package / "stable" / target_payload(True))
    require(len(previews) == 2)
    if data.exists():
        require(not data.is_symlink() and all(p.name == "install-language" for p in data.iterdir()))
    shutil.copytree(ROOT / "seed", data, dirs_exist_ok=True)
    require((data / "settings.json").is_file() and (data / "user-rules.json").is_file())
    # All five independent previews must leave the pristine data tree intact.
    # Starting the host updates state.json, so finish them all before that.
    seed = fingerprint(data)
    for preview in previews:
        exercise(package, preview, False, old, data, wizard)
    prior = previous(root)
    a = prior / "stable" / target_payload(True)
    b = prior / "preview" / target_payload(False)
    previous_wizard, installed = predecessor.install_prior(root, prior)
    host, local = installed["stable"], installed["preview"]
    exercise(package, b, False, a, data, wizard, True)
    exercise(package, local, False, host, data, wizard, True)
    require(fingerprint(data) == seed)
    latest_tool = predecessor.install_latest(root, installed)
    exercise(package, local, False, host, data, wizard, True)
    require(fingerprint(data) == seed)

    exercise(package, old, True, previews[-1], data, wizard)
    exercise(package, a, True, b, data, wizard, True)
    # Cover 0.1.4 first, then use its own backup to exercise the 0.1.3 host.
    exercise(package, host, True, local, data, wizard, True)
    saved = fingerprint(data)
    predecessor.restore_latest(latest_tool, installed)
    require(fingerprint(data) == saved)
    exercise(package, host, True, local, data, wizard, True)
    saved = fingerprint(data)
    predecessor.restore_prior(previous_wizard, installed, prior)
    require(fingerprint(data) == saved)
    print("PASS signed distribution", NAME, os.environ["QA_INSTALLER"], os.environ["GITHUB_SHA"])


if __name__ == "__main__":
    with ci.runner_workspace("signed-") as tmp:
        main(tmp)
