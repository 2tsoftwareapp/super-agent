//! Filesystem layout for `super-agentd` (`~/.super-agent` or `$SUPER_AGENT_HOME`).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DaemonPaths {
    pub home: PathBuf,
}

impl DaemonPaths {
    /// Resolve daemon home directory: `$SUPER_AGENT_HOME` if set, otherwise `~/.super-agent`.
    pub fn resolve() -> Self {
        if let Ok(custom) = std::env::var("SUPER_AGENT_HOME") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return Self {
                    home: PathBuf::from(trimmed),
                };
            }
        }
        let home = dirs::home_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(".super-agent");
        Self { home }
    }

    pub fn with_home(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn data_dir(&self) -> &Path {
        &self.home
    }

    pub fn memory_dir(&self) -> PathBuf {
        self.home.join("memory")
    }

    pub fn runs_dir(&self) -> PathBuf {
        self.home.join("runs")
    }

    pub fn config_path(&self) -> PathBuf {
        self.home.join("config.json")
    }

    pub fn daemon_json_path(&self) -> PathBuf {
        self.home.join("daemon.json")
    }

    pub fn daemon_lock_path(&self) -> PathBuf {
        self.home.join("daemon.lock")
    }

    pub fn daemon_log_path(&self) -> PathBuf {
        self.home.join("daemon.log")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.home.join("logs")
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.home)?;
        std::fs::create_dir_all(self.memory_dir())?;
        std::fs::create_dir_all(self.runs_dir())?;
        std::fs::create_dir_all(self.logs_dir())?;
        Ok(())
    }

    /// Best-effort one-time migration of legacy Tauri `app_data_dir/memory/` into
    /// `~/.super-agent/memory/` when the new memory directory is still empty.
    pub fn migrate_legacy_memory_if_needed(&self) {
        let target = self.memory_dir();
        if dir_has_entries(&target) {
            return;
        }
        let Some(legacy_base) = dirs::data_dir() else {
            return;
        };
        let legacy_memory = legacy_base.join("com.superagent.desktop").join("memory");
        if !dir_has_entries(&legacy_memory) {
            return;
        }
        let _ = copy_dir_recursive(&legacy_memory, &target);

        let legacy_embedding = legacy_base
            .join("com.superagent.desktop")
            .join("embedding-settings.json");
        let target_embedding = self.home.join("embedding-settings.json");
        if legacy_embedding.is_file() && !target_embedding.exists() {
            let _ = std::fs::copy(&legacy_embedding, &target_embedding);
        }
    }
}

fn dir_has_entries(path: &Path) -> bool {
    std::fs::read_dir(path)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &to)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}
