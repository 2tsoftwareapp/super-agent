use super::{native_permission_mode, session_meta};
use crate::policy::Policy;
use executor::ApprovalMode::{Ask, AutoEdit, FullAuto};

#[test]
fn only_claude_with_restrictions_gets_session_options() {
    let mut policy = Policy::default();
    assert_eq!(session_meta("claude-code", &policy), None);
    policy.deny_commands.push("npm publish".into());
    assert_eq!(session_meta("opencode", &policy), None);
    assert_eq!(
        session_meta("claude-code", &policy),
        Some(serde_json::json!({
            "claudeCode": { "options": { "disallowedTools": ["Bash(npm publish:*)"] } }
        }))
    );
}

#[test]
fn maps_known_agents_and_leaves_others_alone() {
    assert_eq!(native_permission_mode("claude-code", Ask), Some("default"));
    assert_eq!(
        native_permission_mode("claude-code", AutoEdit),
        Some("acceptEdits")
    );
    assert_eq!(
        native_permission_mode("claude-code", FullAuto),
        Some("bypassPermissions")
    );
    assert_eq!(
        native_permission_mode("agy", AutoEdit),
        Some("accept-edits")
    );
    assert_eq!(native_permission_mode("opencode", Ask), None);
}
