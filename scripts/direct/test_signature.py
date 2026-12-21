"""Exercise the CLI signature gate in a disposable copy with an ephemeral test key."""
from pathlib import Path
import json
import shutil
import subprocess
import sys
import tempfile
from install import ROOT, target_payload, fingerprint, require


def main(source):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        scripts = root / "scripts"
        scripts.mkdir()
        shutil.copytree(ROOT / "scripts/direct", scripts / "direct")
        shutil.copy2(ROOT / "scripts/verify-update-signature.mjs", scripts)
        config = root / "src-tauri/tauri.conf.json"
        config.parent.mkdir()
        name = target_payload(False)
        dest = root / name
        shutil.copytree(source / "gpui-preview-0.1.0" / name, dest)
        package = root / "package"
        package.mkdir()
        shutil.copytree(source / name, package / name)
        manifest = package / "direct.json"
        shutil.copy2(source / "direct.json", manifest)
        signed = json.loads(subprocess.check_output(["node", ROOT / "scripts/sign-update-fixture.mjs", manifest]))
        config.write_text(json.dumps(dict(plugins=dict(updater=dict(pubkey=signed["pubkey"])))))
        (package / "direct.json.sig").write_text(signed["signature"])
        command = [sys.executable, scripts / "direct/install.py", "preview", dest, package]
        original = manifest.read_bytes()
        manifest.write_bytes(original + b" ")
        require(subprocess.run(command, capture_output=True).returncode == 1)
        require(fingerprint(dest) in json.loads(original)["old"])
        manifest.write_bytes(original)
        subprocess.run(command, check=True)
        require(fingerprint(dest) == json.loads(original)["new"])


if __name__ == "__main__":
    main(Path(sys.argv[1]))
