//! Memory tools and memory page queries.

use super::*;

pub(super) async fn execute_memory_tool(
    memory: &memory_bridge::MemoryBridge,
    project_key: &str,
    call: &providers::ToolCall,
) -> ToolResult {
    if call.name == "memory_search" {
        let query = call
            .input
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let limit = call
            .input
            .get("limit")
            .and_then(|v| v.as_u64())
            .unwrap_or(5) as usize;
        return match memory.search(project_key, query, limit).await {
            Ok(hits) if hits.is_empty() => ToolResult {
                tool_call_id: call.id.clone(),
                content: "no memory pages match".into(),
                is_error: false,
            },
            Ok(hits) => {
                let mut out = String::new();
                for h in hits {
                    out.push_str(&format!("### {} ({})\n{}\n\n", h.title, h.path, h.snippet));
                }
                ToolResult {
                    tool_call_id: call.id.clone(),
                    content: out,
                    is_error: false,
                }
            }
            Err(e) => ToolResult {
                tool_call_id: call.id.clone(),
                content: format!("memory error: {e}"),
                is_error: true,
            },
        };
    }
    let get_str = |key: &str| {
        call.input
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    match (get_str("path"), get_str("title"), get_str("body")) {
        (Some(path), Some(title), Some(body)) => {
            match memory.write_page(project_key, &path, &title, &body).await {
                Ok(()) => ToolResult {
                    tool_call_id: call.id.clone(),
                    content: format!("memory page written: {path}"),
                    is_error: false,
                },
                Err(e) => ToolResult {
                    tool_call_id: call.id.clone(),
                    content: format!("memory error: {e}"),
                    is_error: true,
                },
            }
        }
        _ => ToolResult {
            tool_call_id: call.id.clone(),
            content: "memory_write_page requires path, title and body".into(),
            is_error: true,
        },
    }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct MemoryPageHitDto {
    pub path: String,
    pub title: String,
    pub snippet: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct MemoryPageDetailDto {
    pub path: String,
    pub title: String,
    pub body: String,
}

pub(super) async fn search_memory_page_hits(
    memory: &memory_bridge::MemoryBridge,
    project_key: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<MemoryPageHitDto>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    memory
        .search(project_key, query, limit.clamp(1, 50))
        .await
        .map(|hits| {
            hits.into_iter()
                .map(|hit| MemoryPageHitDto {
                    path: hit.path,
                    title: hit.title,
                    snippet: hit.snippet,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

pub(super) async fn read_memory_page_detail(
    memory: &memory_bridge::MemoryBridge,
    project_key: &str,
    path: &str,
) -> Result<Option<MemoryPageDetailDto>, String> {
    let scope = memory
        .scope_for(project_key)
        .await
        .map_err(|e| e.to_string())?;
    memory
        .read_page(scope, path)
        .map(|page| {
            page.map(|page| MemoryPageDetailDto {
                path: path.to_string(),
                title: page.title,
                body: page.body,
            })
        })
        .map_err(|e| e.to_string())
}

pub async fn search_memory_pages(
    state: &DaemonState,
    project_root: String,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<MemoryPageHitDto>, String> {
    search_memory_page_hits(
        state.memory.as_ref(),
        &project_root,
        &query,
        limit.unwrap_or(20),
    )
    .await
}

pub async fn read_memory_page(
    state: &DaemonState,
    project_root: String,
    path: String,
) -> Result<Option<MemoryPageDetailDto>, String> {
    read_memory_page_detail(state.memory.as_ref(), &project_root, &path).await
}
