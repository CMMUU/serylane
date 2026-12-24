from pathlib import Path
import tempfile
import unittest
from formats import ARCHES, FORMATS, inventory, name


class Formats(unittest.TestCase):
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
