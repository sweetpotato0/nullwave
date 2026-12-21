use super::model::{now_string, SCHEMA_VERSION};
use super::policy;
use super::store::{CollaborationStore, StoreError, StoreResult};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const BUILTIN_COLLABORATION_PLUGIN_ID: &str = "internal.collaboration";

pub const BUILTIN_COLLABORATION_CAPABILITIES: &[&str] = &[
    "task.create_child",
    "agent.invite",
    "message.send",
    "message.claim",
    "message.release",
    "message.respond",
    "message.acknowledge",
    "artifact.submit",
    "artifact.review",
    "artifact.read",
    "memory.propose",
    "collaboration.read",
    "worktree.bind",
    "worktree.create",
    "worktree.cleanup",
    "action.request",
];

pub fn ensure_builtin(store: &mut CollaborationStore, workspace_id: &str) -> StoreResult<()> {
    let manifest = json!({
        "id": BUILTIN_COLLABORATION_PLUGIN_ID,
        "name": "Nullwave 协作能力",
        "version": "1.0.0",
        "minProtocolVersion": 1,
        "maxProtocolVersion": SCHEMA_VERSION,
        "source": {"kind": "bundled", "publisher": "Nullwave"},
        "capabilities": BUILTIN_COLLABORATION_CAPABILITIES,
        "dependencies": []
    });
    match store.plugin(workspace_id, BUILTIN_COLLABORATION_PLUGIN_ID) {
        Ok(existing) => {
            let existing_manifest = &existing["manifest"];
            if existing_manifest == &manifest {
                return Ok(());
            }
            if existing_manifest["source"]["kind"] != "bundled" {
                return Err(StoreError::Conflict {
                    message: "reserved built-in collaboration package has an untrusted manifest"
                        .into(),
                    revision: None,
                });
            }
            if existing_manifest["version"] == manifest["version"] {
                return Err(StoreError::Conflict {
                    message: "built-in capability manifest changed without a version update".into(),
                    revision: None,
                });
            }
            return upsert(
                store,
                workspace_id,
                manifest,
                existing["enabled"].as_bool().unwrap_or(false),
                "system",
            )
            .map(|_| ());
        }
        Err(StoreError::NotFound(_)) => {}
        Err(error) => return Err(error),
    }
    upsert(store, workspace_id, manifest, true, "system")?;
    Ok(())
}

pub fn upsert(
    store: &mut CollaborationStore,
    workspace_id: &str,
    manifest: Value,
    enabled: bool,
    actor_id: &str,
) -> StoreResult<Value> {
    validate_manifest(&manifest)?;
    validate_dependencies(store, workspace_id, &manifest, enabled)?;
    let id = manifest["id"].as_str().unwrap();
    let version = manifest["version"].as_str().unwrap();
    if id == BUILTIN_COLLABORATION_PLUGIN_ID {
        if manifest["source"]["kind"] != "bundled" {
            return Err(StoreError::Invalid(
                "the built-in collaboration package must have a bundled source".into(),
            ));
        }
        if actor_id != "system" {
            let current = store.plugin(workspace_id, id)?;
            if current["manifest"] != manifest {
                return Err(StoreError::Invalid(
                    "the built-in collaboration manifest can only be changed by the bundled application".into(),
                ));
            }
        }
    }
    let updated_at = now_string();
    store.upsert_plugin(workspace_id, id, &manifest, enabled, &updated_at, actor_id)?;
    Ok(json!({
        "id": id,
        "version": version,
        "enabled": enabled,
        "manifest": manifest,
        "versions": store.plugin_versions(workspace_id, id)?
    }))
}

pub fn set_enabled(
    store: &mut CollaborationStore,
    workspace_id: &str,
    id: &str,
    enabled: bool,
    actor_id: &str,
) -> StoreResult<Value> {
    let plugin = store.plugin(workspace_id, id)?;
    if !enabled {
        let dependents = store
            .list_plugins(workspace_id)?
            .into_iter()
            .filter(|candidate| candidate["enabled"].as_bool().unwrap_or(false))
            .filter(|candidate| candidate["id"].as_str() != Some(id))
            .filter_map(|candidate| {
                let candidate_id = candidate["id"].as_str()?.to_owned();
                let required = dependencies(&candidate["manifest"])
                    .ok()?
                    .into_iter()
                    .any(|dependency| dependency.id == id && !dependency.optional);
                required.then_some(candidate_id)
            })
            .collect::<Vec<_>>();
        if !dependents.is_empty() {
            return Err(StoreError::Conflict {
                message: format!(
                    "cannot disable plugin {id}; enabled plugins depend on it: {}",
                    dependents.join(", ")
                ),
                revision: None,
            });
        }
    }
    let manifest = plugin["manifest"].clone();
    upsert(store, workspace_id, manifest, enabled, actor_id)
}

pub fn rollback(
    store: &mut CollaborationStore,
    workspace_id: &str,
    id: &str,
    target_version: Option<&str>,
    actor_id: &str,
) -> StoreResult<Value> {
    let current = store.plugin(workspace_id, id)?;
    let current_version = current["manifest"]["version"].as_str();
    let versions = store.plugin_versions(workspace_id, id)?;
    let target = if let Some(version) = target_version {
        versions
            .iter()
            .find(|entry| entry["version"].as_str() == Some(version))
    } else {
        versions
            .iter()
            .rev()
            .find(|entry| entry["version"].as_str() != current_version)
    }
    .ok_or_else(|| StoreError::NotFound("plugin rollback version not found".into()))?;
    let result = upsert(
        store,
        workspace_id,
        target["manifest"].clone(),
        current["enabled"].as_bool().unwrap_or(false),
        actor_id,
    )?;
    Ok(json!({"rolledBack": true, "fromVersion": current_version, "plugin": result}))
}

pub fn list(
    store: &CollaborationStore,
    workspace_id: &str,
    task_id: Option<&str>,
) -> StoreResult<Vec<Value>> {
    let mut plugins = store.list_plugins(workspace_id)?;
    if let Some(task_id) = task_id {
        for plugin in &mut plugins {
            let Some(plugin_id) = plugin["id"].as_str() else {
                continue;
            };
            let declared = plugin["manifest"]["capabilities"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if let Some(assignment) =
                store.task_plugin_assignment(workspace_id, task_id, plugin_id)?
            {
                let effective = assignment["capabilities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|capability| {
                        store
                            .task_plugin_capability_allowed(
                                workspace_id,
                                task_id,
                                plugin_id,
                                capability,
                            )
                            .unwrap_or(false)
                    })
                    .map(|capability| json!(capability))
                    .collect::<Vec<_>>();
                plugin["taskEnabled"] =
                    json!(store.task_plugin_enabled_in_scope(workspace_id, task_id, plugin_id)?);
                plugin["taskCapabilities"] = json!(effective);
                plugin["taskScopeExplicit"] = json!(true);
            } else {
                let enabled = plugin["enabled"].as_bool().unwrap_or(false);
                let effective = declared
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|capability| {
                        store
                            .task_plugin_capability_allowed(
                                workspace_id,
                                task_id,
                                plugin_id,
                                capability,
                            )
                            .unwrap_or(false)
                    })
                    .map(|capability| json!(capability))
                    .collect::<Vec<_>>();
                plugin["taskEnabled"] = json!(
                    enabled
                        && store.task_plugin_enabled_in_scope(workspace_id, task_id, plugin_id)?
                );
                plugin["taskCapabilities"] = json!(effective);
                plugin["taskScopeExplicit"] = json!(false);
            }
        }
    }
    Ok(plugins)
}

pub fn configure_task(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
    plugin_id: &str,
    enabled: bool,
    capabilities: Vec<String>,
    actor_id: &str,
) -> StoreResult<Value> {
    store.configure_task_plugin(
        workspace_id,
        task_id,
        plugin_id,
        enabled,
        &capabilities,
        actor_id,
    )
}

pub fn authorize_capability(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
    run_id: &str,
    agent_id: &str,
    plugin_id: &str,
    capability: &str,
) -> StoreResult<Value> {
    let plugin = store.plugin(workspace_id, plugin_id)?;
    let run = store.run_record(workspace_id, run_id)?;
    let assignment = store.task_plugin_assignment(workspace_id, task_id, plugin_id)?;
    let declared = plugin["manifest"]["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(capability)));
    let run_status = run["status"].as_str().unwrap_or("");
    let status_matches = run_status == "running"
        || (capability == "message.claim" && run_status == "queued")
        || (capability == "message.release"
            && matches!(
                run_status,
                "queued"
                    | "waiting"
                    | "blocked"
                    | "completed"
                    | "failed"
                    | "cancelled"
                    | "interrupted"
            ));
    let run_matches = run["taskId"].as_str() == Some(task_id)
        && run["agentId"].as_str() == Some(agent_id)
        && status_matches;
    let workspace_enabled = plugin["enabled"].as_bool().unwrap_or(false);
    let task_enabled = assignment
        .as_ref()
        .and_then(|value| value["enabled"].as_bool())
        .unwrap_or(workspace_enabled);
    let capability_selected =
        store.task_plugin_capability_allowed(workspace_id, task_id, plugin_id, capability)?;
    let (authorized, reason) = if !run_matches {
        (
            false,
            "capability request does not match an active run owned by this Agent",
        )
    } else if !workspace_enabled {
        (false, "capability package is disabled for this workspace")
    } else if !task_enabled {
        (false, "capability package is disabled for this task")
    } else if !declared {
        (false, "capability is not declared by this package version")
    } else if !capability_selected {
        (
            false,
            "capability is not granted to this task or an ancestor task",
        )
    } else {
        (true, "capability is granted to this task and active run")
    };
    store.record_plugin_capability_decision(
        workspace_id,
        task_id,
        plugin_id,
        capability,
        run_id,
        agent_id,
        authorized,
        reason,
    )?;
    Ok(json!({"authorized": authorized, "reason": reason}))
}

fn validate_manifest(manifest: &Value) -> StoreResult<()> {
    let object = manifest
        .as_object()
        .ok_or_else(|| StoreError::Invalid("plugin manifest must be an object".into()))?;
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| valid_identifier(value, 128))
        .ok_or_else(|| StoreError::Invalid("plugin manifest id is invalid".into()))?;
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .filter(|value| valid_version(value))
        .ok_or_else(|| StoreError::Invalid("plugin version must use major.minor.patch".into()))?;

    let minimum =
        optional_protocol_version(object.get("minProtocolVersion"), "minProtocolVersion")?
            .unwrap_or(SCHEMA_VERSION);
    let maximum =
        optional_protocol_version(object.get("maxProtocolVersion"), "maxProtocolVersion")?
            .unwrap_or(SCHEMA_VERSION);
    if minimum > maximum || minimum > SCHEMA_VERSION || maximum < SCHEMA_VERSION {
        return Err(StoreError::Invalid(format!(
            "plugin {id}@{version} is incompatible with protocol {SCHEMA_VERSION}"
        )));
    }

    if let Some(name) = object.get("name") {
        if !name
            .as_str()
            .is_some_and(|value| !value.trim().is_empty() && value.len() <= 256)
        {
            return Err(StoreError::Invalid(
                "plugin name must be 1..256 bytes".into(),
            ));
        }
    }
    if let Some(capabilities) = object.get("capabilities") {
        let capabilities = capabilities
            .as_array()
            .ok_or_else(|| StoreError::Invalid("plugin capabilities must be an array".into()))?;
        let mut unique = HashSet::new();
        for capability in capabilities {
            let capability = capability
                .as_str()
                .filter(|value| valid_identifier(value, 128))
                .ok_or_else(|| StoreError::Invalid("plugin capability ID is invalid".into()))?;
            if !unique.insert(capability) {
                return Err(StoreError::Invalid(format!(
                    "plugin capability {capability} is duplicated"
                )));
            }
        }
    }
    if let Some(dependencies) = object.get("dependencies") {
        let dependencies = dependencies
            .as_array()
            .ok_or_else(|| StoreError::Invalid("plugin dependencies must be an array".into()))?;
        let mut unique = HashSet::new();
        for dependency in dependencies {
            let dependency = dependency
                .as_object()
                .ok_or_else(|| StoreError::Invalid("plugin dependency must be an object".into()))?;
            let dependency_id = dependency
                .get("id")
                .and_then(Value::as_str)
                .filter(|value| valid_identifier(value, 128))
                .ok_or_else(|| StoreError::Invalid("plugin dependency ID is invalid".into()))?;
            if dependency_id == id || !unique.insert(dependency_id) {
                return Err(StoreError::Invalid(format!(
                    "plugin dependency {dependency_id} is duplicated or self-referential"
                )));
            }
            if let Some(dependency_version) = dependency.get("version") {
                if !dependency_version.as_str().is_some_and(valid_version) {
                    return Err(StoreError::Invalid(format!(
                        "plugin dependency version for {dependency_id} is invalid"
                    )));
                }
            }
            if dependency
                .get("optional")
                .is_some_and(|value| !value.is_boolean())
            {
                return Err(StoreError::Invalid(format!(
                    "plugin dependency optional flag for {dependency_id} must be boolean"
                )));
            }
        }
    }
    if let Some(default_policy) = object.get("defaultPolicy") {
        policy::validate_values(default_policy)?;
    }
    Ok(())
}

fn validate_dependencies(
    store: &CollaborationStore,
    workspace_id: &str,
    candidate: &Value,
    enabled: bool,
) -> StoreResult<()> {
    let candidate_id = candidate["id"].as_str().unwrap();
    let installed = store.list_plugins(workspace_id)?;
    let mut manifests = HashMap::<String, Value>::new();
    let mut enabled_ids = HashSet::new();
    for plugin in installed {
        if plugin["id"].as_str() == Some(candidate_id) {
            continue;
        }
        let Some(id) = plugin["id"].as_str() else {
            continue;
        };
        if plugin["enabled"].as_bool().unwrap_or(false) {
            enabled_ids.insert(id.to_owned());
        }
        manifests.insert(id.to_owned(), plugin["manifest"].clone());
    }
    manifests.insert(candidate_id.to_owned(), candidate.clone());
    if enabled {
        enabled_ids.insert(candidate_id.to_owned());
    } else {
        enabled_ids.remove(candidate_id);
    }

    for dependency in dependencies(candidate)? {
        let Some(target) = manifests.get(dependency.id) else {
            if enabled && !dependency.optional {
                return Err(StoreError::Invalid(format!(
                    "enabled plugin {candidate_id} requires missing plugin {}",
                    dependency.id
                )));
            }
            continue;
        };
        if let Some(required_version) = dependency.version {
            if target["version"].as_str() != Some(required_version) {
                return Err(StoreError::Invalid(format!(
                    "plugin {} requires {}@{}, but a different version is installed",
                    candidate_id, dependency.id, required_version
                )));
            }
        }
        if enabled && !dependency.optional && !enabled_ids.contains(dependency.id) {
            return Err(StoreError::Invalid(format!(
                "enabled plugin {candidate_id} requires disabled plugin {}",
                dependency.id
            )));
        }
    }

    let graph = manifests
        .iter()
        .map(|(id, manifest)| {
            let ids = dependencies(manifest)
                .unwrap_or_default()
                .into_iter()
                .filter(|dependency| manifests.contains_key(dependency.id))
                .map(|dependency| dependency.id.to_owned())
                .collect::<Vec<_>>();
            (id.clone(), ids)
        })
        .collect::<HashMap<_, _>>();
    reject_dependency_cycles(&graph)
}

struct Dependency<'a> {
    id: &'a str,
    version: Option<&'a str>,
    optional: bool,
}

fn dependencies(manifest: &Value) -> StoreResult<Vec<Dependency<'_>>> {
    manifest
        .get("dependencies")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let object = item.as_object().ok_or_else(|| {
                        StoreError::Invalid("plugin dependency must be an object".into())
                    })?;
                    let id = object.get("id").and_then(Value::as_str).ok_or_else(|| {
                        StoreError::Invalid("plugin dependency ID is required".into())
                    })?;
                    Ok(Dependency {
                        id,
                        version: object.get("version").and_then(Value::as_str),
                        optional: object
                            .get("optional")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_else(|| Ok(Vec::new()))
}

fn reject_dependency_cycles(graph: &HashMap<String, Vec<String>>) -> StoreResult<()> {
    let mut colors = HashMap::<String, u8>::new();
    for root in graph.keys() {
        if colors.get(root).copied() == Some(2) {
            continue;
        }
        let mut stack = vec![(root.clone(), false)];
        while let Some((node, expanded)) = stack.pop() {
            if expanded {
                colors.insert(node, 2);
                continue;
            }
            match colors.get(&node).copied() {
                Some(1) => {
                    return Err(StoreError::Invalid(format!(
                        "plugin dependency cycle reaches {node}"
                    )))
                }
                Some(2) => continue,
                _ => {}
            }
            colors.insert(node.clone(), 1);
            stack.push((node.clone(), true));
            for dependency in graph.get(&node).into_iter().flatten().rev() {
                if colors.get(dependency).copied() == Some(1) {
                    return Err(StoreError::Invalid(format!(
                        "plugin dependency cycle reaches {dependency}"
                    )));
                }
                if colors.get(dependency).copied() != Some(2) {
                    stack.push((dependency.clone(), false));
                }
            }
        }
    }
    Ok(())
}

fn optional_protocol_version(value: Option<&Value>, field: &str) -> StoreResult<Option<u32>> {
    value
        .map(|value| {
            value
                .as_u64()
                .and_then(|version| u32::try_from(version).ok())
                .ok_or_else(|| StoreError::Invalid(format!("{field} must be an unsigned integer")))
        })
        .transpose()
}

fn valid_identifier(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_version(value: &str) -> bool {
    value.split('.').count() == 3
        && value
            .split('.')
            .all(|component| !component.is_empty() && component.parse::<u64>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (CollaborationStore, String) {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = store
            .ensure_workspace("/tmp/plugin-test", Some("workspace-plugin-test"))
            .unwrap();
        (store, workspace_id)
    }

    fn manifest(id: &str, version: &str, dependencies: Value) -> Value {
        json!({
            "id": id,
            "name": id,
            "version": version,
            "minProtocolVersion": 1,
            "maxProtocolVersion": 1,
            "capabilities": ["agent.developer"],
            "dependencies": dependencies
        })
    }

    #[test]
    fn task_grants_scope_capabilities_to_a_declared_package_and_active_run() {
        let (mut store, workspace_id) = store();
        let agent = store
            .create_agent(&workspace_id, "developer", "Developer", "code", "user")
            .unwrap();
        let task = store
            .create_task(super::super::store::TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Plugin capability gate".into(),
                objective: "Verify task-scoped capability grants".into(),
                kind: super::super::model::TaskKind::Exploration,
                owner_agent_id: Some(agent.id.clone()),
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let mut package = manifest("internal.dev", "1.0.0", json!([]));
        package["capabilities"] = json!(["agent.developer", "agent.publisher"]);
        upsert(&mut store, &workspace_id, package, true, "user").unwrap();
        configure_task(
            &mut store,
            &workspace_id,
            &task.id,
            "internal.dev",
            true,
            vec!["agent.developer".into()],
            "user",
        )
        .unwrap();
        let scoped = list(&store, &workspace_id, Some(&task.id)).unwrap();
        let plugin = scoped
            .iter()
            .find(|plugin| plugin["id"] == "internal.dev")
            .unwrap();
        assert_eq!(plugin["taskEnabled"], true);
        assert_eq!(plugin["taskCapabilities"][0], "agent.developer");
        let child = store
            .create_task(super::super::store::TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: Some(task.id.clone()),
                title: "Child inherits package scope".into(),
                objective: "Verify descendants cannot broaden capability grants".into(),
                kind: super::super::model::TaskKind::Exploration,
                owner_agent_id: Some(agent.id.clone()),
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let child_scope = list(&store, &workspace_id, Some(&child.id)).unwrap();
        let child_plugin = child_scope
            .iter()
            .find(|plugin| plugin["id"] == "internal.dev")
            .unwrap();
        assert_eq!(child_plugin["taskEnabled"], true);
        assert_eq!(child_plugin["taskCapabilities"][0], "agent.developer");
        assert!(!store
            .task_plugin_capability_allowed(
                &workspace_id,
                &child.id,
                "internal.dev",
                "agent.publisher"
            )
            .unwrap());
        assert!(matches!(
            configure_task(
                &mut store,
                &workspace_id,
                &child.id,
                "internal.dev",
                true,
                vec!["agent.publisher".into()],
                "user"
            ),
            Err(StoreError::Invalid(_))
        ));
        let run = super::super::run::start(
            &mut store,
            &workspace_id,
            &task.id,
            &agent.id,
            json!({}),
            &agent.id,
            None,
            None,
        )
        .unwrap()
        .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                super::super::model::RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();

        let allowed = authorize_capability(
            &mut store,
            &workspace_id,
            &task.id,
            &run.id,
            &agent.id,
            "internal.dev",
            "agent.developer",
        )
        .unwrap();
        assert_eq!(allowed["authorized"], true);

        let undeclared = authorize_capability(
            &mut store,
            &workspace_id,
            &task.id,
            &run.id,
            &agent.id,
            "internal.dev",
            "agent.publisher",
        )
        .unwrap();
        assert_eq!(undeclared["authorized"], false);

        let wrong_owner = authorize_capability(
            &mut store,
            &workspace_id,
            &task.id,
            &run.id,
            "another-agent",
            "internal.dev",
            "agent.developer",
        )
        .unwrap();
        assert_eq!(wrong_owner["authorized"], false);

        configure_task(
            &mut store,
            &workspace_id,
            &task.id,
            "internal.dev",
            false,
            vec![],
            "user",
        )
        .unwrap();
        assert!(!store
            .task_plugin_capability_allowed(
                &workspace_id,
                &child.id,
                "internal.dev",
                "agent.developer"
            )
            .unwrap());
        let disabled = authorize_capability(
            &mut store,
            &workspace_id,
            &task.id,
            &run.id,
            &agent.id,
            "internal.dev",
            "agent.developer",
        )
        .unwrap();
        assert_eq!(disabled["authorized"], false);
        let history = store.list_events(&workspace_id, 0, 100, None).unwrap();
        assert!(history
            .iter()
            .any(|event| event.event_type == "plugin.capability.denied"));
    }

    #[test]
    fn versions_are_immutable_and_rollback_selects_an_existing_version() {
        let (mut store, workspace_id) = store();
        upsert(
            &mut store,
            &workspace_id,
            manifest("internal.dev", "1.0.0", json!([])),
            true,
            "user",
        )
        .unwrap();
        upsert(
            &mut store,
            &workspace_id,
            manifest("internal.dev", "2.0.0", json!([])),
            true,
            "user",
        )
        .unwrap();
        let mut changed_manifest = manifest("internal.dev", "1.0.0", json!([]));
        changed_manifest["name"] = json!("Changed same version");
        assert!(matches!(
            upsert(&mut store, &workspace_id, changed_manifest, true, "user"),
            Err(StoreError::Conflict { .. })
        ));

        let rolled_back =
            rollback(&mut store, &workspace_id, "internal.dev", None, "user").unwrap();
        assert_eq!(rolled_back["rolledBack"], true);
        assert_eq!(rolled_back["plugin"]["manifest"]["version"], "1.0.0");
        assert_eq!(
            store
                .plugin_versions(&workspace_id, "internal.dev")
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn enabled_plugin_requires_present_enabled_compatible_dependencies() {
        let (mut store, workspace_id) = store();
        assert!(upsert(
            &mut store,
            &workspace_id,
            manifest(
                "internal.consumer",
                "1.0.0",
                json!([{"id":"internal.provider","version":"1.0.0"}])
            ),
            true,
            "user"
        )
        .is_err());

        upsert(
            &mut store,
            &workspace_id,
            manifest("internal.provider", "1.0.0", json!([])),
            false,
            "user",
        )
        .unwrap();
        assert!(upsert(
            &mut store,
            &workspace_id,
            manifest(
                "internal.consumer",
                "1.0.0",
                json!([{"id":"internal.provider","version":"1.0.0"}])
            ),
            true,
            "user"
        )
        .is_err());

        set_enabled(&mut store, &workspace_id, "internal.provider", true, "user").unwrap();
        upsert(
            &mut store,
            &workspace_id,
            manifest(
                "internal.consumer",
                "1.0.0",
                json!([{"id":"internal.provider","version":"1.0.0"}]),
            ),
            true,
            "user",
        )
        .unwrap();
        assert!(matches!(
            set_enabled(
                &mut store,
                &workspace_id,
                "internal.provider",
                false,
                "user"
            ),
            Err(StoreError::Conflict { .. })
        ));
    }

    #[test]
    fn manifest_validation_rejects_incompatible_protocol_and_dependency_cycles() {
        let (mut store, workspace_id) = store();
        let mut incompatible = manifest("internal.future", "1.0.0", json!([]));
        incompatible["minProtocolVersion"] = json!(99);
        assert!(upsert(&mut store, &workspace_id, incompatible, false, "user").is_err());

        upsert(
            &mut store,
            &workspace_id,
            manifest(
                "internal.first",
                "1.0.0",
                json!([{"id":"internal.second","optional":true}]),
            ),
            false,
            "user",
        )
        .unwrap();
        assert!(upsert(
            &mut store,
            &workspace_id,
            manifest(
                "internal.second",
                "1.0.0",
                json!([{"id":"internal.first","optional":true}]),
            ),
            false,
            "user"
        )
        .is_err());
    }
}
