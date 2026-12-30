"""Build-only tools are outside the native installer's execution environment."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from install import ROOT, OS, require, fingerprint


def build_installer(tool, package):
    # Compile the same sources with the disposable public key in a separate
    # build tree. No runtime public-key override exists in the executable.
    source = ROOT / "scripts/direct/native"
    crate = tool / "scripts/direct/native"
    crate.mkdir(parents=True)
    for filename in ["Cargo.toml", "Cargo.lock", "build.rs", "installer.rc"]:
        shutil.copy2(source / filename, crate)
    shutil.copytree(source / "src", crate / "src")
    env = os.environ.copy()
    if OS == "windows":
        (tool / "src-tauri/icons").mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "src-tauri/icons/icon.ico", tool / "src-tauri/icons/icon.ico")
        env["RUSTFLAGS"] = "-C target-feature=+crt-static"
    subprocess.run(["cargo", "build", "--locked", "--release", "--target-dir", tool / "target"],
                   cwd=crate, env=env, check=True)
    ext = ".exe" if OS == "windows" else ""
    installed = package / ("Serylane-Install"+ext)
    shutil.copy2(tool / "target/release" / ("serylane-install"+ext), installed)
    print("Native installer", OS, hashlib.sha256(installed.read_bytes()).hexdigest(), flush=True)


def invoke_installer(cli, success=False):
    with tempfile.TemporaryDirectory() as tmp:
        tools = Path(tmp)
        if OS == "linux":
            # AppImage AppRun shell helpers only. No interpreters beyond sh.
            for name in ("sh", "bash", "readlink", "dirname", "basename", "realpath", "sed",
                         "grep", "cut", "head", "tail", "cat", "tr", "uname", "rm", "mkdir",
                         "ls", "find", "env", "which", "sort", "awk", "printf", "xargs", "test",
                         "mktemp", "chmod", "ln", "touch", "cp", "id"):
                path = Path("/usr/bin") / name
                if path.is_file():
                    (tools / name).symlink_to(path)
        env = {k: v for k, v in os.environ.items() if k.upper() in {
            "HOME", "TMPDIR", "TEMP", "TMP", "USERPROFILE", "SYSTEMROOT", "WINDIR",
            "LOCALAPPDATA", "APPDATA", "LANG", "LC_ALL", "DISPLAY", "XDG_SESSION_TYPE"}}
        env["PATH"] = str(tools)
        for name in ("node", "npm", "python", "python3", "py", "cargo", "rustc", "cc"):
            require(shutil.which(name, path=str(tools)) is None)
        result = subprocess.run(cli, cwd=tools, env=env, capture_output=True, timeout=200)
        if success:
            require(result.returncode == 0 and b"Verified signed installation manifest." in result.stderr)
        return result


def negative_cases(cli, package, before, data, saved):
    target = cli[-1]
    manifest = package / "direct.json"
    raw = manifest.read_bytes()
    try:
        manifest.write_bytes(raw+b" ")
        require(invoke_installer(cli).returncode != 0)
    finally:
        manifest.write_bytes(raw)
    require(fingerprint(target) == before and fingerprint(data) == saved)
    print("PASS native CLI rejects modified signed manifest without development runtimes", flush=True)
