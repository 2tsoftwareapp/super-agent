//! Traceability between spec requirements and the code and tests that satisfy
//! them.
//!
//! A link comes from a tag in a comment or a test name (`FR-012`,
//! `test_fr012_*`), or from a suggestion the user confirmed. The accepted state
//! of each link is a hash of the linked declaration, kept in
//! `specs/<feature>/trace.json` so it is reviewed and versioned with the code.
//! A declaration that no longer matches its hash has drifted.

mod requirements;
mod source;
mod suggest;

pub use requirements::{parse_requirements, Kind, Requirement};

use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use source::SourceFile;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

const MAX_FILE_BYTES: u64 = 1_000_000;
const SNIPPET_LINES: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkSource {
    Tag,
    Confirmed,
}

/// One accepted link, as stored in `trace.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Accepted {
    requirement: String,
    file: String,
    /// Empty when the tag covers the whole file.
    symbol: String,
    hash: String,
    source: LinkSource,
    test: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TraceFile {
    #[serde(default)]
    links: Vec<Accepted>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Link {
    pub file: String,
    pub symbol: String,
    /// 1-based; 0 when the declaration is gone.
    pub line: usize,
    pub test: bool,
    pub source: LinkSource,
    pub drifted: bool,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub file: String,
    pub symbol: String,
    pub line: usize,
    pub test: bool,
    pub score: f32,
    pub snippet: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Missing,
    Implemented,
    Tested,
    Drifted,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Missing => "Missing",
            Status::Implemented => "Implemented",
            Status::Tested => "Tested",
            Status::Drifted => "Needs re-check",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub requirement: Requirement,
    pub status: Status,
    pub has_test: bool,
    pub links: Vec<Link>,
    pub suggestions: Vec<Suggestion>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Matrix {
    pub feature: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Propose links for requirements that lack code or a test.
    pub suggest: bool,
    /// Store the hash of links seen for the first time in `trace.json`.
    pub record_new: bool,
}

/// Feature directories under `specs/` that have a `spec.md`, sorted.
fn features(root: &Path, only: Option<&str>) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(root.join("specs")) {
        for entry in entries.flatten() {
            let slug = entry.file_name().to_string_lossy().into_owned();
            let dir = entry.path();
            if dir.join("spec.md").is_file() && only.is_none_or(|o| o == slug) {
                out.push((slug, dir));
            }
        }
    }
    out.sort();
    if let (Some(slug), true) = (only, out.is_empty()) {
        return Err(format!("no spec.md for feature `{slug}`"));
    }
    Ok(out)
}

fn scan_sources(root: &Path) -> Vec<SourceFile> {
    let walker = ignore::WalkBuilder::new(root)
        .require_git(false)
        .filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some(".git" | "node_modules" | "target" | "specs" | "vendor" | "dist")
            )
        })
        .build();
    let mut files: Vec<SourceFile> = walker
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            if !source::is_source(&rel) || path.metadata().ok()?.len() > MAX_FILE_BYTES {
                return None;
            }
            source::parse(&rel, &fs::read_to_string(path).ok()?)
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// A requirement mentioned in code. `feature` is the `003` of `003:FR-001`.
struct Tag {
    feature: Option<String>,
    id: String,
}

/// `FR-012` → `FR-12`, so that `fr12`, `FR-012` and `FR_012` all match.
fn normalise(id: &str) -> String {
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    let number = NUMBER.get_or_init(|| Regex::new(r"0*(\d+)").expect("static pattern"));
    number
        .replace_all(&id.to_ascii_uppercase(), "$1")
        .into_owned()
}

fn tags(text: &str) -> Vec<Tag> {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\b(\d{3})(?:-[a-z0-9-]+)?[:/])?(?:\b|_)(?:(fr|sc)[-_]?(\d+)|(us)(\d+)(?:[-_]as(\d+))?)",
        )
        .expect("static pattern")
    });
    tag.captures_iter(text)
        .filter(|c| {
            // `fr1abc` is a word, not a tag.
            let end = c.get(0).map_or(0, |m| m.end());
            !text[end..].starts_with(|ch: char| ch.is_ascii_alphanumeric())
        })
        .map(|c| {
            let id = match c.get(2) {
                Some(kind) => format!("{}-{}", kind.as_str(), &c[3]),
                None => match c.get(6) {
                    Some(scenario) => format!("US{}-AS{}", &c[5], scenario.as_str()),
                    None => format!("US{}", &c[5]),
                },
            };
            Tag {
                feature: c.get(1).map(|m| m.as_str().to_string()),
                id: normalise(&id),
            }
        })
        .collect()
}

/// Every tagged `(file, symbol)` with the requirement it names.
fn tagged(files: &[SourceFile]) -> Vec<(Tag, &SourceFile, String)> {
    let mut out = Vec::new();
    for file in files {
        for s in &file.symbols {
            for tag in tags(&s.name) {
                out.push((tag, file, s.name.clone()));
            }
        }
        for (i, comment) in file.comments.iter().enumerate() {
            for tag in tags(comment) {
                let symbol = file
                    .symbol_for_line(i)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                out.push((tag, file, symbol));
            }
        }
    }
    out
}

struct Target {
    hash: String,
    line: usize,
    test: bool,
    snippet: String,
}

/// Current state of `symbol` in `file`. Declarations sharing a name are hashed
/// together, so a change to any of them shows.
fn target(file: &SourceFile, symbol: &str) -> Option<Target> {
    let found: Vec<_> = file.symbols.iter().filter(|s| s.name == symbol).collect();
    let (ranges, line, test): (Vec<(usize, usize)>, usize, bool) = if symbol.is_empty() {
        let end = file.lines.len().checked_sub(1)?;
        (vec![(0, end)], 1, file.is_test_file())
    } else {
        let first = found.first()?;
        (
            found.iter().map(|s| (s.start, s.end)).collect(),
            first.start + 1,
            found.iter().any(|s| s.is_test),
        )
    };
    let mut hasher = Sha256::new();
    for &(start, end) in &ranges {
        for text in &file.lines[start..=end] {
            // Indentation and blank lines do not change behaviour enough to
            // ask for a new review.
            let text = text.trim();
            if !text.is_empty() {
                hasher.update(text.as_bytes());
                hasher.update(b"\n");
            }
        }
    }
    let hash = hasher
        .finalize()
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect();
    let (start, end) = ranges[0];
    let snippet = file.lines[start..=end.min(start + SNIPPET_LINES - 1)].join("\n");
    Some(Target {
        hash,
        line,
        test,
        snippet,
    })
}

/// Every change to a `trace.json` is a read-modify-write, and the app asks for
/// the matrix concurrently with the user's decisions.
fn lock_traces() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    // A panic cannot leave a half-written file: saving is a rename.
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn load_trace(dir: &Path) -> Result<TraceFile, String> {
    let path = dir.join("trace.json");
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(TraceFile::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn save_trace(dir: &Path, trace: &mut TraceFile) -> Result<(), String> {
    trace.links.sort_by(|a, b| {
        (&a.requirement, &a.file, &a.symbol).cmp(&(&b.requirement, &b.file, &b.symbol))
    });
    let text = serde_json::to_string_pretty(trace).map_err(|e| e.to_string())? + "\n";
    let tmp = dir.join(".trace.json.tmp");
    fs::write(&tmp, text)
        .and_then(|_| fs::rename(&tmp, dir.join("trace.json")))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// Links that exist now or were accepted before, keyed by (requirement, file, symbol).
type Links = BTreeMap<(String, String, String), Link>;

fn links_for(
    slug: &str,
    requirements: &[Requirement],
    trace: &TraceFile,
    files: &[SourceFile],
    tagged: &[(Tag, &SourceFile, String)],
) -> (Links, Vec<Accepted>) {
    let by_path: BTreeMap<&str, &SourceFile> = files.iter().map(|f| (f.path.as_str(), f)).collect();
    let by_id: BTreeMap<String, &str> = requirements
        .iter()
        .map(|r| (normalise(&r.id), r.id.as_str()))
        .collect();
    let number = slug.split('-').next().unwrap_or(slug);
    let mut links = Links::new();
    let mut new = Vec::new();

    for accepted in &trace.links {
        let now = by_path
            .get(accepted.file.as_str())
            .and_then(|f| target(f, &accepted.symbol));
        let drifted = now.as_ref().is_none_or(|t| t.hash != accepted.hash);
        links.insert(
            (
                accepted.requirement.clone(),
                accepted.file.clone(),
                accepted.symbol.clone(),
            ),
            Link {
                file: accepted.file.clone(),
                symbol: accepted.symbol.clone(),
                line: now.as_ref().map_or(0, |t| t.line),
                test: now.as_ref().map_or(accepted.test, |t| t.test),
                source: accepted.source,
                drifted,
                snippet: now.map(|t| t.snippet).unwrap_or_default(),
            },
        );
    }

    for (tag, file, symbol) in tagged {
        if tag.feature.as_deref().is_some_and(|f| f != number) {
            continue;
        }
        let Some(id) = by_id.get(&tag.id) else {
            continue;
        };
        let key = (id.to_string(), file.path.clone(), symbol.clone());
        if links.contains_key(&key) {
            continue;
        }
        let Some(t) = target(file, symbol) else {
            continue;
        };
        new.push(Accepted {
            requirement: key.0.clone(),
            file: key.1.clone(),
            symbol: key.2.clone(),
            hash: t.hash,
            source: LinkSource::Tag,
            test: t.test,
        });
        links.insert(
            key,
            Link {
                file: file.path.clone(),
                symbol: symbol.clone(),
                line: t.line,
                test: t.test,
                source: LinkSource::Tag,
                drifted: false,
                snippet: t.snippet,
            },
        );
    }
    (links, new)
}

/// Build the matrix of every feature, or of `feature` only.
pub fn build(root: &Path, feature: Option<&str>, options: Options) -> Result<Vec<Matrix>, String> {
    let features = features(root, feature)?;
    if features.is_empty() {
        return Ok(Vec::new());
    }
    let files = scan_sources(root);
    let tagged = tagged(&files);
    let ranker = options.suggest.then(|| suggest::Ranker::new(&files));

    let mut out = Vec::new();
    for (slug, dir) in features {
        let spec = fs::read_to_string(dir.join("spec.md"))
            .map_err(|e| format!("{}: {e}", dir.join("spec.md").display()))?;
        let requirements = parse_requirements(&spec);
        let links = {
            let _guard = lock_traces();
            let mut trace = load_trace(&dir)?;
            let (links, new) = links_for(&slug, &requirements, &trace, &files, &tagged);
            if options.record_new && !new.is_empty() {
                trace.links.extend(new);
                save_trace(&dir, &mut trace)?;
            }
            links
        };

        let rows = requirements
            .into_iter()
            .map(|requirement| {
                let links: Vec<Link> = links
                    .iter()
                    .filter(|((id, _, _), _)| *id == requirement.id)
                    .map(|(_, link)| link.clone())
                    .collect();
                let has_test = links.iter().any(|l| l.test && l.line > 0);
                let has_code = links.iter().any(|l| !l.test && l.line > 0);
                let status = if links.iter().any(|l| l.drifted) {
                    Status::Drifted
                } else if has_test {
                    Status::Tested
                } else if has_code {
                    Status::Implemented
                } else {
                    Status::Missing
                };
                let mut suggestions = Vec::new();
                if let Some(ranker) = &ranker {
                    for (tests, wanted) in [(false, !has_code), (true, !has_test)] {
                        if !wanted {
                            continue;
                        }
                        for (c, score) in ranker.rank(&requirement.text, tests, 3) {
                            let Some(t) = target(c.file, c.symbol) else {
                                continue;
                            };
                            suggestions.push(Suggestion {
                                file: c.file.path.clone(),
                                symbol: c.symbol.to_string(),
                                line: c.line + 1,
                                test: tests,
                                score,
                                snippet: t.snippet,
                            });
                        }
                    }
                }
                Row {
                    requirement,
                    status,
                    has_test,
                    links,
                    suggestions,
                }
            })
            .collect();
        out.push(Matrix {
            feature: slug,
            rows,
        });
    }
    Ok(out)
}

/// Where to ask a language server who uses a linked declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceQuery {
    pub requirement: String,
    pub file: String,
    /// 1-based, of the declaration's name.
    pub line: usize,
    /// 1-based, in UTF-16 units as language servers count.
    pub column: usize,
}

/// A use of linked code, found by a language server.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub requirement: String,
    /// Absolute, or relative to the project root.
    pub file: PathBuf,
    /// 1-based.
    pub line: usize,
}

/// One query per linked piece of code, at most `limit`. Requirements without a
/// test come first, since callers are where a missing test link is found.
pub fn reference_queries(matrix: &Matrix, limit: usize) -> Vec<ReferenceQuery> {
    let mut rows: Vec<&Row> = matrix.rows.iter().collect();
    rows.sort_by_key(|r| r.has_test);
    rows.iter()
        .flat_map(|row| {
            row.links
                .iter()
                .filter(|l| !l.test && l.line > 0 && !l.symbol.is_empty())
                .filter_map(|link| {
                    let declaration = link.snippet.lines().next()?;
                    let name = Regex::new(&format!(r"\b{}\b", regex::escape(&link.symbol))).ok()?;
                    let start = name.find(declaration)?.start();
                    Some(ReferenceQuery {
                        requirement: row.requirement.id.clone(),
                        file: link.file.clone(),
                        line: link.line,
                        column: declaration[..start].encode_utf16().count() + 1,
                    })
                })
        })
        .take(limit)
        .collect()
}

/// Suggest the declarations that use linked code, ahead of the text matches.
pub fn add_reference_suggestions(root: &Path, matrix: &mut Matrix, references: &[Reference]) {
    const PER_KIND: usize = 3;
    let Ok(root) = root.canonicalize() else {
        return;
    };
    let mut files: BTreeMap<PathBuf, Option<SourceFile>> = BTreeMap::new();
    let mut found: BTreeMap<&str, Vec<Suggestion>> = BTreeMap::new();
    for reference in references {
        // Servers also report uses inside dependencies.
        let Ok(path) = root.join(&reference.file).canonicalize() else {
            continue;
        };
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let file = files.entry(path.clone()).or_insert_with(|| {
            let small = path.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES);
            let text = small.then(|| fs::read_to_string(&path).ok()).flatten()?;
            source::parse(&relative, &text)
        });
        let Some(file) = file else {
            continue;
        };
        let Some(symbol) = reference
            .line
            .checked_sub(1)
            .and_then(|i| file.symbol_for_line(i))
        else {
            continue;
        };
        let Some(t) = target(file, &symbol.name) else {
            continue;
        };
        let list = found.entry(&reference.requirement).or_default();
        if list
            .iter()
            .any(|s| s.file == file.path && s.symbol == symbol.name)
        {
            continue;
        }
        list.push(Suggestion {
            file: file.path.clone(),
            symbol: symbol.name.clone(),
            line: t.line,
            test: t.test,
            score: 1.0,
            snippet: t.snippet,
        });
    }

    for row in &mut matrix.rows {
        let Some(mut callers) = found.remove(row.requirement.id.as_str()) else {
            continue;
        };
        callers.retain(|s| {
            !row.links
                .iter()
                .any(|l| l.file == s.file && l.symbol == s.symbol)
        });
        row.suggestions.retain(|old| {
            !callers
                .iter()
                .any(|s| s.file == old.file && s.symbol == old.symbol)
        });
        callers.append(&mut row.suggestions);
        let mut kept = [0; 2];
        callers.retain(|s| {
            kept[usize::from(s.test)] += 1;
            kept[usize::from(s.test)] <= PER_KIND
        });
        row.suggestions = callers;
    }
}

fn feature_context(
    root: &Path,
    feature: &str,
    requirement: &str,
) -> Result<(PathBuf, Vec<Requirement>), String> {
    let (_, dir) = features(root, Some(feature))?.remove(0);
    let spec = fs::read_to_string(dir.join("spec.md")).map_err(|e| e.to_string())?;
    let requirements = parse_requirements(&spec);
    if !requirements.iter().any(|r| r.id == requirement) {
        return Err(format!("{requirement} is not in {feature}/spec.md"));
    }
    Ok((dir, requirements))
}

/// Accept a suggested (or hand-picked) declaration as a link.
pub fn confirm(
    root: &Path,
    feature: &str,
    requirement: &str,
    file: &str,
    symbol: &str,
) -> Result<(), String> {
    let (dir, _) = feature_context(root, feature, requirement)?;
    // Only paths found by the walk are accepted, so nothing outside the project is read.
    let files = scan_sources(root);
    let now = files
        .iter()
        .find(|f| f.path == file)
        .and_then(|f| target(f, symbol))
        .ok_or_else(|| format!("{file} has no declaration `{symbol}`"))?;
    let _guard = lock_traces();
    let mut trace = load_trace(&dir)?;
    trace
        .links
        .retain(|l| !(l.requirement == requirement && l.file == file && l.symbol == symbol));
    trace.links.push(Accepted {
        requirement: requirement.into(),
        file: file.into(),
        symbol: symbol.into(),
        hash: now.hash,
        source: LinkSource::Confirmed,
        test: now.test,
    });
    save_trace(&dir, &mut trace)
}

/// Drop an accepted link. A tag still present in the code links it again.
pub fn unlink(
    root: &Path,
    feature: &str,
    requirement: &str,
    file: &str,
    symbol: &str,
) -> Result<(), String> {
    let (dir, _) = feature_context(root, feature, requirement)?;
    let _guard = lock_traces();
    let mut trace = load_trace(&dir)?;
    trace
        .links
        .retain(|l| !(l.requirement == requirement && l.file == file && l.symbol == symbol));
    save_trace(&dir, &mut trace)
}

/// Accept the current code of one requirement's links, or of all of them:
/// hashes are refreshed and links whose declaration is gone are dropped.
pub fn accept(root: &Path, feature: &str, requirement: Option<&str>) -> Result<(), String> {
    let (_, dir) = features(root, Some(feature))?.remove(0);
    let spec = fs::read_to_string(dir.join("spec.md")).map_err(|e| e.to_string())?;
    let requirements = parse_requirements(&spec);
    let files = scan_sources(root);
    let tagged = tagged(&files);
    let _guard = lock_traces();
    let mut trace = load_trace(&dir)?;
    let (_, new) = links_for(feature, &requirements, &trace, &files, &tagged);
    trace.links.extend(new);
    trace.links.retain_mut(|l| {
        if requirement.is_some_and(|r| r != l.requirement) {
            return true;
        }
        let now = files
            .iter()
            .find(|f| f.path == l.file)
            .and_then(|f| target(f, &l.symbol));
        match now {
            Some(now) => {
                l.hash = now.hash;
                l.test = now.test;
                true
            }
            None => false,
        }
    });
    save_trace(&dir, &mut trace)
}

/// Functional requirements that fail the CI gate, one line each.
pub fn check_failures(matrices: &[Matrix]) -> Vec<String> {
    let mut out = Vec::new();
    for matrix in matrices {
        for row in &matrix.rows {
            if row.requirement.kind != Kind::Functional {
                continue;
            }
            let id = &row.requirement.id;
            if row.status == Status::Drifted {
                out.push(format!(
                    "{} {id}: linked code changed, needs re-check",
                    matrix.feature
                ));
            }
            if !row.has_test {
                out.push(format!("{} {id}: no test", matrix.feature));
            }
        }
    }
    out
}

fn link_list(row: &Row, tests: bool) -> String {
    row.links
        .iter()
        .filter(|l| l.test == tests)
        .map(|l| {
            let changed = if l.drifted { " (changed)" } else { "" };
            format!("{}:{} {}{changed}", l.file, l.line, l.symbol)
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn to_markdown(matrices: &[Matrix]) -> String {
    let cell = |s: &str| s.replace('|', "\\|");
    let mut out = String::from("# Traceability matrix\n");
    for matrix in matrices {
        out.push_str(&format!(
            "\n## {}\n\n| ID | Requirement | Status | Code | Tests |\n|---|---|---|---|---|\n",
            matrix.feature
        ));
        for row in &matrix.rows {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                row.requirement.id,
                cell(&row.requirement.text),
                row.status.label(),
                cell(&link_list(row, false)),
                cell(&link_list(row, true)),
            ));
        }
    }
    out
}

pub fn to_csv(matrices: &[Matrix]) -> String {
    let cell = |s: &str| {
        // Spreadsheets run cells that start like a formula.
        let guard = if s.starts_with(['=', '+', '-', '@']) {
            "'"
        } else {
            ""
        };
        format!("\"{guard}{}\"", s.replace('"', "\"\""))
    };
    let mut out = String::from("feature,id,requirement,status,code,tests\n");
    for matrix in matrices {
        for row in &matrix.rows {
            let fields = [
                matrix.feature.clone(),
                row.requirement.id.clone(),
                row.requirement.text.clone(),
                row.status.label().to_string(),
                link_list(row, false),
                link_list(row, true),
            ];
            out.push_str(&fields.map(|f| cell(&f)).join(","));
            out.push('\n');
        }
    }
    out
}
