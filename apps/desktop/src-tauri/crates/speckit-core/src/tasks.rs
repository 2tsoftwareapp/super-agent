//! `tasks.md` as a dependency graph, following the spec-kit task template:
//! phases run in order, user story phases are independent of each other, `[P]` tasks of a phase
//! may run together and any other task waits for the ones listed before it in its phase.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub phase: String,
    pub parallel: bool,
    pub done: bool,
    /// `US1`-style label.
    pub story: Option<String>,
    /// `FR-012`-style requirement ids mentioned on the task line.
    pub requirements: Vec<String>,
    /// Ids of the tasks that must be merged before this one starts.
    pub depends_on: Vec<String>,
}

pub fn parse_tasks(markdown: &str) -> Result<Vec<Task>, String> {
    // (phase title, is user story phase, tasks)
    let mut phases: Vec<(String, bool, Vec<Task>)> = Vec::new();
    let mut in_comment = false;
    let mut fenced = false;
    for line in markdown.lines() {
        let line = line.trim();
        if in_comment {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.starts_with("<!--") {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some(title) = line.strip_prefix("## ") {
            let story = title.to_ascii_lowercase().contains("user story");
            phases.push((title.trim().to_string(), story, Vec::new()));
            continue;
        }
        let Some(task) = parse_line(line) else {
            continue;
        };
        if phases.is_empty() {
            phases.push((String::new(), false, Vec::new()));
        }
        let last = phases.len() - 1;
        phases[last].2.push(task);
    }

    // Everything a phase must wait for. Story phases share the barrier that preceded them.
    let mut barrier: Vec<String> = Vec::new();
    let mut stories: Vec<String> = Vec::new();
    let mut out: Vec<Task> = Vec::new();
    for (title, is_story, tasks) in phases {
        if tasks.is_empty() {
            continue;
        }
        if !is_story && !stories.is_empty() {
            barrier = std::mem::take(&mut stories);
        }
        // Last sequential task of this phase, and the `[P]` tasks listed since.
        let mut sequential: Option<String> = None;
        let mut group: Vec<String> = Vec::new();
        for mut task in tasks {
            if out.iter().any(|t| t.id == task.id) {
                return Err(format!("duplicate task id {} in tasks.md", task.id));
            }
            let mut deps = if task.parallel || group.is_empty() {
                sequential
                    .clone()
                    .map_or_else(|| barrier.clone(), |s| vec![s])
            } else {
                group.clone()
            };
            // "depends on T001" on the line; only earlier tasks, so the graph stays acyclic.
            for id in std::mem::take(&mut task.depends_on) {
                if out.iter().any(|t| t.id == id) && !deps.contains(&id) {
                    deps.push(id);
                }
            }
            task.depends_on = deps;
            task.phase = title.clone();
            if task.parallel {
                group.push(task.id.clone());
            } else {
                sequential = Some(task.id.clone());
                group.clear();
            }
            out.push(task);
        }
        // The phase is over once its trailing `[P]` group, or else its last task, is done.
        let exit = if group.is_empty() {
            sequential.into_iter().collect()
        } else {
            group
        };
        if is_story {
            stories.extend(exit);
        } else {
            barrier = exit;
        }
    }
    Ok(out)
}

/// `- [ ] T012 [P] [US1] Description` — the template's task line.
fn parse_line(line: &str) -> Option<Task> {
    let rest = line.strip_prefix("- [")?;
    let done = match rest.chars().next()? {
        ' ' => false,
        'x' | 'X' => true,
        _ => return None,
    };
    let rest = rest.get(1..)?.strip_prefix(']')?.trim_start();
    let (id, mut rest) = rest.split_once(char::is_whitespace)?;
    if !is_task_id(id) {
        return None;
    }
    let mut parallel = false;
    let mut story = None;
    loop {
        rest = rest.trim_start();
        let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) else {
            break;
        };
        if tag == "P" {
            parallel = true;
        } else if tag.starts_with("US") {
            story = Some(tag.to_string());
        } else {
            break;
        }
        rest = after;
    }
    let title = rest.trim().to_string();
    let words: Vec<&str> = title
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut requirements: Vec<String> = Vec::new();
    for word in &words {
        if word
            .strip_prefix("FR-")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            && !requirements.iter().any(|r| r == word)
        {
            requirements.push(word.to_string());
        }
    }
    let lower = title.to_ascii_lowercase();
    let depends_on = lower
        .find("depends on")
        .map(|at| {
            title[at..]
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| is_task_id(w))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(Task {
        id: id.to_string(),
        title,
        phase: String::new(),
        parallel,
        done,
        story,
        requirements,
        depends_on,
    })
}

fn is_task_id(word: &str) -> bool {
    word.strip_prefix('T')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Tick the checkbox of every task in `ids`.
pub fn mark_done(markdown: &str, ids: &[String]) -> String {
    markdown
        .split_inclusive('\n')
        .map(|line| match parse_line(line.trim()) {
            Some(task) if ids.contains(&task.id) => line.replacen("- [ ]", "- [X]", 1),
            _ => line.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "\
# Tasks
## Phase 1: Setup
- [ ] T001 Create project
## Phase 2: Foundational
- [ ] T002 [P] Schema (FR-001)
- [ ] T003 [P] Config
## Phase 3: User Story 1 - Login
- [ ] T004 [P] [US1] Test login, FR-002
- [ ] T005 [US1] Service
## Phase 4: User Story 2 - Logout
- [ ] T006 [US2] Logout (depends on T005)
## Phase 5: Polish
- [x] T007 Docs
<!--
- [ ] T999 example inside a comment
-->
";

    #[test]
    fn builds_the_dependency_graph() {
        let tasks = parse_tasks(DOC).unwrap();
        let deps = |id: &str| {
            tasks
                .iter()
                .find(|t| t.id == id)
                .unwrap()
                .depends_on
                .clone()
        };
        assert_eq!(tasks.len(), 7);
        assert!(deps("T001").is_empty());
        assert_eq!(deps("T002"), ["T001"]);
        assert_eq!(deps("T003"), ["T001"]);
        assert_eq!(deps("T004"), ["T002", "T003"]);
        assert_eq!(deps("T005"), ["T004"]);
        assert_eq!(deps("T006"), ["T002", "T003", "T005"]);
        assert_eq!(deps("T007"), ["T005", "T006"]);
        assert_eq!(tasks[1].requirements, ["FR-001"]);
        assert_eq!(tasks[3].story.as_deref(), Some("US1"));
        assert!(tasks[6].done);
    }

    #[test]
    fn rejects_duplicate_ids() {
        assert!(parse_tasks("- [ ] T001 a\n- [ ] T001 b\n").is_err());
    }

    #[test]
    fn marks_only_the_given_tasks() {
        let marked = mark_done(DOC, &["T001".into()]);
        assert!(marked.contains("- [X] T001"));
        assert!(marked.contains("- [ ] T002"));
    }
}
