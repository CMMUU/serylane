"""Bundle the installer, trusted verification key and verifier beside direct.json."""
import argparse
import json
from pathlib import Path
import shutil
import tempfile
import zipapp
from install import ROOT, require

LAUNCHER = '''import install
import sys
import tempfile
import zipfile
from pathlib import Path

if len(sys.argv) != 3:
    sys.exit("Usage: python Install.pyz stable|preview TARGET")
archive = Path(sys.argv[0]).resolve()
sys.argv.append(str(archive.parent))
with tempfile.TemporaryDirectory() as folder, zipfile.ZipFile(archive) as z:
    install.ROOT = Path(folder).resolve()
    for name in ("scripts/verify-update-signature.mjs", "src-tauri/tauri.conf.json"):
        z.extract(name, folder)
    install.run()
'''


def bundle(package, root=ROOT):
    manifest = package / "direct.json"
    require(manifest.is_file() and manifest.with_suffix(".json.sig").is_file())
    out = package / "Install.pyz"
    require(not out.exists() and not out.is_symlink())
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp)
        (src / "scripts").mkdir()
        (src / "src-tauri").mkdir()
        key = json.loads((root / "src-tauri/tauri.conf.json").read_bytes())["plugins"]["updater"]["pubkey"]
        (src / "src-tauri/tauri.conf.json").write_text(json.dumps({"plugins":{"updater":{"pubkey":key}}}))
        shutil.copy2(ROOT / "scripts/verify-update-signature.mjs", src / "scripts")
        shutil.copy2(ROOT / "scripts/direct/install.py", src)
        (src / "__main__.py").write_text(LAUNCHER, encoding="utf-8")
        zipapp.create_archive(src, out, interpreter="/usr/bin/env python3")
    return out


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("package", type=Path)
    bundle(parser.parse_args().package)
