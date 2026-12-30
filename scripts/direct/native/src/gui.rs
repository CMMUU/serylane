use super::*;
use std::path::PathBuf;

// Only static scripts. Never interpolate a selected filename into executable code.
#[cfg(target_os = "macos")]
fn dialog(kind: &str, message: &str) -> Command {
    let script = match kind {
        "pick" => {
            "POSIX path of (choose file with prompt msg of type {\"com.apple.application-bundle\"})"
        }
        "retry" => {
            "display dialog msg buttons {\"取消\", \"重新检查\"} default button 2 cancel button 1 with title \"Serylane\""
        }
        "confirm" => {
            "display dialog msg buttons {\"取消\", \"继续\"} default button 1 cancel button 1 with title \"Serylane\""
        }
        _ => "display dialog msg buttons {\"好\"} with title \"Serylane\"",
    };
    let mut c = Command::new("/usr/bin/osascript");
    c.arg("-e")
        .arg(format!(
            "on run argv\nset msg to item 1 of argv\n{script}\nend run"
        ))
        .arg(message);
    c
}

#[cfg(target_os = "linux")]
fn dialog(kind: &str, message: &str) -> Command {
    let mut c = Command::new("/usr/bin/zenity");
    if kind == "pick" {
        c.args(["--file-selection", "--title", message]);
    } else {
        if kind == "confirm" {
            c.args(["--question", "--default-cancel"]);
        } else {
            c.arg("--info");
        }
        c.args(["--no-markup", "--title=Serylane", "--text", message]);
    }
    c
}

#[cfg(windows)]
fn dialog(kind: &str, message: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let script = match kind {
        "pick" => {
            "$d=New-Object Windows.Forms.OpenFileDialog; $d.Title=$env:SERY_MSG; $d.Filter='Serylane|serylane.exe;serylane-gpui-preview.exe'; if ($d.ShowDialog() -ne 'OK'){exit 1}; [Console]::Write($d.FileName)"
        }
        "confirm" => {
            "if ([Windows.Forms.MessageBox]::Show($env:SERY_MSG,'Serylane','YesNo','Question','Button2') -ne 'Yes'){exit 1}"
        }
        _ => "[void][Windows.Forms.MessageBox]::Show($env:SERY_MSG,'Serylane')",
    };
    let mut c = Command::new(
        PathBuf::from(env::var_os("SystemRoot").unwrap_or_default())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe"),
    );
    c.creation_flags(0x08000000).env("SERY_MSG",message)
        .args(["-NoProfile","-NonInteractive","-STA","-Command"])
        .arg(format!("$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Windows.Forms; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); {script}"));
    c
}

fn identify<'a>(f: &Fingerprint, manifests: &'a [Manifest; 2]) -> Result<(&'a str, bool)> {
    let mut matches = manifests
        .iter()
        .filter(|m| m.old.contains(f) || m.new == *f);
    let found = matches.next().ok_or("unknown")?;
    check(matches.next().is_none())?;
    Ok((&found.identity[2], found.new == *f))
}

pub(super) fn payloads() -> Result<(PathBuf, Option<tempfile::TempDir>)> {
    let exe = env::current_exe()?;
    let dir = exe.parent().ok_or("package")?;
    let root = if OS == "macos" {
        dir.parent().ok_or("Contents")?.join("Resources/overlay")
    } else {
        dir.join("overlay")
    };
    #[cfg(windows)]
    let embedded = embedded::unpack()?;
    #[cfg(windows)]
    let root = embedded
        .as_ref()
        .map(|t| t.path().to_owned())
        .unwrap_or(root);
    #[cfg(not(windows))]
    let embedded = None;
    Ok((root, embedded))
}

fn confirm_target(
    root: &Path,
    manifests: &[Manifest; 2],
    selected: PathBuf,
    confirm: impl FnOnce(&str) -> Result<bool>,
) -> Result<Option<(PathBuf, Fingerprint, String)>> {
    check(selected.is_absolute())?;
    regular(&selected)?.ok_or("missing")?;
    let target = selected.canonicalize()?;
    check(!target.starts_with(root.canonicalize()?))?;
    let f = fingerprint(&target, None)?;
    let (channel, restore) = identify(&f, manifests)?;
    let label = if channel == "stable" {
        "正式版目录（使用原数据）"
    } else {
        "独立预览版（隔离数据）"
    };
    let action = if restore {
        "从备份恢复上一个程序"
    } else {
        concat!("备份原程序并覆盖为预览版 ", env!("CARGO_PKG_VERSION"))
    };
    let text = format!(
        "{action}？\n{label}\n{}\n\n请先从菜单中退出原程序。仅关闭窗口不会退出。配置数据不会回退。",
        target.display()
    );
    if !confirm(&text)? {
        return Ok(None);
    }
    let op = if restore {
        format!("restore-{channel}")
    } else {
        channel.to_string()
    };
    check(fingerprint(&target, None)? == f)?;
    Ok(Some((target, f, op)))
}

#[cfg(any(target_os = "macos", test))]
fn wait_for_exit(
    mut check_running: impl FnMut() -> Result<()>,
    mut retry: impl FnMut() -> Result<bool>,
) -> Result<bool> {
    loop {
        match check_running() {
            Ok(()) => return Ok(true),
            Err(err) if err.to_string() == "busy" => {
                if !retry()? {
                    return Ok(false);
                }
            }
            Err(err) => return Err(err),
        }
    }
}

fn choose() -> Result<Option<&'static str>> {
    let (root, _keep) = payloads()?;
    let manifests = [
        manifest(&root.join("stable"), "stable")?,
        manifest(&root.join("preview"), "preview")?,
    ];
    let picked = dialog("pick", "请选择要覆盖或回退的原程序（正式版或独立预览版）").output()?;
    if !picked.status.success() {
        return Ok(None);
    }
    let mut raw = String::from_utf8(picked.stdout)?;
    #[cfg(unix)]
    if raw.ends_with('\n') {
        raw.pop();
    }
    check(!raw.chars().any(char::is_control))?;
    let Some((target, f, op)) = confirm_target(&root, &manifests, PathBuf::from(raw), |text| {
        Ok(dialog("confirm", text).status()?.success())
    })?
    else {
        return Ok(None);
    };
    let channel = op.strip_prefix("restore-").unwrap_or(&op);
    #[cfg(target_os = "macos")]
    if !op.starts_with("restore-") {
        let app = root.join(channel).join(if channel == "stable" {
            "Serylane.app"
        } else {
            "Serylane GPUI Preview.app"
        });
        output(
            Command::new("/usr/sbin/spctl")
                .args(["--assess", "--type", "execute"])
                .arg(&app),
        )?;
    }
    #[cfg(target_os = "macos")]
    {
        // No locks or staged files while the user is deciding. apply rechecks
        // the original fingerprint and running state after the dialog.
        let stable = channel == "stable";
        let message = if stable {
            "Serylane 或代理核心仍在运行。请从屏幕顶部菜单栏选择「退出 Serylane」，再点「重新检查」。仅关闭窗口不会退出。安装器不会替你断开连接。"
        } else {
            "独立预览版仍在运行。请先退出独立预览，再点「重新检查」。无需退出正式版。"
        };
        if !wait_for_exit(
            || macos_activity::running(stable).map(|_| ()),
            || Ok(dialog("retry", message).status()?.success()),
        )? {
            return Ok(None);
        }
    }
    Ok(Some(apply(&root.join(channel), &op, &target, Some(&f))?))
}
pub(super) fn run() {
    let msg = match choose() {
        Ok(None) => return,
        Ok(Some("restored")) => "已恢复上一个程序，配置数据已保留。",
        Ok(Some(_)) => "覆盖完成。请从原路径打开程序，回退时再次运行此安装器。",
        Err(e) if e.to_string() == "busy" => {
            "程序或服务重新启动，安装已停止。请从菜单退出原程序，再运行安装器。"
        }
        Err(e) if e.to_string() == "helper" => {
            "未能确认常驻 TUN 辅助服务与此安装包兼容。请在原程序设置中停用 TUN 辅助服务，退出程序后重试。请保留备份。"
        }
        Err(e) if e.to_string() == "inspection" => {
            "未能核实程序运行状态。请退出原程序后重试，安装器不会停止服务。"
        }
        Err(e) if e.to_string() == "unknown" => {
            "所选程序与支持的版本或架构不匹配。请选择原来安装的 Serylane，不要选择安装器或备份。"
        }
        Err(_) => {
            "操作未完成。请检查安装包签名、原程序版本和架构、备份及目录写入权限。请保留备份。"
        }
    };
    let _ = dialog("info", msg).status();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coexistence_cancel_restore_and_changed_selection() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("payloads");
        fs::create_dir(&package).unwrap();
        let stable = temp.path().join("stable target");
        let preview = temp.path().join("preview target");
        fs::write(&stable, b"old stable").unwrap();
        fs::write(&preview, b"installed preview").unwrap();
        let make = |channel: &str, old, new| Manifest {
            identity: [
                OS.into(),
                ARCH.into(),
                channel.into(),
                env!("CARGO_PKG_VERSION").into(),
            ],
            old: vec![old],
            new,
            dashboard: None,
        };
        let both = [
            make(
                "stable",
                fingerprint(&stable, None).unwrap(),
                (10, "different".into()),
            ),
            make(
                "preview",
                (20, "other".into()),
                fingerprint(&preview, None).unwrap(),
            ),
        ];
        let result = confirm_target(&package, &both, stable.clone(), |message| {
            assert!(message.contains("正式版目录") && message.contains("stable target"));
            assert!(message.contains(env!("CARGO_PKG_VERSION")));
            Ok(false)
        })
        .unwrap();
        assert!(result.is_none());
        let (_, _, op) = confirm_target(&package, &both, preview.clone(), |message| {
            assert!(
                message.contains("独立预览版")
                    && message.contains("从备份恢复")
                    && message.contains("preview target")
            );
            Ok(true)
        })
        .unwrap()
        .unwrap();
        assert_eq!(op, "restore-preview");
        assert_eq!(fs::read(&stable).unwrap(), b"old stable");
        assert!(
            confirm_target(&package, &both, stable.clone(), |_| {
                fs::write(&stable, b"changed while confirming")?;
                Ok(true)
            })
            .is_err()
        );
        assert_eq!(fs::read(&preview).unwrap(), b"installed preview");
    }

    #[test]
    fn retry_is_user_driven_and_only_possible_before_the_transaction() {
        let mut checks = 0;
        let mut clicks = 0;
        let ready = wait_for_exit(
            || {
                checks += 1;
                if checks < 3 {
                    Err("busy".into())
                } else {
                    Ok(())
                }
            },
            || {
                clicks += 1;
                Ok(true)
            },
        )
        .unwrap();
        assert!(ready);
        assert_eq!((checks, clicks), (3, 2));
        assert!(!wait_for_exit(|| Err("busy".into()), || Ok(false)).unwrap());
        assert!(wait_for_exit(|| Err("helper".into()), || panic!("unknown helper")).is_err());
    }

    #[test]
    fn exact_unique_channel_only() {
        let make = |channel: &str, id| Manifest {
            identity: ["".into(), "".into(), channel.into(), "".into()],
            old: vec![(id, String::new())],
            new: (id + 1, String::new()),
            dashboard: None,
        };
        let mut both = [make("stable", 1), make("preview", 3)];
        for (i, c, r) in [
            (1, "stable", false),
            (2, "stable", true),
            (3, "preview", false),
            (4, "preview", true),
        ] {
            assert_eq!(identify(&(i, String::new()), &both).unwrap(), (c, r));
        }
        assert!(identify(&(5, String::new()), &both).is_err());
        both[1].old.push((1, String::new()));
        assert!(identify(&(1, String::new()), &both).is_err());
    }
}

#[cfg(windows)]
mod embedded;
