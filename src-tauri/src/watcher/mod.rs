use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use globset::{Glob, GlobSet, GlobSetBuilder};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;

const DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FsChangeKind {
    Created,
    Modified,
    Removed,
    Renamed,
    Other,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FsChange {
    pub path: String,
    pub relative_path: String,
    pub kind: FsChangeKind,
    pub writable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FsChangeBatch {
    pub terminal_id: String,
    pub workspace: String,
    pub changes: Vec<FsChange>,
    pub outside_scope: bool,
}

struct WorkspaceWatch {
    _watcher: RecommendedWatcher,
    stop: mpsc::Sender<()>,
}

#[derive(Default)]
pub struct WatcherService {
    watches: Mutex<HashMap<String, WorkspaceWatch>>,
}

impl WatcherService {
    pub fn watch(
        &self,
        terminal_id: String,
        workspace: PathBuf,
        writable_globs: Vec<String>,
        callback: Arc<dyn Fn(FsChangeBatch) + Send + Sync>,
    ) -> Result<(), String> {
        self.stop(&terminal_id);
        let scope = WriteScope::new(&workspace, &writable_globs)?;
        let (events_tx, events_rx) = mpsc::channel::<notify::Result<Event>>();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = events_tx.send(event);
        })
        .map_err(display)?;
        watcher
            .watch(&workspace, RecursiveMode::Recursive)
            .map_err(display)?;
        let (stop_tx, stop_rx) = mpsc::channel();
        let worker_terminal_id = terminal_id.clone();
        std::thread::Builder::new()
            .name(format!("orq-fs-{terminal_id}"))
            .spawn(move || worker_loop(worker_terminal_id, scope, events_rx, stop_rx, callback))
            .map_err(display)?;
        self.watches.lock().map_err(display)?.insert(
            terminal_id,
            WorkspaceWatch {
                _watcher: watcher,
                stop: stop_tx,
            },
        );
        Ok(())
    }

    pub fn stop(&self, terminal_id: &str) {
        if let Ok(mut watches) = self.watches.lock()
            && let Some(watch) = watches.remove(terminal_id)
        {
            let _ = watch.stop.send(());
        }
    }
}

struct WriteScope {
    root: PathBuf,
    matcher: GlobSet,
}

impl WriteScope {
    fn new(root: &Path, patterns: &[String]) -> Result<Self, String> {
        let mut builder = GlobSetBuilder::new();
        let patterns = if patterns.is_empty() {
            &["**/*".to_owned()][..]
        } else {
            patterns
        };
        for pattern in patterns {
            builder.add(Glob::new(pattern).map_err(display)?);
        }
        Ok(Self {
            root: root.to_path_buf(),
            matcher: builder.build().map_err(display)?,
        })
    }

    fn classify(&self, path: &Path, kind: FsChangeKind) -> FsChange {
        let relative = path.strip_prefix(&self.root).unwrap_or(path);
        FsChange {
            path: path.to_string_lossy().into_owned(),
            relative_path: relative.to_string_lossy().into_owned(),
            kind,
            writable: path.starts_with(&self.root) && self.matcher.is_match(relative),
        }
    }
}

fn worker_loop(
    terminal_id: String,
    scope: WriteScope,
    events: mpsc::Receiver<notify::Result<Event>>,
    stop: mpsc::Receiver<()>,
    callback: Arc<dyn Fn(FsChangeBatch) + Send + Sync>,
) {
    loop {
        if stop.try_recv().is_ok() {
            return;
        }
        let first = match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(event)) => event,
            Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let mut pending = vec![first];
        loop {
            if stop.try_recv().is_ok() {
                return;
            }
            match events.recv_timeout(DEBOUNCE) {
                Ok(Ok(event)) => pending.push(event),
                Ok(Err(_)) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        let mut seen = HashSet::new();
        let mut changes = Vec::new();
        for event in pending {
            let kind = classify_kind(&event.kind);
            for path in event.paths {
                let key = (path.clone(), kind);
                if seen.insert(key) {
                    changes.push(scope.classify(&path, kind));
                }
            }
        }
        if !changes.is_empty() {
            callback(FsChangeBatch {
                terminal_id: terminal_id.clone(),
                workspace: scope.root.to_string_lossy().into_owned(),
                outside_scope: changes.iter().any(|change| !change.writable),
                changes,
            });
        }
    }
}

fn classify_kind(kind: &EventKind) -> FsChangeKind {
    use notify::event::ModifyKind;
    match kind {
        EventKind::Create(_) => FsChangeKind::Created,
        EventKind::Modify(ModifyKind::Name(_)) => FsChangeKind::Renamed,
        EventKind::Modify(_) => FsChangeKind::Modified,
        EventKind::Remove(_) => FsChangeKind::Removed,
        _ => FsChangeKind::Other,
    }
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writable_globs_classify_nested_paths() {
        let scope = WriteScope::new(
            Path::new("/workspace"),
            &["src/**".into(), "Cargo.toml".into()],
        )
        .unwrap();
        assert!(
            scope
                .classify(Path::new("/workspace/src/lib.rs"), FsChangeKind::Modified)
                .writable
        );
        assert!(
            scope
                .classify(Path::new("/workspace/Cargo.toml"), FsChangeKind::Modified)
                .writable
        );
        assert!(
            !scope
                .classify(Path::new("/workspace/.env"), FsChangeKind::Modified)
                .writable
        );
    }

    #[test]
    fn default_recursive_glob_accepts_workspace_files() {
        let scope = WriteScope::new(Path::new("/workspace"), &["**/*".into()]).unwrap();
        assert!(
            scope
                .classify(Path::new("/workspace/README.md"), FsChangeKind::Created)
                .writable
        );
        assert!(
            scope
                .classify(Path::new("/workspace/src/lib.rs"), FsChangeKind::Created)
                .writable
        );
    }
}
