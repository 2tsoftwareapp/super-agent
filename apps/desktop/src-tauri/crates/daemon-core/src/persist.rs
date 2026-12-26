//! Crash-safe persistence helpers for daemon state files.
//!
//! * [`write_atomic`]: write to a temp file, fsync, rename over the target.
//! * [`load_json`]: read + parse; a corrupt file is preserved as `<name>.corrupt.<ts>` and
//!   reported through [`warnings`] instead of being silently replaced by defaults.
//! * [`backup`]: keep a rolling `<name>.bak.N` copy before destructive upgrades.
//! * [`Versioned`]: `{ "schemaVersion": N, "items": … }` envelope with legacy (bare) support.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const BACKUPS_KEPT: usize = 3;

static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn warn(msg: String) {
    tracing::warn!("{msg}");
    if let Ok(mut w) = WARNINGS.lock() {
        w.push(msg);
    }
}

/// Startup problems (corrupt state files that were quarantined) for the UI to show once.
pub fn warnings() -> Vec<String> {
    WARNINGS.lock().map(|w| w.clone()).unwrap_or_default()
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

/// Write `bytes` to `path` atomically: readers see the old or the new file, never a torn one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = sibling(path, &format!(".tmp{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    if let Some(dir) = path.parent().and_then(|d| std::fs::File::open(d).ok()) {
        let _ = dir.sync_all();
    }
    Ok(())
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let body = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write_atomic(path, (body + "\n").as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Move a corrupt file aside as `<name>.corrupt.<unix-ms>`; returns the new path.
pub fn quarantine(path: &Path) -> Option<PathBuf> {
    let ts = crate::events::now_ms();
    let dest = sibling(path, &format!(".corrupt.{ts}"));
    std::fs::rename(path, &dest).ok().map(|_| dest)
}

/// Rolling backups: `.bak.1` is the newest, up to [`BACKUPS_KEPT`].
pub fn backup(path: &Path) {
    if !path.exists() {
        return;
    }
    for i in (1..BACKUPS_KEPT).rev() {
        let from = sibling(path, &format!(".bak.{i}"));
        if from.exists() {
            let _ = std::fs::rename(&from, sibling(path, &format!(".bak.{}", i + 1)));
        }
    }
    let _ = std::fs::copy(path, sibling(path, ".bak.1"));
}

pub enum Loaded<T> {
    Missing,
    Ok(T),
    /// File existed but did not parse; it was moved to `moved_to` (if the rename worked).
    Corrupt {
        error: String,
        moved_to: Option<PathBuf>,
    },
}

pub fn load_json<T: DeserializeOwned>(path: &Path) -> Loaded<T> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Loaded::Missing,
        Err(e) => {
            return Loaded::Corrupt {
                error: e.to_string(),
                moved_to: None,
            }
        }
    };
    match serde_json::from_str::<T>(&text) {
        Ok(v) => Loaded::Ok(v),
        Err(e) => {
            let moved_to = quarantine(path);
            let where_ = moved_to
                .as_ref()
                .map(|p| format!(" (kept as {})", p.display()))
                .unwrap_or_default();
            warn(format!(
                "{} was corrupt and was reset{where_}: {e}",
                path.display()
            ));
            Loaded::Corrupt {
                error: e.to_string(),
                moved_to,
            }
        }
    }
}

/// `load_json` that falls back to `T::default()` for missing or corrupt files.
pub fn load_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match load_json::<T>(path) {
        Loaded::Ok(v) => v,
        _ => T::default(),
    }
}

/// On-disk envelope. Files written before versioning hold the bare payload (version 0).
#[derive(Debug, Serialize, Deserialize)]
pub struct Versioned<T> {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub items: T,
}

/// Load a versioned list. `current` is the newest version this build understands;
/// `migrate(from_version, raw_items)` upgrades older payloads. Files from a *newer* build are
/// refused (kept untouched, reported) so a downgrade never destroys data.
pub fn load_versioned<T, F>(path: &Path, current: u32, migrate: F) -> Option<T>
where
    T: DeserializeOwned,
    F: Fn(u32, serde_json::Value) -> Result<serde_json::Value, String>,
{
    let raw: serde_json::Value = match load_json(path) {
        Loaded::Ok(v) => v,
        _ => return None,
    };
    let (version, items) = match &raw {
        serde_json::Value::Object(m) if m.contains_key("schemaVersion") => (
            m.get("schemaVersion").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            m.get("items").cloned().unwrap_or(serde_json::Value::Null),
        ),
        _ => (0, raw.clone()),
    };
    if version > current {
        warn(format!(
            "{} was written by a newer version (schema {version} > {current}); leaving it untouched",
            path.display()
        ));
        return None;
    }
    let upgraded = if version < current {
        backup(path);
        match migrate(version, items) {
            Ok(v) => v,
            Err(e) => {
                let moved = quarantine(path);
                warn(format!(
                    "{}: migration from schema {version} failed ({e}); original kept as {:?}",
                    path.display(),
                    moved
                ));
                return None;
            }
        }
    } else {
        items
    };
    match serde_json::from_value::<T>(upgraded) {
        Ok(v) => Some(v),
        Err(e) => {
            let moved = quarantine(path);
            warn(format!(
                "{} has an invalid structure ({e}); original kept as {:?}",
                path.display(),
                moved
            ));
            None
        }
    }
}

pub fn save_versioned<T: Serialize>(path: &Path, current: u32, items: &T) -> Result<(), String> {
    #[derive(Serialize)]
    struct Out<'a, T> {
        #[serde(rename = "schemaVersion")]
        schema_version: u32,
        items: &'a T,
    }
    write_json_atomic(
        path,
        &Out {
            schema_version: current,
            items,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn corrupt_file_is_preserved_not_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        std::fs::write(&p, "{ not json").unwrap();
        let loaded: Loaded<Vec<u32>> = load_json(&p);
        let Loaded::Corrupt {
            moved_to: Some(moved),
            ..
        } = loaded
        else {
            panic!("expected corrupt")
        };
        assert!(!p.exists());
        assert_eq!(std::fs::read_to_string(moved).unwrap(), "{ not json");
        assert!(warnings().iter().any(|w| w.contains("s.json")));
    }

    #[test]
    fn missing_is_not_corrupt() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            load_json::<Vec<u32>>(&d.path().join("x.json")),
            Loaded::Missing
        ));
    }

    #[test]
    fn backups_roll() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        for i in 0..5 {
            std::fs::write(&p, format!("v{i}")).unwrap();
            backup(&p);
        }
        assert_eq!(
            std::fs::read_to_string(sibling(&p, ".bak.1")).unwrap(),
            "v4"
        );
        assert_eq!(
            std::fs::read_to_string(sibling(&p, ".bak.3")).unwrap(),
            "v2"
        );
        assert!(!sibling(&p, ".bak.4").exists());
    }

    #[test]
    fn versioned_migrates_legacy_and_backs_up() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("v.json");
        std::fs::write(&p, "[1,2,3]").unwrap(); // legacy bare payload
        let got: Option<Vec<u32>> = load_versioned(&p, 1, |from, v| {
            assert_eq!(from, 0);
            Ok(v)
        });
        assert_eq!(got, Some(vec![1, 2, 3]));
        assert!(sibling(&p, ".bak.1").exists());
        save_versioned(&p, 1, &vec![1u32, 2, 3]).unwrap();
        assert!(std::fs::read_to_string(&p)
            .unwrap()
            .contains("\"schemaVersion\": 1"));
        let again: Option<Vec<u32>> = load_versioned(&p, 1, |_, v| Ok(v));
        assert_eq!(again, Some(vec![1, 2, 3]));
    }

    #[test]
    fn newer_schema_is_left_untouched() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("n.json");
        std::fs::write(&p, r#"{"schemaVersion": 9, "items": [1]}"#).unwrap();
        let got: Option<Vec<u32>> = load_versioned(&p, 1, |_, v| Ok(v));
        assert!(got.is_none());
        assert!(p.exists());
    }

    #[test]
    fn failed_migration_keeps_original() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m.json");
        std::fs::write(&p, "[1]").unwrap();
        let got: Option<Vec<u32>> = load_versioned(&p, 1, |_, _| Err("boom".into()));
        assert!(got.is_none());
        assert!(!p.exists());
        assert_eq!(
            std::fs::read_dir(d.path())
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().contains(".corrupt."))
                .count(),
            1
        );
    }
}
