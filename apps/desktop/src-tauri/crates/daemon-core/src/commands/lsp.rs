//! LSP navigation tools.

use super::*;

pub(super) fn lsp_tool_error(call: &providers::ToolCall, message: impl Into<String>) -> ToolResult {
    ToolResult {
        tool_call_id: call.id.clone(),
        content: message.into(),
        is_error: true,
    }
}

pub(super) fn relative_or_full_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}

pub(super) fn format_lsp_locations(root: &Path, locations: &[::lsp::LspLocation]) -> String {
    locations
        .iter()
        .map(|loc| {
            format!(
                "{}:{}:{}",
                relative_or_full_path(root, &loc.path),
                loc.line,
                loc.character
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn symbol_kind_name(kind: u32) -> &'static str {
    match kind {
        1 => "file",
        2 => "module",
        3 => "namespace",
        4 => "package",
        5 => "class",
        6 => "method",
        7 => "property",
        8 => "field",
        9 => "constructor",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        15 => "string",
        16 => "number",
        17 => "boolean",
        18 => "array",
        19 => "object",
        20 => "key",
        21 => "null",
        22 => "enum-member",
        23 => "struct",
        24 => "event",
        25 => "operator",
        26 => "type-parameter",
        _ => "symbol",
    }
}

pub(super) fn format_lsp_symbols(symbols: &[::lsp::LspSymbol]) -> String {
    symbols
        .iter()
        .map(|sym| {
            let container = sym
                .container
                .as_deref()
                .map(|c| format!(" in {c}"))
                .unwrap_or_default();
            format!(
                "{}:{} {} {}{}",
                sym.line,
                sym.character,
                symbol_kind_name(sym.kind),
                sym.name,
                container
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) async fn execute_lsp_tool(
    manager: &::lsp::LspManager,
    project_root: &Path,
    call: &providers::ToolCall,
) -> ToolResult {
    let rel = call
        .input
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if rel.trim().is_empty() {
        return lsp_tool_error(call, format!("{} requires a file path", call.name));
    }
    let path = match executor::resolve_scoped(project_root, rel) {
        Ok(path) => path,
        Err(e) => return lsp_tool_error(call, format!("invalid path: {e}")),
    };
    let client = match manager.client_for_path(project_root, &path).await {
        Ok(client) => client,
        Err(e) => return lsp_tool_error(call, format!("lsp error: {e}")),
    };
    let line = call
        .input
        .get("line")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    let character = call
        .input
        .get("character")
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as u32;

    let result = match call.name.as_str() {
        "goto_definition" => {
            let Some(line) = line else {
                return lsp_tool_error(call, "goto_definition requires line");
            };
            client
                .goto_definition(&path, line, character)
                .await
                .map(|locations| format_lsp_locations(project_root, &locations))
        }
        "find_references" => {
            let Some(line) = line else {
                return lsp_tool_error(call, "find_references requires line");
            };
            let include_declaration = call
                .input
                .get("include_declaration")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            client
                .find_references(&path, line, character, include_declaration)
                .await
                .map(|locations| format_lsp_locations(project_root, &locations))
        }
        "document_symbols" => client
            .document_symbols(&path)
            .await
            .map(|symbols| format_lsp_symbols(&symbols)),
        other => return lsp_tool_error(call, format!("unknown lsp tool: {other}")),
    };

    match result {
        Ok(text) => ToolResult {
            tool_call_id: call.id.clone(),
            content: if text.is_empty() {
                "(no results)".into()
            } else {
                text
            },
            is_error: false,
        },
        Err(e) => lsp_tool_error(call, format!("lsp error: {e}")),
    }
}

pub async fn close_project_lsp(state: &DaemonState, project_root: String) -> Result<(), String> {
    state.lsp.shutdown_project(Path::new(&project_root)).await;
    Ok(())
}
