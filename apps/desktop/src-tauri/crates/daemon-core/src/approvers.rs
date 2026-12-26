//! Remote approvers: devices that may answer approval prompts and do nothing else.
//!
//! An approver token is a random secret shown once at creation. Only its SHA-256 is stored.
//! The daemon's own full-access token is never handed to a remote device; an approver token
//! is accepted only by the approval endpoints (`GET /api/approvals`, `POST /api/approvals/<id>`).

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::events::now_ms;

pub const TOKEN_PREFIX: &str = "sa_appr_";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Approver {
    pub id: String,
    pub name: String,
    pub token_hash: String,
    pub created_ms: u64,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default)]
    pub last_used_ms: Option<u64>,
}

/// What the UI is allowed to see: never the hash.
#[derive(Debug, Clone, Serialize)]
pub struct ApproverView {
    pub id: String,
    pub name: String,
    pub created_ms: u64,
    pub revoked: bool,
    pub last_used_ms: Option<u64>,
}

impl From<&Approver> for ApproverView {
    fn from(a: &Approver) -> Self {
        Self {
            id: a.id.clone(),
            name: a.name.clone(),
            created_ms: a.created_ms,
            revoked: a.revoked,
            last_used_ms: a.last_used_ms,
        }
    }
}

pub struct ApproverStore {
    path: PathBuf,
    items: Mutex<Vec<Approver>>,
}

fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Constant-time equality for equal-length hex digests.
pub fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

impl ApproverStore {
    pub fn open(path: PathBuf) -> Self {
        let items = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            path,
            items: Mutex::new(items),
        }
    }

    fn persist(&self, items: &[Approver]) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(body) = serde_json::to_string_pretty(items) {
            let tmp = self.path.with_extension("json.tmp");
            if std::fs::write(&tmp, body).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                }
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    /// Returns the approver and its plaintext token. The token cannot be recovered later.
    pub fn create(&self, name: &str) -> Result<(ApproverView, String), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err("name must be 1-40 characters".into());
        }
        let token = format!(
            "{TOKEN_PREFIX}{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let approver = Approver {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            name: name.to_string(),
            token_hash: hash_token(&token),
            created_ms: now_ms(),
            revoked: false,
            last_used_ms: None,
        };
        let view = ApproverView::from(&approver);
        let mut items = self
            .items
            .lock()
            .map_err(|_| "approver store poisoned".to_string())?;
        items.push(approver);
        self.persist(&items);
        Ok((view, token))
    }

    pub fn list(&self) -> Vec<ApproverView> {
        self.items
            .lock()
            .map(|g| g.iter().map(ApproverView::from).collect())
            .unwrap_or_default()
    }

    pub fn revoke(&self, id: &str) -> bool {
        let Ok(mut items) = self.items.lock() else {
            return false;
        };
        let Some(a) = items.iter_mut().find(|a| a.id == id && !a.revoked) else {
            return false;
        };
        a.revoked = true;
        self.persist(&items);
        true
    }

    /// The approver that owns `token`, if it exists and is not revoked.
    pub fn authenticate(&self, token: &str) -> Option<ApproverView> {
        if !token.starts_with(TOKEN_PREFIX) {
            return None;
        }
        let h = hash_token(token);
        let mut items = self.items.lock().ok()?;
        let a = items
            .iter_mut()
            .find(|a| !a.revoked && ct_eq(&a.token_hash, &h))?;
        a.last_used_ms = Some(now_ms());
        let view = ApproverView::from(&*a);
        self.persist(&items);
        Some(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_roundtrip_revocation_and_no_plaintext_at_rest() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("approvers.json");
        let store = ApproverStore::open(file.clone());
        let (view, token) = store.create("my phone").unwrap();
        assert!(token.starts_with(TOKEN_PREFIX) && token.len() > 60);
        assert_eq!(store.authenticate(&token).unwrap().id, view.id);
        assert!(store.authenticate("sa_appr_wrong").is_none());
        assert!(store.authenticate("not-a-token").is_none());
        let on_disk = std::fs::read_to_string(&file).unwrap();
        assert!(
            !on_disk.contains(&token),
            "plaintext token must never be stored"
        );
        // Survives reopen; revocation is immediate and permanent.
        let reopened = ApproverStore::open(file);
        assert!(reopened.authenticate(&token).is_some());
        assert!(reopened.revoke(&view.id));
        assert!(reopened.authenticate(&token).is_none());
        assert!(!reopened.revoke(&view.id));
    }

    #[test]
    fn rejects_bad_names_and_compares_in_constant_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = ApproverStore::open(dir.path().join("a.json"));
        assert!(store.create("  ").is_err());
        assert!(store.create(&"x".repeat(41)).is_err());
        assert!(ct_eq("abc", "abc") && !ct_eq("abc", "abd") && !ct_eq("abc", "ab"));
    }
}
