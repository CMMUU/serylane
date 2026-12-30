"""Offline builders for the two-channel overlay. Never publish or edit updater feeds."""
from pathlib import Path
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
import tempfile
import uuid
from install import ARCH, OS, ROOT, VERSION, require, fingerprint, target_payload

TAG = "gpui-preview-" + VERSION
FORMATS = {"macos": ("dmg",), "windows": ("exe", "msi"), "linux": ("AppImage", "deb", "rpm")}
ARCHES = {"x86_64": "x64", "aarch64": "arm64"}
TOOL = "Serylane-Install" + (".exe" if OS == "windows" else "")
HERE = Path(__file__).resolve().parent


def name(system, arch, ext):
    require(ext in FORMATS[system])
    return f"Serylane-Preview-{VERSION}-{system}-{ARCHES[arch]}.{ext}"


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def verify(file, config):
    run("node", ROOT / "scripts/verify-update-signature.mjs", config, file, str(file)+".sig")


def stage(source, dest, config):
    require(ARCH in ARCHES and OS in FORMATS)
    for channel in ("stable", "preview"):
        src = source / channel
        path = src / "direct.json"
        verify(path, config)
        manifest = json.loads(path.read_bytes())
        require(manifest["identity"] == [OS, ARCH, channel, VERSION])
        require(manifest["old"] and manifest["new"] not in manifest["old"])
        payload = src / target_payload(channel == "stable")
        require(fingerprint(payload) == manifest["new"])
        files = [path, src / "direct.json.sig", payload]
        if channel == "stable" and OS == "windows":
            digest = manifest["dashboard"]
            dash = src / f"serylane-dashboard-{digest}.exe"
            require(hashlib.sha256(dash.read_bytes()).hexdigest() == digest)
            files.append(dash)
        folder = dest / channel
        folder.mkdir(parents=True)
        for file in files:
            require(not file.is_symlink())
            (shutil.copytree if file.is_dir() else shutil.copy2)(file, folder / file.name)
        require(fingerprint(folder / payload.name) == manifest["new"])


def mac(work, image, tool, fixture):
    app = work / "volume/Serylane Installer.app"
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(tool, contents / "MacOS" / TOOL)
    shutil.copy2(ROOT / "src-tauri/icons/icon.icns", contents / "Resources/Serylane.icns")
    (work / "overlay").rename(contents / "Resources/overlay")
    info = dict(CFBundleName="Serylane Installer", CFBundleIdentifier="com.cmmuu.serylane.preview.installer",
                CFBundleExecutable=TOOL, CFBundleShortVersionString=VERSION, CFBundleVersion="6",
                CFBundlePackageType="APPL", CFBundleIconFile="Serylane.icns")
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    if fixture:
        run("codesign", "--force", "--sign", "-", app)
        import mac_image
        mac_image.build(app, image)
    else:
        run("bash", HERE / "sign-overlay.sh", "installer", app, image)
    run("hdiutil", "verify", image)


def windows(work, exe, msi, config):
    # Compile a native self-contained GUI, including the two signed payloads.
    crate = work / "scripts/direct/native"
    shutil.copytree(HERE / "native", crate, ignore=shutil.ignore_patterns("target"))
    (work / "src-tauri").mkdir()
    shutil.copy2(config, work / "src-tauri/tauri.conf.json")
    (work / "src-tauri/icons").mkdir()
    shutil.copy2(ROOT / "src-tauri/icons/icon.ico", work / "src-tauri/icons/icon.ico")
    lines = ["pub(super) fn unpack()->super::Result<Option<tempfile::TempDir>> {",
             "let t=tempfile::tempdir()?;"]
    overlay = work / "overlay"
    for file in sorted(overlay.rglob("*")):
        rel = json.dumps(file.relative_to(overlay).as_posix())
        if file.is_dir():
            lines.append(f"std::fs::create_dir(t.path().join({rel}))?;")
        else:
            lines.append(f'std::fs::write(t.path().join({rel}),include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../overlay/",{rel})))?;')
    (crate / "src/gui/embedded.rs").write_text("\n".join(lines+["Ok(Some(t))}"]))
    run("cargo", "build", "--locked", "--release", cwd=crate,
        env=dict(os.environ, RUSTFLAGS="-C target-feature=+crt-static", CARGO_TARGET_DIR=str(work / "target")))
    shutil.copy2(work / "target/release/serylane-install.exe", exe)
    wxs = work / "installer.wxs"
    wxs.write_text(f'''<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
      <Package Name="Serylane Preview Installer {VERSION}" Manufacturer="CMMUU"
        Version="{VERSION}" UpgradeCode="03A8135D-1823-4591-827C-9C3A4A79CF61" Scope="perUser">
        <MediaTemplate EmbedCab="yes"/>
        <Icon Id="Serylane.ico" SourceFile="src-tauri/icons/icon.ico"/>
        <Property Id="ARPPRODUCTICON" Value="Serylane.ico"/>
        <StandardDirectory Id="LocalAppDataFolder"><Directory Id="INSTALLDIR" Name="SerylaneInstaller-{VERSION}">
          <Component Id="Wizard" Guid="{uuid.uuid5(uuid.NAMESPACE_URL, exe.name)}">
            <File Id="WizardExe" Source="{exe.name}" />
            <Shortcut Id="Launch" Directory="ProgramMenuFolder" Name="Serylane Preview Installer {VERSION}" Target="[#WizardExe]" Icon="Serylane.ico" IconIndex="0" />
            <RemoveFolder Id="RemoveDir" On="uninstall"/>
            <RegistryValue Root="HKCU" Key="Software\\CMMUU\\PreviewInstaller\\{VERSION}" Name="Installed" Type="integer" Value="1" KeyPath="yes"/>
          </Component>
        </Directory></StandardDirectory>
        <Feature Id="Main"><ComponentRef Id="Wizard"/></Feature>
      </Package></Wix>''')
    run("wix", "build", "-arch", ARCHES[ARCH], "-bindpath", exe.parent, "-pdbtype", "none",
        "-o", msi, wxs, cwd=work)


def linux(work, image, deb, rpm, tool):
    pkg = "serylane-preview-installer"
    root = work / "root"
    app = root / "opt" / (pkg + "-" + VERSION)
    app.mkdir(parents=True)
    shutil.copy2(tool, app / "AppRun")
    (work / "overlay").rename(app / "overlay")
    desktop = app / (pkg+".desktop")
    desktop.write_text(f"[Desktop Entry]\nType=Application\nName=Serylane Preview Installer {VERSION}\n"
                       f"Exec=AppRun\nIcon={pkg}\nCategories=Utility;\nTerminal=false\n")
    icon = app / (pkg+".png")
    shutil.copy2(ROOT / "src-tauri/icons/128x128@2x.png", icon)
    shutil.copy2(icon, app / ".DirIcon")
    base = app / "overlay/stable/Serylane.AppImage"
    offset = int(subprocess.check_output([base, "--appimage-offset"], timeout=20))
    require(0 < offset < base.stat().st_size)
    with base.open("rb") as stream:
        runtime = stream.read(offset)
        require(stream.read(4) == b"hsqs")
    fs = work / "app.squashfs"
    run("mksquashfs", app, fs, "-all-root", "-noappend", "-no-progress", "-processors", "2")
    with image.open("xb") as out, fs.open("rb") as src:
        out.write(runtime)
        shutil.copyfileobj(src, out)
    image.chmod(0o755)
    run(image, "--appimage-extract", cwd=work, stdout=subprocess.DEVNULL)
    require(fingerprint(work / "squashfs-root") == fingerprint(app))
    launch = root / "usr/share/applications" / desktop.name
    launch.parent.mkdir(parents=True)
    launch.write_text(desktop.read_text().replace("Exec=AppRun", f"Exec=/opt/{app.name}/AppRun"))
    icons = root / "usr/share/pixmaps"
    icons.mkdir()
    shutil.copy2(icon, icons)
    spec = work / "installer.spec"
    spec.write_text(f"""Name: {pkg}
Version: {VERSION}
Release: 1
Summary: Serylane Preview Installer
License: GPL-3.0-only
Requires: zenity
AutoReqProv: no
%global __os_install_post %{{nil}}
%description
Interactive installer for existing Serylane applications.
%install
mkdir -p "%{{buildroot}}"
cp -a "{root}/." "%{{buildroot}}/"
%files
/opt/{app.name}
/usr/share/applications/{desktop.name}
/usr/share/pixmaps/{icon.name}
""")
    run("rpmbuild", "-bb", "--define", f"_topdir {work}/rpm", "--target", ARCH, spec)
    built, = (work / "rpm/RPMS").rglob("*.rpm")
    shutil.copy2(built, rpm)
    (root / "DEBIAN").mkdir()
    arch = "amd64" if ARCH == "x86_64" else "arm64"
    (root / "DEBIAN/control").write_text(f"Package: {pkg}\nVersion: {VERSION}\nArchitecture: {arch}\n"
        "Depends: zenity\nMaintainer: CMMUU <noreply@github.com>\nDescription: Serylane Preview Installer\n")
    run("dpkg-deb", "--root-owner-group", "--build", root, deb)


def build(source, output, config=ROOT / "src-tauri/tauri.conf.json", fixture=False):
    output = output.resolve()
    output.mkdir()
    paths = [output / name(OS, ARCH, ext) for ext in FORMATS[OS]]
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp).resolve()
        stage(source, work / "overlay", config)
        tool = source / "stable" / TOOL
        if OS == "macos":
            mac(work, *paths, tool, fixture)
        elif OS == "windows":
            windows(work, *paths, config)
        else:
            linux(work, *paths, tool)
    require(all(p.stat().st_size > 0 for p in paths))
    return paths


def inventory(folder):
    expected = {name(system, arch, ext): (system, arch, ext)
                for system, exts in FORMATS.items() for arch in ARCHES for ext in exts}
    require({p.name for p in folder.iterdir()} == set(expected))
    rows = []
    for filename, (system, arch, ext) in sorted(expected.items()):
        p = folder / filename
        require(p.is_file() and not p.is_symlink() and p.stat().st_size)
        rows.append(dict(platform=system, arch=arch, format=ext, name=filename,
                         size=p.stat().st_size, sha256=hashlib.sha256(p.read_bytes()).hexdigest(),
                         key=f"{TAG}/{filename}", signature=filename+".sig"))
    return rows


def index(folder):
    rows = inventory(folder)
    # Signed bytes must not depend on the host's text-mode newline conversion.
    catalog = dict(tag=TAG, version=VERSION, prerelease=True, installers=rows)
    sums = "".join(f"{r['sha256']}  {r['name']}\n" for r in rows)
    (folder / "installers.json").write_bytes((json.dumps(catalog, indent=2)+"\n").encode("utf-8"))
    (folder / "SHA256SUMS").write_bytes(sums.encode("ascii"))


if __name__ == "__main__":
    import sys
    if sys.argv[1] == "build":
        build(Path(sys.argv[2]).resolve(), Path(sys.argv[3]))
    elif sys.argv[1] == "index":
        index(Path(sys.argv[2]))
    else:
        sys.exit(2)
