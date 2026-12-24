"""Black-box acceptance on clean hosted runners. Never linked into the apps."""
import csv
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time
import zipfile

from distribute import NAME, INSTALLER
import native_ci as ci
from install import OS, ROOT, backup_path, fingerprint, require, target_payload
from native_gate import invoke_installer, negative_cases


def verify(path):
    subprocess.run(["node", ROOT / "scripts/verify-update-signature.mjs",
                    ROOT / "src-tauri/tauri.conf.json", path, str(path)+".sig"], check=True)


def check_apple(app, stable):
    if OS != "macos":
        return
    if stable:
        subprocess.run(["bash", "scripts/verify-macos-identity.sh", app], check=True)
        subprocess.run(["xcrun", "stapler", "validate", app], check=True)
        subprocess.run(["spctl", "--assess", "--type", "execute", app], check=True)
    else:
        subprocess.run(["bash", "src-gpui/verify-preview-macos.sh", app, "release"], check=True)


def extract(root):
    packages = ROOT / "packages"
    archive = packages / (NAME + ".zip")
    sums = packages / "SHA256SUMS"
    verify(sums)
    verify(archive)
    require(hashlib.sha256(archive.read_bytes()).hexdigest()+"  "+archive.name in
            sums.read_text().splitlines())
    if OS == "windows":
        with zipfile.ZipFile(archive) as src:
            src.extractall(root)
    else:
        subprocess.run(["unzip", "-q", archive, "-d", root], check=True)
    for channel in ("stable", "preview"):
        package = root / NAME / channel
        verify(package / "direct.json")
        if OS == "macos":
            exe = package / INSTALLER
            subprocess.run(["codesign", "--verify", "--strict", "-R",
                            "=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists",
                            exe], check=True)
            details = subprocess.check_output(["codesign", "-dv", "--verbose=4", exe],
                                              stderr=subprocess.STDOUT, text=True)
            require("TeamIdentifier="+os.environ["APPLE_TEAM_ID"] in details.splitlines())
            require("(runtime)" in details and "Timestamp=" in details)
    return root / NAME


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
    previous = json.loads((data / "state.json").read_bytes()) if stable else None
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
    print("PASS release launch, busy refusal, retained seed", cli[1], flush=True)


def exercise(package, target, stable, other, data):
    channel = "stable" if stable else "preview"
    directory = package / channel
    cli = [directory / INSTALLER, channel, target]
    before, untouched, saved = map(fingerprint, (target, other, data))
    backup = backup_path(target.with_name("."+target.name+".gpui-013"))
    manifest = json.loads((directory / "direct.json").read_bytes())
    if stable and OS == "windows":
        require(len(manifest["old"]) == 2)
        require(len({v[1] for v in manifest["old"]}) == 2)
    require(before in manifest["old"])
    negative_cases(cli, directory, before, data, saved)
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
        else:
            ci.smoke(target)
        print("PASS original restored, coexistence", channel, target.parent.name, cycle, flush=True)


def main(root):
    data = ci.data_directory()
    require(not data.exists() and not data.is_symlink())
    package = extract(root)
    old, previews = ci.old_packages(root)
    if OS == "macos":
        for asset in [old, *sorted(root.glob("gpui-preview-*/*.zip"))]:
            if asset == old:
                subprocess.run(["tar", "xf", asset, "-C", asset.parent], check=True)
            else:
                subprocess.run(["ditto", "-x", "-k", asset, asset.parent], check=True)
                previews.append(asset.parent / target_payload(False))
        old = old.parent / target_payload(True)
    require(len(previews) == 2)
    if data.exists():
        require(not data.is_symlink() and all(p.name == "install-language" for p in data.iterdir()))
    shutil.copytree(ROOT / "seed", data, dirs_exist_ok=True)
    require((data / "settings.json").is_file() and (data / "user-rules.json").is_file())
    for preview in previews:
        exercise(package, preview, False, old, data)
    exercise(package, old, True, previews[-1], data)
    print("PASS signed distribution", NAME, os.environ["QA_INSTALLER"], os.environ["GITHUB_SHA"])


if __name__ == "__main__":
    ci.runner()
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="signed-") as tmp:
        main(Path(tmp).resolve())
