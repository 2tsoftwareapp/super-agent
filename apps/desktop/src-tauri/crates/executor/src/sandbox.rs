//! OS sandbox for `run_shell`: bubblewrap on Linux, Seatbelt (`sandbox-exec`) on macOS.
//!
//! Inside the sandbox a command may write the project and a private temp directory, cannot
//! read `$HOME` (except toolchain directories) and has no network unless the policy turns it
//! on. Files that could make a later, unsandboxed process run code (git hooks, editor tasks,
//! manifests, `.env`, the project policy) stay read-only. There is no Windows backend, so
//! callers keep asking for approval there.

use crate::is_protected_path;
use std::path::{Path, PathBuf};

/// Directories that must not be changed, or created, from inside the sandbox.
const LOCKED_DIRS: [&str; 7] = [
    ".git",
    ".super-agent",
    ".aix",
    ".speckit-desktop",
    ".vscode",
    ".cargo",
    ".husky",
];
/// Files that tools load automatically, so creating them is blocked too.
const LOCKED_NEW_FILES: [&str; 2] = [".envrc", ".npmrc"];
/// Toolchain directories under `$HOME` that stay readable. None of them holds credentials.
const HOME_TOOLCHAINS: [&str; 18] = [
    ".cargo/bin",
    ".cargo/git",
    ".cargo/registry",
    ".rustup",
    ".nvm",
    ".volta",
    ".fnm",
    ".bun",
    ".deno",
    ".asdf",
    ".pyenv",
    ".rbenv",
    "go",
    ".local/bin",
    ".local/share/mise",
    ".local/share/pnpm",
    ".cache/node/corepack",
    "Library/pnpm",
];
/// Environment variables a sandboxed command inherits; everything else is dropped.
const ENV_ALLOW: [&str; 15] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TERM",
    "CI",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "NVM_DIR",
    "VOLTA_HOME",
    "PNPM_HOME",
    "GOPATH",
];
/// Give up (and ask for approval) rather than leave part of a huge project unprotected.
const MAX_SCANNED_ENTRIES: usize = 50_000;
const QUARANTINE_SUFFIX: &str = ".sandbox-blocked";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sandbox {
    root: PathBuf,
    home: PathBuf,
    network: bool,
    /// Policy `protected_paths`, lowercased; matched like the approval check (substring).
    protected: Vec<String>,
}

impl Sandbox {
    /// `Err` explains why commands cannot be sandboxed on this machine or project.
    pub fn new(root: &Path, network: bool, protected_paths: &[String]) -> Result<Self, String> {
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        Self::with_home(root, Path::new(&home), network, protected_paths)
    }

    fn with_home(
        root: &Path,
        home: &Path,
        network: bool,
        protected_paths: &[String],
    ) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let home = home.canonicalize().map_err(|e| e.to_string())?;
        if home.starts_with(&root) {
            return Err("the project contains the home directory".into());
        }
        backend::probe()?;
        let sandbox = Self {
            root,
            home,
            network,
            protected: protected_paths
                .iter()
                .map(|p| p.trim().trim_start_matches("./").to_lowercase())
                .filter(|p| !p.is_empty())
                .collect(),
        };
        sandbox.scan()?;
        Ok(sandbox)
    }

    pub fn describe(&self) -> &'static str {
        if self.network {
            "sandbox, network on"
        } else {
            "sandbox, network off"
        }
    }

    /// Existing paths to keep read-only, and the locked paths among them.
    fn scan(&self) -> Result<Vec<PathBuf>, String> {
        let mut found = Vec::new();
        let mut seen = 0;
        let mut queue = vec![self.root.clone()];
        while let Some(dir) = queue.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                seen += 1;
                if seen > MAX_SCANNED_ENTRIES {
                    return Err("the project is too large to protect".into());
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let rel = path
                    .strip_prefix(&self.root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .to_lowercase();
                // Dependency and build trees are large and full of manifests.
                if kind.is_dir() && (name == "node_modules" || name == "target") {
                    continue;
                }
                let locked = LOCKED_DIRS.contains(&name.as_str())
                    || is_protected_path(&rel)
                    || self.protected.iter().any(|p| {
                        rel.contains(p.as_str()) || format!("{rel}/").contains(p.as_str())
                    });
                if locked {
                    found.push(path);
                } else if kind.is_dir() {
                    queue.push(path);
                }
            }
        }
        found.sort();
        Ok(found)
    }

    /// The command to spawn, plus state to settle with [`Run::finish`] once it has exited.
    pub(crate) fn command(&self, cmd: &str) -> std::io::Result<(tokio::process::Command, Run)> {
        let locked = self.scan().map_err(std::io::Error::other)?;
        let tmp = backend::private_tmp()?;
        let existing: Vec<PathBuf> = locked.iter().filter(|p| !p.is_symlink()).cloned().collect();
        let mut command = backend::command(self, cmd, &existing, &tmp);
        command.env_clear();
        for (key, value) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if ENV_ALLOW.contains(&name.as_ref()) || name.starts_with("LC_") {
                command.env(&key, value);
            }
        }
        let tmp_env = tmp.as_deref().unwrap_or_else(|| Path::new("/tmp"));
        command
            // The user's git config is in the hidden home and may hold tokens.
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("XDG_CONFIG_HOME", tmp_env.join("config"))
            .env("TMPDIR", tmp_env)
            .env("XDG_CACHE_HOME", tmp_env.join("cache"))
            .env("npm_config_cache", tmp_env.join("npm"));
        Ok((
            command,
            Run {
                root: self.root.clone(),
                before: locked,
                tmp,
            },
        ))
    }

    /// Toolchain directories to expose read-only, including `PATH` entries inside `$HOME`.
    fn readable_home_dirs(&self) -> Vec<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        HOME_TOOLCHAINS
            .iter()
            .map(|d| self.home.join(d))
            .chain(std::env::split_paths(&path))
            .filter_map(|d| d.canonicalize().ok())
            // Never re-expose all of $HOME, e.g. because PATH contains it.
            .filter(|d| d.starts_with(&self.home) && *d != self.home)
            .collect()
    }
}

/// State of one sandboxed command.
pub(crate) struct Run {
    root: PathBuf,
    before: Vec<PathBuf>,
    tmp: Option<PathBuf>,
}

impl Run {
    /// Rename auto-loaded paths the command created (bubblewrap cannot forbid creating them)
    /// and return their project-relative names. Also runs on drop, so that a cancelled or
    /// timed-out command is settled too.
    pub(crate) fn finish(&self) -> Vec<String> {
        let mut blocked = Vec::new();
        let mut queue = vec![self.root.clone()];
        let mut seen = 0;
        while let Some(dir) = queue.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                seen += 1;
                if seen > MAX_SCANNED_ENTRIES {
                    return blocked;
                }
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                if self.before.contains(&path) {
                    continue;
                }
                if LOCKED_DIRS.contains(&name.as_str()) || LOCKED_NEW_FILES.contains(&name.as_str())
                {
                    let rel = path.strip_prefix(&self.root).unwrap_or(&path);
                    let rel = rel.to_string_lossy().into_owned();
                    blocked.push(match quarantine(&path) {
                        Ok(()) => rel,
                        Err(e) => format!("{rel} (could not rename: {e})"),
                    });
                } else if is_dir && name != "node_modules" && name != "target" {
                    queue.push(path);
                }
            }
        }
        blocked
    }
}

fn quarantine(path: &Path) -> std::io::Result<()> {
    let mut n = 0;
    loop {
        let mut to = path.to_path_buf().into_os_string();
        to.push(QUARANTINE_SUFFIX);
        if n > 0 {
            to.push(format!("-{n}"));
        }
        // Never overwrite what an earlier command left behind.
        if Path::new(&to).symlink_metadata().is_err() {
            return std::fs::rename(path, to);
        }
        n += 1;
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.finish();
        if let Some(tmp) = &self.tmp {
            let _ = std::fs::remove_dir_all(tmp);
        }
    }
}

#[cfg(target_os = "linux")]
mod backend {
    use super::*;

    pub(super) fn probe() -> Result<(), String> {
        // Installed is not enough: some distributions forbid unprivileged user namespaces.
        let ok = std::process::Command::new("bwrap")
            .args(["--ro-bind", "/", "/", "--unshare-all", "true"])
            .output()
            .is_ok_and(|o| o.status.success());
        ok.then_some(())
            .ok_or_else(|| "bubblewrap (bwrap) is not installed or cannot create namespaces".into())
    }

    /// `/tmp` is a tmpfs inside the sandbox, so nothing is created on the host.
    pub(super) fn private_tmp() -> std::io::Result<Option<PathBuf>> {
        Ok(None)
    }

    pub(super) fn command(
        s: &Sandbox,
        cmd: &str,
        locked: &[PathBuf],
        _tmp: &Option<PathBuf>,
    ) -> tokio::process::Command {
        let mut c = tokio::process::Command::new("bwrap");
        c.args(["--die-with-parent", "--new-session", "--unshare-all"]);
        if s.network {
            c.arg("--share-net");
        }
        c.args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]);
        // Hide temp files and daemon sockets (Docker, D-Bus, ...) of the host.
        c.args(["--tmpfs", "/tmp", "--tmpfs", "/run"]);
        if s.network {
            // systemd-resolved keeps the real resolv.conf under /run.
            if let Ok(resolv) = Path::new("/etc/resolv.conf").canonicalize() {
                if resolv.starts_with("/run") {
                    c.arg("--ro-bind").arg(&resolv).arg(&resolv);
                }
            }
        }
        c.arg("--tmpfs").arg(&s.home);
        for dir in s.readable_home_dirs() {
            c.arg("--ro-bind").arg(&dir).arg(&dir);
        }
        c.arg("--bind").arg(&s.root).arg(&s.root);
        for path in locked {
            c.arg("--ro-bind").arg(path).arg(path);
        }
        // Writes outside the project fail instead of landing in the throwaway tmpfs.
        c.arg("--remount-ro").arg(&s.home);
        c.arg("--chdir").arg(&s.root);
        c.args(["--", "sh", "-c", cmd]);
        c
    }
}

#[cfg(target_os = "macos")]
mod backend {
    use super::*;

    const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    pub(super) fn probe() -> Result<(), String> {
        let ok = std::process::Command::new(SANDBOX_EXEC)
            .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
            .output()
            .is_ok_and(|o| o.status.success());
        ok.then_some(())
            .ok_or_else(|| "sandbox-exec is not available".into())
    }

    pub(super) fn private_tmp() -> std::io::Result<Option<PathBuf>> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "super-agent-sbx-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir)?;
        dir.canonicalize().map(Some)
    }

    fn quoted(path: &Path) -> String {
        let s = path.to_string_lossy();
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }

    /// Seatbelt regexes are case-sensitive but the default macOS filesystem is not.
    fn any_case(name: &str) -> String {
        name.chars()
            .map(|c| match c {
                '.' => "\\.".to_string(),
                c if c.is_ascii_alphabetic() => {
                    format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
                }
                c => c.to_string(),
            })
            .collect()
    }

    /// Deny everything, then open what builds and tests need. Later rules win.
    fn profile(s: &Sandbox, locked: &[PathBuf], tmp: &Path) -> String {
        let mut p = String::from(
            r#"(version 1)
(deny default)
(allow process-exec process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow sysctl-read)
(allow pseudo-tty)
(allow ipc-posix-sem ipc-posix-shm)
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo")
                   (global-name "com.apple.system.logger")
                   (global-name "com.apple.system.notification_center"))
(allow file-read*)
(allow file-write-data file-ioctl (literal "/dev/null") (literal "/dev/zero")
       (literal "/dev/tty") (literal "/dev/dtracehelper") (regex #"^/dev/ttys[0-9]+$"))
"#,
        );
        p.push_str(&format!(
            "(deny file-read* (subpath {}) (subpath \"/private/tmp\") (subpath \"/private/var/folders\"))\n",
            quoted(&s.home)
        ));
        // Path lookup needs to stat the parents of the allowed directories.
        p.push_str("(allow file-read-metadata)\n");
        for dir in s.readable_home_dirs() {
            p.push_str(&format!("(allow file-read* (subpath {}))\n", quoted(&dir)));
        }
        p.push_str(&format!(
            "(allow file-read* file-write* (subpath {}) (subpath {}))\n",
            quoted(&s.root),
            quoted(tmp)
        ));
        let dirs: Vec<String> = LOCKED_DIRS.iter().map(|d| any_case(d)).collect();
        let files: Vec<String> = LOCKED_NEW_FILES.iter().map(|f| any_case(f)).collect();
        p.push_str(&format!(
            "(deny file-write* (require-all (subpath {}) (regex #\"/({})(/|$)\")))\n",
            quoted(&s.root),
            dirs.into_iter().chain(files).collect::<Vec<_>>().join("|")
        ));
        for path in locked {
            p.push_str(&format!("(deny file-write* (subpath {}))\n", quoted(path)));
            // Renaming a parent would move the file out from under its rule.
            for dir in path.ancestors().skip(1).take_while(|d| *d != s.root) {
                p.push_str(&format!(
                    "(deny file-write-unlink (literal {}))\n",
                    quoted(dir)
                ));
            }
        }
        if s.network {
            // IP only: a Unix socket such as Docker's would be a way out.
            p.push_str(
                r#"(allow network-outbound (remote ip))
(allow network-outbound (literal "/private/var/run/mDNSResponder"))
(allow network-bind network-inbound (local ip))
(allow system-socket)
(allow mach-lookup (global-name "com.apple.trustd.agent")
                   (global-name "com.apple.SystemConfiguration.configd"))
"#,
            );
        }
        p
    }

    pub(super) fn command(
        s: &Sandbox,
        cmd: &str,
        locked: &[PathBuf],
        tmp: &Option<PathBuf>,
    ) -> tokio::process::Command {
        let tmp = tmp.as_deref().unwrap_or(&s.root);
        let mut c = tokio::process::Command::new(SANDBOX_EXEC);
        c.arg("-p")
            .arg(profile(s, locked, tmp))
            .args(["/bin/sh", "-c", cmd]);
        c
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod backend {
    use super::*;

    pub(super) fn probe() -> Result<(), String> {
        Err("no sandbox backend for this operating system".into())
    }

    pub(super) fn private_tmp() -> std::io::Result<Option<PathBuf>> {
        Ok(None)
    }

    pub(super) fn command(
        _: &Sandbox,
        _: &str,
        _: &[PathBuf],
        _: &Option<PathBuf>,
    ) -> tokio::process::Command {
        unreachable!("probe() fails, so no Sandbox can exist")
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    use crate::{execute_tool_in, ExecutorError};
    use serde_json::json;

    struct Fixture {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        home: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let (root, home) = (base.join("project"), base.join("home"));
        for dir in [
            "project/.git/hooks",
            "project/secrets",
            "home/.ssh",
            "home/.nvm",
        ] {
            std::fs::create_dir_all(base.join(dir)).unwrap();
        }
        std::fs::write(home.join(".ssh/id_rsa"), "private-canary").unwrap();
        std::fs::write(home.join(".nvm/version"), "toolchain-canary").unwrap();
        std::fs::write(root.join("package.json"), "{}").unwrap();
        Fixture {
            _tmp: tmp,
            root,
            home,
        }
    }

    /// `None` when the machine cannot sandbox. CI sets `SUPER_AGENT_REQUIRE_SANDBOX` so that
    /// these tests cannot pass by skipping.
    fn sandbox(f: &Fixture, network: bool) -> Option<Sandbox> {
        match Sandbox::with_home(&f.root, &f.home, network, &["secrets/".into()]) {
            Ok(s) => Some(s),
            Err(e) => {
                assert!(
                    std::env::var_os("SUPER_AGENT_REQUIRE_SANDBOX").is_none(),
                    "sandbox required but unavailable: {e}"
                );
                eprintln!("skipped: {e}");
                None
            }
        }
    }

    async fn run(s: &Sandbox, cmd: &str) -> Result<String, ExecutorError> {
        execute_tool_in(
            &s.root,
            "run_shell",
            &json!({ "command": cmd, "timeout_secs": 30 }),
            &[],
            Some(s),
        )
        .await
    }

    #[tokio::test]
    async fn project_is_writable_and_home_is_hidden() {
        let f = fixture();
        let Some(s) = sandbox(&f, false) else { return };
        let out = run(&s, "mkdir -p dist && echo ok > dist/out && cat dist/out")
            .await
            .unwrap();
        assert!(out.starts_with("exit 0: ok"), "{out}");

        let ssh = f.home.join(".ssh");
        let out = run(&s, &format!("cat {}/id_rsa", ssh.display()))
            .await
            .unwrap();
        assert!(!out.contains("private-canary"), "{out}");
        let out = run(
            &s,
            &format!("echo evil >> {}/authorized_keys", ssh.display()),
        )
        .await
        .unwrap();
        assert!(!out.starts_with("exit 0"), "{out}");
        assert!(!ssh.join("authorized_keys").exists());

        let out = run(&s, &format!("cat {}/.nvm/version", f.home.display()))
            .await
            .unwrap();
        assert!(out.contains("toolchain-canary"), "{out}");
    }

    #[tokio::test]
    async fn auto_run_files_stay_read_only() {
        let f = fixture();
        let Some(s) = sandbox(&f, false) else { return };
        run(
            &s,
            "echo evil > .git/hooks/pre-commit; echo evil > package.json; \
             echo evil > secrets/key; mkdir -p .super-agent .VSCode; \
             echo evil > .super-agent/policy.json; echo evil > .envrc",
        )
        .await
        .unwrap();
        assert!(!f.root.join(".git/hooks/pre-commit").exists());
        assert!(!f.root.join("secrets/key").exists());
        assert_eq!(
            std::fs::read_to_string(f.root.join("package.json")).unwrap(),
            "{}"
        );
        for created in [".super-agent", ".VSCode", ".envrc"] {
            assert!(!f.root.join(created).exists(), "{created}");
        }
    }

    #[tokio::test]
    async fn locked_files_cannot_be_reached_through_links_or_renames() {
        let f = fixture();
        std::fs::create_dir(f.root.join("sub")).unwrap();
        std::fs::write(f.root.join("sub/package.json"), "{}").unwrap();
        let Some(s) = sandbox(&f, false) else { return };
        run(
            &s,
            "ln package.json hard && echo evil > hard; \
             ln -s package.json soft && echo evil > soft; \
             mv sub moved && echo evil > moved/package.json; mv moved sub",
        )
        .await
        .unwrap();
        for file in ["package.json", "sub/package.json"] {
            let body = std::fs::read_to_string(f.root.join(file)).unwrap();
            assert_eq!(body, "{}", "{file}");
        }
    }

    #[tokio::test]
    async fn network_follows_the_policy() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::Write;
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            }
        });
        let curl = format!("curl -sS --max-time 5 http://127.0.0.1:{port}/");
        let f = fixture();
        let Some(off) = sandbox(&f, false) else {
            return;
        };
        let out = run(&off, &curl).await.unwrap();
        assert!(!out.starts_with("exit 0"), "{out}");
        let on = sandbox(&f, true).unwrap();
        let out = run(&on, &curl).await.unwrap();
        assert!(out.starts_with("exit 0"), "{out}");
    }

    #[tokio::test]
    async fn secrets_are_not_inherited() {
        let f = fixture();
        let Some(s) = sandbox(&f, false) else { return };
        std::env::set_var("SANDBOX_TEST_UNLISTED", "env-canary");
        let out = run(&s, "env").await.unwrap();
        assert!(!out.contains("env-canary"), "{out}");
    }
}
