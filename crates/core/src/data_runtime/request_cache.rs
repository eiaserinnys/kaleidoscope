use std::path::Path;
use std::time::Instant;

use kaleidoscope_contract::{data::SourceFormat, CoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CachedRequest, DataRuntimes, RequestCacheKey};

const FORMAT: u32 = 1;
const ITEM_LIMIT: usize = 2 * 1024 * 1024;
const FILE_LIMIT: usize = 32 * 1024 * 1024;
const FILE_NAME: &str = "request-cache.json";

#[derive(Serialize, Deserialize)]
struct CacheFile {
    format: u32,
    server_url: String,
    entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    key: RequestCacheKey,
    value: Value,
    fetched_at: String,
    updated_at: Option<String>,
}

pub(super) fn load(manager: &DataRuntimes, data_dir: &Path, server_url: Option<&str>) {
    let Some(server_url) = server_url else { return };
    let path = data_dir.join(FILE_NAME);
    let Some(file) = std::fs::metadata(&path)
        .ok()
        .filter(|m| m.len() <= FILE_LIMIT as u64)
        .and_then(|_| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<CacheFile>(&bytes).ok())
    else {
        return;
    };
    if file.format != FORMAT || file.server_url != server_url {
        return;
    }
    let entries: Option<Vec<_>> = file
        .entries
        .into_iter()
        .map(|entry| {
            if entry.key.format != SourceFormat::Json {
                return None;
            }
            let fetched_at = chrono::DateTime::parse_from_rfc3339(&entry.fetched_at)
                .ok()?
                .with_timezone(&chrono::Utc);
            Some((
                entry.key,
                CachedRequest {
                    value: entry.value,
                    fetched_at,
                    fetched_instant: Instant::now(),
                    updated_at: entry.updated_at,
                    outdated: true,
                },
            ))
        })
        .collect();
    if let Some(entries) = entries {
        *manager.request_cache.lock().unwrap() = entries;
    }
}

pub(crate) fn save(inner: &crate::Inner) -> Result<(), CoreError> {
    let server_url = inner
        .link_file
        .lock()
        .unwrap()
        .as_ref()
        .map(|link| link.server_url.clone());
    let mut entries = inner.data_runtimes.request_cache.lock().unwrap().clone();
    entries.sort_by(|a, b| b.1.fetched_at.cmp(&a.1.fetched_at));
    let mut file = CacheFile {
        format: FORMAT,
        server_url: server_url.clone().unwrap_or_default(),
        entries: Vec::new(),
    };
    let mut size = serde_json::to_vec_pretty(&file).map_or(FILE_LIMIT, |bytes| bytes.len()) + 16;
    if server_url.is_some() {
        for (key, cached) in entries {
            if key.format != SourceFormat::Json {
                continue;
            }
            let entry = Entry {
                key,
                value: cached.value,
                fetched_at: cached.fetched_at.to_rfc3339(),
                updated_at: cached.updated_at,
            };
            let Ok(encoded) = serde_json::to_vec_pretty(&entry) else {
                continue;
            };
            let contribution =
                encoded.len() + 4 * (encoded.iter().filter(|&&byte| byte == b'\n').count() + 1) + 3;
            if contribution > ITEM_LIMIT {
                continue;
            }
            if size + contribution <= FILE_LIMIT {
                size += contribution;
                file.entries.push(entry);
            }
        }
    }
    crate::storage::save_atomic(&inner.data_dir.join(FILE_NAME), &file)
}
