"""Offline regression checks for signed overlay inputs and restart evidence."""
from pathlib import Path
import errno
import json
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

import accept_signed as gate
from accept_signed import check_started_state
import distribute as dist


class ReleaseGate(unittest.TestCase):
    def test_interruption_repeated_for_two_prior_installers(self):
        from native_ci import interrupted_install
        for name in ("Serylane.app", "serylane.exe"):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp:
                target = Path(tmp) / name
                backup = Path(tmp) / "workspace" / "backup"
                backup.parent.mkdir()
                backup.write_bytes(b"original")
                for version in (b"013", b"014"):
                    if target.suffix == ".app":
                        target.mkdir(exist_ok=True)
                        payload = target / "binary"
                    else:
                        payload = target
                    payload.write_bytes(version)
                    with interrupted_install(target, backup) as parked:
                        self.assertFalse(target.exists())
                        self.assertEqual((parked / payload.relative_to(target)).read_bytes(), version)
                        payload.parent.mkdir(exist_ok=True)
                        payload.write_bytes(b"installed")
                    self.assertFalse(parked.parent.exists())
                    self.assertEqual(payload.read_bytes(), b"installed")
                    self.assertEqual(backup.read_bytes(), b"original")

    def test_macos_bundle_uses_desktop_icon(self):
        import plistlib
        from mac_image import ICON, check_bundle
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "Serylane Installer.app"
            assets = app / "Contents/Resources"
            assets.mkdir(parents=True)
            plist = app / "Contents/Info.plist"
            icon = assets / "Serylane.icns"
            icon.write_bytes(ICON.read_bytes())
            for name in ("Serylane.icns", "Serylane"):
                plist.write_bytes(plistlib.dumps(dict(CFBundleIconFile=name)))
                check_bundle(app)
            icon.write_bytes(b"obsolete")
            with self.assertRaises(ValueError):
                check_bundle(app)

    def test_windows_icon_all_sizes_checked(self):
        import struct
        from windows_icon import ICON, check_frames
        raw = ICON.read_bytes()
        group = bytearray(raw[:6])
        frames = {}
        for i in range(struct.unpack_from("<H", raw, 4)[0]):
            entry = 6 + 16 * i
            n, start = struct.unpack_from("<II", raw, entry + 8)
            frames[3, i+1] = raw[start:start+n]
            group += raw[entry:entry+12] + struct.pack("<H", i+1)
        frames[14, 1] = bytes(group)
        check_frames(lambda kind, key: frames[kind, key])
        frames[3, 1] = b"obsolete"
        with self.assertRaises(ValueError):
            check_frames(lambda kind, key: frames[kind, key])

    def test_preview_and_desktop_share_brand(self):
        root = gate.ROOT
        icon = root / "src-tauri/icons"
        self.assertEqual((root / "assets/brand/app-icon-128.png").read_bytes(),
                         (icon / "128x128.png").read_bytes())
        for suffix in ("ico", "icns", "png", "svg"):
            self.assertFalse((root / "src-gpui/assets/atlas" / ("atlas." + suffix)).exists())
        for rc in (root / "src-gpui/atlas.rc", root / "scripts/direct/native/installer.rc"):
            resource = rc.read_text().strip().split('"')[1]
            self.assertTrue((rc.parent / resource).samefile(icon / "icon.ico"))
        self.assertIn('include_bytes!("../../src-tauri/icons/128x128@2x.png")',
                      (root / "src-gpui/src/atlas.rs").read_text(encoding="utf-8"))
        self.assertIn('assets/brand/app-icon-128.png',
                      (root / "src/atlas-manager.ts").read_text(encoding="utf-8"))

    def test_only_macos_late_entry_cleanup_is_retried(self):
        ci = gate.ci
        with tempfile.TemporaryDirectory() as parent, patch.dict(ci.os.environ, RUNNER_TEMP=parent), \
                patch.object(ci, "runner") as guard, patch.object(ci, "OS", "macos"), \
                patch.object(ci.time, "sleep") as pause:
            rmdir = ci.os.rmdir

            def late_entry(path, *args, **kwargs):
                if Path(path).resolve() == owned and not pause.called:
                    (owned / "late").write_text("only in test")
                    if ci.os.name == "nt":
                        raise OSError(errno.ENOTEMPTY, "simulated Mac directory race")
                return rmdir(path, *args, **kwargs)

            with patch.object(ci.os, "rmdir", side_effect=late_entry):
                with ci.runner_workspace("overlay-") as owned:
                    (owned / "data").write_bytes(b"fixture")
            self.assertFalse(owned.exists())
            guard.assert_called_once()
            pause.assert_called_once_with(0.15)

    def test_cleanup_retries_are_bounded_and_do_not_mask_test_failures(self):
        ci = gate.ci
        with tempfile.TemporaryDirectory() as parent, patch.dict(ci.os.environ, RUNNER_TEMP=parent), \
                patch.object(ci, "runner"), patch.object(ci, "OS", "macos"), \
                patch.object(ci.time, "sleep") as pause:
            with self.assertRaisesRegex(OSError, "test body"):
                with ci.runner_workspace("signed-"):
                    raise OSError(errno.ENOTEMPTY, "test body")
            pause.assert_not_called()
            for system, code, retries in (("macos", errno.ENOTEMPTY, 3),
                                         ("macos", errno.EACCES, 0),
                                         ("linux", errno.ENOTEMPTY, 0)):
                with self.subTest(system=system, code=code):
                    with patch.object(ci, "OS", system), patch.object(ci.shutil, "rmtree",
                            side_effect=OSError(code, "still busy")) as remove:
                        pause.reset_mock()
                        with self.assertRaisesRegex(OSError, "still busy"):
                            with ci.runner_workspace("signed-"):
                                pass
                        self.assertEqual(pause.call_count, retries)
                        self.assertEqual(remove.call_count, retries + 1)

    def test_cleanup_refuses_a_replaced_or_mounted_workspace(self):
        ci = gate.ci
        with tempfile.TemporaryDirectory() as parent, patch.object(ci, "OS", "macos"), \
                patch.object(ci.time, "sleep"):
            with tempfile.TemporaryDirectory(dir=parent) as root:
                owner = Path(root)
                other = Path(parent)
                with patch.object(ci.shutil, "rmtree", side_effect=OSError(errno.ENOTEMPTY, "late")) as remove:
                    for original, mounted in ((other.stat(), False), (owner.stat(), True)):
                        remove.reset_mock()
                        with patch.object(ci.os.path, "ismount", return_value=mounted), self.assertRaises(ValueError):
                            temp = SimpleNamespace(name=root, cleanup=lambda: ci.shutil.rmtree(root))
                            ci.cleanup_workspace(temp, original)
                        remove.assert_called_once_with(root)

    def test_native_version_and_historical_coverage(self):
        import predecessor as prior
        import formats
        self.assertEqual(formats.VERSION, "0.1.5")
        self.assertEqual(formats.TAG, "gpui-preview-0.1.5")
        target = Path("original.app")
        self.assertEqual(gate.ci.tx.workspace(target).name, ".original.app.gpui-015")
        self.assertEqual(prior.legacy_backup(target).parent.name, ".original.app.gpui-013")
        # Previous packages have different formats, not the 0.1.2 ZIP.
        fingerprints = set()
        for os_name, extension in [("linux", "deb"), ("windows", "exe"), ("macos", "dmg")]:
            for arch, suffix in [("x86_64", "x64"), ("aarch64", "arm64")]:
                self.assertEqual(prior.filename(os_name, arch),
                                 f"Serylane-Preview-0.1.3-{os_name}-{suffix}.{extension}")
                for channel in prior.CHANNELS:
                    size, digest = prior.installed_fingerprint(channel, os_name, arch)
                    self.assertGreater(size, 0)
                    fingerprints.add(digest)
                    latest = prior.installed_fingerprint(channel, os_name, arch, prior.LATEST)
                    self.assertGreater(latest[0], 0)
                    fingerprints.add(latest[1])
        self.assertEqual(len(fingerprints), 24)
        self.assertEqual(prior.legacy_backup(target, prior.LATEST).parent.name, ".original.app.gpui-014")

    def test_history_rejects_repeated_and_current_payloads(self):
        import predecessor as prior
        for channel in prior.CHANNELS:
            installed = prior.installed_fingerprint(channel)
            manifest = dict(old=[[1, "original"]], new=[2, "current"])
            latest = prior.installed_fingerprint(channel, version=prior.LATEST)
            older = [3, "0.1.2"]
            prior.append_history(manifest, channel, older)
            self.assertEqual(manifest["old"], [[1, "original"], older, installed, latest])
            for bad in [older, installed, latest, manifest["new"], [4, "another"]]:
                with self.assertRaises(ValueError):
                    prior.append_history(manifest, channel, bad)
                self.assertEqual(len(manifest["old"]), 4)
            with self.assertRaises(ValueError):
                prior.append_history(dict(old=[], new=installed), channel, older)

    def test_distribution_histories_match_each_platform_and_channel(self):
        import predecessor as prior
        for system in ("macos", "windows", "linux"):
            for arch in ("x86_64", "aarch64"):
                for channel in prior.CHANNELS:
                    with self.subTest(system=system, arch=arch, channel=channel):
                        pins = prior.installed_fingerprint(channel, system, arch)
                        originals = [[1, "host-NSIS"], [2, "host-MSI"]] if system == "windows" else [[1, "host"]]
                        if channel == "preview":
                            originals = [[1, "0.1.0"], [2, "0.1.1"]]
                        latest = prior.installed_fingerprint(channel, system, arch, prior.LATEST)
                        history = [*originals, [3, "0.1.2"], pins, latest]
                        current = [4, "0.1.5"]
                        args = channel, system, arch
                        prior.check_distribution_history(dict(old=history, new=current), *args)
                        other = "aarch64" if arch == "x86_64" else "x86_64"
                        wrong = prior.installed_fingerprint(channel, system, other, prior.LATEST)
                        for bad in (history[1:], history[:-1], [current, *history],
                                    [*originals, [9, originals[0][1]], pins],
                                    [*history[:-1], wrong], [*history[:-2], latest, pins],
                                    [*originals, current, pins, latest]):
                            with self.assertRaises(ValueError):
                                prior.check_distribution_history(dict(old=bad, new=current), *args)

    def test_intermediate_backup_is_verified_before_using_the_old_wizard(self):
        import predecessor as prior
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            before = root / "0.1.2"
            target = root / "0.1.3" / "test"
            target.parent.mkdir()
            target.write_bytes(b"0.1.3")
            src = before / "stable" / target.name
            src.parent.mkdir(parents=True)
            src.write_bytes(b"0.1.2")
            old = prior.legacy_backup(target)
            old.parent.mkdir()
            old.write_bytes(b"unexpected change")
            with patch.object(prior, "installed_fingerprint", return_value=prior.fingerprint(target)), \
                    patch.object(prior, "invoke_installer") as launch:
                with self.assertRaises(ValueError):
                    prior.restore_prior(root / "wizard", dict(stable=target), before)
                launch.assert_not_called()
            self.assertEqual(target.read_bytes(), b"0.1.3")
            self.assertEqual(old.read_bytes(), b"unexpected change")

    def test_only_expected_startup_writes(self):
        seed = dict(cleanShutdown=True, updatedAt="2026-12-23T12:00:00Z",
                    activeProfileId="one", activeRevisionId="two",
                    desiredRunning=False, systemProxySnapshotPresent=False)
        live = dict(seed, cleanShutdown=False, updatedAt="2026-12-23T12:00:01Z")
        restarted = dict(live, updatedAt="2026-12-23T12:00:02Z")
        check_started_state(seed, live, seed)
        check_started_state(seed, restarted, live)
        for key, value in dict(activeProfileId="other", activeRevisionId="other",
                               desiredRunning=True, systemProxySnapshotPresent=True,
                               cleanShutdown=True, updatedAt=live["updatedAt"],
                               injected=True).items():
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_started_state(seed, dict(restarted, **{key: value}), live)

    def test_all_preview_histories_use_the_pristine_seed_before_host_start(self):
        # Replay the actual orchestration without any platform installer or process.
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            seed, data = root / "seed", root / "data"
            seed.mkdir()
            original = dict(cleanShutdown=True, updatedAt="2026-12-23T12:00:00Z", activeProfileId="one")
            (seed / "state.json").write_text(json.dumps(original))
            (seed / "settings.json").write_text(json.dumps(dict(theme="dark", manualOutbound="node")))
            (seed / "user-rules.json").write_text("{}")
            installed = {c: root / "prior" / c for c in ("stable", "preview")}
            version = "0.1.3"
            history = []

            def upgrade(_, targets):
                nonlocal version
                self.assertEqual(targets, installed)
                version = "0.1.4"
                return "latest"

            def restore(tool, targets):
                nonlocal version
                self.assertEqual((tool, targets, version), ("latest", installed, "0.1.4"))
                version = "0.1.3"

            def exercise(_, target, stable, other, location, wizard, prior=False):
                self.assertEqual(location, data)
                baseline = version if target in installed.values() else target.relative_to(root).parts[0]
                history.append((stable, baseline))
                if not stable:
                    gate.check_data(data)
                    return
                state = data / "state.json"
                previous = json.loads(state.read_bytes())
                state.write_text(json.dumps(dict(original, cleanShutdown=False,
                                                 updatedAt=f"2026-12-23T12:01:{len(history):02d}Z")))
                gate.check_data(data, previous)

            old = root / "v0.7.54" / "host"
            previews = [root / label / "preview" for label in ("0.1.0", "0.1.1")]
            with (patch.multiple(gate, ROOT=root, OS="linux", exercise=exercise,
                                 extract=lambda _: (root, "wizard"), previous=lambda _: root / "0.1.2"),
                  patch.multiple(gate.ci, data_directory=lambda: data, old_packages=lambda _: (old, previews)),
                  patch.multiple(gate.predecessor, install_prior=lambda *_: ("prior", installed),
                                 install_latest=upgrade, restore_latest=restore, restore_prior=lambda *_: None),
                  patch.dict(gate.os.environ, QA_INSTALLER="test", GITHUB_SHA="test"),
                  patch.object(gate, "print", create=True)):
                gate.main(root)
            self.assertEqual([s for s, _ in history], [False] * 5 + [True] * 4)
            self.assertCountEqual([v for stable, v in history if not stable],
                                  ["0.1.0", "0.1.1", "0.1.2", "0.1.3", "0.1.4"])
            self.assertCountEqual([v for stable, v in history if stable],
                                  ["v0.7.54", "0.1.2", "0.1.3", "0.1.4"])

    def test_preview_cannot_reuse_a_stable_startup_as_pristine_state(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(gate, "ROOT", Path(temp)):
            seed, data = Path(temp) / "seed", Path(temp) / "data"
            seed.mkdir()
            data.mkdir()
            old = dict(cleanShutdown=True, updatedAt="2026-12-23T12:00:00Z", activeProfileId="one")
            live = dict(old, cleanShutdown=False, updatedAt="2026-12-23T12:00:01Z")
            (seed / "state.json").write_text(json.dumps(old))
            state = data / "state.json"
            state.write_text(json.dumps(old))
            gate.check_data(data)
            state.write_text(json.dumps(live))
            gate.check_data(data, old)
            with self.assertRaisesRegex(ValueError, "state.json"):
                gate.check_data(data)
            state.write_text(json.dumps(dict(live, activeProfileId="other")))
            with self.assertRaises(ValueError):
                gate.check_data(data, old)

    def test_msiexec_image_and_nsis_are_independent(self):
        for arch, suffix in (("x86_64", "x64"), ("aarch64", "arm64")):
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                host = root / "serylane.exe"
                host.write_bytes(b"NSIS")
                msi = root / "msi" / "Serylane.msi"
                def extract(args, **options):
                    self.assertEqual(args[:3], ["msiexec.exe", "/a", msi])
                    self.assertTrue(options["check"])
                    image = Path(args[-1].removeprefix("TARGETDIR=")) / "Serylane"
                    image.mkdir()
                    (image / host.name).write_bytes(b"MSI")

                identity = dict(os="windows", arch=arch, identifier="com.cmmuu.mihomodesktop",
                                version="0.7.54")
                with patch.multiple(dist, WORK=root, OS="windows", ARCH=arch), \
                     patch.dict(dist.os.environ, QA_INSTALLER="default"), \
                     patch.object(dist.ci, "fetch", return_value=msi) as fetch, \
                     patch.object(dist.subprocess, "run", side_effect=extract), \
                     patch.object(dist.subprocess, "check_output",
                                  return_value=dist.json.dumps(identity)) as probe:
                    hosts = dist.windows_baselines(host)
                    fetch.assert_called_once_with(root / "msi", "v0.7.54",
                                                  f"Serylane_0.7.54_{suffix}_en-US.msi")
                    self.assertEqual(probe.call_count, 2)
                    self.assertEqual([p.read_bytes() for p in hosts], [b"NSIS", b"MSI"])


if __name__ == "__main__":
    unittest.main()
