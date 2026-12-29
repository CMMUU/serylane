"""Offline regression checks for signed overlay inputs and restart evidence."""
from pathlib import Path
import json
import tempfile
import unittest
from unittest.mock import patch

import accept_signed as gate
from accept_signed import check_started_state
import distribute as dist


class ReleaseGate(unittest.TestCase):
    def test_native_version_and_historical_coverage(self):
        import predecessor as prior
        import formats
        self.assertEqual(formats.VERSION, "0.1.4")
        self.assertEqual(formats.TAG, "gpui-preview-0.1.4")
        target = Path("original.app")
        self.assertEqual(gate.ci.tx.workspace(target).name, ".original.app.gpui-014")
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
        self.assertEqual(len(fingerprints), 12)

    def test_history_rejects_repeated_and_current_payloads(self):
        import predecessor as prior
        for channel in prior.CHANNELS:
            installed = prior.installed_fingerprint(channel)
            manifest = dict(old=[[1, "original"]], new=[2, "current"])
            older = [3, "0.1.2"]
            prior.append_history(manifest, channel, older)
            self.assertEqual(manifest["old"], [[1, "original"], older, installed])
            for bad in [older, installed, manifest["new"], [4, "another"]]:
                with self.assertRaises(ValueError):
                    prior.append_history(manifest, channel, bad)
                self.assertEqual(len(manifest["old"]), 3)
            with self.assertRaises(ValueError):
                prior.append_history(dict(old=[], new=installed), channel, older)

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
