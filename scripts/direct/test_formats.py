from pathlib import Path
import json
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from formats import ARCHES, FORMATS, inventory, name, index, ROOT
from release_set import check


class Formats(unittest.TestCase):
    def test_signed_catalog(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "packages"
            root.mkdir()
            for system, formats in FORMATS.items():
                for arch in ARCHES:
                    for ext in formats:
                        path = root / name(system, arch, ext)
                        path.write_bytes(path.name.encode())
            # Exercise the Windows text writer even on Unix CI. The signed
            # catalog must still be a single LF-terminated stream.
            original = Path.write_text
            def crlf(file, value, *args, **kwargs):
                return original(file, value.replace("\n", "\r\n"), *args, **kwargs)
            with patch.object(Path, "write_text", crlf):
                index(root)
            for filename in ("installers.json", "SHA256SUMS"):
                encoded = (root / filename).read_bytes()
                self.assertNotIn(b"\r", encoded)
                self.assertTrue(encoded.endswith(b"\n"))
            self.assertEqual((root / "SHA256SUMS").read_bytes().count(b"\n"), 12)
            files = sorted(root.iterdir())
            lines = subprocess.check_output(["node", ROOT / "scripts/sign-update-fixture.mjs", *files]).splitlines()
            self.assertEqual(len(files), len(lines))
            for file, line in zip(files, lines):
                signed = json.loads(line)
                (root / (file.name+".sig")).write_text(signed["signature"])
            config = Path(tmp) / "config.json"
            config.write_text(json.dumps({"plugins":{"updater":{"pubkey":signed["pubkey"]}}}))
            self.assertEqual(len(check(root, config)), 28)
            path.write_bytes(b"modified")
            with self.assertRaises(subprocess.CalledProcessError):
                check(root, config)

    def test_exact_set(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for system, formats in FORMATS.items():
                for arch in ARCHES:
                    for ext in formats:
                        path = root / name(system, arch, ext)
                        path.write_bytes(path.name.encode())
            self.assertEqual(len(inventory(root)), 12)
            extra = root / "extra.zip"
            extra.touch()
            with self.assertRaises(ValueError):
                inventory(root)
            extra.unlink()
            path.unlink()
            with self.assertRaises(ValueError):
                inventory(root)


if __name__ == "__main__":
    unittest.main()
