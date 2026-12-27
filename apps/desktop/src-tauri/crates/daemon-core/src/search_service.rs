//! Long-lived code-search indexes, one per project root.
//!
//! A project is walked once when first searched; after that a file watcher
//! reindexes it in the background and tool calls only query. Chunk embedding
//! runs in its own task and is persisted batch by batch.

use notify::{Event, EventKind, RecursiveMode, Watcher};
use providers::embeddings::{EmbeddingConfig, EMBEDDING_BATCH_SIZE};
use providers::http::HttpPolicy;
use search::{PendingChunk, ProjectIndex, SearchError};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(500);
/// Upper bound on debouncing, so a project that never goes quiet still reindexes.
const MAX_DEBOUNCE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct EmbedStatus {
    pub model: String,
    pub done: usize,
    pub total: usize,
    pub running: bool,
    pub error: Option<String>,
}

type Slot = Arc<tokio::sync::Mutex<Option<Arc<Project>>>>;

pub struct SearchService {
    data_dir: PathBuf,
    projects: Mutex<HashMap<PathBuf, Slot>>,
}

pub struct Project {
    index: Arc<Mutex<ProjectIndex>>,
    /// `None` when the OS refused a watcher: every lookup then reindexes.
    watcher: Option<notify::RecommendedWatcher>,
    embed: Arc<Mutex<EmbedStatus>>,
}

/// A panic while holding one of these locks leaves nothing half-written that the
/// next caller could not redo, so poisoning is ignored.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

impl SearchService {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            projects: Mutex::default(),
        }
    }

    /// The open index for `root`, building it on first use.
    pub async fn project(&self, root: &Path) -> Result<Arc<Project>, String> {
        let root = canonical(root);
        let slot = Arc::clone(lock(&self.projects).entry(root.clone()).or_default());
        let mut slot = slot.lock().await;
        if let Some(project) = slot.as_ref() {
            if project.watcher.is_none() {
                project.with_index(|idx| idx.index_project()).await?;
            }
            return Ok(Arc::clone(project));
        }
        let data_dir = self.data_dir.clone();
        let project = tokio::task::spawn_blocking(move || Project::open(&data_dir, &root))
            .await
            .map_err(|e| e.to_string())??;
        let project = Arc::new(project);
        *slot = Some(Arc::clone(&project));
        Ok(project)
    }

    pub fn embed_status(&self, root: &Path) -> Option<EmbedStatus> {
        let slot = Arc::clone(lock(&self.projects).get(&canonical(root))?);
        let project = slot.try_lock().ok()?.clone()?;
        let status = lock(&project.embed).clone();
        (!status.model.is_empty()).then_some(status)
    }

    /// Forget every open index, e.g. before their files are purged.
    pub fn clear(&self) {
        lock(&self.projects).clear();
    }
}

impl Project {
    fn open(data_dir: &Path, root: &Path) -> Result<Self, String> {
        let index = ProjectIndex::open_or_create(data_dir, root).map_err(|e| e.to_string())?;
        let index = Arc::new(Mutex::new(index));
        // Watch before the first walk so that edits made during it are not lost.
        let watcher = watch(root, &canonical(data_dir), Arc::downgrade(&index))
            .map_err(|e| tracing::warn!("code search: no file watcher: {e}"))
            .ok();
        lock(&index).index_project().map_err(|e| e.to_string())?;
        Ok(Self {
            index,
            watcher,
            embed: Arc::default(),
        })
    }

    /// Run `f` on the index off the async runtime threads (tantivy/sqlite block).
    pub async fn with_index<T, F>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut ProjectIndex) -> Result<T, SearchError> + Send + 'static,
    {
        let index = Arc::clone(&self.index);
        tokio::task::spawn_blocking(move || f(&mut lock(&index)).map_err(|e| e.to_string()))
            .await
            .map_err(|e| e.to_string())?
    }

    /// Start embedding the chunks that have no vector yet, unless a job is
    /// already running. Returns without waiting for it.
    pub async fn ensure_embeddings(&self, config: &EmbeddingConfig) -> Result<EmbedStatus, String> {
        {
            let status = lock(&self.embed);
            if status.running {
                return Ok(status.clone());
            }
        }
        let model = config.model.clone();
        let mut pending = self
            .with_index(move |idx| idx.pending_embeddings(&model))
            .await?;
        let mut seen = HashSet::new();
        pending.retain(|chunk| seen.insert(chunk.content_hash.clone()));

        let mut status = lock(&self.embed);
        if status.running {
            return Ok(status.clone());
        }
        *status = EmbedStatus {
            model: config.model.clone(),
            done: 0,
            total: pending.len(),
            running: !pending.is_empty(),
            error: None,
        };
        if status.running {
            tokio::spawn(embed_job(
                config.clone(),
                pending,
                Arc::clone(&self.index),
                Arc::clone(&self.embed),
            ));
        }
        Ok(status.clone())
    }
}

/// Embed `pending` batch by batch, storing each batch before requesting the
/// next, so a failure keeps everything already paid for.
async fn embed_job(
    config: EmbeddingConfig,
    pending: Vec<PendingChunk>,
    index: Arc<Mutex<ProjectIndex>>,
    status: Arc<Mutex<EmbedStatus>>,
) {
    // Nobody waits on this job, so it can sit out a long rate limit.
    let policy = HttpPolicy {
        max_retries: 5,
        max_backoff: Duration::from_secs(30),
        ..Default::default()
    };
    let mut error = None;
    for batch in pending.chunks(EMBEDDING_BATCH_SIZE) {
        let inputs: Vec<String> = batch.iter().map(|c| c.content.clone()).collect();
        let vectors = match providers::embeddings::embed_texts(&config, &inputs, &policy).await {
            Ok(vectors) => vectors,
            Err(e) => {
                error = Some(e.to_string());
                break;
            }
        };
        let pairs: Vec<(String, Vec<f32>)> = batch
            .iter()
            .map(|c| c.content_hash.clone())
            .zip(vectors)
            .collect();
        let (index, model) = (Arc::clone(&index), config.model.clone());
        let stored = tokio::task::spawn_blocking(move || {
            lock(&index)
                .store_embeddings(&model, &pairs)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        if let Err(e) = stored {
            error = Some(e);
            break;
        }
        lock(&status).done += batch.len();
    }
    if let Some(e) = &error {
        tracing::warn!("code search: embedding stopped: {e}");
    }
    let mut status = lock(&status);
    status.running = false;
    status.error = error;
}

/// Reindex `index` after changes under `root`, debounced. The thread ends when
/// the returned watcher is dropped.
fn watch(
    root: &Path,
    data_dir: &Path,
    index: std::sync::Weak<Mutex<ProjectIndex>>,
) -> notify::Result<notify::RecommendedWatcher> {
    let (tx, rx) = mpsc::channel::<()>();
    let mut filter = ChangeFilter::new(root, data_dir);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if event.map_or(true, |e| filter.matters(&e)) {
            let _ = tx.send(());
        }
    })?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            let first = Instant::now();
            while first.elapsed() < MAX_DEBOUNCE && rx.recv_timeout(DEBOUNCE).is_ok() {}
            let Some(index) = index.upgrade() else {
                return;
            };
            let result = lock(&index).index_project();
            if let Err(e) = result {
                tracing::warn!("code search: reindex failed: {e}");
            }
        }
    });
    Ok(watcher)
}

/// Drops events that cannot change the index, so builds and git do not keep
/// triggering walks.
struct ChangeFilter {
    root: PathBuf,
    data_dir: PathBuf,
    ignored: ignore::gitignore::Gitignore,
}

impl ChangeFilter {
    fn new(root: &Path, data_dir: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            data_dir: data_dir.to_path_buf(),
            ignored: ignore::gitignore::Gitignore::new(root.join(".gitignore")).0,
        }
    }

    fn matters(&mut self, event: &Event) -> bool {
        if matches!(event.kind, EventKind::Access(_)) {
            return false;
        }
        if event.need_rescan() || event.paths.is_empty() {
            return true;
        }
        if event.paths.contains(&self.root.join(".gitignore")) {
            *self = Self::new(&self.root, &self.data_dir);
            return true;
        }
        event.paths.iter().any(|path| {
            let Ok(rel) = path.strip_prefix(&self.root) else {
                return false;
            };
            !path.starts_with(&self.data_dir)
                && !rel.components().any(|c| c.as_os_str() == ".git")
                && !self
                    .ignored
                    .matched_path_or_any_parents(rel, path.is_dir())
                    .is_ignore()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn project_dir() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("proj");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.rs"), "fn alpha() {}\n").unwrap();
        let data = tmp.path().join("data");
        (tmp, root, data)
    }

    async fn hits(project: &Project, query: &'static str) -> usize {
        project
            .with_index(move |idx| idx.search(query, 10))
            .await
            .unwrap()
            .len()
    }

    async fn eventually(mut check: impl AsyncFnMut() -> bool) {
        for _ in 0..400 {
            if check().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("condition not reached within 10s");
    }

    #[tokio::test]
    async fn index_is_reused_and_follows_file_changes() {
        let (_tmp, root, data) = project_dir();
        let service = SearchService::new(&data);
        let first = service.project(&root).await.unwrap();
        let second = service.project(&root).await.unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(second.watcher.is_some());

        std::fs::write(root.join("b.rs"), "fn zebra() {}\n").unwrap();
        eventually(async || hits(&second, "zebra").await == 1).await;
        std::fs::remove_file(root.join("b.rs")).unwrap();
        eventually(async || hits(&second, "zebra").await == 0).await;
    }

    /// `cargo test -p daemon-core ten_thousand -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "timing measurement over 10k files"]
    async fn second_lookup_on_ten_thousand_files_is_fast() {
        let (_tmp, root, data) = project_dir();
        for i in 0..10_000 {
            let dir = root.join(format!("m{}", i % 100));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("f{i}.rs")), format!("fn f{i}() {{}}\n")).unwrap();
        }
        let service = SearchService::new(&data);
        let started = Instant::now();
        service.project(&root).await.unwrap();
        println!("first: {:?}", started.elapsed());
        let started = Instant::now();
        let project = service.project(&root).await.unwrap();
        assert_eq!(hits(&project, "f42").await, 1);
        let second = started.elapsed();
        println!("second: {second:?}");
        assert!(second < Duration::from_millis(150));
    }

    #[test]
    fn filter_skips_git_ignored_and_index_files() {
        let (_tmp, root, _) = project_dir();
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        let data = root.join("data");
        let mut filter = ChangeFilter::new(&root, &data);
        let mut matters = |rel: &str| {
            let event = Event::new(EventKind::Any).add_path(root.join(rel));
            filter.matters(&event)
        };
        assert!(matters("src/main.rs"));
        assert!(!matters("target/debug/x"));
        assert!(!matters(".git/index"));
        assert!(!matters("data/search/seg"));
    }

    /// Embeddings endpoint that answers `ok` requests, then fails with 500.
    async fn flaky_server(ok: usize) -> String {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = Arc::new(AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let served = Arc::clone(&served);
                tokio::spawn(async move {
                    let (read, mut write) = socket.into_split();
                    let mut reader = tokio::io::BufReader::new(read);
                    let mut length = 0usize;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).await.unwrap();
                        if line == "\r\n" || line.is_empty() {
                            break;
                        }
                        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = v.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0u8; length];
                    reader.read_exact(&mut body).await.unwrap();
                    let (status, response) = if served.fetch_add(1, Ordering::SeqCst) < ok {
                        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
                        let data: Vec<_> = (0..json["input"].as_array().unwrap().len())
                            .map(|i| serde_json::json!({"index": i, "embedding": [1.0]}))
                            .collect();
                        ("200 OK", serde_json::json!({ "data": data }).to_string())
                    } else {
                        // Not retryable, to keep the test fast.
                        ("400 Bad Request", "{}".to_string())
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{response}",
                        response.len()
                    );
                    write.write_all(reply.as_bytes()).await.unwrap();
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn batches_embedded_before_a_failure_are_kept() {
        let (_tmp, root, data) = project_dir();
        for i in 0..EMBEDDING_BATCH_SIZE + 5 {
            std::fs::write(root.join(format!("f{i}.rs")), format!("fn f{i}() {{}}\n")).unwrap();
        }
        let config = EmbeddingConfig {
            provider_id: "test".into(),
            model: "embed".into(),
            base_url: flaky_server(1).await,
            api_key: "key".into(),
            extra_headers: Default::default(),
        };
        let service = SearchService::new(&data);
        let project = service.project(&root).await.unwrap();
        let started = project.ensure_embeddings(&config).await.unwrap();
        assert!(started.running);
        eventually(async || !service.embed_status(&root).unwrap().running).await;

        let status = service.embed_status(&root).unwrap();
        assert!(status.error.is_some());
        assert_eq!(status.done, EMBEDDING_BATCH_SIZE);
        let left = project
            .with_index(|idx| idx.pending_embeddings("embed"))
            .await
            .unwrap();
        assert_eq!(left.len(), started.total - EMBEDDING_BATCH_SIZE);
    }
}
