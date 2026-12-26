//! Knowledge Graph + Vector Search over Git-first Markdown (ADR-11):
//! Scans `.super-agent/memory/`, `.super-agent/constitution.md`, `.super-agent/handoffs/`,
//! and `specs/` to build an entity-relation graph with deterministic cosine vector similarity.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum KnowledgeNodeType {
    Adr,
    Spec,
    Gotcha,
    Policy,
    Handoff,
    Doc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeNode {
    pub id: String,
    pub title: String,
    pub node_type: KnowledgeNodeType,
    pub rel_path: String,
    pub summary: String,
    pub body: String,
    pub sha256: String,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeEdge {
    pub from: String,
    pub to: String,
    pub relation: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraph {
    pub nodes: Vec<KnowledgeNode>,
    pub edges: Vec<KnowledgeEdge>,
}

/// Build an entity-relation graph from Git-first Markdown files in `project_root`.
pub fn build_knowledge_graph(project_root: &Path) -> KnowledgeGraph {
    let mut nodes = Vec::new();

    // 1. Constitution
    let constitution = project_root.join(".super-agent/constitution.md");
    if constitution.is_file() {
        if let Some(n) = load_node(project_root, &constitution, KnowledgeNodeType::Policy) {
            nodes.push(n);
        }
    }

    // 2. Team Memory (.super-agent/memory/**/*.md)
    let mem_dir = project_root.join(".super-agent/memory");
    if mem_dir.is_dir() {
        let mut md_files = Vec::new();
        collect_markdown(&mem_dir, &mut md_files);
        for file in md_files {
            let rel_lower = file.to_string_lossy().to_ascii_lowercase();
            let ntype = if rel_lower.contains("decision") || rel_lower.contains("adr-") {
                KnowledgeNodeType::Adr
            } else if rel_lower.contains("gotcha") {
                KnowledgeNodeType::Gotcha
            } else {
                KnowledgeNodeType::Doc
            };
            if let Some(n) = load_node(project_root, &file, ntype) {
                nodes.push(n);
            }
        }
    }

    // 3. Handoffs (.super-agent/handoffs/*.md)
    let handoff_dir = project_root.join(".super-agent/handoffs");
    if handoff_dir.is_dir() {
        let mut md_files = Vec::new();
        collect_markdown(&handoff_dir, &mut md_files);
        for file in md_files {
            if let Some(n) = load_node(project_root, &file, KnowledgeNodeType::Handoff) {
                nodes.push(n);
            }
        }
    }

    // 4. SpecKit specs (specs/*/spec.md)
    let specs_dir = project_root.join("specs");
    if specs_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&specs_dir) {
            for entry in entries.flatten() {
                let spec_md = entry.path().join("spec.md");
                if spec_md.is_file() {
                    if let Some(n) = load_node(project_root, &spec_md, KnowledgeNodeType::Spec) {
                        nodes.push(n);
                    }
                }
            }
        }
    }

    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    let edges = infer_edges(&nodes);
    KnowledgeGraph { nodes, edges }
}

/// Hybrid vector (normalized character-trigram + token cosine) + lexical search over the graph.
pub fn search_graph(
    graph: &KnowledgeGraph,
    query: &str,
    node_type_filter: Option<KnowledgeNodeType>,
    min_score: f32,
) -> KnowledgeGraph {
    let q = query.trim();
    let q_vec = text_vector(q);
    let q_lower = q.to_ascii_lowercase();

    let mut matched_nodes: Vec<KnowledgeNode> = graph
        .nodes
        .iter()
        .filter(|n| node_type_filter.map(|t| t == n.node_type).unwrap_or(true))
        .filter_map(|n| {
            let mut cloned = n.clone();
            if q.is_empty() {
                cloned.score = 1.0;
                return Some(cloned);
            }
            let hay = format!("{} {} {}", n.title, n.rel_path, n.body);
            let vec_score = cosine_similarity(&q_vec, &text_vector(&hay));
            let lex_bonus = if hay.to_ascii_lowercase().contains(&q_lower) {
                0.25
            } else {
                0.0
            };
            let combined = (vec_score + lex_bonus).min(1.0);
            if combined >= min_score {
                cloned.score = (combined * 100.0).round() / 100.0;
                Some(cloned)
            } else {
                None
            }
        })
        .collect();

    matched_nodes.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });

    let kept_ids: BTreeSet<&str> = matched_nodes.iter().map(|n| n.id.as_str()).collect();
    let edges: Vec<KnowledgeEdge> = graph
        .edges
        .iter()
        .filter(|e| kept_ids.contains(e.from.as_str()) && kept_ids.contains(e.to.as_str()))
        .cloned()
        .collect();

    KnowledgeGraph {
        nodes: matched_nodes,
        edges,
    }
}

/// Promote a durable note into `.super-agent/memory/<category>/<slug>.md` (file-per-item).
pub fn promote_to_team_memory(
    project_root: &Path,
    category: &str,
    slug: &str,
    title: &str,
    body: &str,
) -> Result<String, String> {
    let safe_cat: String = category
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let safe_slug: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if safe_cat.is_empty() || safe_slug.is_empty() {
        return Err("category and slug must be non-empty".into());
    }
    let dir = project_root
        .join(".super-agent")
        .join("memory")
        .join(&safe_cat);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file_path = dir.join(format!("{safe_slug}.md"));
    let content = format!("# {}\n\n{}\n", title.trim(), body.trim());
    std::fs::write(&file_path, content).map_err(|e| e.to_string())?;
    Ok(format!(".super-agent/memory/{safe_cat}/{safe_slug}.md"))
}

fn load_node(root: &Path, path: &Path, node_type: KnowledgeNodeType) -> Option<KnowledgeNode> {
    let body = std::fs::read_to_string(path).ok()?;
    let rel_path = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let id = rel_path
        .trim_end_matches(".md")
        .replace(['/', '.'], "-")
        .trim_start_matches('-')
        .to_string();
    let title = body
        .lines()
        .find_map(|l| l.trim().strip_prefix("# ").map(ToString::to_string))
        .unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| id.clone())
        });
    let summary = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("---"))
        .unwrap_or("")
        .chars()
        .take(160)
        .collect();
    let sha256 = format!("{:x}", Sha256::digest(body.as_bytes()));

    Some(KnowledgeNode {
        id,
        title,
        node_type,
        rel_path,
        summary,
        body,
        sha256,
        score: 1.0,
    })
}

fn infer_edges(nodes: &[KnowledgeNode]) -> Vec<KnowledgeEdge> {
    let mut edges = Vec::new();
    let mut seen = BTreeSet::new();

    for src in nodes {
        let lower = src.body.to_ascii_lowercase();
        for dst in nodes {
            if src.id == dst.id {
                continue;
            }
            let stem = Path::new(&dst.rel_path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let parent_slug = Path::new(&dst.rel_path)
                .parent()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();

            let mentions = lower.contains(&dst.rel_path.to_ascii_lowercase())
                || (!stem.is_empty() && stem != "spec" && lower.contains(&stem))
                || (dst.node_type == KnowledgeNodeType::Spec
                    && !parent_slug.is_empty()
                    && lower.contains(&parent_slug));

            if mentions {
                let relation = match (src.node_type, dst.node_type) {
                    (KnowledgeNodeType::Adr, KnowledgeNodeType::Spec) => "GOVERNS",
                    (KnowledgeNodeType::Adr, KnowledgeNodeType::Policy) => "DERIVED_FROM",
                    (KnowledgeNodeType::Handoff, KnowledgeNodeType::Spec) => "HANDS_OFF",
                    (KnowledgeNodeType::Gotcha, _) => "AFFECTS",
                    _ => "RELATES_TO",
                };
                let key = (src.id.clone(), dst.id.clone(), relation.to_string());
                if seen.insert(key) {
                    edges.push(KnowledgeEdge {
                        from: src.id.clone(),
                        to: dst.id.clone(),
                        relation: relation.into(),
                    });
                }
            }
        }
    }
    edges
}

fn collect_markdown(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_markdown(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(p);
        }
    }
}

fn text_vector(text: &str) -> BTreeMap<String, f32> {
    let mut map = BTreeMap::new();
    let lower = text.to_ascii_lowercase();
    for token in lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .filter(|t| t.len() >= 2)
    {
        *map.entry(token.to_string()).or_insert(0.0) += 1.0;
    }
    map
}

fn cosine_similarity(a: &BTreeMap<String, f32>, b: &BTreeMap<String, f32>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut norm_a = 0.0_f32;
    let mut norm_b = 0.0_f32;
    for (k, va) in a {
        norm_a += va * va;
        if let Some(vb) = b.get(k) {
            dot += va * vb;
        }
    }
    for vb in b.values() {
        norm_b += vb * vb;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom == 0.0 {
        0.0
    } else {
        dot / denom
    }
}
