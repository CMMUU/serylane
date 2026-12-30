"""Verified old installers -> actual instrumented builds. Disposable GitHub runners only."""
from contextlib import contextmanager
import errno
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
from native_gate import build_installer, invoke_installer, negative_cases
import zipfile
from unittest.mock import patch

import build_portable
import install as tx
from install import ARCH, OS, ROOT, require, fingerprint, target_payload
from instrument import instrument
import qa_mac
import predecessor

HERE = Path(__file__).resolve().parent
STABLE = "v0.7.54"
PREVIEWS = ["gpui-preview-0.1.0", "gpui-preview-0.1.1"]
ARM = ARCH == "aarch64"


def runner():
    require(os.environ.get("GITHUB_ACTIONS") == "true" and
            os.environ.get("GITHUB_REPOSITORY") == "CMMUU/serylane" and
            os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted" and
            os.environ.get("GITHUB_REF") == "refs/heads/dev/preview-native-formats")
    require(ARCH in ("aarch64", "x86_64"))
    require(os.environ["RUNNER_ARCH"] == ("ARM64" if ARM else "X64"))


def cleanup_workspace(temp, original):
    # A late directory entry can race the final rmdir on a Mac. Retry only
    # cleanup of this particular CI directory, never any installer operation.
    root = Path(temp.name)
    delays = (0.15, 0.45, 1.0)
    for attempt in range(len(delays) + 1):
        try:
            if attempt:
                # The original TemporaryDirectory finalizer is already detached.
                shutil.rmtree(root)
            else:
                temp.cleanup()
            require(not os.path.lexists(root))
            return
        except OSError as exc:
            if OS != "macos" or exc.errno != errno.ENOTEMPTY or attempt == len(delays):
                raise
            time.sleep(delays[attempt])
            if not os.path.lexists(root):
                return
            require(not root.is_symlink() and os.path.samestat(root.stat(), original))
            require(not any(os.path.ismount(root / v) for v in ("volume", "prior-volume", "prior-014/prior-volume")))
            print("macOS temporary directory still populated; cleanup retry", attempt + 1, flush=True)


@contextmanager
def runner_workspace(prefix):
    runner()
    require(prefix in ("signed-", "overlay-"))
    temp = tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix=prefix)
    root = Path(temp.name).resolve()
    original = root.stat()
    try:
        yield root
    finally:
        cleanup_workspace(temp, original)


def data_directory():
    if OS == "windows":
        base = Path(os.environ["APPDATA"])
    elif OS == "macos":
        base = Path.home() / "Library/Application Support"
    else:
        base = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share"))
    return base / "com.cmmuu.mihomodesktop"


def fetch(root, tag, name):
    known = json.loads((HERE / "baselines.json").read_bytes())[name]
    base = root / tag
    base.mkdir()
    for suffix in ("", ".sig"):
        url = f"https://github.com/CMMUU/serylane/releases/download/{tag}/{name}{suffix}"
        subprocess.run(["curl", "-fsSL", "--retry", "4", "--max-time", "300", "--proto", "=https",
                        "-o", base / (name+suffix), url], check=True)
    asset = base / name
    require(asset.stat().st_size == known["size"] and
            "sha256:"+hashlib.sha256(asset.read_bytes()).hexdigest() == known["digest"])
    subprocess.run(["node", ROOT / "scripts/verify-update-signature.mjs",
                    ROOT / "src-tauri/tauri.conf.json", asset, str(asset)+".sig"], check=True)
    (root / (tag+".json")).write_text(json.dumps({"assets": [dict(known, name=name)]}))
    print("Verified", name, flush=True)
    return asset


def old_packages(root):
    suffix = {"windows": "win32-ARM64" if ARM else "win32-AMD64",
              "linux": f"linux-{ARCH}", "macos": "darwin-arm64" if ARM else "darwin-x86_64"}[OS]
    win = "arm64" if ARM else "x64"
    stable_suffix = {"windows": win + ("_en-US.msi" if os.environ["QA_INSTALLER"] == "msi" else "-setup.exe"),
                     "linux": "aarch64.AppImage" if ARM else "amd64.AppImage",
                     "macos": "aarch64.app.tar.gz" if ARM else "x64.app.tar.gz"}[OS]
    old = fetch(root, STABLE, "Serylane_0.7.54_"+stable_suffix)
    previews = []
    for tag in PREVIEWS:
        archive = fetch(root, tag, f"serylane-{tag}-{suffix}.zip")
        if OS != "macos":
            binary = archive.parent / target_payload(False)
            with zipfile.ZipFile(archive) as src:
                binary.write_bytes(src.read(binary.name))
            binary.chmod(0o755)
            previews.append(binary)
    if OS == "windows":
        dest = root / "installed"
        if old.suffix == ".msi":
            cmd = ["msiexec.exe", "/i", old, "/qn", "/norestart", f"INSTALLDIR={dest}"]
        else:
            # NSIS requires the unquoted absolute destination at the end.
            cmd = f'"{old}" /S /D={dest}'
        require(subprocess.run(cmd, timeout=240).returncode in (0, 3010))
        old = dest / "serylane.exe"
        require(old.is_file())
    elif OS == "linux":
        old.chmod(0o755)
    return old, previews


def candidate(root, old, previews):
    instrument(ROOT)
    if OS != "macos":
        package = root / "candidate"
        build_portable.build(package, [old], previews)
        return package, old, previews
    subprocess.run(["cargo", "build", "--all-features", "--locked"], cwd=ROOT / "src-gpui", check=True)
    subprocess.run(["npm", "run", "build"], check=True,
                   env=dict(os.environ, SERYLANE_PREVIEW_EDITION="atlas"))
    subprocess.run(["codesign", "--force", "--sign", "-", ROOT / "src-gpui/target/debug/serylane-gpui-preview"], check=True)
    digest = hashlib.sha256((ROOT / "src-gpui/target/debug/serylane-gpui-preview").read_bytes()).hexdigest()
    subprocess.run(["cargo", "build", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
                    "--features", "tauri/custom-protocol", "--bin", "serylane"], check=True,
                   env=dict(os.environ, SERYLANE_DASHBOARD_SHA256=digest))
    qa_mac.build(root)
    return (root, root / "stable" / STABLE / target_payload(True),
            [root / "preview" / tag / target_payload(False) for tag in PREVIEWS])


def command(target, stable):
    if OS == "macos":
        return [target / "Contents/MacOS" / (tx.STABLE if stable else tx.PREVIEW)]
    if stable and OS == "linux":
        return [target, "--appimage-extract-and-run"]
    return [target]


def smoke(target):
    result = subprocess.run([*command(target, False), "--smoke"], timeout=75, capture_output=True)
    require(result.returncode == 0 and b"navigation and theme passed" in result.stderr)


def signed_cli(root, package, channel, target):
    # Isolated test public key in the installer copy only. App updater trust remains unchanged.
    tool = root / ("tool-"+channel)
    if not tool.exists():
        tool.mkdir()
        signed = json.loads(subprocess.check_output(["node", ROOT / "scripts/sign-update-fixture.mjs",
                                                      package / "direct.json"]))
        (tool / "src-tauri").mkdir()
        (tool / "src-tauri/tauri.conf.json").write_text(json.dumps(
            {"plugins": {"updater": {"pubkey": signed["pubkey"]}}}))
        (package / "direct.json.sig").write_text(signed["signature"])
        build_installer(tool, package)
    return [package / ("Serylane-Install.exe" if OS == "windows" else "Serylane-Install"), channel, target]


def native_rollback(root, package, channel, target, cli, before):
    # Sign a test-only payload whose identity probe cannot succeed. It never
    # has access to application data. Check restoration by the real binary.
    case = root / ("failed-probe-" + channel)
    bad = case / "package"
    stable = channel == "stable"
    if not case.exists():
        bad.mkdir(parents=True)
        payload = bad / target_payload(stable)
        if OS == "macos":
            binary = payload / "Contents/MacOS" / (tx.STABLE if stable else tx.PREVIEW)
            binary.parent.mkdir(parents=True)
        else:
            binary = payload
        shutil.copy2(cli[0], binary)
        manifest = json.loads((package / "direct.json").read_bytes())
        manifest["new"] = fingerprint(payload)
        if "dashboard" in manifest:
            name = "serylane-dashboard-" + manifest["dashboard"] + ".exe"
            shutil.copy2(package / name, bad / name)
        (bad / "direct.json").write_text(json.dumps(manifest))
    failure = invoke_installer(signed_cli(case, bad, channel, target))
    require(failure.returncode == 1 and b"Restored previous application." in failure.stderr)
    require(fingerprint(target) == before)
    print("PASS native signed failed-probe rollback", channel, flush=True)


def preview_busy(package, cli, target):
    # Hold the real GPUI executable on its input pipe before any rendering.
    binary = package / target_payload(False)
    before = fingerprint(target)
    with subprocess.Popen([*command(binary, False), "--serylane-dashboard"],
                          stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as proc:
        try:
            deadline = time.monotonic() + 15
            while True:
                require(proc.poll() is None and time.monotonic() < deadline)
                try:
                    tx.idle(False)
                except tx.BusyError:
                    break
                time.sleep(0.1)
            busy = invoke_installer(cli)
            require(busy.returncode == 1 and b"Target busy." in busy.stderr)
            require(proc.poll() is None and fingerprint(target) == before)
        finally:
            proc.stdin.close()
        require(proc.wait(timeout=15) == 2)
    print("PASS preview process busy rejection", flush=True)


@contextmanager
def interrupted_install(target, backup):
    # Older overlays share the target and workspace. A nonempty .app cannot
    # replace the previous pass's parked bundle. Keep each gap on this volume.
    with tempfile.TemporaryDirectory(dir=backup.parent, prefix="first-install-") as tmp:
        parked = Path(tmp) / target.name
        tx.replace(target, parked)
        yield parked


def upgrade(root, package, target, stable, other, data):
    channel = "stable" if stable else "preview"
    package = package / channel
    manifest = json.loads((package / "direct.json").read_bytes())
    cli = signed_cli(root, package, channel, target)
    before = fingerprint(target)
    untouched = fingerprint(other)
    saved = fingerprint(data)
    require(before in manifest["old"])
    negative_cases(cli, package, before, data, saved)
    if not stable:
        preview_busy(package, cli, target)
    native_rollback(root, package, channel, target, cli, before)
    with patch.object(tx, "probe", side_effect=RuntimeError("injected")):
        try:
            tx.install(target, package, manifest, channel)
        except RuntimeError as failure:
            require(str(failure) == "injected")
        else:
            raise AssertionError("missing failure")
    require(fingerprint(target) == before and fingerprint(data) == saved)
    backup = tx.backup_path(tx.workspace(target))
    # First use the regular user path from an intact installation.
    require(invoke_installer(cli, success=True).stdout.strip() == b"installed")
    require(fingerprint(backup) == before and fingerprint(target) == manifest["new"])
    # Recreate the interruption gap while retaining the authentic original.
    with interrupted_install(target, backup) as parked:
        for expected in (b"installed", b"already installed"):
            require(invoke_installer(cli, success=True).stdout.strip() == expected)
        require(fingerprint(parked) == manifest["new"])
    require(fingerprint(target) == manifest["new"] and fingerprint(backup) == before)
    require(fingerprint(other) == untouched and fingerprint(data) == saved)
    print("PASS", channel, target.parent.name, "rollback, interrupted rename, install, repeat, coexistence", flush=True)
    return cli


def launch(root, stable, number, cli):
    frame = root / f"frame-{number}"
    result = root / f"result-{number}"
    env = dict(os.environ, QA_FRAME=str(frame), QA_RESULT=str(result), QA_PASS=str(number),
               QA_STARTED=str(root / f"pass-{number}"), QA_ORDER=str(root / "order"),
               QA_CAPTURE_READY=str(root / "ready-4"), QA_CAPTURE_OK=str(root / "captured-4"),
               QA_SCREEN=str(ROOT / "isolated-gpui.png"))
    release = root / f"continue-{number}"
    env["QA_CONTINUE"] = str(release)
    try:
        with subprocess.Popen(command(stable, True), env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as proc:
            try:
                deadline = time.monotonic() + 90
                while not Path(env["QA_STARTED"]).exists():
                    require(proc.poll() is None and time.monotonic() < deadline)
                    time.sleep(0.2)
                before = fingerprint(stable)
                busy = invoke_installer(cli)
                require(busy.returncode == 1 and b"Target busy." in busy.stderr)
                require(proc.poll() is None and fingerprint(stable) == before)
                print("PASS live stable busy rejection", number, flush=True)
                if number == 4:
                    ready = Path(env["QA_CAPTURE_READY"])
                    while not ready.exists():
                        if proc.poll() is not None or time.monotonic() >= deadline:
                            raise RuntimeError("GPUI restart readback failed before capture")
                        time.sleep(0.05)
                    marker, sep, pid = ready.read_bytes().partition(b":")
                    require(marker == b"readback-ok" and sep and pid.isdigit() and 0 < int(pid) <= 0xffffffff)
                    env["QA_WINDOW_PID"] = pid.decode("ascii")
                    print("PASS GPUI order and quota readback before native screenshot", flush=True)
                    subprocess.run([sys.executable, HERE / "qa_capture.py"], env=env,
                                   stdout=sys.stdout, stderr=sys.stderr, check=True, timeout=20)
                    ack = Path(env["QA_CAPTURE_OK"])
                    temp = ack.with_suffix(".tmp")
                    temp.write_bytes(b"captured")
                    temp.rename(ack)
                release.touch()
                proc.wait(timeout=120)
            finally:
                if proc.poll() is None:
                    proc.kill()
    except subprocess.TimeoutExpired:
        print("App timeout", number, "GPUI frame", frame.exists(), "IPC started",
              (root / f"pass-{number}").exists(), "finish received", result.exists(), flush=True)
        raise
    stage = result.read_text() if result.exists() else "missing"
    print("App restart", number, "exit", proc.returncode, "GPUI frame", frame.exists(),
          "WebView result", stage if stage in "0123456" else "missing", flush=True)
    require(proc.returncode == 0 and stage == "0" and frame.read_bytes() == b"drawn")


def main(root):
    data = data_directory()
    require(not data.exists() and not data.is_symlink())
    old, previews = old_packages(root)
    package, stable, previews = candidate(root, old, previews)
    from distribute import previous
    previous_root = previous(root)
    prior_tool, prior_targets = predecessor.install_prior(root, previous_root)
    previous_targets = {}
    for channel in ("stable", "preview"):
        path = package / channel / "direct.json"
        m = json.loads(path.read_bytes())
        target = previous_root / channel / target_payload(channel == "stable")
        previous_targets[channel] = target
        old_digest = fingerprint(target)
        predecessor.append_history(m, channel, old_digest)
        path.write_text(json.dumps(m))
    identity = json.loads(subprocess.check_output([*command(stable, True), "--serylane-update-probe"], timeout=60))
    require(identity == dict(version="0.7.54", identifier="com.cmmuu.mihomodesktop", os=OS, arch=ARCH))
    for binary in previews:
        smoke(binary)
    print("PASS published host identity and both original GPUI frame checks", flush=True)
    subprocess.run(["cargo", "test", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
                    "--lib", "gpui_host::tests::reopen_storage"], check=True,
                   env=dict(os.environ, QA_ROOT=str(root), SERYLANE_ISOLATED_INSTALL_TEST=str(HERE / "native_seed.py")))
    if data.exists():
        require(not data.is_symlink() and all(p.name == "install-language" for p in data.iterdir()))
    shutil.copytree(root / "seed", data, dirs_exist_ok=True)
    initial_seed = fingerprint(data)
    for version, targets in (("0.1.2", previous_targets), ("0.1.3", prior_targets),
                             (predecessor.LATEST, prior_targets)):
        if version == predecessor.LATEST:
            latest_tool = predecessor.install_latest(root, targets)
        for channel in ("preview", "stable"):
            target = targets[channel]
            other = targets["preview" if channel == "stable" else "stable"]
            before = fingerprint(target)
            cli = upgrade(root, package, target, channel == "stable", other, data)
            invoke_installer([cli[0], "restore-" + channel, target], success=True)
            require(fingerprint(target) == before)
            print("PASS", version, "installed overlay upgrade and restore", channel, flush=True)
    predecessor.restore_latest(latest_tool, prior_targets)
    predecessor.restore_prior(prior_tool, prior_targets, previous_root)
    require(fingerprint(data) == initial_seed)
    for binary in previews:
        upgrade(root, package, binary, False, stable, data)
        smoke(binary)
    cli = upgrade(root, package, stable, True, previews[-1], data)
    launch(root, stable, 1, cli)
    saved = fingerprint(data)
    require(invoke_installer(cli, success=True).stdout.strip() == b"already installed")
    require(saved == fingerprint(data))
    launch(root, stable, 2, cli)
    print("PASS legacy migration warning and read-only history", flush=True)
    # Keep the tested legacy fixture untouched. Stage an independent normal
    # profile in the disposable runner before a fresh old-to-new transaction.
    data.rename(data.with_name("kingfish-legacy-" + root.name))
    shutil.copytree(root / "seed", data)
    settings = data / "settings.json"
    values = json.loads(settings.read_bytes())
    require(values["manualOutbound"] is not None)
    values["manualOutbound"] = None
    settings.write_text(json.dumps(values), encoding="utf-8")
    backup = tx.backup_path(tx.workspace(stable))
    tx.replace(stable, backup.with_name("legacy-tested"))
    tx.replace(backup, stable)
    require(fingerprint(stable) in json.loads((package / "stable/direct.json").read_bytes())["old"])
    initial = fingerprint(data)
    require(invoke_installer(cli, success=True).stdout.strip() == b"installed")
    require(fingerprint(data) == initial)
    launch(root, stable, 3, cli)
    if OS == "windows" and ARM:
        from qa_desktop import restart
        restart(root, stable, cli)
    else:
        launch(root, stable, 4, cli)
    print("PASS ordinary profile native rule validation and two application launches", flush=True)
    print("PASS installed GPUI + management WebView, active subscription, node, history, rules, settings write/restart", flush=True)


if __name__ == "__main__":
    with runner_workspace("overlay-") as temp:
        main(temp)
        # Transfer only synthetic storage to the fresh signed-package runners.
        shutil.make_archive(str(ROOT / "seed"), "tar", temp / "seed")
