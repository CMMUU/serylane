//! A manual installer. No network, user-data location or runtime key override.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod gui;
#[cfg(target_os = "macos")]
mod macos_activity;
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env::{
        self,
        consts::{ARCH, EXE_SUFFIX, OS},
    },
    fs::{self, File},
    io::{self, Read, Seek},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Fingerprint = (u64, String);
const PREVIEW: &str = "serylane-gpui-preview";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    identity: [String; 4],
    old: Vec<Fingerprint>,
    new: Fingerprint,
    dashboard: Option<String>,
}
fn check(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err("precondition".into())
    }
}
fn decode(s: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(s.trim())?)?)
}
fn manifest(root: &Path, channel: &str) -> Result<Manifest> {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../src-tauri/tauri.conf.json"))?;
    let key = PublicKey::decode(&decode(
        config["plugins"]["updater"]["pubkey"]
            .as_str()
            .ok_or("key")?,
    )?)?;
    let bytes = fs::read(root.join("direct.json"))?;
    let signature =
        Signature::decode(&decode(&fs::read_to_string(root.join("direct.json.sig"))?)?)?;
    key.verify(&bytes, &signature, false)?;
    let m: Manifest = serde_json::from_slice(&bytes)?;
    check(
        m.identity == [OS, ARCH, channel, env!("CARGO_PKG_VERSION")]
            && !m.old.contains(&m.new)
            && !m.old.is_empty(),
    )?;
    Ok(m)
}

fn regular(p: &Path) -> Result<Option<fs::Metadata>> {
    let meta = match fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        check(meta.file_attributes() & 0x400 == 0)?;
    }
    check(!meta.is_symlink() && (meta.is_dir() || meta.is_file()))?;
    Ok(Some(meta))
}
fn visit(p: &Path, name: &str, h: &mut Sha256, total: &mut u64, copy: Option<&Path>) -> Result<()> {
    let meta = regular(p)?.ok_or("missing")?;
    h.update(if meta.is_dir() { b"D" } else { b"F" });
    h.update(name.as_bytes());
    h.update([0]);
    if meta.is_dir() {
        if let Some(dst) = copy {
            fs::create_dir(dst)?;
        }
        let mut entries = fs::read_dir(p)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|x| x.file_name());
        for entry in entries {
            let component = entry.file_name();
            let child = component.to_str().ok_or("encoding")?;
            let rel = if name == "." {
                child.to_owned()
            } else {
                format!("{name}/{child}")
            };
            visit(
                &entry.path(),
                &rel,
                h,
                total,
                copy.map(|dst| dst.join(child)).as_deref(),
            )?;
        }
        if let Some(dst) = copy {
            fs::set_permissions(dst, meta.permissions())?;
        }
    } else {
        *total += meta.len();
        h.update(format!("{}\0", meta.len()).as_bytes());
        #[cfg(unix)]
        let exec = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o111 != 0
        };
        #[cfg(windows)]
        let exec = p
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        h.update([exec as u8]);
        io::copy(&mut File::open(p)?, h)?;
        if let Some(dst) = copy {
            fs::copy(p, dst)?;
            File::options().write(true).open(dst)?.sync_all()?;
        }
    }
    Ok(())
}
fn fingerprint(p: &Path, copy: Option<&Path>) -> Result<Fingerprint> {
    let mut h = Sha256::new();
    let mut total = 0;
    visit(p, ".", &mut h, &mut total, copy)?;
    Ok((total, format!("{:x}", h.finalize())))
}

fn output(cmd: &mut Command) -> Result<Vec<u8>> {
    run_capture(cmd, false)
}
fn run_capture(cmd: &mut Command, with_stderr: bool) -> Result<Vec<u8>> {
    let mut file = tempfile::tempfile()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(if with_stderr {
            Stdio::from(file.try_clone()?)
        } else {
            Stdio::null()
        })
        .stdout(file.try_clone()?)
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            check(status.success())?;
            break;
        }
        if start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timeout".into());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    file.rewind()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}
#[cfg(not(target_os = "macos"))]
fn idle(stable: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    let names = {
        let mut names = Vec::new();
        for p in fs::read_dir("/proc")? {
            let p = p?;
            if p.file_name().to_string_lossy().parse::<u32>().is_ok() {
                match fs::read(p.path().join("comm")) {
                    Ok(bytes) => names.push(String::from_utf8_lossy(&bytes).trim().to_owned()),
                    Err(e)
                        if e.kind() == io::ErrorKind::NotFound
                            || e.raw_os_error() == Some(libc::ESRCH) =>
                    {
                        ()
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        }
        names
    };
    #[cfg(windows)]
    let names = {
        let tasklist = std::path::PathBuf::from(env::var_os("SystemRoot").ok_or("system")?)
            .join("System32/tasklist.exe");
        String::from_utf8_lossy(&output(Command::new(tasklist).args(["/FO", "CSV", "/NH"]))?)
            .lines()
            .filter_map(|s| s.strip_prefix('"')?.split('"').next().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    check(!names.is_empty())?;
    for entry in names {
        let lower = entry.to_ascii_lowercase();
        let n = lower.strip_suffix(".exe").unwrap_or(&lower);
        let busy = if stable {
            matches!(n, "serylane" | "mihomo")
                || ["mihomo-tun-help", "serylane-login-", "serylane-dash"]
                    .iter()
                    .any(|s| n.starts_with(s))
        } else {
            n.starts_with(&PREVIEW[..15])
        };
        if busy {
            return Err("busy".into());
        }
    }
    Ok(())
}
fn probe(target: &Path, stable: bool) -> Result<()> {
    let binary = if OS == "macos" {
        output(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(target),
        )?;
        target
            .join("Contents/MacOS")
            .join(if stable { "serylane" } else { PREVIEW })
    } else {
        target.to_owned()
    };
    let run = |flag: &str| -> Result<String> {
        let mut cmd = Command::new(&binary);
        if OS == "linux" && stable {
            cmd.arg("--appimage-extract-and-run");
        }
        Ok(String::from_utf8(output(cmd.arg(flag))?)?.trim().to_owned())
    };
    let raw = run("--serylane-update-probe")?;
    if stable {
        check(
            serde_json::from_str::<serde_json::Value>(&raw)?
                == serde_json::json!({"identifier":"com.cmmuu.mihomodesktop","os":OS,"arch":ARCH,"version":"0.7.54"}),
        )?;
        check(
            run("--serylane-dashboard-probe")?
                == concat!("serylane-0.7.54 gpui-", env!("CARGO_PKG_VERSION")),
        )
    } else {
        check(raw == format!("gpui-{} {OS} {ARCH}", env!("CARGO_PKG_VERSION")))
    }
}
fn rename(a: &Path, b: &Path) -> Result<()> {
    check(regular(b)?.is_none())?;
    fs::rename(a, b)?;
    #[cfg(unix)]
    for p in [a, b] {
        File::open(p.parent().ok_or("parent")?)?.sync_all()?;
    }
    Ok(())
}
fn rollback(target: &Path, backup: &Path, work: &Path) -> Result<()> {
    if regular(target)?.is_some() {
        let failed = tempfile::tempdir_in(work)?.keep().join("failed");
        rename(target, &failed)?;
    }
    rename(backup, target)?;
    eprintln!("Restored previous application.");
    Ok(())
}
fn lock(work: &Path) -> Result<File> {
    if regular(work)?.is_none() {
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.create(work)?;
    }
    let meta = regular(work)?.ok_or("lock")?;
    check(meta.is_dir())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        check(meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0)?;
    }
    let path = work.join("lock");
    regular(&path)?;
    let f = File::options()
        .create(true)
        .append(true)
        .read(true)
        .open(path)?;
    f.try_lock()?;
    Ok(f)
}
fn sidecar(root: &Path, dir: &Path, tmp: &Path, digest: &str) -> Result<()> {
    check(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let name = format!("serylane-dashboard-{digest}.exe");
    let dst = dir.join(&name);
    let matches =
        |p: &Path| -> Result<()> { check(format!("{:x}", Sha256::digest(fs::read(p)?)) == digest) };
    if regular(&dst)?.is_none() {
        let src = root.join(&name);
        regular(&src)?;
        let stage = tmp.join(name);
        fs::copy(src, &stage)?;
        matches(&stage)?;
        rename(&stage, &dst)?;
    }
    matches(&dst)
}
fn upgrade_workspace(parent: &Path, name: &str) -> Result<(std::path::PathBuf, Vec<File>)> {
    // Keep old restore slots intact. Acquire existing locks in version order.
    let mut guards = Vec::new();
    for suffix in ["013", "014"] {
        let prior = parent.join(format!(".{name}.gpui-{suffix}"));
        if regular(&prior)?.is_some() {
            guards.push(lock(&prior)?);
        }
    }
    let suffix = env!("CARGO_PKG_VERSION").replace('.', "");
    Ok((parent.join(format!(".{name}.gpui-{suffix}")), guards))
}

#[test]
fn upgrade_preserves_prior_restore_slots_and_honors_their_locks() {
    let dir = tempfile::tempdir().unwrap();
    let name = "Serylane";
    let priors = ["013", "014"].map(|v| dir.path().join(format!(".Serylane.gpui-{v}")));
    let (work, handles) = upgrade_workspace(dir.path(), name).unwrap();
    assert!(handles.is_empty() && priors.iter().all(|p| !p.exists()));
    assert_eq!(work, dir.path().join(".Serylane.gpui-015"));
    for prior in &priors {
        let _owner = lock(prior).unwrap();
        fs::write(prior.join("previous"), b"prior program").unwrap();
        assert!(upgrade_workspace(dir.path(), name).is_err());
        assert!(!work.exists());
    }
    let (new, guards) = upgrade_workspace(dir.path(), name).unwrap();
    let _current = lock(&new).unwrap();
    fs::write(new.join("previous"), b"new backup").unwrap();
    for prior in &priors {
        assert!(lock(prior).is_err());
        assert_eq!(fs::read(prior.join("previous")).unwrap(), b"prior program");
    }
    drop(guards);
    assert!(priors.iter().all(|p| lock(p).is_ok()));
}

fn install() -> Result<&'static str> {
    let [_, channel, path]: [std::ffi::OsString; 3] = env::args_os()
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage")?;
    let channel = channel.to_str().ok_or("usage")?;
    let root = env::current_exe()?.parent().ok_or("package")?.to_owned();
    let (bundle, _keep) = gui::payloads()?;
    if bundle.is_dir() {
        apply(
            &bundle.join(channel.strip_prefix("restore-").unwrap_or(channel)),
            channel,
            Path::new(&path),
            None,
        )
    } else {
        apply(&root, channel, Path::new(&path), None)
    }
}
fn apply(
    root: &Path,
    channel: &str,
    path: &Path,
    confirmed: Option<&Fingerprint>,
) -> Result<&'static str> {
    check(
        matches!(
            channel,
            "stable" | "preview" | "restore-stable" | "restore-preview"
        ) && matches!(ARCH, "aarch64" | "x86_64"),
    )?;
    let restore = channel.starts_with("restore-");
    let channel = channel.strip_prefix("restore-").unwrap_or(channel);
    let stable = channel == "stable";
    let m = manifest(root, channel)?;
    eprintln!("Verified signed installation manifest.");
    let path = env::current_dir()?.join(path);
    let name = path.file_name().and_then(|x| x.to_str()).ok_or("name")?;
    let parent = path.parent().ok_or("parent")?.canonicalize()?;
    let target = parent.join(name);
    let payload = match (OS, stable) {
        ("macos", true) => "Serylane.app",
        ("macos", false) => "Serylane GPUI Preview.app",
        ("windows", true) => "serylane.exe",
        ("windows", false) => "serylane-gpui-preview.exe",
        ("linux", true) => "Serylane.AppImage",
        ("linux", false) => PREVIEW,
        _ => return Err("os".into()),
    };
    check(match OS {
        "macos" => name.ends_with(".app"),
        "windows" => name.eq_ignore_ascii_case(payload),
        _ if stable => name.ends_with(".AppImage"),
        _ => name == payload,
    })?;
    let (work, _prior_lock) = upgrade_workspace(&parent, name)?;
    if let Some(expected) = confirmed {
        check(fingerprint(&target, None)? == *expected)?;
    }
    let _lock = lock(&work)?;
    if let Some(expected) = confirmed {
        check(fingerprint(&target, None)? == *expected)?;
    }
    let backup = work.join(if EXE_SUFFIX.is_empty() {
        "previous"
    } else {
        "previous.exe"
    });
    let has_backup = regular(&backup)?.is_some();
    #[cfg(target_os = "macos")]
    let incoming = root.join(payload);
    #[cfg(target_os = "macos")]
    let mut ensure_idle = macos_activity::guard(
        stable,
        &target,
        &backup,
        &incoming,
        restore || (has_backup && regular(&target)?.is_some()),
    );
    #[cfg(not(target_os = "macos"))]
    let ensure_idle = || idle(stable);
    if has_backup {
        check(m.old.contains(&fingerprint(&backup, None)?))?;
        if regular(&target)?.is_none() {
            ensure_idle()?;
            rename(&backup, &target)?;
            if restore {
                return Ok("restored");
            }
        }
    }
    let current = fingerprint(&target, None)?;
    check(confirmed.is_none_or(|f| f == &current))?;
    ensure_idle()?;
    if restore {
        check(has_backup && current == m.new)?;
        rollback(&target, &backup, &work)?;
        check(m.old.contains(&fingerprint(&target, None)?))?;
        return Ok("restored");
    }
    if current == m.new {
        if let Err(e) = probe(&target, stable) {
            if regular(&backup)?.is_some() {
                ensure_idle()?;
                rollback(&target, &backup, &work)?;
            }
            return Err(e);
        }
        return Ok("already installed");
    }
    check(m.old.contains(&current) && regular(&backup)?.is_none() && !m.old.contains(&m.new))?;
    let tmp = tempfile::tempdir_in(&work)?;
    let stage = tmp.path().join(payload);
    check(
        fingerprint(&root.join(payload), Some(&stage))? == m.new
            && fingerprint(&stage, None)? == m.new,
    )?;
    if stable && OS == "windows" {
        sidecar(
            &root,
            &parent,
            tmp.path(),
            m.dashboard.as_deref().ok_or("sidecar")?,
        )?;
    }
    check(fingerprint(&target, None)? == current)?;
    ensure_idle()?;
    let result = (|| -> Result<()> {
        rename(&target, &backup)?;
        check(fingerprint(&backup, None)? == current)?;
        ensure_idle()?;
        rename(&stage, &target)?;
        check(fingerprint(&target, None)? == m.new)?;
        probe(&target, stable)
    })();
    if let Err(e) = result {
        if regular(&backup)?.is_some() {
            rollback(&target, &backup, &work)?;
        }
        return Err(e);
    }
    Ok("installed")
}
fn main() {
    if env::args_os().len() == 1 {
        gui::run();
        return;
    }
    match install() {
        Ok(message) => println!("{message}"),
        Err(e) => {
            eprintln!(
                "{}",
                match e.to_string().as_str() {
                    "busy" =>
                        "Target busy. Close the selected application and its services before retrying.",
                    "helper" =>
                        "Target busy. The registered TUN service could not be safely matched to both signed bundles.",
                    "inspection" => "Cannot confirm application state. No service will be stopped.",
                    "usage" =>
                        "Usage: serylane-install stable|preview|restore-stable|restore-preview TARGET",
                    _ => "Installation stopped. Check the signed package, target and permissions.",
                }
            );
            std::process::exit(1);
        }
    }
}
