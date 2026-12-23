"""Offline regression checks for signed overlay inputs and restart evidence."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from accept_signed import check_started_state
import distribute as dist


class ReleaseGate(unittest.TestCase):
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
