use std::sync::Arc;
use std::time::Instant;

use base64::{engine::general_purpose::STANDARD, Engine};
use kaleidoscope_contract::{
    data::{self, HttpMethod, MediaData, ResourceMediaRef},
    errors,
    registry::ConnectionAccept,
    CoreError,
};

use crate::{
    connections::{self, RequestError},
    Inner,
};

use super::cache::{now_ms, CacheMeta, Entry};
use super::transform::{as_data, dimensions, shrink};

pub(super) enum Remote {
    Connection { name: String, host: String },
    Http { host: String },
}

pub(super) fn get(
    inner: &Arc<Inner>,
    window_id: &str,
    media: &ResourceMediaRef,
    target: &str,
    remote: &Remote,
    key: &str,
    max_px: Option<u32>,
) -> Result<MediaData, CoreError> {
    let original_key = format!("{key}|original");
    let cached = inner.media_cache.get(&original_key);
    let now = now_ms();
    let original = match cached {
        Some(entry)
            if entry
                .cache
                .as_ref()
                .is_some_and(|meta| meta.fresh(now)) =>
        {
            entry
        }
        stale => fetch(
            inner,
            window_id,
            media,
            target,
            remote,
            key,
            &original_key,
            stale,
        )?,
    };
    let result = if let Some(max) = max_px {
        let variant = format!("{key}|{max:?}");
        if let Some(entry) = inner.media_cache.get(&variant) {
            return Ok(as_data(&entry));
        }
        let result = shrink(&original, max, target)?;
        if !Arc::ptr_eq(&original.bytes, &result.bytes)
            && original
                .cache
                .as_ref()
                .is_none_or(|meta| !meta.no_store)
        {
            inner.media_cache.put(variant, result.clone());
        }
        result
    } else {
        original.clone()
    };
    Ok(as_data(&result))
}

#[allow(clippy::too_many_arguments)]
fn fetch(
    inner: &Arc<Inner>,
    window_id: &str,
    media: &ResourceMediaRef,
    target: &str,
    remote: &Remote,
    key: &str,
    original_key: &str,
    stale: Option<Entry>,
) -> Result<Entry, CoreError> {
    let if_none_match = stale
        .as_ref()
        .and_then(|entry| entry.cache.as_ref())
        .and_then(|meta| meta.etag.clone());
    let response = connections::request_with_cache_headers(
        inner,
        window_id,
        &media.permission,
        HttpMethod::Get,
        &media.path,
        media.query.clone(),
        None,
        ConnectionAccept::Bytes,
        if_none_match.as_deref(),
    )
    .map_err(|error| map_request_error(remote, target, error))?;
    let reply = response.reply;
    let headers = response.cache_headers;
    if reply.status == 304 {
        let Some(mut entry) = stale else {
            return Err(status_error(remote, target, 304));
        };
        let mut meta = entry.cache.clone().unwrap_or_else(|| {
            CacheMeta::from_response(None, None, &entry.mime, now_ms(), false, None)
        });
        let content_type = if reply.mime.trim().is_empty() {
            None
        } else {
            Some(reply.mime.as_str())
        };
        meta.apply_revalidation(
            headers.cache_control.as_deref(),
            headers.etag.as_deref(),
            content_type,
            now_ms(),
        );
        meta.size = entry.bytes.len() as u64;
        inner.media_cache.update_cached(original_key, meta.clone());
        if !meta.content_type.trim().is_empty() {
            entry.mime = meta.content_type.clone();
        }
        entry.cache = Some(meta);
        entry.used = Instant::now();
        return Ok(entry);
    }
    if !(200..300).contains(&reply.status) {
        return Err(status_error(remote, target, reply.status));
    }
    let bytes = STANDARD
        .decode(reply.data_base64.unwrap_or_default())
        .map_err(|detail| decode_error(remote, target, detail.to_string()))?;
    if bytes.len() as u64 > data::MEDIA_MAX_BYTES {
        return Err(errors::MEDIA_LOAD_DATA_TOO_LARGE(
            kaleidoscope_contract::size::format_byte_limit(data::MEDIA_MAX_BYTES),
            target,
        ));
    }
    let (width, height) = dimensions(&bytes, &reply.mime);
    let mut meta = CacheMeta::from_response(
        headers.cache_control.as_deref(),
        headers.etag.as_deref(),
        &reply.mime,
        now_ms(),
        false,
        None,
    );
    meta.size = bytes.len() as u64;
    meta.width = width;
    meta.height = height;
    let entry = Entry {
        bytes: Arc::new(bytes),
        mime: reply.mime,
        width,
        height,
        used: Instant::now(),
        cache: Some(meta),
    };
    inner.media_cache.remove_variants(key);
    if entry
        .cache
        .as_ref()
        .is_none_or(|meta| !meta.no_store)
    {
        inner.media_cache.put(original_key.to_string(), entry.clone());
    }
    Ok(entry)
}

fn connection_label(remote: &Remote) -> &str {
    match remote {
        Remote::Connection { name, .. } => name.as_str(),
        Remote::Http { .. } => "공개 HTTP",
    }
}

fn map_request_error(remote: &Remote, target: &str, error: RequestError) -> CoreError {
    match error {
        RequestError::Core(error) => error,
        RequestError::Login(_) => {
            errors::MEDIA_LOAD_CONNECTION_LOGIN_REQUIRED(target, connection_label(remote))
        }
        RequestError::RateLimited { .. } => match remote {
            Remote::Connection { name, host } => {
                errors::MEDIA_LOAD_CONNECTION_RATE_LIMITED(target, name)
                    .and_details(vec![format!("HTTP 429; host={host}")])
            }
            Remote::Http { host } => errors::MEDIA_LOAD_HTTP_RATE_LIMITED(target)
                .and_details(vec![format!("HTTP 429; host={host}")]),
        },
    }
}

fn status_error(remote: &Remote, target: &str, status: u16) -> CoreError {
    let (error, host) = match remote {
        Remote::Connection { name, host } => (
            errors::MEDIA_LOAD_CONNECTION_RESPONSE_FAILED(target, name),
            host,
        ),
        Remote::Http { host } => (errors::MEDIA_LOAD_HTTP_RESPONSE_FAILED(target), host),
    };
    error.and_details(vec![format!("HTTP {status}; host={host}")])
}

fn decode_error(remote: &Remote, target: &str, detail: String) -> CoreError {
    let error = match remote {
        Remote::Connection { name, .. } => {
            errors::MEDIA_LOAD_CONNECTION_DATA_INVALID(target, name)
        }
        Remote::Http { .. } => errors::MEDIA_LOAD_HTTP_DATA_INVALID(target),
    };
    error.and_details(vec![detail])
}
