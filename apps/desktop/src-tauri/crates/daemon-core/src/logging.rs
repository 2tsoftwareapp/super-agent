//! Rolling file logging with secret redaction, plus a diagnostics export.
//!
//! Logs go to `<home>/logs/daemon.<date>.log`, rotated daily, at most [`MAX_LOG_FILES`] files
//! and [`MAX_LOG_BYTES`] in total. Every line is passed through [`redact`] before it is written.

use crate::paths::DaemonPaths;
use regex::Regex;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MAX_LOG_FILES: usize = 7;
pub const MAX_LOG_BYTES: u64 = 20 * 1024 * 1024;
const REDACTED: &str = "[REDACTED]";

fn patterns() -> &'static [(Regex, &'static str)] {
    static P: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    P.get_or_init(|| {
        let defs: [(&str, &str); 4] = [
            (r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]{6,}", "${1}[REDACTED]"),
            // key/value forms: JSON ("api_key": "x"), headers (x-api-key: x), env (FOO_API_KEY=x)
            (
                r#"(?i)((?:authorization|x-api-key|[a-z0-9_-]*api[_-]?key|[a-z0-9_-]*token|[a-z0-9_-]*secret|[a-z0-9_-]*password)["']?\s*[:=]\s*["']?)[^"'\s,}]+"#,
                "${1}[REDACTED]",
            ),
            // well-known token shapes
            (
                r"\b(?:sk-[A-Za-z0-9_-]{8,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AIza[0-9A-Za-z_-]{20,}|xox[abprs]-[A-Za-z0-9-]{10,})",
                REDACTED,
            ),
            (r"(?i)(https?://[^/\s:@]+:)[^@\s/]+@", "${1}[REDACTED]@"),
        ];
        defs.iter()
            .map(|(re, rep)| (Regex::new(re).expect("valid redaction regex"), *rep))
            .collect()
    })
}

/// Scrub API keys, bearer tokens, authorization headers and secret-looking env/JSON values.
pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for (re, rep) in patterns() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    out
}

/// `io::Write` adapter that redacts each write (tracing's fmt layer emits one event per write).
pub struct RedactingWriter<W: Write> {
    inner: W,
    /// Bytes of an unfinished line. Redaction runs on whole lines so a secret split
    /// across two `write` calls is still caught.
    pending: Vec<u8>,
}

impl<W: Write> RedactingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            pending: Vec::new(),
        }
    }

    fn emit(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let text = String::from_utf8_lossy(bytes);
        self.inner.write_all(redact(&text).as_bytes())
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.pending.extend_from_slice(buf);
        if let Some(pos) = self.pending.iter().rposition(|b| *b == b'\n') {
            let rest = self.pending.split_off(pos + 1);
            let lines = std::mem::replace(&mut self.pending, rest);
            self.emit(&lines)?;
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            let _ = self.emit(&rest);
        }
        let _ = self.inner.flush();
    }
}

/// Delete the oldest `*.log*` files until at most `max_files` remain and the total size fits
/// `max_bytes`. The newest file is always kept.
pub fn prune_logs(dir: &Path, max_files: usize, max_bytes: u64) {
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".log"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| {
                (
                    m.modified().unwrap_or(std::time::UNIX_EPOCH),
                    m.len(),
                    e.path(),
                )
            })
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0)); // newest first
    let mut total = 0u64;
    for (i, (_, len, path)) in files.iter().enumerate() {
        total += len;
        if i > 0 && (i >= max_files || total > max_bytes) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Install the global tracing subscriber writing redacted, rotated logs to `dir`.
/// Keep the returned guard alive for the lifetime of the process. Returns `None` if a
/// subscriber is already installed or the directory is unusable.
pub fn init(dir: &Path) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    std::fs::create_dir_all(dir).ok()?;
    prune_logs(dir, MAX_LOG_FILES, MAX_LOG_BYTES);
    // Long-lived daemons: re-enforce the budget periodically, not just at startup.
    let prune_dir = dir.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("log-prune".into())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
            prune_logs(&prune_dir, MAX_LOG_FILES, MAX_LOG_BYTES);
        });
    let appender = tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("daemon")
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(dir)
        .ok()?;
    let (writer, guard) = tracing_appender::non_blocking(RedactingWriter::new(appender));
    let filter = tracing_subscriber::EnvFilter::try_from_env("SUPER_AGENT_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .try_init()
        .ok()?;
    Some(guard)
}

fn tail_of(path: &Path, max_bytes: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(max_bytes)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Build a shareable diagnostics bundle (pretty JSON): version, OS, redacted recent logs and
/// provider setup. Contains no credentials and no project source files.
pub fn export_diagnostics(paths: &DaemonPaths, version: &str) -> String {
    let mut logs: Vec<(std::time::SystemTime, String, String)> =
        std::fs::read_dir(paths.logs_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".log"))
            .map(|e| {
                let modified = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (
                    modified,
                    e.file_name().to_string_lossy().into_owned(),
                    tail_of(&e.path(), 200 * 1024),
                )
            })
            .collect();
    logs.sort_by_key(|l| std::cmp::Reverse(l.0));
    logs.truncate(MAX_LOG_FILES);

    let providers: Vec<Value> = providers::vendor::vendors()
        .iter()
        .map(|v| json!({ "id": v.id, "base_url": v.resolved_base_url(), "key_configured": providers::credentials::retrieve(&v.id).is_ok() }))
        .collect();
    let bundle = json!({
        "app": "super-agent",
        "version": version,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "generated_at_ms": crate::events::now_ms(),
        "providers": providers,
        "logs": logs.into_iter().map(|(_, name, text)| json!({ "file": name, "tail": redact(&text) })).collect::<Vec<_>>(),
    });
    // final pass over the whole document as a safety net
    redact(&serde_json::to_string_pretty(&bundle).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_keys_and_bearer_tokens() {
        let cases = [
            "Authorization: Bearer abcDEF123456xyz",
            "x-api-key: sk-ant-api03-AAAAAAAAAAAAAAAA",
            r#"{"api_key":"supersecretvalue","model":"x"}"#,
            "OPENAI_API_KEY=sk-proj-1234567890abcdef",
            "token=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "url https://user:hunter2@example.com/repo",
            "AIzaSyA-1234567890abcdefghijklmnop",
        ];
        for c in cases {
            let r = redact(c);
            for secret in [
                "abcDEF123456xyz",
                "AAAAAAAAAAAAAAAA",
                "supersecretvalue",
                "1234567890abcdef",
                "abcdefghijklmnopqrstuvwxyz0123456789",
                "hunter2",
                "1234567890abcdefghijklmnop",
            ] {
                assert!(!r.contains(secret), "{c} -> {r}");
            }
            assert!(r.contains(REDACTED), "{c} -> {r}");
        }
    }

    #[test]
    fn leaves_normal_text_alone() {
        let s = "run 42 finished: 3 files changed, model=claude-sonnet";
        assert_eq!(redact(s), s);
    }

    #[test]
    fn writer_redacts_output() {
        let mut w = RedactingWriter::new(Vec::new());
        write!(w, "calling with Bearer topsecrettoken123\n").unwrap();
        let out = String::from_utf8(w.inner.clone()).unwrap();
        assert!(!out.contains("topsecrettoken123"));
        assert!(out.ends_with('\n'));
    }

    #[test]
    fn writer_redacts_secret_split_across_writes() {
        let mut w = RedactingWriter::new(Vec::new());
        write!(w, "token=Bearer topsecret").unwrap();
        write!(w, "token123 end\n").unwrap();
        let out = String::from_utf8(w.inner.clone()).unwrap();
        assert!(!out.contains("topsecrettoken123"), "{out}");
    }

    #[test]
    fn prune_respects_file_count_and_keeps_newest() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..10 {
            let p = tmp.path().join(format!("daemon.2026-01-{:02}.log", i + 1));
            std::fs::write(&p, "x").unwrap();
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + i * 100);
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        prune_logs(tmp.path(), 7, u64::MAX);
        let left: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().flatten().collect();
        assert_eq!(left.len(), 7);
        assert!(tmp.path().join("daemon.2026-01-10.log").exists());
        assert!(!tmp.path().join("daemon.2026-01-01.log").exists());
    }

    #[test]
    fn prune_respects_byte_budget_but_keeps_newest() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..3u64 {
            let p = tmp.path().join(format!("daemon.{i}.log"));
            std::fs::write(&p, vec![b'x'; 100]).unwrap();
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + i * 100);
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        prune_logs(tmp.path(), 7, 150);
        assert!(tmp.path().join("daemon.2.log").exists());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn diagnostics_bundle_has_no_secrets() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = DaemonPaths::with_home(tmp.path());
        paths.ensure_dirs().unwrap();
        std::fs::write(
            paths.logs_dir().join("daemon.2026-01-01.log"),
            "INFO request Authorization: Bearer leakedtoken987654\nINFO key sk-leakedkey1234567890\n",
        )
        .unwrap();
        let out = export_diagnostics(&paths, "9.9.9");
        assert!(out.contains("9.9.9"));
        assert!(!out.contains("leakedtoken987654"));
        assert!(!out.contains("leakedkey1234567890"));
    }
}
