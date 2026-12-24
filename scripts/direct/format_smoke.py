"""Private hosted-runner packaging rehearsal. Never export fixture artifacts."""
import json
from pathlib import Path
import subprocess
import tempfile
import distribute
import formats
from install import ROOT, OS, ARCH, require
from native_ci import runner, build_installer

runner()
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp).resolve()
    src = distribute.previous(root)
    paths = [src / channel / "direct.json" for channel in ("stable", "preview")]
    for path in paths:
        data = json.loads(path.read_bytes())
        data["identity"][-1] = formats.VERSION
        path.write_text(json.dumps(data))
    lines = subprocess.check_output(["node", ROOT / "scripts/sign-update-fixture.mjs", *paths]).splitlines()
    keys = set()
    for path, raw in zip(paths, lines, strict=True):
        result = json.loads(raw)
        keys.add(result["pubkey"])
        path.with_suffix(".json.sig").write_text(result["signature"])
    key, = keys
    config = root / "src-tauri/tauri.conf.json"
    config.parent.mkdir()
    config.write_text(json.dumps(dict(plugins=dict(updater=dict(pubkey=key)))))
    build_installer(root, src / "stable")
    artifacts = formats.build(src, root / "private", config, fixture=True)
    for path in artifacts:
        if path.suffix == ".msi":
            target = root / "msi"
            formats.run("msiexec.exe", "/a", path, "/qn", f"TARGETDIR={target}")
            exe, = target.rglob("*.exe")
            require(exe.read_bytes() == artifacts[0].read_bytes())
        elif path.suffix == ".deb":
            formats.run("dpkg-deb", "--info", path)
        elif path.suffix == ".rpm":
            formats.run("rpm", "-qpi", path)
        print("PASS private format", OS, ARCH, path.name, path.stat().st_size)
