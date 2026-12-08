use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use uuid::Uuid;

use kaleidoscope_contract::{
    errors, migrate_window_state, AppVersion, CoreError, DeviceState, SharedState,
};

mod flusher;
pub(crate) use flusher::{start_flusher, StorageFlusher};

const FORMAT: u32 = 1;
const VERSIONS_FILE: &str = "app-versions.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct LinkFile {
    #[serde(default)]
    pub(crate) revoked: bool,
    #[serde(default)]
    pub(crate) mode: kaleidoscope_contract::ServerMode,
    pub(crate) format: u32,
    pub(crate) server_url: String,
    pub(crate) device_id: String,
    pub(crate) device_name: String,
    pub(crate) token: String,
}

#[derive(Default, Serialize, Deserialize)]
struct SharedFile {
    format: u32,
    #[serde(flatten)]
    shared: SharedState,
}

#[derive(Serialize)]
struct VersionsFile<'a> {
    format: u32,
    app_versions: &'a [AppVersion],
}

#[derive(Default, Serialize, Deserialize)]
struct DeviceFile {
    format: u32,
    #[serde(flatten)]
    device: DeviceState,
}

pub(crate) fn load_shared(data_dir: &Path) -> Result<SharedState, CoreError> {
    let path = data_dir.join("state.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SharedState::default())
        }
        Err(error) => {
            return Err(errors::DESK_LOCAL_STATE_READ_FAILED(path.display())
                .and_details(vec![error.to_string()]));
        }
    };
    let raw: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(raw) => raw,
        Err(_) => return recover_shared_state(&path),
    };
    let serde_json::Value::Object(mut root) = raw else {
        return recover_shared_state(&path);
    };
    let inline_versions =
        match root.insert("app_versions".into(), serde_json::Value::Array(Vec::new())) {
            Some(serde_json::Value::Array(versions)) => Some(versions),
            Some(_) => return recover_shared_state(&path),
            None => None,
        };
    let mut file: SharedFile = match serde_json::from_value(serde_json::Value::Object(root)) {
        Ok(file) => file,
        Err(_) => return recover_shared_state(&path),
    };
    if file.format != FORMAT {
        return recover_shared_state(&path);
    }

    let (versions_path, raw_versions) = match inline_versions {
        Some(versions) => (path, versions),
        None => {
            let versions_path = data_dir.join(VERSIONS_FILE);
            let versions = load_versions(&versions_path)?;
            (versions_path, versions)
        }
    };
    let mut versions = Vec::new();
    let mut skipped_versions = Vec::new();
    for raw_version in raw_versions {
        match serde_json::from_value::<AppVersion>(raw_version.clone()) {
            Ok(version) => versions.push(version),
            Err(reason) => {
                let app_id = raw_version
                    .get("app_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("알 수 없음");
                let version_number = raw_version
                    .get("version")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|version| u32::try_from(version).ok())
                    .unwrap_or_default();
                let error = errors::DESK_LOCAL_STATE_APP_VERSION_SKIPPED(
                    versions_path.display(),
                    app_id,
                    version_number,
                    reason,
                );
                eprintln!(
                    "{}: {}",
                    error
                        .id
                        .as_deref()
                        .unwrap_or("DESK_LOCAL_STATE_APP_VERSION_SKIPPED"),
                    error.message
                );
                if app_id != "알 수 없음" && version_number != 0 {
                    skipped_versions.push((app_id.to_owned(), version_number));
                }
            }
        }
    }
    file.shared.app_versions = Arc::new(versions);
    repair_windows_for_skipped_versions(&mut file.shared, &skipped_versions);
    for desktop in &mut file.shared.desktops {
        desktop.sharing.clear();
    }
    Ok(file.shared)
}

fn load_versions(path: &Path) -> Result<Vec<serde_json::Value>, CoreError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(errors::DESK_LOCAL_STATE_READ_FAILED(path.display())
                .and_details(vec![error.to_string()]));
        }
    };
    if let Ok(serde_json::Value::Object(mut root)) = serde_json::from_slice(&bytes) {
        if root.get("format").and_then(serde_json::Value::as_u64) == Some(FORMAT.into()) {
            if let Some(serde_json::Value::Array(versions)) = root.remove("app_versions") {
                return Ok(versions);
            }
        }
    }
    move_broken_if_present(path, VERSIONS_FILE)?;
    Ok(Vec::new())
}

fn recover_shared_state(path: &Path) -> Result<SharedState, CoreError> {
    move_broken_if_present(path, "state.json")?;
    Ok(SharedState::default())
}

fn repair_windows_for_skipped_versions(
    shared: &mut SharedState,
    skipped_versions: &[(String, u32)],
) {
    for (app_id, skipped_version) in skipped_versions {
        let builtin = crate::builtin::builtin_app(app_id);
        let replacement = builtin.as_ref().map(|row| row.version.clone()).or_else(|| {
            shared
                .app_versions
                .iter()
                .filter(|version| version.app_id == *app_id)
                .max_by_key(|version| version.version)
                .cloned()
        });
        let Some(replacement) = replacement else {
            continue;
        };
        for window in shared
            .windows
            .iter_mut()
            .filter(|window| window.app_id == *app_id && window.app_version == *skipped_version)
        {
            window.state = migrate_window_state(&replacement.definition, &window.state);
            window.app_version = replacement.version;
            window.updated_at = replacement.created_at.clone();
        }
        if builtin.is_none() {
            if let Some(app) = shared.apps.iter_mut().find(|app| app.id == *app_id) {
                if app.current_version == *skipped_version {
                    app.name = replacement.definition.name.clone();
                    app.current_version = replacement.version;
                    app.updated_at = replacement.created_at;
                    app.fingerprint = None;
                }
            }
        }
    }
}

pub(crate) fn load_device(data_dir: &Path) -> Result<DeviceState, CoreError> {
    let path = data_dir.join("device.json");
    let file: DeviceFile = load_file(&path, "device.json")?;
    if file.format == FORMAT {
        Ok(file.device)
    } else {
        move_broken_if_present(&path, "device.json")?;
        Ok(DeviceState::default())
    }
}

pub(crate) fn load_link(data_dir: &Path) -> Result<Option<LinkFile>, CoreError> {
    let path = data_dir.join("link.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(errors::DESK_LOCAL_LINK_READ_FAILED(path.display())
                .and_details(vec![error.to_string()]))
        }
    };

    match serde_json::from_slice::<LinkFile>(&bytes) {
        Ok(file) if file.format == FORMAT => Ok(Some(file)),
        _ => {
            move_broken_if_present(&path, "link.json")?;
            Ok(None)
        }
    }
}

pub(crate) fn save_link(data_dir: &Path, link: &LinkFile) -> Result<(), CoreError> {
    save_atomic(&data_dir.join("link.json"), link)
}

pub(crate) fn remove_link(data_dir: &Path) -> Result<(), CoreError> {
    match fs::remove_file(data_dir.join("link.json")) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(errors::DESK_LOCAL_LINK_REMOVE_FAILED(
            data_dir.join("link.json").display(),
        )
        .and_details(vec![error.to_string()])),
    }
}

pub(crate) fn load_file<T: DeserializeOwned + Default>(
    path: &Path,
    file_name: &str,
) -> Result<T, CoreError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => {
            return Err(errors::DESK_LOCAL_STATE_READ_FAILED(path.display())
                .and_details(vec![error.to_string()]));
        }
    };

    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(value),
        Err(_) => {
            let broken_path = broken_path(path, file_name);
            fs::rename(path, broken_path).map_err(|error| recovery_rename_error(error, path))?;
            Ok(T::default())
        }
    }
}

fn broken_path(path: &Path, file_name: &str) -> PathBuf {
    let timestamp = Utc::now().format("%Y%m%dT%H%M%SZ");
    path.with_file_name(format!("{file_name}.broken-{timestamp}"))
}

fn move_broken_if_present(path: &Path, file_name: &str) -> Result<(), CoreError> {
    if path.exists() {
        fs::rename(path, broken_path(path, file_name))
            .map_err(|error| recovery_rename_error(error, path))?;
    }
    Ok(())
}

pub(crate) fn save_state(
    data_dir: &Path,
    shared: &SharedState,
    device: &DeviceState,
) -> Result<(), CoreError> {
    save_shared(data_dir, shared, &mut None)?;
    save_device(data_dir, device)
}

/// `saved_versions`는 이 폴더에 마지막으로 쓴 앱 정의다. 그대로면 정의 파일을 다시 쓰지 않는다.
fn save_shared(
    data_dir: &Path,
    shared: &SharedState,
    saved_versions: &mut Option<Arc<Vec<AppVersion>>>,
) -> Result<(), CoreError> {
    let versions = &shared.app_versions;
    if !saved_versions
        .as_ref()
        .is_some_and(|saved| Arc::ptr_eq(saved, versions))
    {
        write_atomic(
            &data_dir.join(VERSIONS_FILE),
            serde_json::to_vec(&VersionsFile {
                format: FORMAT,
                app_versions: versions,
            }),
        )?;
        *saved_versions = Some(Arc::clone(versions));
    }
    let state = serde_json::to_value(SharedFile {
        format: FORMAT,
        shared: SharedState {
            app_versions: Default::default(),
            ..shared.clone()
        },
    })
    .map(|mut state| {
        if let Some(root) = state.as_object_mut() {
            root.remove("app_versions");
        }
        state
    });
    write_atomic(
        &data_dir.join("state.json"),
        state.and_then(|state| serde_json::to_vec(&state)),
    )
}

fn save_device(data_dir: &Path, device: &DeviceState) -> Result<(), CoreError> {
    save_atomic(
        &data_dir.join("device.json"),
        &DeviceFile {
            format: FORMAT,
            device: device.clone(),
        },
    )
}

pub(crate) fn save_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
    write_atomic(path, serde_json::to_vec_pretty(value))
}

fn write_atomic(path: &Path, serialized: serde_json::Result<Vec<u8>>) -> Result<(), CoreError> {
    let bytes = serialized.map_err(|error| {
        errors::DESK_LOCAL_STATE_SERIALIZE_FAILED().and_details(vec![error.to_string()])
    })?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("state.json");
    let temp_path = path.with_file_name(format!(".{file_name}.tmp-{}", Uuid::new_v4()));
    fs::write(&temp_path, bytes).map_err(|error| {
        let mapped = if error.kind() == std::io::ErrorKind::NotFound {
            errors::DESK_LOCAL_STATE_TEMP_WRITE_NOT_FOUND(path.parent().unwrap_or(path).display())
        } else {
            errors::DESK_LOCAL_STATE_TEMP_WRITE_FAILED(path.parent().unwrap_or(path).display())
        };
        mapped.and_details(vec![error.to_string()])
    })?;
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        let mapped = if error.kind() == std::io::ErrorKind::NotFound {
            errors::DESK_LOCAL_STATE_REPLACE_NOT_FOUND(path.parent().unwrap_or(path).display())
        } else {
            errors::DESK_LOCAL_STATE_REPLACE_FAILED(path.display())
        };
        return Err(mapped.and_details(vec![error.to_string()]));
    }
    Ok(())
}

fn recovery_rename_error(error: std::io::Error, path: &Path) -> CoreError {
    let mapped = if error.kind() == std::io::ErrorKind::NotFound {
        errors::DESK_LOCAL_STATE_RECOVERY_RENAME_NOT_FOUND(path.display())
    } else {
        errors::DESK_LOCAL_STATE_RECOVERY_RENAME_FAILED(path.display())
    };
    mapped.and_details(vec![error.to_string()])
}
