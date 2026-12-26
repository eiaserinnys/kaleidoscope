use super::*;
use crate::logins::LoginEntry;
use base64::{engine::general_purpose::STANDARD, Engine};
use kaleidoscope_contract::data::{MediaData, MediaRef, ResourceMediaRef};
use kaleidoscope_contract::registry::{ConnectionInfo, ConnectionKind};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone)]
struct MockResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockResponse {
    fn json(status: u16, body: String) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.into_bytes(),
        }
    }

    fn ok(headers: &[(&str, &str)], body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body,
        }
    }

    fn status(status: u16, headers: &[(&str, &str)]) -> Self {
        Self {
            status,
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl RecordedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

struct MockState {
    responses: VecDeque<MockResponse>,
    requests: Vec<RecordedRequest>,
}

struct MockServer {
    base_url: String,
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start(responses: Vec<MockResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MockState {
            responses: responses.into(),
            requests: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_state = state.clone();
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let request = read_http_request(&mut stream);
                        let response = {
                            let mut state = thread_state.lock().unwrap();
                            state.requests.push(request);
                            state.responses.pop_front()
                        };
                        let response = response.unwrap_or_else(|| MockResponse {
                            status: 500,
                            headers: vec![("Content-Type".into(), "text/plain".into())],
                            body: "unexpected request".as_bytes().to_vec(),
                        });
                        write_http_response(&mut stream, &response);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://{address}"),
            state,
            stop,
            thread: Some(thread),
        }
    }

    fn push(&self, response: MockResponse) {
        self.state.lock().unwrap().responses.push_back(response);
    }

    fn request_count(&self) -> usize {
        self.state.lock().unwrap().requests.len()
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().unwrap().requests.clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> RecordedRequest {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let header_end = loop {
        let read = stream.read(&mut buffer).unwrap();
        assert_ne!(read, 0, "request ended before headers arrived");
        bytes.extend_from_slice(&buffer[..read]);
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break index + 4;
        }
    };
    let header_text = String::from_utf8_lossy(&bytes[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    while bytes.len() < header_end + length {
        let read = stream.read(&mut buffer).unwrap();
        assert_ne!(read, 0, "request ended before body arrived");
        bytes.extend_from_slice(&buffer[..read]);
    }
    RecordedRequest {
        method,
        target,
        headers,
        body: bytes[header_end..header_end + length].to_vec(),
    }
}

fn write_http_response(stream: &mut TcpStream, response: &MockResponse) {
    let reason = match response.status {
        200 => "OK",
        304 => "Not Modified",
        404 => "Not Found",
        _ => "Response",
    };
    let mut head = format!("HTTP/1.1 {} {reason}\r\n", response.status);
    let mut has_length = false;
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-length") {
            has_length = true;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !has_length && response.status != 304 {
        head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(&response.body).unwrap();
    stream.flush().unwrap();
}

#[derive(Default)]
struct RecordingOpener {
    opened: Mutex<Vec<PathBuf>>,
    revealed: Mutex<Vec<PathBuf>>,
}

impl crate::AttachmentOpener for RecordingOpener {
    fn open(&self, path: &Path) -> std::io::Result<()> {
        self.opened.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }

    fn reveal(&self, path: &Path) -> std::io::Result<()> {
        self.revealed.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
}

fn pas_definition() -> String {
    include_str!("../../../../examples/workspace-pas-v2.json").to_string()
}

fn open_pas_core(
    base: &str,
    temp: &TempDir,
    opener: Arc<dyn crate::AttachmentOpener>,
) -> (Core, Arc<FakeRegistryClient>, String) {
    let client = registry_client();
    let host = Arc::new(FakeHost::default());
    let core = open_core_with_attachment_opener(
        &temp.path().join("data"),
        vec![pas_definition()],
        &host,
        client.clone(),
        opener,
    );
    *core.inner.connections.lock().unwrap() = vec![ConnectionInfo {
        name: "conversation".into(),
        kind: ConnectionKind::Oauth,
        base_url: base.into(),
        writable: true,
        paths: vec![],
        issuer: None,
        scopes: None,
        resource: None,
    }];
    core.inner
        .login_store
        .store(
            "conversation",
            LoginEntry {
                issuer: base.into(),
                client_id: None,
                redirect_port: None,
                scopes: None,
                access_token: Some("access".into()),
                refresh_token: None,
                expires_at: None,
            },
        )
        .unwrap();
    mark_connected(&core);
    mark_layout_synced(&core);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "workspace-pas-v2");
    (core, client, window)
}

fn set_attached_thread(client: &FakeRegistryClient, thread_id: &str) {
    let entry = json!({
        "connection": "conversation",
        "namespace": "bucket/attached",
        "external_key": thread_id,
        "thread_id": thread_id,
        "created_at": "2026-11-08T12:00:00Z",
        "attached": true
    });
    *client.storage_value.lock().unwrap() = Some((entry, "rev-1".into()));
}

fn thread_info_json(thread_id: &str) -> String {
    json!({
        "thread": {
            "id": thread_id,
            "external": {"namespace": "bucket/attached", "key": thread_id},
            "title": "연결한 대화",
            "model": {"id": "model-a", "label": "모델 A"},
            "created_at": "2026-11-08T12:00:00Z",
            "archived": false
        },
        "busy": false,
        "tool": null,
        "current_model": null
    })
    .to_string()
}

fn media_definition() -> String {
    json!({
        "id": "media-cache-test",
        "name": "미디어 캐시 시험",
        "requires": {"blocks": 4, "modules": {"connection": 1}},
        "permissions": [
            {"module": "connection", "id": "api", "connection": "conversation", "access": "read", "label": "API"},
            {"module": "connection", "id": "other-api", "connection": "other", "access": "read", "label": "다른 API"}
        ],
        "state": {},
        "ui": {"type": "text", "value": "시험"}
    })
    .to_string()
}

fn open_media_core(
    base: &str,
    data_dir: &Path,
    cache_dir: Option<PathBuf>,
) -> (Core, String) {
    let client = registry_client();
    let host = Arc::new(FakeHost::default());
    let core = Core::open_with_client_and_opener(
        CoreConfig {
            media_origin: None,
            cache_dir,
            embedded_server: None,
            data_dir: data_dir.to_path_buf(),
            seed_definitions: vec![media_definition()],
            server_url: "https://registry.test".into(),
            device_name: "test-device".into(),
        },
        host,
        client,
        Arc::new(RecordingOpener::default()),
    )
    .unwrap();
    *core.inner.connections.lock().unwrap() = vec![
        ConnectionInfo {
            name: "conversation".into(),
            kind: ConnectionKind::Oauth,
            base_url: base.into(),
            writable: true,
            paths: vec![],
            issuer: None,
            scopes: None,
            resource: None,
        },
        ConnectionInfo {
            name: "other".into(),
            kind: ConnectionKind::Oauth,
            base_url: base.into(),
            writable: true,
            paths: vec![],
            issuer: None,
            scopes: None,
            resource: None,
        },
    ];
    for connection in ["conversation", "other"] {
        core.inner
            .login_store
            .store(
                connection,
                LoginEntry {
                    issuer: base.into(),
                    client_id: None,
                    redirect_port: None,
                    scopes: None,
                    access_token: Some("access".into()),
                    refresh_token: None,
                    expires_at: None,
                },
            )
            .unwrap();
    }
    mark_connected(&core);
    mark_layout_synced(&core);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "media-cache-test");
    (core, window)
}

fn fetch_media(
    core: &Core,
    window: &str,
    permission: &str,
    path: &str,
    query: BTreeMap<String, String>,
) -> CoreReply {
    core.handle(CoreRequest::DataMedia {
        window_id: window.into(),
        media: MediaRef::Resource(ResourceMediaRef {
            permission: permission.into(),
            path: path.into(),
            query,
            crop: None,
        }),
        max_px: None,
    })
    .unwrap()
}

fn media_of(reply: CoreReply) -> MediaData {
    match reply {
        CoreReply::DataMedia { media } => media,
        other => panic!("unexpected media reply: {other:?}"),
    }
}

fn cache_files(cache_dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(cache_dir.join("media-cache"))
        .map(|directory| {
            directory
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|value| value.to_str()) == Some(extension))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

#[test]
fn immutable_media_persists_across_cache_instances_and_reuses_disk() {
    let png = test_png(8, 8);
    let server = MockServer::start(vec![MockResponse::ok(
        &[
            ("Content-Type", "image/png"),
            ("Cache-Control", "public, max-age=3600, immutable"),
            ("ETag", "\"etag-1\""),
        ],
        png.clone(),
    )]);
    let temp = TempDir::new().unwrap();
    let cache_dir = temp.path().join("cache");
    {
        let (core, window) = open_media_core(
            &server.base_url,
            &temp.path().join("data-1"),
            Some(cache_dir.clone()),
        );
        let media = media_of(fetch_media(
            &core,
            &window,
            "api",
            "/api/attachments/a1/content",
            BTreeMap::new(),
        ));
        assert_eq!(STANDARD.decode(&media.data_base64).unwrap(), png);
        assert_eq!(server.request_count(), 1);
        let metas = cache_files(&cache_dir, "json");
        assert_eq!(metas.len(), 1);
        let meta: Value = serde_json::from_slice(&fs::read(&metas[0]).unwrap()).unwrap();
        assert_eq!(meta["content_type"], "image/png");
        assert_eq!(meta["etag"], "\"etag-1\"");
        assert_eq!(meta["immutable"], true);
        assert_eq!(meta["size"], png.len());
        assert!(meta["expires_at_ms"].as_u64().is_some());
        assert!(meta["last_accessed_ms"].as_u64().is_some());
        let bins = cache_files(&cache_dir, "bin");
        assert_eq!(bins.len(), 1);
        assert_eq!(fs::read(&bins[0]).unwrap(), png);
    }
    let (core, window) = open_media_core(
        &server.base_url,
        &temp.path().join("data-2"),
        Some(cache_dir),
    );
    let media = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/a1/content",
        BTreeMap::new(),
    ));
    assert_eq!(STANDARD.decode(&media.data_base64).unwrap(), png);
    assert_eq!(
        server.request_count(),
        1,
        "restarted cache should serve immutable media from disk"
    );
}

#[test]
fn attachment_cache_key_drops_context_and_isolates_connections() {
    let png = test_png(8, 8);
    let other_png = test_png(10, 10);
    let server = MockServer::start(vec![
        MockResponse::ok(
            &[
                ("Content-Type", "image/png"),
                ("Cache-Control", "max-age=3600"),
            ],
            png.clone(),
        ),
        MockResponse::ok(
            &[
                ("Content-Type", "image/png"),
                ("Cache-Control", "max-age=3600"),
            ],
            other_png.clone(),
        ),
    ]);
    let temp = TempDir::new().unwrap();
    let (core, window) = open_media_core(
        &server.base_url,
        &temp.path().join("data"),
        Some(temp.path().join("cache")),
    );
    let query = BTreeMap::from([
        ("context_type".into(), "card".into()),
        ("context_id".into(), "card-1".into()),
        ("variant".into(), "thumb".into()),
        ("id".into(), "a1".into()),
    ]);
    let other_context = BTreeMap::from([
        ("context_id".into(), "window-2".into()),
        ("variant".into(), "thumb".into()),
        ("context_type".into(), "window".into()),
        ("id".into(), "a1".into()),
    ]);
    let first = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/a1/content",
        query.clone(),
    ));
    assert_eq!(STANDARD.decode(&first.data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 1);
    let second = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/a1/content",
        other_context,
    ));
    assert_eq!(STANDARD.decode(&second.data_base64).unwrap(), png);
    assert_eq!(
        server.request_count(),
        1,
        "context query changes should share the attachment cache key"
    );
    let other = media_of(fetch_media(
        &core,
        &window,
        "other-api",
        "/api/attachments/a1/content",
        query.clone(),
    ));
    assert_eq!(STANDARD.decode(&other.data_base64).unwrap(), other_png);
    assert_eq!(
        server.request_count(),
        2,
        "different connections must not share the cache key"
    );
    let again = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/a1/content",
        query,
    ));
    assert_eq!(STANDARD.decode(&again.data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 2);
}

#[test]
fn expired_etag_revalidates_with_if_none_match_and_reuses_bytes_on_304() {
    let png = test_png(8, 8);
    let server = MockServer::start(vec![
        MockResponse::ok(
            &[
                ("Content-Type", "image/png"),
                ("Cache-Control", "max-age=0"),
                ("ETag", "\"etag-v1\""),
            ],
            png.clone(),
        ),
        MockResponse::status(
            304,
            &[
                ("Cache-Control", "max-age=3600"),
                ("ETag", "\"etag-v1\""),
            ],
        ),
    ]);
    let temp = TempDir::new().unwrap();
    let cache_dir = temp.path().join("cache");
    let (core, window) = open_media_core(
        &server.base_url,
        &temp.path().join("data"),
        Some(cache_dir.clone()),
    );
    let first = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/e1/content",
        BTreeMap::new(),
    ));
    assert_eq!(STANDARD.decode(&first.data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 1);
    let metas = cache_files(&cache_dir, "json");
    assert_eq!(metas.len(), 1);
    let bins = cache_files(&cache_dir, "bin");
    assert_eq!(bins.len(), 1);
    assert_eq!(fs::read(&bins[0]).unwrap(), png);
    let before: Value = serde_json::from_slice(&fs::read(&metas[0]).unwrap()).unwrap();
    let second = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/e1/content",
        BTreeMap::new(),
    ));
    assert_eq!(STANDARD.decode(&second.data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 2);
    let requests = server.requests();
    assert_eq!(requests[1].header("if-none-match"), Some("\"etag-v1\""));
    let after: Value = serde_json::from_slice(&fs::read(&metas[0]).unwrap()).unwrap();
    assert!(
        after["expires_at_ms"].as_u64().unwrap() > before["expires_at_ms"].as_u64().unwrap()
    );
    assert_eq!(after["etag"], "\"etag-v1\"");
    assert_eq!(after["content_type"], "image/png");
    assert_eq!(fs::read(&bins[0]).unwrap(), png);
    let third = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/e1/content",
        BTreeMap::new(),
    ));
    assert_eq!(STANDARD.decode(&third.data_base64).unwrap(), png);
    assert_eq!(
        server.request_count(),
        2,
        "revalidated metadata should make the entry fresh"
    );
}

#[test]
fn no_store_response_is_not_written_to_disk_and_fetched_again() {
    let png = test_png(8, 8);
    let server = MockServer::start(vec![
        MockResponse::ok(
            &[
                ("Content-Type", "image/png"),
                ("Cache-Control", "no-store"),
            ],
            png.clone(),
        ),
        MockResponse::ok(
            &[
                ("Content-Type", "image/png"),
                ("Cache-Control", "no-store"),
            ],
            png.clone(),
        ),
    ]);
    let temp = TempDir::new().unwrap();
    let cache_dir = temp.path().join("cache");
    let (core, window) = open_media_core(
        &server.base_url,
        &temp.path().join("data"),
        Some(cache_dir.clone()),
    );
    let first = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/n1/content",
        BTreeMap::new(),
    ));
    assert_eq!(STANDARD.decode(&first.data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 1);
    let files = fs::read_dir(cache_dir.join("media-cache"))
        .map(|directory| directory.flatten().count())
        .unwrap_or(0);
    assert_eq!(files, 0, "no-store response must not create disk cache files");
    let second = media_of(fetch_media(
        &core,
        &window,
        "api",
        "/api/attachments/n1/content",
        BTreeMap::new(),
    ));
    assert_eq!(STANDARD.decode(&second.data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 2);
}

#[test]
fn conversation_attachment_repeat_and_open_use_cache_without_second_network() {
    let thread_id = "thread-1";
    let png = test_png(8, 8);
    let mut responses = Vec::new();
    for _ in 0..4 {
        responses.push(MockResponse::json(200, thread_info_json(thread_id)));
        responses.push(MockResponse::ok(
            &[
                ("Content-Type", "image/png"),
                ("Content-Disposition", "attachment; filename*=UTF-8''image.png"),
            ],
            png.clone(),
        ));
    }
    let server = MockServer::start(responses);
    let temp = TempDir::new().unwrap();
    let opener = Arc::new(RecordingOpener::default());
    let (core, registry, window) = open_pas_core(&server.base_url, &temp, opener.clone());
    set_attached_thread(&registry, thread_id);

    let attachment_request = || CoreRequest::ConversationAttachment {
        window_id: window.clone(),
        item_id: "item-1".into(),
        attachment_id: "att-1".into(),
    };
    let first = core.handle(attachment_request()).unwrap();
    let CoreReply::ConversationAttachment {
        name,
        mime,
        data_base64,
    } = first
    else {
        panic!("unexpected attachment reply: {first:?}");
    };
    assert_eq!(name, "image.png");
    assert_eq!(mime, "image/png");
    assert_eq!(STANDARD.decode(&data_base64).unwrap(), png);
    assert_eq!(server.request_count(), 2);

    let second = core.handle(attachment_request()).unwrap();
    let CoreReply::ConversationAttachment {
        name,
        mime,
        data_base64,
    } = second
    else {
        panic!("unexpected attachment reply: {second:?}");
    };
    assert_eq!(name, "image.png");
    assert_eq!(mime, "image/png");
    assert_eq!(STANDARD.decode(&data_base64).unwrap(), png);
    assert_eq!(
        server.request_count(),
        2,
        "repeated conversation attachment fetch should not hit the network"
    );

    let open = core
        .handle(CoreRequest::ConversationAttachmentOpen {
            window_id: window.clone(),
            item_id: "item-1".into(),
            attachment_id: "att-1".into(),
        })
        .unwrap();
    assert!(matches!(open, CoreReply::ConversationAttachmentOpen {}));
    assert_eq!(
        server.request_count(),
        2,
        "opening a cached attachment should not hit the network"
    );
    let key = format!(
        "{:x}",
        Sha256::digest(format!("item-1\0att-1").as_bytes())
    );
    let attachment_dir = temp.path().join("data").join("attachments").join(&key);
    let written = attachment_dir.join("image.png");
    assert_eq!(fs::read(&written).unwrap(), png);
    assert_eq!(opener.opened.lock().unwrap().as_slice(), &[written.clone()]);

    assert!(matches!(
        core.handle(CoreRequest::ConversationAttachmentOpen {
            window_id: window.clone(),
            item_id: "item-1".into(),
            attachment_id: "att-1".into(),
        })
        .unwrap(),
        CoreReply::ConversationAttachmentOpen {}
    ));
    assert_eq!(
        server.request_count(),
        2,
        "reopening an already written attachment should reuse its file"
    );
    assert_eq!(opener.opened.lock().unwrap().len(), 2);

    let existing_key = format!(
        "{:x}",
        Sha256::digest(format!("item-2\0att-2").as_bytes())
    );
    let existing_dir = temp
        .path()
        .join("data")
        .join("attachments")
        .join(&existing_key);
    fs::create_dir_all(&existing_dir).unwrap();
    let existing_file = existing_dir.join("pre.txt");
    fs::write(&existing_file, b"stored earlier").unwrap();
    assert!(matches!(
        core.handle(CoreRequest::ConversationAttachmentOpen {
            window_id: window,
            item_id: "item-2".into(),
            attachment_id: "att-2".into(),
        })
        .unwrap(),
        CoreReply::ConversationAttachmentOpen {}
    ));
    assert_eq!(
        server.request_count(),
        2,
        "an existing attachment file should be reused without the network"
    );
    assert_eq!(opener.opened.lock().unwrap().last().unwrap(), &existing_file);
    assert_eq!(fs::read(&existing_file).unwrap(), b"stored earlier");
}
