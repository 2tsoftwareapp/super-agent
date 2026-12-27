//! Workspace template overrides (`.aix/templates/`): which templates can be
//! overridden and the structure the app relies on in each of them.

use crate::steps::Step;
use crate::tasks::parse_tasks;

/// Directory, relative to the project root, that holds workspace overrides.
pub const OVERRIDE_DIR: &str = ".aix/templates";

/// Overridable artifact templates. Each is `<name>.md` under `templates/`.
pub const TEMPLATE_NAMES: [&str; 5] = [
    "constitution-template",
    "spec-template",
    "plan-template",
    "tasks-template",
    "checklist-template",
];

/// The artifact template a step fills in, if any.
pub fn template_for_step(step: Step) -> Option<&'static str> {
    match step {
        Step::Constitution => Some("constitution-template"),
        Step::Specify => Some("spec-template"),
        Step::Plan => Some("plan-template"),
        Step::Tasks => Some("tasks-template"),
        Step::Checklist => Some("checklist-template"),
        Step::Clarify | Step::Analyze | Step::Implement | Step::Converge => None,
    }
}

fn required_headings(name: &str) -> &'static [&'static str] {
    match name {
        "constitution-template" => &["Core Principles", "Governance"],
        "spec-template" => &[
            "User Scenarios & Testing",
            "Requirements",
            "Success Criteria",
        ],
        "plan-template" => &[
            "Summary",
            "Technical Context",
            "Constitution Check",
            "Project Structure",
        ],
        _ => &[],
    }
}

/// Lines outside fenced code blocks and HTML comments.
fn visible_lines(markdown: &str) -> impl Iterator<Item = &str> {
    let mut fenced = false;
    let mut in_comment = false;
    markdown.lines().map(str::trim).filter(move |line| {
        if in_comment {
            in_comment = !line.contains("-->");
            return false;
        }
        if line.starts_with("<!--") {
            in_comment = !line.contains("-->");
            return false;
        }
        if line.starts_with("```") {
            fenced = !fenced;
            return false;
        }
        !fenced
    })
}

/// Warnings for structure that gates and the artifact views depend on but
/// `content` omits. An empty list means the template is safe to use.
pub fn validate(name: &str, content: &str) -> Vec<String> {
    let headings: Vec<String> = visible_lines(content)
        .filter_map(|l| l.strip_prefix("## "))
        .map(|h| h.to_lowercase())
        .collect();
    let mut warnings: Vec<String> = required_headings(name)
        .iter()
        .filter(|required| {
            let required = required.to_lowercase();
            // Prefix match, so suffixes such as "*(mandatory)*" are fine.
            !headings.iter().any(|h| h.starts_with(&required))
        })
        .map(|required| format!("missing heading `## {required}`"))
        .collect();
    match name {
        "tasks-template" => {
            if !headings.iter().any(|h| h.starts_with("phase")) {
                warnings.push("missing a `## Phase …` heading".into());
            }
            if parse_tasks(content).map_or(true, |tasks| tasks.is_empty()) {
                warnings.push(
                    "no `- [ ] T001 …` task lines: the implement gate blocks an empty tasks.md"
                        .into(),
                );
            }
        }
        "checklist-template" if !visible_lines(content).any(|l| l.starts_with("- [ ]")) => {
            warnings
                .push("no `- [ ]` items: the implement gate has nothing to hold for review".into());
        }
        _ => {}
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templates::TemplateStore;
    use std::path::PathBuf;

    #[test]
    fn built_in_templates_pass_validation() {
        let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        for _ in 0..3 {
            root.pop();
        }
        let store = TemplateStore::load_verified(root.join("speckit-templates")).unwrap();
        for name in TEMPLATE_NAMES {
            let content = store.get(&format!("templates/{name}.md")).unwrap();
            assert_eq!(validate(name, content), Vec::<String>::new(), "{name}");
        }
    }

    #[test]
    fn omitted_headings_are_reported() {
        let custom = "# Spec\n## Requirements *(mandatory)*\n<!--\n## Success Criteria\n-->\n```\n## User Scenarios & Testing\n```\n";
        let warnings = validate("spec-template", custom);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("User Scenarios & Testing"));
        assert!(warnings[1].contains("Success Criteria"));
    }

    #[test]
    fn tasks_and_checklist_need_checkboxes() {
        assert_eq!(validate("tasks-template", "# Tasks\n- do it\n").len(), 2);
        assert_eq!(validate("checklist-template", "# QA\n- one\n").len(), 1);
    }
}
