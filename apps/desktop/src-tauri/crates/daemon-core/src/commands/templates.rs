//! Template manager: built-in artifact templates and their workspace overrides.

use super::pipeline::{template_root, ARTIFACT_CONTEXT_BUDGET};
use super::*;
use speckit_core::overrides::{template_for_step, validate, OVERRIDE_DIR, TEMPLATE_NAMES};

#[derive(Debug, Serialize)]
pub struct TemplateInfo {
    pub name: String,
    pub builtin: String,
    /// Workspace override, if the project has one.
    pub custom: Option<String>,
    /// Why the override cannot be used (unreadable, too large, outside the project).
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

/// Path of an override. Symlinks that leave the project are refused, because
/// the content is sent to the model.
fn override_path(project_root: &str, name: &str) -> Result<PathBuf, String> {
    if !TEMPLATE_NAMES.contains(&name) {
        return Err(format!("unknown template: {name}"));
    }
    let root = Path::new(project_root);
    if !root.is_dir() {
        return Err(format!("project not found: {project_root}"));
    }
    executor::resolve_scoped(root, &format!("{OVERRIDE_DIR}/{name}.md")).map_err(|e| e.to_string())
}

fn check_size(content: &str) -> Result<(), String> {
    if content.len() > ARTIFACT_CONTEXT_BUDGET {
        return Err(format!(
            "template is larger than {ARTIFACT_CONTEXT_BUDGET} bytes"
        ));
    }
    Ok(())
}

fn read_override(project_root: &str, name: &str) -> Result<Option<String>, String> {
    let path = override_path(project_root, name)?;
    match std::fs::read_to_string(&path) {
        Ok(content) => check_size(&content).map(|()| Some(content)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn list_templates(project_root: String) -> Result<Vec<TemplateInfo>, String> {
    list_from(&template_root(), &project_root)
}

fn list_from(content_root: &Path, project_root: &str) -> Result<Vec<TemplateInfo>, String> {
    let store = TemplateStore::load_verified(content_root).map_err(|e| e.to_string())?;
    TEMPLATE_NAMES
        .iter()
        .map(|&name| {
            let builtin = store
                .get(&format!("templates/{name}.md"))
                .map_err(|e| e.to_string())?
                .to_string();
            let (custom, error) = match read_override(project_root, name) {
                Ok(custom) => (custom, None),
                Err(e) => (None, Some(e)),
            };
            let warnings = custom
                .as_deref()
                .map(|content| validate(name, content))
                .unwrap_or_default();
            Ok(TemplateInfo {
                name: name.to_string(),
                builtin,
                custom,
                error,
                warnings,
            })
        })
        .collect()
}

pub fn save_template(project_root: String, name: String, content: String) -> Result<(), String> {
    check_size(&content)?;
    let path = override_path(&project_root, &name)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())
}

/// Go back to the built-in template. The override is kept as `<name>.md.bak`
/// so a one-click reset never loses work.
pub fn reset_template(project_root: String, name: String) -> Result<(), String> {
    let path = override_path(&project_root, &name)?;
    match std::fs::rename(&path, path.with_extension("md.bak")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// System prompt section that makes a step follow the workspace override.
/// Empty when the step has no artifact template or the project keeps the default.
/// An unusable override is an error: silently using the built-in would hide it.
pub(super) fn override_prompt(project_root: &str, step: Step) -> Result<String, String> {
    let Some(name) = template_for_step(step) else {
        return Ok(String::new());
    };
    Ok(match read_override(project_root, name)? {
        Some(content) => format!(
            "\n\nWORKSPACE TEMPLATE OVERRIDE: this project replaces `{name}`. Use the text between \
             the markers as its TEMPLATE_CONTENT. Do not run the template resolver for it and do \
             not use the core template.\n<<<{name}\n{content}\n{name}>>>"
        ),
        None => String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bundled templates, located from the crate so the tests do not depend
    /// on where cargo puts the test binary.
    fn list(root: &str) -> Vec<TemplateInfo> {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../speckit-templates");
        list_from(&content, root).unwrap()
    }

    #[test]
    fn override_lifecycle_leaves_built_ins_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_string_lossy().into_owned();
        let builtin_before = list(&root);
        assert!(builtin_before.iter().all(|t| t.custom.is_none()));
        assert_eq!(override_prompt(&root, Step::Specify).unwrap(), "");

        save_template(root.clone(), "spec-template".into(), "# Our RFC\n".into()).unwrap();
        assert!(tmp.path().join(".aix/templates/spec-template.md").is_file());
        let spec = &list(&root)[1];
        assert_eq!(spec.custom.as_deref(), Some("# Our RFC\n"));
        assert_eq!(spec.warnings.len(), 3);
        assert_eq!(spec.builtin, builtin_before[1].builtin);
        assert!(override_prompt(&root, Step::Specify)
            .unwrap()
            .contains("# Our RFC"));
        assert_eq!(override_prompt(&root, Step::Plan).unwrap(), "");

        reset_template(root.clone(), "spec-template".into()).unwrap();
        reset_template(root.clone(), "spec-template".into()).unwrap();
        assert!(list(&root)[1].custom.is_none());
        assert!(tmp
            .path()
            .join(".aix/templates/spec-template.md.bak")
            .is_file());
    }

    #[test]
    fn unknown_names_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_string_lossy().into_owned();
        assert!(save_template(root, "../../evil".into(), "x".into()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_out_of_the_project_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("spec-template.md"), "secret").unwrap();
        std::fs::create_dir(tmp.path().join(".aix")).unwrap();
        std::os::unix::fs::symlink(outside.path(), tmp.path().join(".aix/templates")).unwrap();
        let root = tmp.path().to_string_lossy().into_owned();
        assert!(override_prompt(&root, Step::Specify).is_err());
        assert!(list(&root)[1].error.is_some());
    }
}
