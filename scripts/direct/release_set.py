"""Verify the exact prerelease and optionally compare its public R2 copies."""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile
from formats import ARCHES, FORMATS, TAG, VERSION, ROOT, name, require, run, verify

PUBLIC = "https://pub-91f47556ac754a98baf5e7d5415a01c9.r2.dev"
CONFIG = ROOT / "src-tauri/tauri.conf.json"


def check(folder, config=CONFIG):
    expected = {name(system, arch, ext): (system, arch, ext)
                for system, exts in FORMATS.items() for arch in ARCHES for ext in exts}
    index = folder / "installers.json"
    files = sorted([*expected, index.name, "SHA256SUMS"])
    require({p.name for p in folder.iterdir()} == set(files) | {f+".sig" for f in files})
    for p in folder.iterdir():
        require(p.is_file() and not p.is_symlink() and p.stat().st_size)
    for f in files:
        verify(folder / f, config)
    meta = json.loads(index.read_bytes())
    require(meta["tag"] == TAG and meta["version"] == VERSION and meta["prerelease"] is True)
    rows = meta["installers"]
    require([r["name"] for r in rows] == sorted(expected))
    sums = []
    for row in rows:
        filename = row["name"]
        path = folder / filename
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        system, arch, ext = expected[filename]
        require(row == dict(name=filename, format=ext, platform=system, arch=arch, sha256=digest,
                            size=path.stat().st_size, key=f"{TAG}/{filename}", signature=filename+".sig"))
        sums.append(f"{digest}  {filename}\n")
    require((folder / "SHA256SUMS").read_bytes() == "".join(sums).encode())
    return sorted(folder.iterdir())


def compare_public(folder):
    files = check(folder)
    with tempfile.TemporaryDirectory() as temp:
        dest = Path(temp)
        for src in files:
            path = dest / src.name
            run("curl", "--proto", "=https", "--fail", "--silent", "--show-error", "--retry", "4",
                "--max-time", "1800", "--output", path, f"{PUBLIC}/{TAG}/{src.name}")
            require(path.stat().st_size == src.stat().st_size and
                    hashlib.sha256(path.read_bytes()).digest() == hashlib.sha256(src.read_bytes()).digest())
            print("R2 full readback", src.name, path.stat().st_size, flush=True)
        check(dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--public-r2", action="store_true")
    args = parser.parse_args()
    (compare_public if args.public_r2 else check)(args.folder)
