//! Credential storage in the OS keyring (Keychain, Credential Manager, Secret Service), with
//! a 0600 JSON config file as the fallback when no keyring is usable. Secrets never touch logs.
//! Env vars remain as a fallback for headless/CI shells.
//!
//! An entry in the file is always newer than the keyring's: it only exists when the keyring
//! rejected the write or has not received it yet. So reads check the file first and move what
//! they find into the keyring.
//! Set `SUPER_AGENT_KEYRING=off` to keep everything in the file (headless servers, tests).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CredentialError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("no credential stored for {0}")]
    Missing(String),
}

fn store_path() -> std::path::PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            std::path::PathBuf::from(home).join(".config")
        });
    base.join("super-agent").join("credentials.json")
}

/// Can the credential file's directory be created and written? (Used by startup preflight.)
pub fn store_writable() -> Result<(), String> {
    let path = store_path();
    let dir = path.parent().ok_or("no credentials directory")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let probe = dir.join(format!(".write-probe-{}", std::process::id()));
    std::fs::write(&probe, b"").map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = std::fs::remove_file(&probe);
    if path.exists() {
        std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn read_store() -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(store_path())
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok())
        .unwrap_or_default()
}

fn write_store(map: &serde_json::Map<String, serde_json::Value>) -> Result<(), CredentialError> {
    let path = store_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CredentialError::Storage(e.to_string()))?;
    }
    let body =
        serde_json::to_string_pretty(map).map_err(|e| CredentialError::Storage(e.to_string()))?;
    // Create with owner-only permissions from the first byte (no umask window), then
    // atomically replace so a crash never leaves a truncated key file.
    let tmp = path.with_extension("json.tmp");
    // A stale tmp from a crash would keep its old (possibly looser) mode.
    let _ = std::fs::remove_file(&tmp);
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&tmp)
            .map_err(|e| CredentialError::Storage(e.to_string()))?;
        f.write_all(body.as_bytes())
            .map_err(|e| CredentialError::Storage(e.to_string()))?;
        f.sync_all()
            .map_err(|e| CredentialError::Storage(e.to_string()))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| CredentialError::Storage(e.to_string()))?;
    Ok(())
}

const KEYRING_SERVICE: &str = "super-agent";

/// The secret backend. Errors are strings so they never carry the secret itself.
trait SecretStore {
    fn get(&self, id: &str) -> Option<String>;
    fn set(&self, id: &str, secret: &str) -> Result<(), String>;
    fn remove(&self, id: &str) -> Result<(), String>;
}

struct OsKeyring;

impl OsKeyring {
    fn entry(id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYRING_SERVICE, id).map_err(|e| e.to_string())
    }
}

impl SecretStore for OsKeyring {
    fn get(&self, id: &str) -> Option<String> {
        Self::entry(id).ok()?.get_password().ok()
    }

    fn set(&self, id: &str, secret: &str) -> Result<(), String> {
        Self::entry(id)?
            .set_password(secret)
            .map_err(|e| e.to_string())
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        match Self::entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            // No keyring on this machine, so there is nothing to remove.
            Err(keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_)) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn os_keyring() -> Option<&'static dyn SecretStore> {
    // Unit tests must never touch the developer's real keyring.
    let off = cfg!(test) || std::env::var("SUPER_AGENT_KEYRING").is_ok_and(|v| v == "off");
    (!off).then_some(&OsKeyring as &dyn SecretStore)
}

/// Store a secret. Returns a reference string persisted in app state.
pub fn store(provider_id: &str, secret: &str) -> Result<String, CredentialError> {
    store_in(os_keyring(), provider_id, secret)
}

fn store_in(
    keyring: Option<&dyn SecretStore>,
    provider_id: &str,
    secret: &str,
) -> Result<String, CredentialError> {
    let mut map = read_store();
    if keyring.is_some_and(|k| k.set(provider_id, secret).is_ok()) {
        // Drop any older plaintext copy, which would otherwise shadow the keyring.
        if map.remove(provider_id).is_some() {
            write_store(&map)?;
        }
        return Ok(format!("keyring:{KEYRING_SERVICE}/{provider_id}"));
    }
    map.insert(
        provider_id.to_string(),
        serde_json::Value::String(secret.to_string()),
    );
    write_store(&map)?;
    Ok(format!("config:credentials.json/{provider_id}"))
}

/// Env var checked as a fallback when the config file has no entry. This exists
/// for headless environments and CI — the file remains the primary store.
/// Never log the return value.
fn env_fallback(provider_id: &str) -> Option<String> {
    // primary: provider-derived name; aliases cover ecosystem conventions
    let mut vars = vec![format!("{}_API_KEY", provider_id.to_uppercase())];
    if provider_id == "qwen" {
        vars.push("DASHSCOPE_API_KEY".into());
    }
    vars.iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty())
}

/// Retrieve a secret for use in an Authorization header. Never log the return value.
pub fn retrieve(provider_id: &str) -> Result<String, CredentialError> {
    retrieve_in(os_keyring(), provider_id)
}

fn retrieve_in(
    keyring: Option<&dyn SecretStore>,
    provider_id: &str,
) -> Result<String, CredentialError> {
    let mut map = read_store();
    let from_file = map
        .get(provider_id)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
    if let Some(secret) = from_file {
        // Migrate out of plaintext; the file copy stays if either step fails.
        if keyring.is_some_and(|k| k.set(provider_id, &secret).is_ok()) {
            map.remove(provider_id);
            let _ = write_store(&map);
        }
        return Ok(secret);
    }
    keyring
        .and_then(|k| k.get(provider_id))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env_fallback(provider_id))
        .ok_or_else(|| CredentialError::Missing(provider_id.to_string()))
}

/// True when a key is retrievable from the keyring, the config file or the env fallback.
pub fn available(provider_id: &str) -> bool {
    retrieve(provider_id).is_ok()
}

pub fn delete(provider_id: &str) -> Result<(), CredentialError> {
    delete_in(os_keyring(), provider_id)
}

fn delete_in(keyring: Option<&dyn SecretStore>, provider_id: &str) -> Result<(), CredentialError> {
    let mut map = read_store();
    map.remove(provider_id);
    write_store(&map)?;
    match keyring {
        Some(k) => k.remove(provider_id).map_err(CredentialError::Storage),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Tests below share `XDG_CONFIG_HOME`, so they take turns.
    static CONFIG_HOME: Mutex<()> = Mutex::new(());

    #[derive(Default)]
    struct FakeKeyring {
        entries: Mutex<HashMap<String, String>>,
        locked: std::sync::atomic::AtomicBool,
    }

    impl SecretStore for FakeKeyring {
        fn get(&self, id: &str) -> Option<String> {
            self.entries.lock().unwrap().get(id).cloned()
        }
        fn set(&self, id: &str, secret: &str) -> Result<(), String> {
            if self.locked.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("locked".into());
            }
            self.entries
                .lock()
                .unwrap()
                .insert(id.into(), secret.into());
            Ok(())
        }
        fn remove(&self, id: &str) -> Result<(), String> {
            self.entries.lock().unwrap().remove(id);
            Ok(())
        }
    }

    fn with_config_home(test: impl FnOnce()) {
        let _guard = CONFIG_HOME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("super-agent-cred-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        test();
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn file_text() -> String {
        std::fs::read_to_string(store_path()).unwrap_or_default()
    }

    /// Touches the real OS keyring, so run it by hand: `cargo test -p providers -- --ignored`.
    #[test]
    #[ignore = "needs a desktop keyring"]
    fn os_keyring_roundtrip() {
        let id = "super-agent-selftest";
        OsKeyring.set(id, "sk-selftest").unwrap();
        assert_eq!(OsKeyring.get(id).as_deref(), Some("sk-selftest"));
        OsKeyring.remove(id).unwrap();
        assert_eq!(OsKeyring.get(id), None);
        OsKeyring.remove(id).unwrap();
    }

    #[test]
    fn keyring_keeps_the_key_out_of_the_file() {
        with_config_home(|| {
            let k = FakeKeyring::default();
            store_in(Some(&k), "kprov", "sk-secret").unwrap();
            assert!(!file_text().contains("sk-secret"));
            assert_eq!(retrieve_in(Some(&k), "kprov").unwrap(), "sk-secret");
            delete_in(Some(&k), "kprov").unwrap();
            assert!(retrieve_in(Some(&k), "kprov").is_err());
        });
    }

    #[test]
    fn plaintext_key_migrates_into_the_keyring() {
        with_config_home(|| {
            store_in(None, "old", "sk-old").unwrap();
            assert!(file_text().contains("sk-old"));
            let k = FakeKeyring::default();
            assert_eq!(retrieve_in(Some(&k), "old").unwrap(), "sk-old");
            assert!(!file_text().contains("sk-old"));
            assert_eq!(k.get("old").as_deref(), Some("sk-old"));
        });
    }

    #[test]
    fn locked_keyring_falls_back_to_the_file_without_serving_a_stale_key() {
        with_config_home(|| {
            let k = FakeKeyring::default();
            store_in(Some(&k), "rot", "sk-v1").unwrap();
            k.locked.store(true, std::sync::atomic::Ordering::SeqCst);
            store_in(Some(&k), "rot", "sk-v2").unwrap();
            assert_eq!(retrieve_in(Some(&k), "rot").unwrap(), "sk-v2");
            assert!(file_text().contains("sk-v2"));
        });
    }

    #[test]
    fn env_fallback_reads_uppercased_provider_var() {
        std::env::set_var("TESTPROVIDER_API_KEY", "sk-test-123");
        assert_eq!(
            super::env_fallback("testprovider"),
            Some("sk-test-123".into())
        );
        std::env::remove_var("TESTPROVIDER_API_KEY");
        assert_eq!(super::env_fallback("testprovider"), None);
    }

    #[test]
    fn env_fallback_ignores_empty() {
        std::env::set_var("EMPTYPROV_API_KEY", "   ");
        assert_eq!(super::env_fallback("emptyprov"), None);
        std::env::remove_var("EMPTYPROV_API_KEY");
    }

    #[test]
    fn json_roundtrip() {
        with_config_home(|| {
            super::store("roundtripprov", "sk-roundtrip").unwrap();
            assert_eq!(super::retrieve("roundtripprov").unwrap(), "sk-roundtrip");
            // overwrite
            super::store("roundtripprov", "sk-v2").unwrap();
            assert_eq!(super::retrieve("roundtripprov").unwrap(), "sk-v2");
            assert!(super::available("roundtripprov"));
            // persists across reads (fresh parse each time — no in-process caching)
            assert_eq!(super::retrieve("roundtripprov").unwrap(), "sk-v2");
            super::delete("roundtripprov").unwrap();
            assert!(super::retrieve("roundtripprov").is_err());
        });
    }
}
