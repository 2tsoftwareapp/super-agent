//! skill-registry: loads, validates, and merges Super Agent skills in priority order:
//! Built-in 6 Core Skills -> Repo `.super-agent/skills/<id>/SKILL.md` -> User overrides.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SkillError {
    #[error("missing YAML frontmatter delimiters (`---`)")]
    MissingFrontmatter,
    #[error("invalid skill frontmatter: {0}")]
    InvalidYaml(#[from] serde_yaml::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionProfile {
    ReadOnly,
    ScopedWrite,
    Standard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkillSource {
    BuiltIn,
    Repo,
    UserOverride,
}

#[derive(Debug, Clone, Deserialize)]
struct SkillFrontmatter {
    id: String,
    #[serde(default = "default_version")]
    version: u32,
    name: String,
    #[serde(default)]
    description: String,
    permission_profile: PermissionProfile,
    #[serde(default)]
    allowed_write_globs: Vec<String>,
    #[serde(default)]
    required_capabilities: Vec<String>,
}

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDef {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub description: String,
    pub permission_profile: PermissionProfile,
    pub allowed_write_globs: Vec<String>,
    pub required_capabilities: Vec<String>,
    pub instructions: String,
    pub source: SkillSource,
}

const BUILTIN_SKILLS: [&str; 6] = [
    include_str!("../skills/spec-author.md"),
    include_str!("../skills/codebase-navigator.md"),
    include_str!("../skills/task-implementer.md"),
    include_str!("../skills/bug-investigator.md"),
    include_str!("../skills/team-reviewer.md"),
    include_str!("../skills/team-handoff.md"),
];

pub fn parse_skill_markdown(raw: &str, source: SkillSource) -> Result<SkillDef, SkillError> {
    let trimmed = raw.trim_start();
    let rest = trimmed
        .strip_prefix("---")
        .ok_or(SkillError::MissingFrontmatter)?;
    let end = rest.find("\n---").ok_or(SkillError::MissingFrontmatter)?;
    let yaml_block = &rest[..end];
    let body = rest[end + 4..].trim().to_string();
    let fm: SkillFrontmatter = serde_yaml::from_str(yaml_block)?;

    Ok(SkillDef {
        id: fm.id,
        version: fm.version,
        name: fm.name,
        description: fm.description,
        permission_profile: fm.permission_profile,
        allowed_write_globs: fm.allowed_write_globs,
        required_capabilities: fm.required_capabilities,
        instructions: body,
        source,
    })
}

#[derive(Debug, Clone, Default)]
pub struct SkillRegistry {
    skills: BTreeMap<String, SkillDef>,
}

impl SkillRegistry {
    pub fn load(project_root: Option<&Path>, user_skills_dir: Option<&Path>) -> Self {
        let mut skills = BTreeMap::new();

        for raw in BUILTIN_SKILLS {
            if let Ok(skill) = parse_skill_markdown(raw, SkillSource::BuiltIn) {
                skills.insert(skill.id.clone(), skill);
            }
        }

        if let Some(root) = project_root {
            load_dir(
                &root.join(".super-agent").join("skills"),
                SkillSource::Repo,
                &mut skills,
            );
        }

        if let Some(user_dir) = user_skills_dir {
            load_dir(user_dir, SkillSource::UserOverride, &mut skills);
        }

        Self { skills }
    }

    pub fn list(&self) -> Vec<SkillDef> {
        self.skills.values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<&SkillDef> {
        self.skills.get(id)
    }
}

fn load_dir(dir: &Path, source: SkillSource, out: &mut BTreeMap<String, SkillDef>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let candidate = if path.is_dir() {
            path.join("SKILL.md")
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            path
        } else {
            continue;
        };
        if let Ok(raw) = std::fs::read_to_string(&candidate) {
            if let Ok(skill) = parse_skill_markdown(&raw, source) {
                out.insert(skill.id.clone(), skill);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn loads_all_six_builtin_core_skills_with_locked_permission_profiles() {
        let reg = SkillRegistry::load(None, None);
        assert_eq!(reg.list().len(), 6);
        assert_eq!(
            reg.get("codebase-navigator").unwrap().permission_profile,
            PermissionProfile::ReadOnly
        );
        assert_eq!(
            reg.get("team-reviewer").unwrap().permission_profile,
            PermissionProfile::ReadOnly
        );
        assert_eq!(
            reg.get("spec-author").unwrap().permission_profile,
            PermissionProfile::ScopedWrite
        );
        assert!(!reg
            .get("spec-author")
            .unwrap()
            .allowed_write_globs
            .is_empty());
        assert_eq!(
            reg.get("team-handoff").unwrap().permission_profile,
            PermissionProfile::ScopedWrite
        );
        assert!(!reg
            .get("team-handoff")
            .unwrap()
            .allowed_write_globs
            .is_empty());
        assert_eq!(
            reg.get("task-implementer").unwrap().permission_profile,
            PermissionProfile::Standard
        );
        assert_eq!(
            reg.get("bug-investigator").unwrap().permission_profile,
            PermissionProfile::Standard
        );
    }

    #[test]
    fn precedence_is_builtin_then_repo_then_user_and_corrupt_files_are_skipped() {
        let repo = tempdir().unwrap();
        let user = tempdir().unwrap();

        let repo_override = repo.path().join(".super-agent/skills/team-reviewer");
        fs::create_dir_all(&repo_override).unwrap();
        fs::write(
            repo_override.join("SKILL.md"),
            "---\nid: team-reviewer\nname: Repo Reviewer\npermission_profile: read-only\n---\nRepo rules\n",
        )
        .unwrap();

        let corrupt_dir = repo.path().join(".super-agent/skills/corrupt");
        fs::create_dir_all(&corrupt_dir).unwrap();
        fs::write(corrupt_dir.join("SKILL.md"), "not valid frontmatter").unwrap();

        let user_override = user.path().join("team-reviewer");
        fs::create_dir_all(&user_override).unwrap();
        fs::write(
            user_override.join("SKILL.md"),
            "---\nid: team-reviewer\nname: User Reviewer\npermission_profile: read-only\n---\nUser rules\n",
        )
        .unwrap();

        let reg_repo_only = SkillRegistry::load(Some(repo.path()), None);
        assert_eq!(reg_repo_only.list().len(), 6);
        assert_eq!(
            reg_repo_only.get("team-reviewer").unwrap().source,
            SkillSource::Repo
        );
        assert_eq!(
            reg_repo_only.get("team-reviewer").unwrap().name,
            "Repo Reviewer"
        );

        let reg_with_user = SkillRegistry::load(Some(repo.path()), Some(user.path()));
        assert_eq!(
            reg_with_user.get("team-reviewer").unwrap().source,
            SkillSource::UserOverride
        );
        assert_eq!(
            reg_with_user.get("team-reviewer").unwrap().name,
            "User Reviewer"
        );
    }

    #[test]
    fn repo_skill_overrides_builtin_and_adds_custom() {
        let dir = tempdir().unwrap();
        let custom_dir = dir.path().join(".super-agent/skills/db-migration");
        fs::create_dir_all(&custom_dir).unwrap();
        fs::write(
            custom_dir.join("SKILL.md"),
            "---\nid: db-migration\nname: DB Migration\npermission_profile: scoped-write\nallowed_write_globs: [\"migrations/**\"]\n---\n# DB Migration\nAlways write reversible SQL.\n",
        )
        .unwrap();

        let reg = SkillRegistry::load(Some(dir.path()), None);
        assert_eq!(reg.list().len(), 7);
        let custom = reg.get("db-migration").unwrap();
        assert_eq!(custom.source, SkillSource::Repo);
        assert_eq!(custom.allowed_write_globs, vec!["migrations/**"]);
    }
}
