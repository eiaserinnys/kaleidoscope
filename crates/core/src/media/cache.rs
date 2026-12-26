use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::disk::DiskCache;
use url::form_urlencoded;

pub(crate) const MEMORY_CACHE_MAX: usize = 128 * 1024 * 1024;
pub(crate) const DISK_CACHE_MAX: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) bytes: Arc<Vec<u8>>,
    pub(crate) mime: String,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) used: Instant,
    pub(crate) cache: Option<CacheMeta>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct CacheMeta {
    pub content_type: String,
    pub etag: Option<String>,
    pub expires_at_ms: Option<u64>,
    pub immutable: bool,
    #[serde(default)]
    pub no_cache: bool,
    #[serde(default)]
    pub no_store: bool,
    pub size: u64,
    pub last_accessed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

#[derive(Default)]
struct Directives {
    immutable: bool,
    no_cache: bool,
    no_store: bool,
    max_age: Option<u64>,
}

fn parse_cache_control(value: &str) -> Directives {
    let mut directives = Directives::default();
    for part in value.split(',') {
        let directive = part.trim();
        if directive.is_empty() {
            continue;
        }
        let (name, value) = match directive.split_once('=') {
            Some((name, value)) => (name.trim(), Some(value.trim().trim_matches('"'))),
            None => (directive, None),
        };
        match name.to_ascii_lowercase().as_str() {
            "immutable" => directives.immutable = true,
            "no-cache" => directives.no_cache = true,
            "no-store" => directives.no_store = true,
            "max-age" => {
                if let Some(seconds) = value.and_then(|value| value.parse::<u64>().ok()) {
                    directives.max_age = Some(seconds);
                }
            }
            _ => {}
        }
    }
    directives
}

pub(crate) fn now_ms() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let mut current = LAST.load(Ordering::Relaxed);
    loop {
        let next = now.max(current.saturating_add(1));
        match LAST.compare_exchange_weak(current, next, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(observed) => current = observed,
        }
    }
}

impl CacheMeta {
    pub(crate) fn from_response(
        cache_control: Option<&str>,
        etag: Option<&str>,
        content_type: &str,
        now: u64,
        immutable_when_absent: bool,
        filename: Option<String>,
    ) -> Self {
        let directives = cache_control.map(parse_cache_control).unwrap_or_default();
        let immutable =
            directives.immutable || (cache_control.is_none() && immutable_when_absent);
        let expires_at_ms = directives
            .max_age
            .map(|seconds| now.saturating_add(seconds.saturating_mul(1000)));
        Self {
            content_type: content_type.to_string(),
            etag: etag
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            expires_at_ms,
            immutable,
            no_cache: directives.no_cache,
            no_store: directives.no_store,
            size: 0,
            last_accessed_ms: now,
            width: None,
            height: None,
            filename,
        }
    }

    pub(crate) fn fresh(&self, now: u64) -> bool {
        if self.no_store || self.no_cache {
            return false;
        }
        if self.immutable {
            return true;
        }
        self.expires_at_ms
            .is_some_and(|expires_at_ms| now < expires_at_ms)
    }

    pub(crate) fn persistable(&self) -> bool {
        !self.no_store && (self.immutable || self.expires_at_ms.is_some() || self.etag.is_some())
    }

    pub(crate) fn apply_revalidation(
        &mut self,
        cache_control: Option<&str>,
        etag: Option<&str>,
        content_type: Option<&str>,
        now: u64,
    ) {
        if let Some(header) = cache_control {
            let directives = parse_cache_control(header);
            self.immutable = directives.immutable;
            self.no_cache = directives.no_cache;
            self.no_store = directives.no_store;
            self.expires_at_ms = directives
                .max_age
                .map(|seconds| now.saturating_add(seconds.saturating_mul(1000)));
        }
        if let Some(etag) = etag.map(str::trim).filter(|value| !value.is_empty()) {
            self.etag = Some(etag.to_string());
        }
        if let Some(content_type) = content_type
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            self.content_type = content_type.to_string();
        }
        self.last_accessed_ms = now;
    }
}

fn is_content_parameter(name: &str) -> bool {
    name == "context" || name.starts_with("context_")
}

fn is_attachment_content(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    segments.len() >= 4
        && segments.last().is_some_and(|segment| segment.eq_ignore_ascii_case("content"))
        && segments[segments.len() - 3].eq_ignore_ascii_case("attachments")
        && !segments[segments.len() - 2].is_empty()
}

pub(crate) fn resource_key(
    scope: &str,
    path: &str,
    query: &BTreeMap<String, String>,
) -> String {
    let (base_path, inline) = match path.split_once('?') {
        Some((base, inline)) => (base, Some(inline)),
        None => (path, None),
    };
    let mut merged = BTreeMap::new();
    if let Some(inline) = inline {
        for (key, value) in form_urlencoded::parse(inline.as_bytes()) {
            merged.insert(key.into_owned(), value.into_owned());
        }
    }
    for (key, value) in query {
        merged.insert(key.clone(), value.clone());
    }
    if is_attachment_content(base_path) {
        let filtered = merged
            .into_iter()
            .filter(|(key, _)| !is_content_parameter(key));
        let serialized =
            form_urlencoded::Serializer::new(String::new()).extend_pairs(filtered).finish();
        return format!("{scope}:{base_path}?{serialized}");
    }
    format!(
        "{scope}:{base_path}:{}",
        serde_json::to_string(&merged).unwrap_or_else(|_| "{}".into())
    )
}

pub(crate) struct MediaCache {
    items: Mutex<BTreeMap<String, Entry>>,
    memory_max: usize,
    disk: Option<DiskCache>,
}

impl Default for MediaCache {
    fn default() -> Self {
        Self::new(None)
    }
}

impl MediaCache {
    pub(crate) fn new(cache_dir: Option<PathBuf>) -> Self {
        Self::with_limits(cache_dir, MEMORY_CACHE_MAX, DISK_CACHE_MAX)
    }

    pub(crate) fn with_limits(
        cache_dir: Option<PathBuf>,
        memory_max: usize,
        disk_max: u64,
    ) -> Self {
        Self {
            items: Mutex::new(BTreeMap::new()),
            memory_max,
            disk: cache_dir.map(|dir| DiskCache::new(dir.join("media-cache"), disk_max)),
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.items.lock().unwrap().len()
    }

    pub(crate) fn get(&self, key: &str) -> Option<Entry> {
        let now = now_ms();
        let cached = {
            let mut items = self.items.lock().unwrap();
            match items.get_mut(key) {
                Some(entry) => {
                    entry.used = Instant::now();
                    if let Some(meta) = entry.cache.as_mut() {
                        meta.last_accessed_ms = now;
                    }
                    Some(entry.clone())
                }
                None => None,
            }
        };
        if let Some(entry) = cached {
            if let (Some(disk), Some(meta)) = (&self.disk, &entry.cache) {
                if meta.persistable() {
                    disk.touch(key, meta);
                }
            }
            return Some(entry);
        }
        let disk = self.disk.as_ref()?;
        let entry = disk.load(key)?;
        self.put_memory(key.to_string(), entry.clone());
        Some(entry)
    }

    fn put_memory(&self, key: String, entry: Entry) {
        let mut items = self.items.lock().unwrap();
        items.insert(key, entry);
        while items.values().map(|entry| entry.bytes.len()).sum::<usize>() > self.memory_max {
            let Some(oldest) = items
                .iter()
                .min_by(|left, right| left.1.used.cmp(&right.1.used))
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            items.remove(&oldest);
        }
    }

    pub(crate) fn put(&self, key: String, mut entry: Entry) {
        let now = now_ms();
        let no_store = entry.cache.as_ref().is_some_and(|meta| meta.no_store);
        if let Some(meta) = entry.cache.as_mut() {
            meta.size = entry.bytes.len() as u64;
            meta.width = entry.width;
            meta.height = entry.height;
            meta.last_accessed_ms = now;
        }
        if no_store {
            self.items.lock().unwrap().remove(&key);
            if let Some(disk) = &self.disk {
                disk.remove(&key);
            }
            return;
        }
        let persistable = entry.cache.as_ref().is_some_and(CacheMeta::persistable);
        if let Some(disk) = &self.disk {
            if persistable {
                disk.write(&key, &entry);
            } else if entry.cache.is_some() {
                disk.remove(&key);
            }
        }
        self.put_memory(key, entry);
    }

    pub(crate) fn update_cached(&self, key: &str, mut meta: CacheMeta) {
        meta.last_accessed_ms = now_ms();
        let entry = {
            let mut items = self.items.lock().unwrap();
            match items.get_mut(key) {
                Some(entry) => {
                    if !meta.content_type.is_empty() {
                        entry.mime = meta.content_type.clone();
                    }
                    entry.cache = Some(meta.clone());
                    Some(entry.clone())
                }
                None => None,
            }
        };
        if let Some(disk) = &self.disk {
            if meta.no_store || !meta.persistable() {
                disk.remove(key);
            } else {
                disk.update_meta(key, &meta, entry.map(|entry| entry.bytes));
            }
        }
        if meta.no_store {
            self.items.lock().unwrap().remove(key);
        }
    }

    pub(crate) fn remove(&self, key: &str) {
        self.items.lock().unwrap().remove(key);
        if let Some(disk) = &self.disk {
            disk.remove(key);
        }
    }

    pub(crate) fn remove_variants(&self, key: &str) {
        let prefix = format!("{key}|");
        self.items
            .lock()
            .unwrap()
            .retain(|candidate, _| !candidate.starts_with(&prefix));
        if let Some(disk) = &self.disk {
            disk.remove(&format!("{key}|original"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached_entry(bytes: Vec<u8>) -> Entry {
        let mut meta = CacheMeta::from_response(
            Some("max-age=3600"),
            Some("\"etag\""),
            "image/png",
            now_ms(),
            false,
            None,
        );
        meta.size = bytes.len() as u64;
        Entry {
            bytes: Arc::new(bytes),
            mime: "image/png".into(),
            width: None,
            height: None,
            used: Instant::now(),
            cache: Some(meta),
        }
    }

    #[test]
    fn attachment_keys_merge_inline_query_drop_context_and_keep_connection_scope() {
        let query = BTreeMap::from([
            ("context_type".into(), "card".into()),
            ("context_id".into(), "card-1".into()),
            ("variant".into(), "thumb".into()),
            ("max_px".into(), "512".into()),
        ]);
        let from_query = resource_key(
            "connection:one",
            "/api/attachments/a1/content",
            &query,
        );
        let inline_query = BTreeMap::from([("variant".into(), "thumb".into())]);
        let from_inline = resource_key(
            "connection:one",
            "/api/attachments/a1/content?max_px=512&context_type=window&context_id=window-9&variant=thumb",
            &inline_query,
        );
        assert_eq!(from_query, from_inline);
        assert!(!from_query.contains("context"));
        assert_eq!(
            from_query,
            "connection:one:/api/attachments/a1/content?max_px=512&variant=thumb"
        );
        let other_connection = resource_key(
            "connection:two",
            "/api/attachments/a1/content",
            &query,
        );
        assert_ne!(from_query, other_connection);
        let plain_with_query = resource_key(
            "connection:one",
            "/items",
            &BTreeMap::from([("b".into(), "2".into()), ("a".into(), "1".into())]),
        );
        let plain_with_inline =
            resource_key("connection:one", "/items?a=1&b=2", &BTreeMap::new());
        assert_eq!(plain_with_query, plain_with_inline);
    }

    #[test]
    fn disk_cache_evicts_least_recently_accessed_entry_and_promotes_from_disk() {
        let temp = tempfile::tempdir().unwrap();
        let cache = MediaCache::with_limits(Some(temp.path().to_path_buf()), 1 << 20, 250);
        cache.put("key-a".into(), cached_entry(vec![1; 100]));
        cache.put("key-b".into(), cached_entry(vec![2; 100]));
        assert!(cache.get("key-a").is_some());
        cache.put("key-c".into(), cached_entry(vec![3; 100]));

        let next = MediaCache::with_limits(Some(temp.path().to_path_buf()), 1 << 20, 250);
        assert!(next.get("key-a").is_some());
        assert!(next.get("key-b").is_none());
        assert!(next.get("key-c").is_some());
        let loaded = next.get("key-a").unwrap();
        assert_eq!(*loaded.bytes, vec![1; 100]);
        assert_eq!(loaded.mime, "image/png");
        let meta = loaded.cache.expect("disk metadata");
        assert_eq!(meta.content_type, "image/png");
        assert_eq!(meta.etag.as_deref(), Some("\"etag\""));
        assert_eq!(meta.size, 100);
        assert!(meta.immutable == false && meta.expires_at_ms.is_some());
    }
}
