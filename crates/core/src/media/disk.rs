use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::cache::{now_ms, CacheMeta, Entry};

pub(super) struct DiskCache {
    root: PathBuf,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl DiskCache {
    pub(super) fn new(root: PathBuf, max_bytes: u64) -> Self {
        Self {
            root,
            max_bytes,
            lock: Mutex::new(()),
        }
    }

    fn key_hash(key: &str) -> String {
        format!("{:x}", Sha256::digest(key.as_bytes()))
    }

    fn paths(&self, key: &str) -> (PathBuf, PathBuf) {
        let base = self.root.join(Self::key_hash(key));
        (base.with_extension("bin"), base.with_extension("json"))
    }

    fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        static TEMP: AtomicU64 = AtomicU64::new(0);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("item");
        let temp = path.with_file_name(format!(
            ".{name}.{}.{}.tmp",
            process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        if let Err(error) = fs::write(&temp, bytes) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        if let Err(error) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn write(&self, key: &str, entry: &Entry) {
        let Some(meta) = entry.cache.as_ref() else {
            return;
        };
        let (bin_path, meta_path) = self.paths(key);
        let guard = self.lock.lock().unwrap();
        if Self::atomic_write(&bin_path, &entry.bytes).is_err() {
            return;
        }
        let Ok(meta_bytes) = serde_json::to_vec(meta) else {
            let _ = fs::remove_file(&bin_path);
            return;
        };
        if Self::atomic_write(&meta_path, &meta_bytes).is_err() {
            let _ = fs::remove_file(&bin_path);
            return;
        }
        self.evict_locked();
        drop(guard);
    }

    pub(super) fn load(&self, key: &str) -> Option<Entry> {
        let (bin_path, meta_path) = self.paths(key);
        let _guard = self.lock.lock().unwrap();
        let raw = fs::read(&meta_path).ok()?;
        let mut meta: CacheMeta = serde_json::from_slice(&raw).ok()?;
        if meta.no_store {
            return None;
        }
        let bytes = fs::read(&bin_path).ok()?;
        if meta.size != bytes.len() as u64 {
            return None;
        }
        meta.last_accessed_ms = now_ms();
        if let Ok(meta_bytes) = serde_json::to_vec(&meta) {
            let _ = Self::atomic_write(&meta_path, &meta_bytes);
        }
        let mime = if meta.content_type.is_empty() {
            "application/octet-stream".to_string()
        } else {
            meta.content_type.clone()
        };
        Some(Entry {
            bytes: Arc::new(bytes),
            mime,
            width: meta.width,
            height: meta.height,
            used: Instant::now(),
            cache: Some(meta),
        })
    }

    pub(super) fn touch(&self, key: &str, meta: &CacheMeta) {
        let (_, meta_path) = self.paths(key);
        let _guard = self.lock.lock().unwrap();
        if !meta_path.is_file() {
            return;
        }
        if let Ok(meta_bytes) = serde_json::to_vec(meta) {
            let _ = Self::atomic_write(&meta_path, &meta_bytes);
        }
    }

    pub(super) fn update_meta(&self, key: &str, meta: &CacheMeta, bytes: Option<Arc<Vec<u8>>>) {
        let (bin_path, meta_path) = self.paths(key);
        let _guard = self.lock.lock().unwrap();
        if !bin_path.is_file() {
            let Some(bytes) = bytes else {
                return;
            };
            if Self::atomic_write(&bin_path, &bytes).is_err() {
                return;
            }
        }
        let Ok(meta_bytes) = serde_json::to_vec(meta) else {
            return;
        };
        if Self::atomic_write(&meta_path, &meta_bytes).is_err() {
            return;
        }
        self.evict_locked();
    }

    pub(super) fn remove(&self, key: &str) {
        let (bin_path, meta_path) = self.paths(key);
        let _guard = self.lock.lock().unwrap();
        let _ = fs::remove_file(&bin_path);
        let _ = fs::remove_file(&meta_path);
    }

    fn evict_locked(&self) {
        let Ok(directory) = fs::read_dir(&self.root) else {
            return;
        };
        let mut entries = Vec::new();
        for item in directory.flatten() {
            let path = item.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = fs::read(&path) else {
                continue;
            };
            let Ok(meta) = serde_json::from_slice::<CacheMeta>(&raw) else {
                continue;
            };
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_string();
            entries.push((meta.last_accessed_ms, meta.size, stem));
        }
        let mut total: u64 = entries.iter().map(|(_, size, _)| *size).sum();
        if total <= self.max_bytes {
            return;
        }
        entries.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.2.cmp(&right.2))
        });
        for (_, size, stem) in entries {
            if total <= self.max_bytes {
                break;
            }
            let _ = fs::remove_file(self.root.join(format!("{stem}.bin")));
            let _ = fs::remove_file(self.root.join(format!("{stem}.json")));
            total = total.saturating_sub(size);
        }
    }
}
