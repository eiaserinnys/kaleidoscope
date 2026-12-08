use std::collections::BTreeMap;
use std::sync::Arc;

use kaleidoscope_contract::registry::RegistryApp;
use kaleidoscope_contract::{
    errors, migrate_window_state, App, AppDefinition, AppVersion, CoreError, CoreReply, SharedState,
};

use crate::state_commands::timestamp;
use crate::CoreState;
use kaleidoscope_contract::validate as app_definition;

pub(crate) fn import(
    state: &mut CoreState,
    definition_json: String,
) -> Result<CoreReply, CoreError> {
    let definition = app_definition::parse_app_definition(&definition_json)?;
    if kaleidoscope_contract::builtin::is_builtin(&definition.id) {
        return Err(errors::DESK_APP_IMPORT_BUILTIN(&definition.id));
    }
    if !crate::supported().renders_app(&definition) {
        return Err(errors::DESK_APP_IMPORT_UNSUPPORTED_SHELL());
    }
    Ok(import_definition(state, definition))
}

pub(crate) fn definition_for(
    shared: &SharedState,
    app_id: &str,
    version: u32,
) -> Option<AppDefinition> {
    shared
        .app_versions
        .iter()
        .find(|candidate| candidate.app_id == app_id && candidate.version == version)
        .map(|candidate| candidate.definition.clone())
}

fn import_definition(state: &mut CoreState, definition: AppDefinition) -> CoreReply {
    let now = timestamp();
    let existing = state
        .shared
        .apps
        .iter()
        .find(|app| app.id == definition.id)
        .cloned();
    let previous_version = existing
        .as_ref()
        .map(|app| app.current_version)
        .unwrap_or(0);
    let version_number = previous_version + 1;
    let app = App {
        origin: None,
        installed_version: None,
        id: definition.id.clone(),
        name: definition.name.clone(),
        current_version: version_number,
        created_at: existing
            .as_ref()
            .map(|app| app.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now.clone(),
        fingerprint: None,
    };
    let version = AppVersion {
        app_id: definition.id.clone(),
        version: version_number,
        definition: definition.clone(),
        created_at: now,
    };
    apply_version(state, app, version.clone(), false);
    CoreReply::AppImport {
        app: version_app(state, &version),
        version,
    }
}

pub(crate) fn cached_fingerprints(shared: &SharedState) -> BTreeMap<String, String> {
    shared
        .apps
        .iter()
        .filter(|app| {
            shared.app_versions.iter().any(|version| {
                version.app_id == app.id && version.version == app.current_version
            })
        })
        .filter_map(|app| Some((app.id.clone(), app.fingerprint.clone()?)))
        .collect()
}

pub(crate) fn import_registry(state: &mut CoreState, mut received: RegistryApp) -> bool {
    if kaleidoscope_contract::builtin::is_builtin(&received.app.id) {
        return false;
    }
    if !crate::supported().renders_app(&received.version.definition) {
        return false;
    }
    received.app.fingerprint = received.fingerprint.take();
    if state.shared.app_versions.iter().any(|version| {
            version.app_id == received.app.id
                && version.version == received.app.current_version
                && version.definition == received.version.definition
        })
    {
        if let Some(current) = state.shared.apps.iter_mut().find(|app| app.id == received.app.id && app.current_version == received.app.current_version) {
            let mut unchanged = received.app.clone();
            unchanged.fingerprint = unchanged.fingerprint.or_else(|| current.fingerprint.clone());
            if *current == unchanged { return false; }
            *current = received.app;
            return true;
        }
    }

    let app_id = received.app.id.clone();
    let definition_json = match serde_json::to_string(&received.version.definition) {
        Ok(json) => json,
        Err(error) => {
            eprintln!("레지스트리 앱 반영을 건너뜁니다: app_id={app_id}, code=serialization");
            let _ = error;
            return false;
        }
    };
    if let Err(error) = app_definition::parse_cached_app_definition(&definition_json) {
        eprintln!(
            "레지스트리 앱 반영을 건너뜁니다: app_id={app_id}, code={:?}",
            error.code
        );
        return false;
    }

    apply_version(state, received.app, received.version, true);
    true
}

pub(crate) fn ensure_builtin(state: &mut CoreState) {
    if state
        .shared
        .apps
        .iter()
        .any(|app| kaleidoscope_contract::builtin::is_retired_builtin(&app.id))
    {
        state
            .shared
            .apps
            .retain(|app| !kaleidoscope_contract::builtin::is_retired_builtin(&app.id));
        drop_versions(&mut state.shared, |version| {
            kaleidoscope_contract::builtin::is_retired_builtin(&version.app_id)
        });
        state
            .device
            .pc_access
            .retain(|access| !kaleidoscope_contract::builtin::is_retired_builtin(&access.app_id));
    }
    remove_retired_windows(state, false);
    let moved: Vec<String> = state
        .shared
        .apps
        .iter()
        .filter(|app| {
            kaleidoscope_contract::builtin::is_store_moved_builtin(&app.id) && app.origin.is_none()
        })
        .map(|app| app.id.clone())
        .collect();
    state.shared.apps.retain(|app| !moved.contains(&app.id));
    drop_versions(&mut state.shared, |version| moved.contains(&version.app_id));
    crate::layout_apply::reconcile(state);
    for row in crate::builtin::builtin_apps() {
        let same = state
            .shared
            .apps
            .iter()
            .any(|app| app.id == row.app.id && app.current_version == row.app.current_version)
            && state.shared.app_versions.iter().any(|version| {
                version.app_id == row.app.id
                    && version.version == row.version.version
                    && version.definition == row.version.definition
            });
        if !same {
            apply_version(state, row.app, row.version, true);
        }
    }
}

pub(crate) fn remove_retired_windows(state: &mut CoreState, sync: bool) {
    let retired_windows: Vec<String> = state
        .shared
        .windows
        .iter()
        .filter(|window| {
            kaleidoscope_contract::builtin::is_retired_builtin(&window.app_id)
                && !state.shared.apps.iter().any(|app| app.id == window.app_id)
        })
        .map(|window| window.id.clone())
        .collect();
    if retired_windows.is_empty() {
        return;
    }
    state
        .shared
        .windows
        .retain(|window| !retired_windows.contains(&window.id));
    state
        .device
        .grants
        .retain(|grant| !retired_windows.contains(&grant.window_id));
    state
        .share
        .active_shares
        .retain(|id| !retired_windows.contains(id));
    if sync {
        for id in retired_windows {
            state.sync.mark(crate::sync_state::EntityKind::Window, &id);
        }
    }
}

pub(crate) fn remove_registry_app(state: &mut CoreState, app_id: &str) {
    if kaleidoscope_contract::builtin::is_builtin(app_id) {
        return;
    }
    state.shared.apps.retain(|app| app.id != app_id);
    drop_versions(&mut state.shared, |version| version.app_id == app_id);
    state
        .device
        .pc_access
        .retain(|access| access.app_id != app_id);
    state.device.default_folder_access.retain(|access| access.app_id != app_id);
    state
        .device
        .process_access
        .retain(|access| access.app_id != app_id);
}

fn version_app(state: &CoreState, version: &AppVersion) -> App {
    state
        .shared
        .apps
        .iter()
        .find(|app| app.id == version.app_id)
        .expect("imported app is in shared state")
        .clone()
}

fn apply_version(state: &mut CoreState, app: App, version: AppVersion, replace_history: bool) {
    let definition = &version.definition;
    let new_permissions = app_definition::permission_modules(definition);
    state.device.pc_access.retain(|access| {
        access.app_id != app.id || definition.permissions.iter().any(|permission| matches!(permission,
            kaleidoscope_contract::PermissionDecl::Files { id, scope: kaleidoscope_contract::FilesScope::Pc, .. }
            if id == &access.permission))
    });
    state.device.process_access.retain(|access| {
        access.app_id != app.id
            || definition.permissions.iter().any(|permission| {
                matches!(permission,
            kaleidoscope_contract::PermissionDecl::Process { id, .. } if id == &access.permission)
            })
    });

    let app_exists = state.shared.apps.iter().any(|current| current.id == app.id);
    {
        let windows_to_update = state
            .shared
            .windows
            .iter()
            .filter(|window| {
                window.app_id == app.id
                    && (app_exists || definition_for(&state.shared, &app.id, window.app_version).is_none())
            })
            .map(|window| (window.id.clone(), window.app_version, window.state.clone()))
            .collect::<Vec<_>>();
        let mut old_permissions_by_window = BTreeMap::new();
        for (window_id, old_version, old_state) in windows_to_update {
            let old_permissions = definition_for(&state.shared, &app.id, old_version)
                .map(|old| app_definition::permission_modules(&old))
                .unwrap_or_default();
            let window = state
                .shared
                .windows
                .iter_mut()
                .find(|window| window.id == window_id)
                .unwrap();
            window.state = migrate_window_state(definition, &old_state);
            window.app_version = version.version;
            window.updated_at = version.created_at.clone();
            old_permissions_by_window.insert(window_id, old_permissions);
        }
        state.device.grants.retain(|grant| {
            let Some(old_permissions) = old_permissions_by_window.get(&grant.window_id) else {
                return true;
            };
            old_permissions
                .get(&grant.permission)
                .zip(new_permissions.get(&grant.permission))
                .is_some_and(|(old_module, new_module)| old_module == new_module)
        });
    }

    if let Some(current) = state
        .shared
        .apps
        .iter_mut()
        .find(|current| current.id == app.id)
    {
        *current = app;
    } else {
        state.shared.apps.push(app);
    }
    if replace_history {
        drop_versions(&mut state.shared, |existing| existing.app_id == version.app_id);
    }
    Arc::make_mut(&mut state.shared.app_versions).push(version);
}

/// 지울 것이 없으면 정의를 건드리지 않는다. 건드리면 바뀐 것으로 보고 다시 보내고 쓴다.
fn drop_versions(shared: &mut SharedState, dropped: impl Fn(&AppVersion) -> bool) {
    if shared.app_versions.iter().any(&dropped) {
        Arc::make_mut(&mut shared.app_versions).retain(|version| !dropped(version));
    }
}
