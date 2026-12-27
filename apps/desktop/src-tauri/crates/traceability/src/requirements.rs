//! Requirement extraction from a spec-kit `spec.md`.

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Functional,
    Success,
    Story,
    Scenario,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Requirement {
    /// `FR-012`, `SC-001`, `US2` or `US2-AS1`.
    pub id: String,
    pub kind: Kind,
    pub text: String,
    /// 1-based line in `spec.md`.
    pub line: usize,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("static pattern"))
}

pub fn parse_requirements(spec: &str) -> Vec<Requirement> {
    static ITEM: OnceLock<Regex> = OnceLock::new();
    static STORY: OnceLock<Regex> = OnceLock::new();
    static SCENARIO: OnceLock<Regex> = OnceLock::new();
    let item = re(
        &ITEM,
        r"^\s*[-*]\s*\*{0,2}((?:FR|SC)-\d+)\*{0,2}\s*:\s*(.+)$",
    );
    let story = re(&STORY, r"^###\s+User Story\s+(\d+)\s*[-–—:]?\s*(.*)$");
    let scenario = re(&SCENARIO, r"^\s*(\d+)\.\s+(.*\*\*Given\*\*.*)$");

    let mut out: Vec<Requirement> = Vec::new();
    let mut current_story: Option<String> = None;
    let mut in_comment = false;
    for (index, line) in spec.lines().enumerate() {
        // The templates keep example requirements inside HTML comments.
        if in_comment || line.trim_start().starts_with("<!--") {
            in_comment = !line.contains("-->");
            continue;
        }
        let mut push = |id: String, kind: Kind, text: &str| {
            if !out.iter().any(|r| r.id == id) {
                out.push(Requirement {
                    id,
                    kind,
                    text: text.replace("**", "").trim().to_string(),
                    line: index + 1,
                });
            }
        };
        if let Some(c) = story.captures(line) {
            let id = format!("US{}", &c[1]);
            push(id.clone(), Kind::Story, &c[2]);
            current_story = Some(id);
        } else if line.starts_with("## ") {
            current_story = None;
        } else if let Some(c) = item.captures(line) {
            let kind = if c[1].starts_with("FR") {
                Kind::Functional
            } else {
                Kind::Success
            };
            push(c[1].to_string(), kind, &c[2]);
        } else if let (Some(story), Some(c)) = (&current_story, scenario.captures(line)) {
            push(format!("{story}-AS{}", &c[1]), Kind::Scenario, &c[2]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_template_shapes_and_skips_comments() {
        let spec = "\
### User Story 1 - Sign up (Priority: P1)
1. **Given** a visitor, **When** they submit, **Then** an account exists
## Requirements
<!--
- **FR-009**: commented example
-->
- **FR-001**: System MUST create accounts
## Success Criteria
- **SC-001**: Sign up takes under 2 minutes
";
        let ids: Vec<_> = parse_requirements(spec)
            .into_iter()
            .map(|r| (r.id, r.line))
            .collect();
        assert_eq!(
            ids,
            [
                ("US1".to_string(), 1),
                ("US1-AS1".to_string(), 2),
                ("FR-001".to_string(), 7),
                ("SC-001".to_string(), 9)
            ]
        );
    }
}
