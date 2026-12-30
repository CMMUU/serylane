//! A launchd-owned, idle helper can outlive the UI. Never stop it. Only allow
//! a same-service update when both signed bundles and the live job agree.
use super::{Command, Path, Result, check, output, regular, run_capture};

const SERVICE: &str = "system/com.cmmuu.mihomodesktop.tun-helper";
const PLIST: &str = "Contents/Library/LaunchDaemons/com.cmmuu.mihomodesktop.tun-helper.plist";
const HELPER: &str = "Contents/MacOS/mihomo-tun-helper";

fn classify(rows: &str, stable: bool) -> Result<Option<u32>> {
    let mut saw_process = false;
    let mut helper = None;
    let mut unknown_helper = false;
    for line in rows.lines().filter(|line| !line.trim().is_empty()) {
        let mut rest = line.trim_start();
        let mut field = || -> Result<&str> {
            let (value, tail) = rest.split_once(char::is_whitespace).ok_or("inspection")?;
            rest = tail.trim_start();
            Ok(value)
        };
        let pid = field()?.parse::<u32>().map_err(|_| "inspection")?;
        let parent = field()?;
        let uid = field()?;
        saw_process = true;
        let command = rest.trim_end();
        let lower = command
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = lower.strip_suffix(".exe").unwrap_or(&lower);
        if !stable {
            if name.starts_with(&super::PREVIEW[..15]) {
                return Err("busy".into());
            }
            continue;
        }
        if matches!(name, "serylane" | "mihomo")
            || name.starts_with("serylane-dash")
            || name.starts_with("serylane-login-")
        {
            return Err("busy".into());
        }
        if name.starts_with("mihomo-tun-help") {
            if name != "mihomo-tun-helper"
                || uid != "0"
                || parent != "1"
                || pid <= 1
                || helper.replace(pid).is_some()
            {
                unknown_helper = true;
            }
        }
    }
    if !saw_process {
        return Err("inspection".into());
    }
    if unknown_helper {
        return Err("helper".into());
    }
    Ok(helper)
}

pub(super) fn running(stable: bool) -> Result<Option<u32>> {
    // No arguments, environment or network details.
    let rows = output(Command::new("/bin/ps").args(["-axww", "-o", "pid=,ppid=,uid=,comm="]))
        .map_err(|_| "inspection")?;
    classify(&String::from_utf8_lossy(&rows), stable)
}

fn check_job(job: &str, pid: u32) -> Result<()> {
    // Nested service records also contain 'state'/'pid'. Only use top-level fields.
    check(job.lines().next() == Some("system/com.cmmuu.mihomodesktop.tun-helper = {"))?;
    let pid = format!("pid = {pid}");
    for exact in [
        "state = running",
        "program identifier = Contents/MacOS/mihomo-tun-helper (mode: 2)",
        "parent bundle identifier = com.cmmuu.mihomodesktop",
        "parent bundle version = 0.7.54",
        pid.as_str(),
    ] {
        let key = exact.split_once(" = ").ok_or("job")?.0;
        let mut matches = job
            .lines()
            .filter_map(|line| line.strip_prefix('\t'))
            .filter(|line| line.split_once(" = ").is_some_and(|(k, _)| k == key));
        check(matches.next() == Some(exact) && matches.next().is_none())?;
    }
    Ok(())
}

fn describe(name: &Path) -> Result<String> {
    let report = run_capture(
        Command::new("/usr/bin/codesign")
            .args(["-d", "--verbose=4", "-r-"])
            .arg(name)
            .env("LC_ALL", "C"),
        true,
    )?;
    Ok(String::from_utf8(report)?)
}

fn value<'a>(lines: &'a str, prefix: &str) -> Result<&'a str> {
    let mut values = lines.lines().filter_map(|l| l.strip_prefix(prefix));
    let first = values.next().ok_or("identity")?;
    check(!first.is_empty() && values.next().is_none())?;
    Ok(first)
}

fn signatures(live: &str, old: &str, new: &str, target: &Path) -> Result<()> {
    check(Path::new(value(live, "Executable=")?) == target.join(HELPER))?;
    let hash = value(old, "CandidateCDHashFull sha256=")?;
    let team = value(old, "TeamIdentifier=")?;
    check(hash.len() == 64 && hash.bytes().all(|v| v.is_ascii_hexdigit()))?;
    check(team.len() == 10 && team.bytes().all(|v| v.is_ascii_alphanumeric()))?;
    for report in [old, new, live] {
        check(
            value(report, "Identifier=")? == "mihomo-tun-helper"
                && value(report, "TeamIdentifier=")? == team
                && value(report, "CandidateCDHashFull sha256=")? == hash,
        )?;
    }
    Ok(())
}

fn compatible(pid: u32, target: &Path, installed: &Path, incoming: &Path) -> Result<()> {
    let job = output(
        Command::new("/bin/launchctl")
            .args(["print", SERVICE])
            .env("LC_ALL", "C"),
    )?;
    check_job(std::str::from_utf8(&job)?, pid)?;
    check(std::fs::read(installed.join(PLIST))? == std::fs::read(incoming.join(PLIST))?)?;
    for bundle in [installed, incoming] {
        output(Command::new("/usr/bin/codesign").args(["--verify", "--strict", "-R",
            "=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"])
            .arg(bundle.join(HELPER)))?;
    }
    // The resident XPC service holds the original app's designated requirement.
    let old = describe(&installed.join("Contents/MacOS/serylane"))?;
    let new = describe(&incoming.join("Contents/MacOS/serylane"))?;
    check(value(&old, "designated => ")? == value(&new, "designated => ")?)?;
    let live = describe(Path::new(&format!("+{pid}")))?;
    signatures(
        &live,
        &describe(&installed.join(HELPER))?,
        &describe(&incoming.join(HELPER))?,
        target,
    )
}

pub(super) fn guard<'a>(
    stable: bool,
    target: &'a Path,
    backup: &'a Path,
    payload: &'a Path,
    restore: bool,
) -> impl FnMut() -> Result<()> + 'a {
    // Scope approval to a single transaction. Re-read the process table at
    // every mutation, including the interval when the app is in backup.
    let mut checked = None;
    move || {
        let Some(pid) = running(stable)? else {
            checked = None;
            return Ok(());
        };
        if checked != Some(pid) {
            let old = if regular(target)?.is_some() {
                target
            } else {
                backup
            };
            let new = if restore { backup } else { payload };
            compatible(pid, target, old, new).map_err(|_| "helper")?;
            if running(stable)? != Some(pid) {
                return Err("busy".into());
            }
            checked = Some(pid);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAEMON: &str = "  123   1    0 Contents/MacOS/mihomo-tun-helper\n";
    const JOB: &str = "system/com.cmmuu.mihomodesktop.tun-helper = {\n\tstate = running\n\tprogram identifier = Contents/MacOS/mihomo-tun-helper (mode: 2)\n\tparent bundle identifier = com.cmmuu.mihomodesktop\n\tparent bundle version = 0.7.54\n\tpid = 123\n\t\tstate = active\n}";
    #[test]
    fn never_treat_the_host_core_or_another_service_as_idle() {
        assert_eq!(classify(DAEMON, true).unwrap(), Some(123));
        for name in [
            "serylane",
            "serylane-dashboard-digest",
            "mihomo",
            "serylane-login-helper",
        ] {
            let row = format!("456 1 501 /Apps/Serylane Test.app/Contents/MacOS/{name}\n");
            for table in [format!("{DAEMON}{row}"), format!("{row}{DAEMON}")] {
                assert_eq!(classify(&table, true).unwrap_err().to_string(), "busy");
                assert!(classify(&table, false).unwrap().is_none());
            }
        }
        assert!(classify("55 1 501 serylane-gpui-preview", false).is_err());
        for table in [
            String::new(),
            "bad output".into(),
            DAEMON.repeat(2),
            DAEMON.replace(" 0 ", " 501 "),
            DAEMON.replace(" 1 ", " 23 "),
            DAEMON.replace("helper", "helper-extra"),
        ] {
            assert!(classify(&table, true).is_err());
        }
        assert!(check_job(JOB, 123).is_ok());
        for job in [
            JOB.replace("running", "waiting"),
            JOB.replace("0.7.54", "0.7.53"),
            JOB.replace("pid = 123", "\tpid = 123"),
            JOB.replace("pid = 123", "pid = 123\n\tpid = 999"),
            JOB.replace("MacOS/", "other/"),
        ] {
            assert!(check_job(&job, 123).is_err());
        }
        assert!(check_job(JOB, 124).is_err());
    }

    #[test]
    fn incompatible_code_is_never_approved_by_name() {
        let target = Path::new("/Applications/Serylane.app");
        let report = format!(
            "Executable={}\nIdentifier=mihomo-tun-helper\nTeamIdentifier=AAAAAAAAAA\nCandidateCDHashFull sha256={}\n",
            target.join(HELPER).display(),
            "a".repeat(64)
        );
        assert!(signatures(&report, &report, &report, target).is_ok());
        for bad in [
            report.replace("Applications", "Elsewhere"),
            report.replace("AAAA", "BBBB"),
            report.replace("aaaaaaaa", "00000000"),
            report.replace("Identifier=mihomo", "Identifier=other"),
        ] {
            assert!(signatures(&bad, &report, &report, target).is_err());
        }
        assert!(
            signatures(
                &report,
                &report,
                &report.replace("aaaaaaaa", "00000000"),
                target
            )
            .is_err()
        );
    }
}
