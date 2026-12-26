//! Launch-at-login service files, so scheduled automations keep running without the app open.
//!
//! `install-service` writes a per-user launchd agent (macOS) or systemd user unit (Linux) and
//! loads it. `--print` only prints the file, which is how it is tested.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const LABEL: &str = "app.superagent.daemon";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn launchd_plist(exe: &Path, log: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{exe}</string><string>serve</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>30</integer>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#,
        exe = xml_escape(&exe.to_string_lossy()),
        log = xml_escape(&log.to_string_lossy()),
    )
}

pub fn systemd_unit(exe: &Path) -> String {
    format!(
        "[Unit]\nDescription=Super Agent daemon\n\n[Service]\nExecStart=\"{}\" serve\nRestart=on-failure\nRestartSec=30\n\n[Install]\nWantedBy=default.target\n",
        exe.to_string_lossy()
    )
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_string())
}

/// (file path, file contents) for this platform.
pub fn service_file(exe: &Path, log: &Path) -> Result<(PathBuf, String), String> {
    if cfg!(target_os = "macos") {
        Ok((
            home()?
                .join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist")),
            launchd_plist(exe, log),
        ))
    } else if cfg!(target_os = "linux") {
        Ok((
            home()?.join(".config/systemd/user/super-agentd.service"),
            systemd_unit(exe),
        ))
    } else {
        Err("launch-at-login is only supported on macOS and Linux".into())
    }
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{cmd} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn install(print_only: bool, log: &Path) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (path, body) = service_file(&exe, log)?;
    if print_only {
        return Ok(format!("# {}\n{body}", path.display()));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, body).map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") {
        let _ = run("launchctl", &["unload", &path.to_string_lossy()]);
        run("launchctl", &["load", "-w", &path.to_string_lossy()])?;
    } else {
        run("systemctl", &["--user", "daemon-reload"])?;
        run(
            "systemctl",
            &["--user", "enable", "--now", "super-agentd.service"],
        )?;
    }
    Ok(format!("installed {}", path.display()))
}

pub fn uninstall() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (path, _) = service_file(&exe, Path::new("/dev/null"))?;
    if !path.exists() {
        return Ok("not installed".into());
    }
    if cfg!(target_os = "macos") {
        let _ = run("launchctl", &["unload", "-w", &path.to_string_lossy()]);
    } else {
        let _ = run(
            "systemctl",
            &["--user", "disable", "--now", "super-agentd.service"],
        );
    }
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    Ok(format!("removed {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_runs_serve_at_load_and_escapes() {
        let p = launchd_plist(Path::new("/Apps/A&B/super-agentd"), Path::new("/tmp/d.log"));
        assert!(p.contains("<string>/Apps/A&amp;B/super-agentd</string><string>serve</string>"));
        assert!(p.contains("<key>RunAtLoad</key><true/>"));
        assert!(p.contains(LABEL));
    }

    #[test]
    fn systemd_unit_quotes_exec_path() {
        let u = systemd_unit(Path::new("/opt/my dir/super-agentd"));
        assert!(u.contains("ExecStart=\"/opt/my dir/super-agentd\" serve"));
        assert!(u.contains("WantedBy=default.target"));
    }
}
