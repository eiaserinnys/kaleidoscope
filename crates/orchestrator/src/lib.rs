use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use chrono::{SecondsFormat, Utc};
use futures::{stream, Stream, StreamExt};
use kaleidoscope_contract::{
    registry::{
        self, DeviceEvent, DeviceUploadRequest, PairPollReply, PairPollRequest, PairStartReply,
        PairStartRequest, RegistryApp,
    },
    store::StoreOrigin,
    validate::parse_app_definition,
    App, AppDefinition, AppVersion, CoreError, ErrorCode, Requires, Supported,
    LEGACY_BLOCK_SET_VERSION,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use schemars::{Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex as AsyncMutex};
use uuid::Uuid;

pub(crate) fn log_core_error(error: &CoreError, status: &str) {
    let class = serde_json::to_value(error.code)
        .expect("error class serializes")
        .as_str()
        .expect("error class is a string")
        .to_owned();
    eprintln!(
        "[오류] {} 분류={} 상태={} {}",
        error.id.as_deref().unwrap_or("-"),
        class,
        status,
        error.message,
    );
}

#[cfg(test)]
fn test_definition(raw: &str) -> String {
    let definition: Value = serde_json::from_str(raw).unwrap();
    let id = definition["id"].as_str().unwrap();
    raw.replacen(
        &format!("\"id\": \"{id}\""),
        &format!("\"id\": \"test-{id}\""),
        1,
    )
}

const EVENT_BUFFER: usize = 64;

pub(crate) fn renders_on(supported: Option<&Supported>, requires: &Requires) -> bool {
    match supported {
        Some(supported) => supported.renders(requires),
        None => requires.blocks <= LEGACY_BLOCK_SET_VERSION,
    }
}

pub(crate) fn renders_definition_on(
    supported: Option<&Supported>,
    definition: &AppDefinition,
) -> bool {
    match supported {
        Some(supported) => renders_requirements(
            Some(supported),
            &effective_client_requires(definition),
            &definition.assets,
        ),
        None => {
            definition.assets.is_empty() && definition.requires.blocks <= LEGACY_BLOCK_SET_VERSION
        }
    }
}

pub(crate) fn effective_client_requires(definition: &AppDefinition) -> Requires {
    let mut requires = definition.requires.clone();
    if !kaleidoscope_contract::data::ui_uses_worker_action(definition) {
        requires.modules.remove("worker");
    }
    requires
}

pub(crate) fn app_for_client(mut app: RegistryApp, supported: Option<&Supported>) -> RegistryApp {
    if !supported
        .and_then(|support| support.modules.get("worker"))
        .is_some_and(|version| *version >= 1)
        && !kaleidoscope_contract::data::ui_uses_worker_action(&app.version.definition)
    {
        app.version.definition.worker = None;
        app.version.definition.requires.modules.remove("worker");
    }
    app.fingerprint = Some(app_fingerprint(&app));
    app
}

fn app_fingerprint(app: &RegistryApp) -> String {
    let bytes = serde_json::to_vec(&(&app.app, &app.version)).expect("레지스트리 앱 직렬화");
    sha256_hex(&bytes)[..16].to_owned()
}

fn renders_requirements(
    supported: Option<&Supported>,
    requires: &Requires,
    assets: &[kaleidoscope_contract::assets::AssetDep],
) -> bool {
    renders_on(supported, requires)
        && assets
            .iter()
            .filter(|asset| asset.id.starts_with("builtin-"))
            .all(|asset| supported.is_some_and(|supported| supported.assets.contains(asset)))
}

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

#[derive(Clone, Debug, Default)]
pub(crate) struct McpPrincipal {
    pub(crate) device_id: Option<String>,
    pub(crate) workspace_id: Option<String>,
}

struct Inner {
    db: Mutex<Connection>,
    events: broadcast::Sender<Broadcast>,
    connections: Mutex<HashMap<String, usize>>,
    shares: Mutex<share::ShareStore>,
    window_control: Mutex<window_control::ControlState>,
    store_update: Mutex<store_update::StoreUpdateState>,
    window_control_versions: Mutex<HashMap<String, Vec<u32>>>,
    device_support: Mutex<HashMap<String, Option<Supported>>>,
    layout_sync_devices: Mutex<HashSet<String>>,
    storage_devices: Mutex<HashSet<String>>,
    app_value_devices: Mutex<HashSet<String>>,
    collection_devices: Mutex<HashSet<String>>,
    device_workspaces: Mutex<HashMap<String, HashSet<String>>>,
    pairings: AsyncMutex<HashMap<String, Pairing>>,
    relay_client: std::sync::OnceLock<reqwest::Client>,
    mcp_token: String,
    db_path: Option<PathBuf>,
    workers: worker::WorkerState,
}

#[derive(Clone)]
struct Broadcast {
    event: DeviceEvent,
    open_target: Option<String>,
    strict_open_target: bool,
    account_id: Option<String>,
}

#[derive(Clone)]
struct Pairing {
    device_name: String,
    user_code: String,
    expires_at_unix: i64,
    approved: Option<(String, String)>,
}

#[derive(Debug, Serialize)]
struct AppSummary {
    id: String,
    name: String,
    description: Option<String>,
    current_version: u32,
    updated_at: String,
    builtin: bool,
    definition_available: bool,
    /// 스토어 설치 기록이 있을 때만 있다. 에이전트가 스토어 앱과 커스텀 앱을 가리는 데 쓴다.
    origin: Option<StoreOrigin>,
    /// 출처가 있고 지금 판이 설치 기준 판과 다르면 true다. upload_app으로 고친 수정본이다.
    modified: bool,
}

#[derive(Debug, Serialize)]
struct DeviceSummary {
    id: String,
    name: String,
    created_at: String,
    last_seen_at: Option<String>,
    connected: bool,
    revoked: bool,
}

impl AppState {
    pub fn open(db_path: impl AsRef<Path>, mcp_token: String) -> Result<Self, String> {
        let path = db_path.as_ref().to_path_buf();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("데이터 폴더를 만들 수 없습니다: {e}"))?;
        }
        let connection =
            Connection::open(&path).map_err(|e| format!("데이터베이스를 열 수 없습니다: {e}"))?;
        Self::from_connection(connection, mcp_token, Some(path))
    }

    #[cfg(test)]
    fn in_memory(mcp_token: &str) -> Self {
        Self::from_connection(
            Connection::open_in_memory().unwrap(),
            mcp_token.to_string(),
            None,
        )
        .unwrap()
    }

    fn from_connection(
        connection: Connection,
        mcp_token: String,
        db_path: Option<PathBuf>,
    ) -> Result<Self, String> {
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("SQLite WAL을 설정할 수 없습니다: {e}"))?;
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| format!("SQLite foreign_keys를 설정할 수 없습니다: {e}"))?;
        migrate(&connection).map_err(|e| format!("데이터베이스를 준비할 수 없습니다: {e}"))?;
        let device_workspaces = layouts::load_device_workspaces(&connection)
            .map_err(|e| format!("기기 배치를 읽을 수 없습니다: {e}"))?;
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        Ok(Self(Arc::new(Inner {
            db: Mutex::new(connection),
            events,
            connections: Mutex::new(HashMap::new()),
            shares: Mutex::new(share::ShareStore::default()),
            window_control: Mutex::new(window_control::ControlState::default()),
            store_update: Mutex::new(store_update::StoreUpdateState::default()),
            window_control_versions: Mutex::new(HashMap::new()),
            device_support: Mutex::new(HashMap::new()),
            layout_sync_devices: Mutex::new(HashSet::new()),
            storage_devices: Mutex::new(HashSet::new()),
            app_value_devices: Mutex::new(HashSet::new()),
            collection_devices: Mutex::new(HashSet::new()),
            device_workspaces: Mutex::new(device_workspaces),
            pairings: AsyncMutex::new(HashMap::new()),
            relay_client: Default::default(),
            mcp_token,
            db_path,
            workers: worker::WorkerState::default(),
        })))
    }

    pub fn db_path(&self) -> Option<&Path> {
        self.0.db_path.as_deref()
    }

    fn lock_db(&self) -> Result<std::sync::MutexGuard<'_, Connection>, CoreError> {
        self.0
            .db
            .lock()
            .map_err(|_| kaleidoscope_contract::errors::SERVER_DATABASE_LOCK_FAILED())
    }

    fn mcp_account_id(&self) -> Result<String, CoreError> {
        self.lock_db()?
            .query_row(
                "SELECT account_id FROM mcp_principal WHERE id=1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_MCP_ACCOUNT_LOOKUP_DATABASE_FAILED(),
                )
            })
    }

    fn mcp_device_ids(&self) -> HashSet<String> {
        let Ok(account_id) = self.mcp_account_id() else {
            return HashSet::new();
        };
        let Ok(db) = self.lock_db() else {
            return HashSet::new();
        };
        let Ok(mut statement) = db.prepare("SELECT id FROM devices WHERE account_id=?1") else {
            return HashSet::new();
        };
        statement
            .query_map([account_id], |row| row.get(0))
            .ok()
            .and_then(|rows| rows.collect::<rusqlite::Result<HashSet<_>>>().ok())
            .unwrap_or_default()
    }

    fn device_account_id(&self, device_id: &str) -> Result<String, CoreError> {
        self.lock_db()?
            .query_row(
                "SELECT account_id FROM devices WHERE id=?1",
                [device_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_DEVICE_ACCOUNT_LOOKUP_DATABASE_FAILED(),
                )
            })?
            .ok_or_else(|| {
                kaleidoscope_contract::errors::SERVER_DEVICE_ACCOUNT_NOT_FOUND()
                    .and_details(vec![format!("device_id: {}", device_id)])
            })
    }

    fn device_owns_workspace(
        &self,
        device_id: &str,
        workspace_id: &str,
    ) -> Result<bool, CoreError> {
        let db = self.lock_db()?;
        let owned: bool = db
            .query_row(
                "SELECT EXISTS(
                     SELECT 1 FROM devices d JOIN workspaces w ON w.account_id=d.account_id
                     WHERE d.id=?1 AND w.id=?2
                 ) OR EXISTS(
                     SELECT 1 FROM devices d JOIN legacy_workspace_owners o ON o.account_id=d.account_id
                     WHERE d.id=?1 AND o.workspace_id=?2
                       AND NOT EXISTS(SELECT 1 FROM workspaces w WHERE w.id=?2)
                 )",
                params![device_id, workspace_id],
                |row| row.get(0),
            )
            .map_err(|error| db_error_with(error, kaleidoscope_contract::errors::SERVER_DEVICE_WORKSPACE_ACCESS_DATABASE_FAILED()))?;
        Ok(owned)
    }

    fn mcp_owns_workspace(&self, workspace_id: &str) -> Result<bool, CoreError> {
        let db = self.lock_db()?;
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces w JOIN mcp_principal p ON p.account_id=w.account_id WHERE p.id=1 AND w.id=?1)",
            [workspace_id],
            |row| row.get(0),
        ).map_err(|error| db_error_with(error, kaleidoscope_contract::errors::SERVER_MCP_WORKSPACE_ACCESS_DATABASE_FAILED()))
    }

    fn device_can_render_app(&self, device_id: &str, definition: &AppDefinition) -> bool {
        let support = self
            .0
            .device_support
            .lock()
            .ok()
            .and_then(|devices| devices.get(device_id).cloned())
            .flatten();
        renders_definition_on(support.as_ref(), definition)
    }

    fn unsupported_connected_devices(
        &self,
        requires: &Requires,
        assets: &[kaleidoscope_contract::assets::AssetDep],
    ) -> Vec<String> {
        let owned_devices = self.mcp_device_ids();
        let Ok(connections) = self.0.connections.lock() else {
            return Vec::new();
        };
        let Ok(support) = self.0.device_support.lock() else {
            return Vec::new();
        };
        let mut devices: Vec<_> = connections
            .iter()
            .filter(|(_, count)| **count > 0)
            .filter(|(id, _)| owned_devices.contains(*id))
            .filter(|(id, _)| {
                !renders_requirements(support.get(*id).and_then(Option::as_ref), requires, assets)
            })
            .map(|(id, _)| id.clone())
            .collect();
        devices.sort();
        devices
    }

    fn current_apps(&self) -> Result<Vec<RegistryApp>, CoreError> {
        let db = self.lock_db()?;
        let builtin_ids: Vec<&str> = kaleidoscope_contract::builtin::BUILTIN_IDENTITIES
            .iter()
            .map(|app| app.id)
            .collect();
        let placeholders = vec!["?"; builtin_ids.len()].join(",");
        let query = format!("SELECT a.id,a.name,a.current_version,a.created_at,a.updated_at,v.definition,v.created_at,a.installation_json FROM apps a JOIN app_versions v ON v.app_id=a.id AND v.version=a.current_version WHERE a.deleted_at IS NULL AND a.id NOT IN ({placeholders}) ORDER BY a.id");
        let mut stmt = db.prepare(&query).map_err(|error| {
            db_error_with(
                error,
                kaleidoscope_contract::errors::SERVER_APP_LIST_DATABASE_FAILED(),
            )
        })?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(builtin_ids), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u32>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_APP_LIST_DATABASE_FAILED(),
                )
            })?;
        let mut apps = Vec::new();
        for row in rows {
            let (
                id,
                name,
                current_version,
                created_at,
                updated_at,
                raw_definition,
                version_created_at,
                installation_json,
            ) = row.map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_APP_LIST_DATABASE_FAILED(),
                )
            })?;
            let definition = serde_json::from_str(&raw_definition).map_err(|error| {
                kaleidoscope_contract::errors::SERVER_APP_LIST_DEFINITION_JSON_INVALID(&id)
                    .and_details(vec![error.to_string()])
            })?;
            let installation = registry_install::read_installation(installation_json, &id)?;
            apps.push(RegistryApp {
                app: App {
                    origin: installation.as_ref().map(|item| item.origin.clone()),
                    installed_version: installation.and_then(|item| item.installed_version),
                    id: id.clone(),
                    name,
                    current_version,
                    created_at,
                    updated_at,
                    fingerprint: None,
                },
                version: AppVersion {
                    app_id: id,
                    version: current_version,
                    definition,
                    created_at: version_created_at,
                },
                fingerprint: None,
            });
        }
        Ok(apps)
    }

    fn app(&self, app_id: &str, version: Option<u32>) -> Result<Option<RegistryApp>, CoreError> {
        if kaleidoscope_contract::builtin::is_builtin(app_id) {
            return Ok(None);
        }
        let db = self.lock_db()?;
        let current: Option<(String, String, u32, String, String, Option<String>)> = db
            .query_row(
                "SELECT id,name,current_version,created_at,updated_at,installation_json FROM apps WHERE id=?1 AND deleted_at IS NULL",
                [app_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(|error| db_error_with(error, kaleidoscope_contract::errors::SERVER_APP_LOOKUP_DATABASE_FAILED(app_id)))?;
        let Some((id, name, current_version, created_at, updated_at, installation_json)) = current
        else {
            return Ok(None);
        };
        let version = version.unwrap_or(current_version);
        let found: Option<(String, String)> = db
            .query_row(
                "SELECT definition,created_at FROM app_versions WHERE app_id=?1 AND version=?2",
                params![id, version],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_APP_LOOKUP_DATABASE_FAILED(&id),
                )
            })?;
        let Some((definition, version_created_at)) = found else {
            return Ok(None);
        };
        let definition = serde_json::from_str(&definition).map_err(|error| {
            kaleidoscope_contract::errors::SERVER_APP_DEFINITION_JSON_INVALID(&id)
                .and_details(vec![error.to_string()])
        })?;
        let installation = registry_install::read_installation(installation_json, &id)?;
        Ok(Some(RegistryApp {
            app: App {
                origin: installation.as_ref().map(|item| item.origin.clone()),
                installed_version: installation.and_then(|item| item.installed_version),
                id: id.clone(),
                name,
                current_version,
                created_at,
                updated_at,
                fingerprint: None,
            },
            version: AppVersion {
                app_id: id,
                version,
                definition,
                created_at: version_created_at,
            },
            fingerprint: None,
        }))
    }

    fn deleted_app_ids(&self) -> Result<Vec<String>, CoreError> {
        let db = self.lock_db()?;
        let mut stmt = db
            .prepare("SELECT id FROM apps WHERE deleted_at IS NOT NULL ORDER BY id")
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_APP_LIST_DATABASE_FAILED(),
                )
            })?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_APP_LIST_DATABASE_FAILED(),
                )
            })?;
        let ids = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_APP_LIST_DATABASE_FAILED(),
                )
            })?;
        Ok(ids
            .into_iter()
            .filter(|id| !kaleidoscope_contract::builtin::is_builtin(id))
            .collect())
    }

    fn list_apps(&self) -> Result<Vec<AppSummary>, CoreError> {
        self.current_apps().map(|apps| {
            let mut summaries: Vec<_> = apps
                .into_iter()
                .map(|row| AppSummary {
                    builtin: false,
                    definition_available: true,
                    modified: row.app.origin.is_some()
                        && row.app.installed_version != Some(row.app.current_version),
                    origin: row.app.origin,
                    id: row.app.id,
                    name: row.app.name,
                    description: row.version.definition.description,
                    current_version: row.app.current_version,
                    updated_at: row.app.updated_at,
                })
                .collect();
            summaries.extend(
                kaleidoscope_contract::builtin::BUILTIN_IDENTITIES
                    .iter()
                    .map(|identity| AppSummary {
                        id: identity.id.into(),
                        name: identity.name.into(),
                        description: None,
                        current_version: identity.version,
                        updated_at: identity.updated_at.into(),
                        builtin: true,
                        definition_available: false,
                        origin: None,
                        modified: false,
                    }),
            );
            summaries.sort_by(|a, b| a.id.cmp(&b.id));
            summaries
        })
    }

    fn authenticate_device(&self, token: &str) -> Result<Option<(String, String)>, CoreError> {
        let digest = sha256_hex(token.as_bytes());
        self.lock_db()?
            .query_row(
                "SELECT id,name FROM devices WHERE token_sha256=?1 AND revoked_at IS NULL",
                [digest],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_DEVICE_AUTH_DATABASE_FAILED(),
                )
            })
    }

    fn touch_device(&self, id: &str) -> Result<(), CoreError> {
        self.lock_db()?
            .execute(
                "UPDATE devices SET last_seen_at=?2 WHERE id=?1 AND revoked_at IS NULL",
                params![id, timestamp()],
            )
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_DEVICE_LAST_SEEN_DATABASE_FAILED(),
                )
            })?;
        Ok(())
    }

    fn is_revoked(&self, id: &str) -> bool {
        self.lock_db()
            .ok()
            .and_then(|db| {
                db.query_row("SELECT revoked_at FROM devices WHERE id=?1", [id], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .optional()
                .ok()
                .flatten()
            })
            .flatten()
            .is_some()
    }

    fn device_summaries(&self) -> Result<Vec<DeviceSummary>, CoreError> {
        let db = self.lock_db()?;
        let account_id: String = db
            .query_row(
                "SELECT account_id FROM mcp_principal WHERE id=1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_DEVICE_LIST_DATABASE_FAILED(),
                )
            })?;
        let mut stmt = db.prepare("SELECT id,name,created_at,last_seen_at,revoked_at FROM devices WHERE account_id=?1 ORDER BY created_at,id").map_err(|error| db_error_with(error, kaleidoscope_contract::errors::SERVER_DEVICE_LIST_DATABASE_FAILED()))?;
        let connected = self.0.connections.lock().map_err(|_| {
            kaleidoscope_contract::errors::SERVER_DEVICE_LIST_CONNECTION_STATE_LOCK_FAILED()
        })?;
        let rows = stmt
            .query_map([account_id], |r| {
                let id: String = r.get(0)?;
                let revoked: Option<String> = r.get(4)?;
                Ok(DeviceSummary {
                    connected: !revoked.is_some() && connected.get(&id).copied().unwrap_or(0) > 0,
                    id,
                    name: r.get(1)?,
                    created_at: r.get(2)?,
                    last_seen_at: r.get(3)?,
                    revoked: revoked.is_some(),
                })
            })
            .map_err(|error| {
                db_error_with(
                    error,
                    kaleidoscope_contract::errors::SERVER_DEVICE_LIST_DATABASE_FAILED(),
                )
            })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|error| {
            db_error_with(
                error,
                kaleidoscope_contract::errors::SERVER_DEVICE_LIST_DATABASE_FAILED(),
            )
        })
    }

    fn revoke_device(&self, id: &str) -> Result<bool, CoreError> {
        let changed = {
            let db = self.lock_db()?;
            let account_id: String = db
                .query_row(
                    "SELECT account_id FROM mcp_principal WHERE id=1",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| {
                    db_error_with(
                        error,
                        kaleidoscope_contract::errors::SERVER_DEVICE_REVOKE_DATABASE_FAILED(),
                    )
                })?;
            let changed = db
                .execute(
                    "UPDATE devices SET revoked_at=COALESCE(revoked_at,?3) WHERE id=?1 AND account_id=?2",
                    params![id, account_id, timestamp()],
                )
                .map_err(|error| db_error_with(error, kaleidoscope_contract::errors::SERVER_DEVICE_REVOKE_DATABASE_FAILED()))?;
            // 지운 기기의 배치 보고는 지운다(저장소 판 올림과 같은 규칙). 남겨 두면 작업 조회가 그 기기를
            // 「가장 최근에 그 작업을 본 기기」로 골라 에이전트가 끊긴 시험 쉘의 화면을 읽는다.
            db.execute("DELETE FROM device_layouts WHERE device_id=?1 AND EXISTS(SELECT 1 FROM devices WHERE id=?1 AND account_id=?2)", params![id, account_id])
                .map_err(|error| db_error_with(error, kaleidoscope_contract::errors::SERVER_DEVICE_REVOKE_DATABASE_FAILED()))?;
            changed
        };
        self.refresh_device_workspaces()?;
        if changed > 0 {
            self.delete_device_shared_views(id);
            self.window_control_device_disconnected(id);
            self.store_update_device_disconnected(id);
        }
        Ok(changed > 0)
    }
}

pub fn router(state: AppState) -> Router {
    http::router(state)
}

mod embedded;
mod transfer;
pub use embedded::{load_or_create_token, EmbeddedConfig, EmbeddedServer};

mod app_delete;
mod app_comments;
mod app_comments_http;
mod app_comments_write;
mod app_storage;
mod app_storage_context;
mod app_storage_http;
mod app_values;
mod assets;
mod backup;
mod builtin_specs;
mod collection_storage;
mod connection_relay;
mod connections;
mod device_stream;
mod http;
mod layout_changes;
mod layouts;
mod mcp;
mod pairing;
mod preferences;
mod preview;
mod publish;
mod publish_transaction;
mod registry_install;
#[cfg(test)]
mod registry_install_tests;
mod share;
mod storage;
mod store_update;
mod storage_items;
mod storage_scope_migration;
mod storage_target;
mod window_control;
#[cfg(test)]
mod store_update_tests;
#[cfg(test)]
mod window_control_tests;
pub mod worker;
mod worker_bridge;
mod worker_http;
mod worker_process;
mod worker_schedule;
mod worker_webhook;
mod workspace_queries;

pub use backup::{backup_loop, backup_once};
use storage::*;

#[cfg(test)]
mod account_tests;
#[cfg(test)]
mod app_storage_tests;
#[cfg(test)]
mod app_values_tests;
#[cfg(test)]
mod asset_tests;
#[cfg(test)]
#[path = "layout_store_tests.rs"]
mod layout_store_tests;
#[cfg(test)]
#[path = "layout_sync_tests.rs"]
mod layout_sync_tests;
#[cfg(test)]
mod server_exclusion_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod worker_tests;

#[cfg(test)]
mod transfer_tests;

#[cfg(test)]
mod preferences_tests;

#[cfg(test)]
mod app_comments_tests;
