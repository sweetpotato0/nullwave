use super::artifact;
use super::budget;
use super::model::*;
use super::policy::{self, ActionContext};
use super::protocol::{self, ErrorObject, Request, Response, MAX_LINE_BYTES, MAX_RESPONSE_BYTES};
use super::run;
use super::store::{
    CollaborationStore, RelationInput, StoreError, StoreResult, TaskCreateInput,
    TaskTransitionInput,
};
use super::task_graph;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::io::{self, BufRead, Write};
use std::path::Path;

pub fn run_path(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut store = CollaborationStore::open(path)?;
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let Some(oversized) = read_bounded_line(&mut input, &mut buffer)? else {
            break;
        };
        if oversized {
            write_response(
                &mut output,
                &Response::failure(
                    "unknown",
                    ErrorObject::invalid("request line exceeds 1 MiB"),
                ),
            )?;
            continue;
        }
        while buffer.last().is_some_and(|byte| byte.is_ascii_whitespace()) {
            buffer.pop();
        }
        if buffer.is_empty() {
            continue;
        }
        let response = match serde_json::from_slice::<Request>(&buffer) {
            Ok(request) => handle_request(&mut store, request),
            Err(error) => Response::failure(
                "unknown",
                ErrorObject::invalid(format!("invalid JSON request: {error}")),
            ),
        };
        write_response(&mut output, &response)?;
    }
    store.checkpoint()?;
    Ok(())
}

fn read_bounded_line(reader: &mut impl BufRead, buffer: &mut Vec<u8>) -> io::Result<Option<bool>> {
    let mut oversized = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok((!buffer.is_empty() || oversized).then_some(oversized));
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let count = newline.map_or(available.len(), |index| index + 1);
        if !oversized {
            if buffer.len().saturating_add(count) > MAX_LINE_BYTES {
                oversized = true;
                buffer.clear();
            } else {
                buffer.extend_from_slice(&available[..count]);
            }
        }
        reader.consume(count);
        if newline.is_some() {
            return Ok(Some(oversized));
        }
    }
}

fn write_response(output: &mut impl Write, response: &Response) -> io::Result<()> {
    let encoded = serde_json::to_vec(response).map_err(io::Error::other)?;
    if encoded.len() > MAX_RESPONSE_BYTES {
        let fallback = Response::failure(
            response.request_id.clone(),
            ErrorObject::invalid("response exceeds 4 MiB"),
        );
        serde_json::to_writer(&mut *output, &fallback).map_err(io::Error::other)?;
    } else {
        output.write_all(&encoded)?;
    }
    output.write_all(b"\n")?;
    output.flush()
}

/// In-process entry point for trusted desktop clients. Uses the same schema,
/// capability checks and idempotency records as the JSON-lines worker.
pub fn handle_request(store: &mut CollaborationStore, request: Request) -> Response {
    let request_id = request.request_id.clone();
    if let Err(error) = protocol::validate_request(&request) {
        return Response::failure(request_id, error);
    }
    if let Ok(Some(cached)) = store.request_response(&request.request_id) {
        if let Ok(response) = serde_json::from_str::<Response>(&cached) {
            return response;
        }
    }
    let result = dispatch(store, &request, None);
    let response = match result {
        Ok(value) => Response::success(&request.request_id, value),
        Err(error) => Response::failure(&request.request_id, map_error(error)),
    };
    if let Ok(encoded) = serde_json::to_string(&response) {
        let _ = store.save_request_response(&request.request_id, &encoded);
    }
    response
}

/// Submit a private-channel approval from the embedded desktop. Keep the signing
/// key out of the process environment and reuse external.event scope and replay checks.
pub fn submit_wechat_approval(
    store: &mut CollaborationStore,
    workspace: &str,
    approval_id: &str,
    action: &str,
    content: &str,
    subject: &str,
    nonce: &str,
    secret: &[u8],
) -> StoreResult<Value> {
    let approval = store.approval(workspace, approval_id)?;
    if approval["status"] != "pending" || !matches!(action, "approve" | "reject" | "information") {
        return Err(StoreError::Invalid(
            "approval is no longer pending or action is invalid".into(),
        ));
    }
    let task_id = required_string(&approval, "taskId")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut payload = json!({"source":"wechat","nonce":nonce,"action":action,"content":content,
        "taskId":task_id,"runId":approval["runId"],"approvalId":approval_id});
    let scopes = [json!("approval")];
    let canonical = canonical_external_payload(
        &payload,
        workspace,
        "wechat",
        action,
        Some(task_id),
        subject,
        now,
        now + 300,
        &scopes,
    )?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret)
        .map_err(|_| StoreError::Invalid("external authorization secret is invalid".into()))?;
    mac.update(canonical.as_bytes());
    let signature = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    payload["authorization"] = json!({"subject":subject,"source":"wechat","scopes":scopes,"issuedAt":now,
        "expiresAt":now+300,"taskId":task_id,"signature":signature,"proof":"keychain-ticket"});
    let request = Request {
        schema_version: SCHEMA_VERSION,
        request_id: format!("wechat-{nonce}"),
        operation: "external.event".into(),
        workspace_id: Some(workspace.into()),
        project_path: None,
        payload,
    };
    protocol::validate_request(&request).map_err(|e| StoreError::Invalid(e.message))?;
    dispatch(store, &request, Some(secret))
}

fn dispatch(
    store: &mut CollaborationStore,
    request: &Request,
    desktop_secret: Option<&[u8]>,
) -> StoreResult<Value> {
    let caller = actor(&request.payload);
    let agent_call = caller != "user" && caller != "system";
    if agent_call {
        if request.operation == "task.create" {
            let task_id = required_string(&request.payload, "taskId")?;
            let parent_id = required_string(&request.payload, "parentId")?;
            if task_id != parent_id {
                return Err(StoreError::Invalid(
                    "Agent-created child task must use its current task as the parent".into(),
                ));
            }
        }
        if matches!(
            request.operation.as_str(),
            "artifact.get" | "artifact.review"
        ) {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let detail = store.artifact_detail(
                &workspace_id,
                required_string(&request.payload, "artifactId")?,
            )?;
            let artifact_task_id = detail["artifact"]["taskId"].as_str().unwrap_or("");
            if !agent_task_scope_contains(store, &workspace_id, task_id, artifact_task_id)? {
                return Err(StoreError::Invalid(
                    "Agent capability cannot access an artifact outside its related task scope"
                        .into(),
                ));
            }
        }
        if request.operation == "artifact.submit" {
            let workspace_id = required_workspace(store, request)?;
            let context_task_id = value_str(&request.payload, "capabilityTaskId")
                .or_else(|| value_str(&request.payload, "taskId"))
                .ok_or_else(|| StoreError::Invalid("taskId is required".into()))?;
            let target_task_id = required_string(&request.payload, "taskId")?;
            if !agent_can_submit_to_task(store, &workspace_id, context_task_id, target_task_id)? {
                return Err(StoreError::Invalid(
                    "Agent artifacts may be submitted only to the current task or one of its ancestors".into(),
                ));
            }
        }
        if request.operation == "artifact.version.create" {
            let workspace_id = required_workspace(store, request)?;
            let context_task_id = value_str(&request.payload, "capabilityTaskId")
                .or_else(|| value_str(&request.payload, "taskId"))
                .ok_or_else(|| StoreError::Invalid("taskId is required".into()))?;
            let detail = store.artifact_detail(
                &workspace_id,
                required_string(&request.payload, "artifactId")?,
            )?;
            let artifact = &detail["artifact"];
            let artifact_task_id = artifact["taskId"].as_str().unwrap_or("");
            if artifact["producerId"].as_str() != Some(caller.as_str()) {
                return Err(StoreError::Invalid(
                    "Only the artifact producer may create a revision".into(),
                ));
            }
            if !agent_can_submit_to_task(store, &workspace_id, context_task_id, artifact_task_id)? {
                return Err(StoreError::Invalid(
                    "Agent revisions may target only the current task or one of its ancestors"
                        .into(),
                ));
            }
        }
        if matches!(
            request.operation.as_str(),
            "message.claim" | "message.release" | "message.respond" | "message.acknowledge"
        ) {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let message_task_id = store.message_task_id(
                &workspace_id,
                required_string(&request.payload, "messageId")?,
            )?;
            if message_task_id != task_id {
                return Err(StoreError::Invalid(
                    "Agent capability cannot cross task message boundaries".into(),
                ));
            }
        }
    }
    let required_capability = match request.operation.as_str() {
        "task.create"
            if caller != "user"
                && caller != "system"
                && value_str(&request.payload, "parentId").is_some() =>
        {
            Some("task.create_child")
        }
        "task.create" if caller != "user" && caller != "system" => {
            return Err(StoreError::Invalid(
                "Agent-created tasks must name the current parent task".into(),
            ));
        }
        "agent.invite" | "agent.create" if caller != "user" && caller != "system" => {
            Some("agent.invite")
        }
        "message.create" if caller != "user" && caller != "system" => Some("message.send"),
        "message.claim" if caller != "user" && caller != "system" => Some("message.claim"),
        "message.release" if caller != "user" && caller != "system" => Some("message.release"),
        "message.respond" if caller != "user" && caller != "system" => Some("message.respond"),
        "message.acknowledge" if caller != "user" && caller != "system" => {
            Some("message.acknowledge")
        }
        "artifact.submit" if caller != "user" && caller != "system" => Some("artifact.submit"),
        "artifact.version.create" if caller != "user" && caller != "system" => {
            Some("artifact.submit")
        }
        "artifact.review" if caller != "user" && caller != "system" => Some("artifact.review"),
        "artifact.get" | "collaboration.snapshot" if caller != "user" && caller != "system" => {
            Some(if request.operation == "artifact.get" {
                "artifact.read"
            } else {
                "collaboration.read"
            })
        }
        "memory.propose" if caller != "user" && caller != "system" => Some("memory.propose"),
        "task.worktree.bind" if caller != "user" && caller != "system" => Some("worktree.bind"),
        "task.worktree.create" if caller != "user" && caller != "system" => Some("worktree.create"),
        "task.worktree.cleanup" if caller != "user" && caller != "system" => {
            Some("worktree.cleanup")
        }
        "action.request" if caller != "user" && caller != "system" => Some("action.request"),
        _ => None,
    };
    let requested_plugin = value_str(&request.payload, "pluginId");
    let requested_capability = value_str(&request.payload, "capability");
    if required_capability.is_some_and(|expected| requested_capability != Some(expected)) {
        return Err(StoreError::Invalid(
            "Agent operation is missing its required capability grant".into(),
        ));
    }
    let capability_authorized =
        if let (Some(plugin_id), Some(capability)) = (requested_plugin, requested_capability) {
            let task_id = value_str(&request.payload, "capabilityTaskId")
                .or_else(|| value_str(&request.payload, "taskId"))
                .ok_or_else(|| StoreError::Invalid("taskId is required".into()))?;
            let run_id = required_string(&request.payload, "runId")?;
            let agent_id = actor(&request.payload);
            let workspace_id = required_workspace(store, request)?;
            let decision = super::plugin::authorize_capability(
                store,
                &workspace_id,
                task_id,
                run_id,
                &agent_id,
                plugin_id,
                capability,
            )?;
            if decision["authorized"].as_bool().unwrap_or(false) {
                true
            } else {
                return Err(StoreError::Invalid(
                    decision["reason"]
                        .as_str()
                        .unwrap_or("capability is not authorized")
                        .to_owned(),
                ));
            }
        } else {
            false
        };
    if required_capability.is_some() && !capability_authorized {
        return Err(StoreError::Invalid("capability grant is required".into()));
    }
    match request.operation.as_str() {
        "health" => Ok(json!({"status": "ok", "schemaVersion": SCHEMA_VERSION})),
        "workspace.ensure" => {
            let project_path = request
                .project_path
                .as_deref()
                .or_else(|| value_str(&request.payload, "projectPath"))
                .ok_or_else(|| StoreError::Invalid("projectPath is required".into()))?;
            let id = store.ensure_workspace(
                project_path,
                request
                    .workspace_id
                    .as_deref()
                    .or_else(|| value_str(&request.payload, "workspaceId")),
            )?;
            super::plugin::ensure_builtin(store, &id)?;
            store.ensure_default_agent_templates(&id)?;
            Ok(json!({"workspaceId": id, "workspace": store.workspace(&id)?}))
        }
        "workspace.snapshot" | "collaboration.snapshot" => {
            let workspace_id = required_workspace(store, request)?;
            collaboration_snapshot(store, request, &workspace_id, agent_call)
        }
        "agent.invite" | "agent.create" => {
            let workspace_id = required_workspace(store, request)?;
            let actor_id = actor(&request.payload);
            if actor_id != "user"
                && !store
                    .effective_policy(
                        &workspace_id,
                        None,
                        value_str(&request.payload, "taskId"),
                        None,
                    )?
                    .pointer("/autonomy/allowAgentInvites")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
            {
                return Err(StoreError::Invalid(
                    "当前策略不允许 Agent 邀请新的角色".into(),
                ));
            }
            let template_id = value_str(&request.payload, "templateId");
            let template = if let Some(template_id) = template_id {
                store
                    .list_agent_templates(&workspace_id)?
                    .into_iter()
                    .find(|template| template.id == template_id)
                    .ok_or_else(|| StoreError::NotFound("agent template not found".into()))?
            } else {
                AgentTemplate {
                    id: String::new(),
                    workspace_id: workspace_id.clone(),
                    role: String::new(),
                    name: String::new(),
                    capability: String::new(),
                    model: None,
                    is_builtin: false,
                    created_at: String::new(),
                    updated_at: String::new(),
                }
            };
            let role = value_str(&request.payload, "role").unwrap_or(template.role.as_str());
            let name = value_str(&request.payload, "name").unwrap_or(template.name.as_str());
            // A delegated invite already uses capability for the plugin grant.
            let capability = if agent_call {
                value_str(&request.payload, "agentCapability")
            } else {
                value_str(&request.payload, "capability")
            }
            .unwrap_or(template.capability.as_str());
            let model = value_str(&request.payload, "model").or(template.model.as_deref());
            let agent = if let Some(task_id) = value_str(&request.payload, "taskId") {
                let agent = store.create_task_agent(
                    &workspace_id,
                    task_id,
                    role,
                    name,
                    capability,
                    &actor_id,
                )?;
                store.save_task_agent_profile(
                    &workspace_id,
                    task_id,
                    &agent.id,
                    role,
                    name,
                    capability,
                    model,
                    template_id,
                    &actor_id,
                )?;
                agent
            } else {
                store.create_agent(&workspace_id, role, name, capability, &actor_id)?
            };
            Ok(json!(agent))
        }
        "agent.list" => {
            let workspace_id = required_workspace(store, request)?;
            let agents = if let Some(task_id) = value_str(&request.payload, "taskId") {
                store.list_agents_for_task(&workspace_id, task_id)?
            } else {
                store.list_agents(&workspace_id)?
            };
            Ok(json!(agents))
        }
        "agent.template.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.list_agent_templates(&workspace_id)?))
        }
        "agent.template.save" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can edit Agent role templates".into(),
                ));
            }
            Ok(json!(store.save_agent_template(
                &workspace_id,
                value_str(&request.payload, "templateId"),
                required_string(&request.payload, "role")?,
                required_string(&request.payload, "name")?,
                value_str(&request.payload, "capability").unwrap_or(""),
                value_str(&request.payload, "model"),
                "user",
            )?))
        }
        "agent.template.delete" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can delete Agent role templates".into(),
                ));
            }
            store.delete_agent_template(
                &workspace_id,
                required_string(&request.payload, "templateId")?,
                "user",
            )?;
            Ok(json!({"deleted": true}))
        }
        "task.agent.profile.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.list_task_agent_profiles(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
            )?))
        }
        "task.agent.resolve" => {
            let workspace_id = required_workspace(store, request)?;
            if !matches!(actor(&request.payload).as_str(), "user" | "system") {
                return Err(StoreError::Invalid(
                    "only the user can resolve an Agent profile for a task".into(),
                ));
            }
            Ok(json!(store.resolve_task_agent(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                required_string(&request.payload, "agentId")?,
            )?))
        }
        "task.agent.recommend" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(store
                .recommend_task_agent(&workspace_id, required_string(&request.payload, "taskId")?)?
                .map(|agent| json!(agent))
                .unwrap_or(Value::Null))
        }
        "task.agent.artifact_type" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.task_agent_artifact_type(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                required_string(&request.payload, "agentId")?,
            )?))
        }
        "task.agent.profile.save" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can edit a task Agent profile".into(),
                ));
            }
            Ok(json!(store.save_task_agent_profile(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                required_string(&request.payload, "agentId")?,
                required_string(&request.payload, "role")?,
                required_string(&request.payload, "name")?,
                value_str(&request.payload, "capability").unwrap_or(""),
                value_str(&request.payload, "model"),
                value_str(&request.payload, "templateId"),
                "user",
            )?))
        }
        "task.agent.profile.reset" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can reset a task Agent profile".into(),
                ));
            }
            store.clear_task_agent_profile(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                required_string(&request.payload, "agentId")?,
                "user",
            )?;
            Ok(json!({"reset": true}))
        }
        "task.create" => {
            let workspace_id = required_workspace(store, request)?;
            let actor_id = actor(&request.payload);
            let parent_id = value_str(&request.payload, "parentId").map(ToOwned::to_owned);
            if actor_id != "user"
                && parent_id.is_some()
                && !store
                    .effective_policy(&workspace_id, None, parent_id.as_deref(), None)?
                    .pointer("/autonomy/allowSubtasks")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
            {
                return Err(StoreError::Invalid(
                    "当前策略不允许 Agent 创建子任务".into(),
                ));
            }
            let inherited_workspace_mode = if let Some(parent_id) = parent_id.as_deref() {
                let parent = store.task(parent_id)?;
                if parent.workspace_id != workspace_id {
                    return Err(StoreError::NotFound(
                        "parent task not found in workspace".into(),
                    ));
                }
                Some(parent.workspace_mode)
            } else {
                None
            };
            let workspace_mode = value_str(&request.payload, "workspaceMode")
                .map(ToOwned::to_owned)
                .or(inherited_workspace_mode)
                .unwrap_or_else(|| "shared_write".into());
            let worktree_enabled = value_bool(
                &request.payload,
                "worktreeEnabled",
                workspace_mode == "worktree",
            );
            let task = task_graph::create_task(
                store,
                TaskCreateInput {
                    workspace_id,
                    parent_id,
                    title: required_string(&request.payload, "title")?.to_owned(),
                    objective: value_str(&request.payload, "objective")
                        .unwrap_or("")
                        .into(),
                    kind: required_string(&request.payload, "kind")?
                        .parse()
                        .map_err(StoreError::Invalid)?,
                    owner_agent_id: value_str(&request.payload, "ownerAgentId")
                        .map(ToOwned::to_owned),
                    success_conditions: string_array(&request.payload, "successConditions"),
                    required_artifacts: string_array(&request.payload, "requiredArtifacts"),
                    risk_level: value_str(&request.payload, "riskLevel")
                        .unwrap_or("normal")
                        .into(),
                    auto_complete_allowed: value_bool(
                        &request.payload,
                        "autoCompleteAllowed",
                        false,
                    ),
                    workspace_mode,
                    worktree_enabled,
                    actor_id: actor(&request.payload),
                },
            )?;
            maybe_create_shadow_review(store, &task)?;
            Ok(json!(task))
        }
        "task.get" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            store.require_task_in_workspace(task_id, &workspace_id)?;
            Ok(json!(store.task(task_id)?))
        }
        "task.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.list_tasks(
                &workspace_id,
                value_str(&request.payload, "status"),
                number(&request.payload, "limit", 500),
                number(&request.payload, "offset", 0)
            )?))
        }
        "task.transition" | "task.pause" | "task.resume" | "task.reopen" | "task.cancel" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?.to_owned();
            store.require_task_in_workspace(&task_id, &workspace_id)?;
            let next_status: TaskStatus = match request.operation.as_str() {
                "task.pause" => TaskStatus::Paused,
                "task.resume" | "task.reopen" => TaskStatus::Collaborating,
                "task.cancel" => TaskStatus::Cancelled,
                _ => required_string(&request.payload, "status")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
            };
            let actor_id = actor(&request.payload);
            if matches!(next_status, TaskStatus::Paused | TaskStatus::Cancelled) {
                cancel_task_runs(store, &workspace_id, &task_id, "任务已暂停或取消")?;
                cancel_pending_task_approvals(store, &workspace_id, &task_id)?;
            }
            if next_status == TaskStatus::Completed {
                let task = store.task(&task_id)?;
                let check = completion_check(store, &task.workspace_id, &task_id)?;
                if !check["canConverge"].as_bool().unwrap_or(false) {
                    return Err(StoreError::Invalid(
                        "正式任务缺少成功条件或已接受的必需产物".into(),
                    ));
                }
                let effective_policy =
                    store.effective_policy(&workspace_id, None, Some(&task_id), None)?;
                let final_confirmation = effective_policy
                    .pointer("/completion/userConfirmation")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let global_auto_complete = effective_policy
                    .pointer("/completion/lowRiskAutoComplete")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let auto_complete =
                    task.auto_complete_allowed && task.risk_level == "low" && global_auto_complete;
                if task.parent_id.is_none()
                    && actor_id != "user"
                    && final_confirmation
                    && !auto_complete
                {
                    return store.request_final_confirmation(
                        &workspace_id,
                        &task_id,
                        &actor_id,
                        value_i64(&request.payload, "expectedRevision"),
                    );
                }
            }
            let task = task_graph::transition(
                store,
                TaskTransitionInput {
                    task_id: task_id.clone(),
                    status: next_status,
                    expected_revision: value_i64(&request.payload, "expectedRevision"),
                    actor_id,
                    reason: value_str(&request.payload, "reason").map(ToOwned::to_owned),
                },
            )?;
            if matches!(
                next_status,
                TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Collaborating
            ) {
                transition_task_descendants(store, &workspace_id, &task_id, next_status)?;
            }
            Ok(json!(task))
        }
        "run.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.list_runs(
                &workspace_id,
                value_str(&request.payload, "taskId"),
                value_str(&request.payload, "status"),
                number(&request.payload, "limit", 500),
                number(&request.payload, "offset", 0),
            )?))
        }
        "run.reconcile" => {
            let workspace_id = required_workspace(store, request)?;
            let mut interrupted = 0usize;
            loop {
                let active = store.active_runs(&workspace_id, 500)?;
                if active.is_empty() {
                    break;
                }
                for run in active {
                    let Some(run_id) = run["id"].as_str() else {
                        continue;
                    };
                    let task_id = run["taskId"].as_str().map(ToOwned::to_owned);
                    store.transition_run(
                        &workspace_id,
                        run_id,
                        RunStatus::Interrupted,
                        None,
                        "system",
                        Some("应用重启后恢复未完成运行"),
                    )?;
                    if let (Some(message_id), Some(agent_id)) = (
                        run.pointer("/input/incomingMessageId")
                            .and_then(Value::as_str),
                        run["agentId"].as_str(),
                    ) {
                        let _ = store.release_message(
                            &workspace_id,
                            message_id,
                            agent_id,
                            "应用重启后恢复未完成消息",
                        );
                    }
                    if let Some(task_id) = task_id {
                        cancel_pending_task_approvals(store, &workspace_id, &task_id)?;
                        let task = store.task(&task_id)?;
                        if task.status == TaskStatus::WaitingUser {
                            store.transition_task(TaskTransitionInput {
                                task_id,
                                status: TaskStatus::Collaborating,
                                expected_revision: Some(task.revision),
                                actor_id: "system".into(),
                                reason: Some("应用重启后由 Agent 协调器恢复任务".into()),
                            })?;
                        }
                    }
                    interrupted += 1;
                }
            }
            Ok(json!({"interrupted": interrupted}))
        }
        "task.worktree.bind" => {
            let workspace_id = required_workspace(store, request)?;
            let workspace = store.workspace(&workspace_id)?;
            let project_path = workspace
                .get("projectPath")
                .and_then(Value::as_str)
                .ok_or_else(|| StoreError::Invalid("workspace project path is missing".into()))?;
            let path = Path::new(required_string(&request.payload, "path")?);
            let canonical = path.canonicalize().map_err(|error| {
                StoreError::Invalid(format!("worktree path is unavailable: {error}"))
            })?;
            if !crate::git::is_registered_worktree(Path::new(project_path), &canonical)
                .map_err(|error| StoreError::Invalid(error.to_string()))?
            {
                return Err(StoreError::Invalid(
                    "path must be an active Git worktree registered by this project".into(),
                ));
            }
            Ok(json!(store.bind_task_worktree(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                &canonical.to_string_lossy(),
                value_i64(&request.payload, "expectedRevision"),
                &actor(&request.payload),
            )?))
        }
        "task.worktree.verify" => {
            let workspace_id = required_workspace(store, request)?;
            let task = store.task(required_string(&request.payload, "taskId")?)?;
            if task.workspace_id != workspace_id
                || !task.worktree_enabled
                || task.workspace_mode != "worktree"
            {
                return Err(StoreError::Invalid(
                    "task is not configured to use a managed worktree".into(),
                ));
            }
            let path = task
                .worktree_path
                .as_deref()
                .ok_or_else(|| StoreError::NotFound("task has no bound worktree".into()))?;
            let canonical = Path::new(path).canonicalize().map_err(|error| {
                StoreError::Invalid(format!("bound worktree is unavailable: {error}"))
            })?;
            let workspace = store.workspace(&workspace_id)?;
            let project_path = workspace
                .get("projectPath")
                .and_then(Value::as_str)
                .ok_or_else(|| StoreError::Invalid("workspace project path is missing".into()))?;
            if !crate::git::is_registered_worktree(Path::new(project_path), &canonical)
                .map_err(|error| StoreError::Invalid(error.to_string()))?
            {
                return Err(StoreError::Invalid(
                    "bound path is no longer a registered worktree of this project".into(),
                ));
            }
            Ok(json!({"verified": true, "path": canonical}))
        }
        "task.worktree.create" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let task = store.task(task_id)?;
            if task.workspace_id != workspace_id {
                return Err(StoreError::NotFound("task not found in workspace".into()));
            }
            if !task.worktree_enabled || task.workspace_mode != "worktree" {
                return Err(StoreError::Invalid(
                    "task must explicitly enable worktree isolation before creating a path".into(),
                ));
            }
            if task.worktree_path.is_some() {
                return Err(StoreError::Conflict {
                    message: "task already has a bound worktree".into(),
                    revision: Some(task.revision),
                });
            }
            let workspace = store.workspace(&workspace_id)?;
            let project_path = workspace
                .get("projectPath")
                .and_then(Value::as_str)
                .ok_or_else(|| StoreError::Invalid("workspace project path is missing".into()))?
                .to_owned();
            let destination = required_string(&request.payload, "path")?;
            let created = crate::git::create_worktree(
                Path::new(&project_path),
                Path::new(destination),
                value_str(&request.payload, "revision"),
            )
            .map_err(|error| StoreError::Invalid(error.to_string()))?;
            let bound = match store.bind_task_worktree(
                &workspace_id,
                task_id,
                &created.to_string_lossy(),
                value_i64(&request.payload, "expectedRevision"),
                &actor(&request.payload),
            ) {
                Ok(task) => task,
                Err(error) => {
                    let _ = crate::git::remove_worktree(Path::new(&project_path), &created, true);
                    return Err(error);
                }
            };
            Ok(json!({"task": bound, "path": created}))
        }
        "task.worktree.clear" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.clear_task_worktree(
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                value_i64(&request.payload, "expectedRevision"),
                &actor(&request.payload),
            )?))
        }
        "task.worktree.cleanup" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let task = store.task(task_id)?;
            if task.workspace_id != workspace_id {
                return Err(StoreError::NotFound("task not found in workspace".into()));
            }
            let Some(worktree_path) = task.worktree_path.clone() else {
                return Ok(json!({"task": task, "removed": false}));
            };
            if value_i64(&request.payload, "expectedRevision")
                .is_some_and(|revision| revision != task.revision)
            {
                return Err(StoreError::Conflict {
                    message: "task changed since it was read".into(),
                    revision: Some(task.revision),
                });
            }
            if store.active_run_count(&workspace_id, Some(task_id), None)? > 0 {
                return Err(StoreError::Conflict {
                    message: "cannot clean up a worktree while task runs are active".into(),
                    revision: Some(task.revision),
                });
            }
            let workspace = store.workspace(&workspace_id)?;
            let project_path = workspace
                .get("projectPath")
                .and_then(Value::as_str)
                .ok_or_else(|| StoreError::Invalid("workspace project path is missing".into()))?
                .to_owned();
            crate::git::remove_worktree(Path::new(&project_path), Path::new(&worktree_path), false)
                .map_err(|error| StoreError::Invalid(error.to_string()))?;
            let updated = store.clear_task_worktree(
                &workspace_id,
                task_id,
                value_i64(&request.payload, "expectedRevision"),
                &actor(&request.payload),
            )?;
            Ok(json!({"task": updated, "removed": true}))
        }
        "task.worktree.list" => {
            let workspace_id = required_workspace(store, request)?;
            let workspace = store.workspace(&workspace_id)?;
            let project_path = workspace
                .get("projectPath")
                .and_then(Value::as_str)
                .ok_or_else(|| StoreError::Invalid("workspace project path is missing".into()))?
                .to_owned();
            let roots = crate::git::worktrees(Path::new(&project_path))
                .map_err(|error| StoreError::Invalid(error.to_string()))?;
            Ok(json!(roots))
        }
        "task.relation.add" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(task_graph::add_relation(
                store,
                RelationInput {
                    workspace_id,
                    from_task_id: required_string(&request.payload, "fromTaskId")?.to_owned(),
                    to_task_id: required_string(&request.payload, "toTaskId")?.to_owned(),
                    relation_type: super::task_graph::validate_relation_type(required_string(
                        &request.payload,
                        "relationType",
                    )?)?,
                    actor_id: actor(&request.payload),
                },
            )?)
        }
        "task.relation.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.relations(
                &workspace_id,
                value_str(&request.payload, "taskId")
            )?))
        }
        "task.graph.page" => {
            let workspace_id = required_workspace(store, request)?;
            super::task_graph::graph_page(
                store,
                &workspace_id,
                number(&request.payload, "offset", 0),
                number(&request.payload, "limit", 500),
            )
        }
        "task.relation.remove" => {
            let workspace_id = required_workspace(store, request)?;
            store.remove_relation(
                &workspace_id,
                &required_string(&request.payload, "relationId")?,
                &actor(&request.payload),
            )?;
            Ok(json!({"removed": true}))
        }
        "task.ready" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(task_graph::ready_tasks(
                store,
                &workspace_id,
                number(&request.payload, "limit", 500),
                number(&request.payload, "offset", 0)
            )?))
        }
        "task.ready.page" => {
            let workspace_id = required_workspace(store, request)?;
            let after_created_at = value_str(&request.payload, "afterCreatedAt");
            let after_task_id = value_str(&request.payload, "afterTaskId");
            let after = match (after_created_at, after_task_id) {
                (Some(created_at), Some(task_id)) => Some((created_at, task_id)),
                (None, None) => None,
                _ => {
                    return Err(StoreError::Invalid(
                        "ready task cursor requires both afterCreatedAt and afterTaskId".into(),
                    ))
                }
            };
            let (tasks, has_more) = task_graph::ready_tasks_page(
                store,
                &workspace_id,
                number(&request.payload, "limit", 500),
                after,
            )?;
            let next_cursor = tasks
                .last()
                .map(|task| json!({"createdAt": task.created_at, "taskId": task.id}));
            Ok(json!({"tasks": tasks, "hasMore": has_more, "nextCursor": next_cursor}))
        }
        "task.completion.candidates" => {
            let workspace_id = required_workspace(store, request)?;
            let after_created_at = value_str(&request.payload, "afterCreatedAt");
            let after_task_id = value_str(&request.payload, "afterTaskId");
            let after = match (after_created_at, after_task_id) {
                (Some(created_at), Some(task_id)) => Some((created_at, task_id)),
                (None, None) => None,
                _ => {
                    return Err(StoreError::Invalid(
                        "completion cursor requires both afterCreatedAt and afterTaskId".into(),
                    ))
                }
            };
            Ok(json!(store.completion_candidates(
                &workspace_id,
                number(&request.payload, "limit", 500),
                after,
            )?))
        }
        "message.create" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent message creation requires a granted capability".into(),
                ));
            }
            let sender = owned_or_actor(&request.payload, "senderId")?;
            let content = required_string(&request.payload, "content")?.to_owned();
            let session_thread_id = value_str(&request.payload, "runId")
                .map(|run_id| store.run_session_thread_id(&workspace_id, run_id))
                .transpose()?
                .flatten();
            let message = store.create_chat_message(
                &workspace_id,
                &required_string(&request.payload, "taskId")?,
                &sender,
                value_str(&request.payload, "recipientId"),
                required_string(&request.payload, "messageType")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
                &content,
                value_str(&request.payload, "expectedAction"),
                value_str(&request.payload, "priority").unwrap_or("normal"),
                value_str(&request.payload, "replyToId"),
                &string_array(&request.payload, "mentionedAgentIds"),
                session_thread_id.as_deref(),
                request
                    .payload
                    .get("evidence")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )?;
            Ok(json!(message))
        }
        "message.pending" => {
            let workspace_id = required_workspace(store, request)?;
            let after_created_at = value_str(&request.payload, "afterCreatedAt");
            let after_message_id = value_str(&request.payload, "afterMessageId");
            let after = match (after_created_at, after_message_id) {
                (Some(created_at), Some(message_id)) => Some((created_at, message_id)),
                (None, None) => None,
                _ => {
                    return Err(StoreError::Invalid(
                        "message cursor requires afterCreatedAt and afterMessageId".into(),
                    ))
                }
            };
            Ok(json!(store.pending_messages(
                &workspace_id,
                number(&request.payload, "limit", 500),
                after,
            )?))
        }
        "message.claim" => {
            let workspace_id = required_workspace(store, request)?;
            let actor_id = owned_or_actor(&request.payload, "agentId")?;
            if actor_id != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent message claims require a granted capability".into(),
                ));
            }
            let message_id = required_string(&request.payload, "messageId")?;
            store.claim_message(&workspace_id, message_id, &actor_id)?;
            Ok(json!({"messageId": message_id, "status": "in_progress"}))
        }
        "message.release" => {
            let workspace_id = required_workspace(store, request)?;
            let actor_id = owned_or_actor(&request.payload, "agentId")?;
            if actor_id != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent message release requires a granted capability".into(),
                ));
            }
            let message_id = required_string(&request.payload, "messageId")?;
            store.release_message(
                &workspace_id,
                message_id,
                &actor_id,
                value_str(&request.payload, "reason").unwrap_or("Agent run did not finish"),
            )?;
            Ok(json!({"messageId": message_id, "status": "open"}))
        }
        "message.acknowledge" => {
            let workspace_id = required_workspace(store, request)?;
            let actor_id = owned_or_actor(&request.payload, "agentId")?;
            if actor_id != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent message acknowledgement requires a granted capability".into(),
                ));
            }
            let message_id = required_string(&request.payload, "messageId")?;
            store.acknowledge_message(&workspace_id, message_id, &actor_id)?;
            Ok(json!({"messageId": message_id, "status": "closed"}))
        }
        "message.respond" => {
            let workspace_id = required_workspace(store, request)?;
            let sender_id = owned_or_actor(&request.payload, "senderId")?;
            if sender_id != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent message responses require a granted capability".into(),
                ));
            }
            let session_thread_id = value_str(&request.payload, "runId")
                .map(|run_id| store.run_session_thread_id(&workspace_id, run_id))
                .transpose()?
                .flatten();
            Ok(store.respond_to_message_with_session(
                &workspace_id,
                required_string(&request.payload, "messageId")?,
                &sender_id,
                required_string(&request.payload, "messageType")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
                required_string(&request.payload, "content")?,
                value_str(&request.payload, "priority").unwrap_or("normal"),
                session_thread_id.as_deref(),
                request
                    .payload
                    .get("evidence")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )?)
        }
        "message.list" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = value_str(&request.payload, "taskId");
            let messages = match (
                value_str(&request.payload, "beforeCreatedAt"),
                value_str(&request.payload, "beforeId"),
            ) {
                (Some(created_at), Some(id)) => store.list_messages_before(
                    &workspace_id,
                    task_id,
                    number(&request.payload, "limit", 12),
                    created_at,
                    id,
                )?,
                (None, None) => store.list_messages(
                    &workspace_id,
                    task_id,
                    number(&request.payload, "limit", 12),
                    number(&request.payload, "offset", 0),
                )?,
                _ => {
                    return Err(StoreError::Invalid(
                        "message cursor requires beforeCreatedAt and beforeId".into(),
                    ))
                }
            };
            Ok(json!(messages))
        }
        "artifact.submit" => {
            let workspace_id = required_workspace(store, request)?;
            let producer = owned_or_actor(&request.payload, "producerId")?;
            if producer != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent artifact submission requires a granted capability".into(),
                ));
            }
            let title = required_string(&request.payload, "title")?.to_owned();
            let content = required_string(&request.payload, "content")?.to_owned();
            Ok(artifact::submit(
                store,
                &workspace_id,
                &required_string(&request.payload, "taskId")?,
                &producer,
                required_string(&request.payload, "artifactType")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
                &title,
                &content,
                value_bool(&request.payload, "required", false),
                request
                    .payload
                    .get("evidence")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )?)
        }
        "artifact.review" => {
            let workspace_id = required_workspace(store, request)?;
            let reviewer = owned_or_actor(&request.payload, "reviewerId")?;
            if reviewer != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent artifact review requires a granted capability".into(),
                ));
            }
            Ok(artifact::review(
                store,
                &workspace_id,
                &required_string(&request.payload, "artifactId")?,
                &reviewer,
                value_i64(&request.payload, "version").unwrap_or(1),
                required_string(&request.payload, "result")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
                value_str(&request.payload, "comment").unwrap_or(""),
            )?)
        }
        "artifact.version.create" => {
            let workspace_id = required_workspace(store, request)?;
            let producer = owned_or_actor(&request.payload, "producerId")?;
            if producer != "user" && !capability_authorized {
                return Err(StoreError::Invalid(
                    "Agent artifact revisions require a granted capability".into(),
                ));
            }
            Ok(store.create_artifact_version(
                &workspace_id,
                &required_string(&request.payload, "artifactId")?,
                &producer,
                value_i64(&request.payload, "expectedVersion").unwrap_or(0),
                value_str(&request.payload, "content").unwrap_or(""),
                value_str(&request.payload, "contentRef"),
                request
                    .payload
                    .get("evidence")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )?)
        }
        "artifact.get" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(store.artifact_detail(
                &workspace_id,
                &required_string(&request.payload, "artifactId")?,
            )?)
        }
        "artifact.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.artifacts(
                &workspace_id,
                value_str(&request.payload, "taskId")
            )?))
        }
        "approval.create" => {
            let workspace_id = required_workspace(store, request)?;
            let approval = store.create_approval(
                &workspace_id,
                value_str(&request.payload, "taskId"),
                value_str(&request.payload, "runId"),
                required_string(&request.payload, "kind")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
                &required_string(&request.payload, "title")?,
                value_str(&request.payload, "detail").unwrap_or(""),
                &actor(&request.payload),
            )?;
            Ok(json!(approval))
        }
        "approval.list" | "inbox.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.list_approvals(
                &workspace_id,
                value_str(&request.payload, "status").or(Some("pending"))
            )?))
        }
        "approval.resolve" | "inbox.resolve" => {
            let workspace_id = required_workspace(store, request)?;
            let approval_id = required_string(&request.payload, "approvalId")?;
            let status: ApprovalStatus = required_string(&request.payload, "status")?
                .parse()
                .map_err(StoreError::Invalid)?;
            let approval = store.approval(&workspace_id, approval_id)?;
            let final_confirmation = approval["kind"] == ApprovalKind::FinalConfirmation.as_str();
            if final_confirmation {
                let result = store.resolve_final_confirmation(
                    &workspace_id,
                    approval_id,
                    status.clone(),
                    &actor(&request.payload),
                    value_str(&request.payload, "response"),
                )?;
                if status == ApprovalStatus::NeedsInformation {
                    route_approval_information(
                        store,
                        &workspace_id,
                        approval["taskId"].as_str(),
                        approval_id,
                        value_str(&request.payload, "response"),
                        &actor(&request.payload),
                    )?;
                } else if matches!(status, ApprovalStatus::Rejected | ApprovalStatus::Cancelled) {
                    route_final_confirmation_feedback(
                        store,
                        &workspace_id,
                        approval["taskId"].as_str(),
                        approval_id,
                        status.clone(),
                        value_str(&request.payload, "response"),
                        &actor(&request.payload),
                    )?;
                }
                return Ok(result);
            }
            let result = store.resolve_approval(
                &workspace_id,
                approval_id,
                status.clone(),
                &actor(&request.payload),
                value_str(&request.payload, "response"),
            )?;
            apply_approval_resolution(
                store,
                &workspace_id,
                &approval,
                &status,
                value_str(&request.payload, "response"),
                &actor(&request.payload),
            )?;
            Ok(result)
        }
        "run.start" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let agent_id = required_string(&request.payload, "agentId")?;
            let effective_policy =
                store.effective_policy(&workspace_id, None, Some(task_id), Some(agent_id))?;
            let limits = budget::BudgetLimits::from_policy(&effective_policy);
            let grants = store.available_budget_metrics(&workspace_id, task_id, agent_id)?;
            let decision = budget::evaluate_task_start_excluding(
                store,
                &workspace_id,
                task_id,
                agent_id,
                &limits,
                &grants,
            )?;
            if !decision.allowed {
                if limits.on_limit == "deny" {
                    return Err(StoreError::Conflict {
                        message: decision.reason,
                        revision: None,
                    });
                }
                if limits.on_limit == "pause" {
                    let task = store.task(task_id)?;
                    if !matches!(
                        task.status,
                        TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Completed
                    ) {
                        let _ = store.transition_task(TaskTransitionInput {
                            task_id: task_id.to_owned(),
                            status: TaskStatus::Paused,
                            expected_revision: Some(task.revision),
                            actor_id: "system".into(),
                            reason: Some(format!("预算限制触发暂停：{}", decision.reason)),
                        })?;
                    }
                    cancel_task_runs(store, &workspace_id, task_id, "预算限制触发暂停")?;
                    cancel_pending_task_approvals(store, &workspace_id, task_id)?;
                    transition_task_descendants(store, &workspace_id, task_id, TaskStatus::Paused)?;
                    return Ok(json!({
                        "blocked": true,
                        "paused": true,
                        "reason": decision.reason,
                        "used": decision.used
                    }));
                }
                let metric = budget_metric_from_reason(&decision.reason);
                let approval = store.create_budget_approval(
                    &workspace_id,
                    task_id,
                    None,
                    agent_id,
                    metric,
                    "预算限制阻止新的 Agent 运行",
                    &decision.reason,
                    &actor(&request.payload),
                )?;
                return Ok(json!({
                    "blocked": true,
                    "reason": decision.reason,
                    "used": decision.used,
                    "approval": approval
                }));
            }
            let started = run::start(
                store,
                &workspace_id,
                task_id,
                agent_id,
                request
                    .payload
                    .get("input")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
                &actor(&request.payload),
                limits.request_count,
                limits.concurrency,
            )?;
            let Some(started) = started else {
                let reason = "model requests or concurrent runs reached the configured budget";
                match limits.on_limit.as_str() {
                    "deny" => {
                        return Err(StoreError::Conflict {
                            message: reason.into(),
                            revision: None,
                        })
                    }
                    "pause" => {
                        let task = store.task(task_id)?;
                        if !matches!(
                            task.status,
                            TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Completed
                        ) {
                            store.transition_task(TaskTransitionInput {
                                task_id: task_id.to_owned(),
                                status: TaskStatus::Paused,
                                expected_revision: Some(task.revision),
                                actor_id: "system".into(),
                                reason: Some(format!("预算限制触发暂停：{reason}")),
                            })?;
                        }
                        cancel_task_runs(store, &workspace_id, task_id, reason)?;
                        cancel_pending_task_approvals(store, &workspace_id, task_id)?;
                        transition_task_descendants(
                            store,
                            &workspace_id,
                            task_id,
                            TaskStatus::Paused,
                        )?;
                        return Ok(json!({"blocked": true, "paused": true, "reason": reason}));
                    }
                    _ => {
                        let metric = run_start_blocking_metric(store, &workspace_id, &limits)?;
                        let approval = store.create_budget_approval(
                            &workspace_id,
                            task_id,
                            None,
                            agent_id,
                            metric,
                            "运行预算需要批准",
                            reason,
                            &actor(&request.payload),
                        )?;
                        return Ok(json!({
                            "blocked": true,
                            "reason": reason,
                            "approval": approval
                        }));
                    }
                }
            };
            Ok(json!(started))
        }
        "run.transition" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(run::transition(
                store,
                &workspace_id,
                &required_string(&request.payload, "runId")?,
                required_string(&request.payload, "status")?
                    .parse()
                    .map_err(StoreError::Invalid)?,
                request.payload.get("output").cloned(),
                &actor(&request.payload),
                value_str(&request.payload, "reason"),
            )?)
        }
        "run.attach_session" => {
            let workspace_id = required_workspace(store, request)?;
            store.attach_run_session(
                &workspace_id,
                required_string(&request.payload, "runId")?,
                required_string(&request.payload, "threadId")?,
                &actor(&request.payload),
            )
        }
        "run.cancel" | "run.stop" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(run::transition(
                store,
                &workspace_id,
                &required_string(&request.payload, "runId")?,
                RunStatus::Cancelled,
                None,
                &actor(&request.payload),
                value_str(&request.payload, "reason"),
            )?)
        }
        "run.retry" | "run.recover" => {
            let workspace_id = required_workspace(store, request)?;
            let run_id = required_string(&request.payload, "runId")?;
            let existing = store.run_record(&workspace_id, run_id)?;
            let task_id = existing["taskId"]
                .as_str()
                .ok_or_else(|| StoreError::Invalid("run task is missing".into()))?;
            let agent_id = existing["agentId"]
                .as_str()
                .ok_or_else(|| StoreError::Invalid("run agent is missing".into()))?;
            let policy =
                store.effective_policy(&workspace_id, None, Some(task_id), Some(agent_id))?;
            let limits = budget::BudgetLimits::from_policy(&policy);
            let grants = store.available_budget_metrics(&workspace_id, task_id, agent_id)?;
            let decision = budget::evaluate_task_start_excluding(
                store,
                &workspace_id,
                task_id,
                agent_id,
                &limits,
                &grants,
            )?;
            if !decision.allowed {
                if limits.on_limit == "deny" {
                    return Err(StoreError::Conflict {
                        message: decision.reason,
                        revision: None,
                    });
                }
                if limits.on_limit == "pause" {
                    let task = store.task(task_id)?;
                    if !matches!(
                        task.status,
                        TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Completed
                    ) {
                        store.transition_task(TaskTransitionInput {
                            task_id: task_id.to_owned(),
                            status: TaskStatus::Paused,
                            expected_revision: Some(task.revision),
                            actor_id: "system".into(),
                            reason: Some(format!("预算限制触发暂停：{}", decision.reason)),
                        })?;
                    }
                    cancel_task_runs(store, &workspace_id, task_id, "预算限制触发暂停")?;
                    cancel_pending_task_approvals(store, &workspace_id, task_id)?;
                    transition_task_descendants(store, &workspace_id, task_id, TaskStatus::Paused)?;
                    return Ok(json!({"blocked": true, "paused": true, "reason": decision.reason}));
                }
                let metric = budget_metric_from_reason(&decision.reason);
                let approval = store.create_budget_approval(
                    &workspace_id,
                    task_id,
                    Some(run_id),
                    agent_id,
                    metric,
                    "重试任务需要预算批准",
                    &decision.reason,
                    &actor(&request.payload),
                )?;
                return Ok(
                    json!({"blocked": true, "reason": decision.reason, "approval": approval}),
                );
            }
            let retried = store.retry_run_with_limits(
                &workspace_id,
                run_id,
                &actor(&request.payload),
                value_str(&request.payload, "reason"),
                limits.request_count,
                limits.concurrency,
            )?;
            if let Some(retried) = retried {
                return Ok(retried);
            }
            let reason = "model requests or concurrent runs reached the configured budget";
            match limits.on_limit.as_str() {
                "deny" => Err(StoreError::Conflict {
                    message: reason.into(),
                    revision: None,
                }),
                "pause" => {
                    let task = store.task(task_id)?;
                    if !matches!(
                        task.status,
                        TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Completed
                    ) {
                        store.transition_task(TaskTransitionInput {
                            task_id: task_id.to_owned(),
                            status: TaskStatus::Paused,
                            expected_revision: Some(task.revision),
                            actor_id: "system".into(),
                            reason: Some(format!("预算限制触发暂停：{reason}")),
                        })?;
                    }
                    cancel_task_runs(store, &workspace_id, task_id, reason)?;
                    cancel_pending_task_approvals(store, &workspace_id, task_id)?;
                    transition_task_descendants(store, &workspace_id, task_id, TaskStatus::Paused)?;
                    Ok(json!({"blocked": true, "paused": true, "reason": reason}))
                }
                _ => {
                    let metric = run_start_blocking_metric(store, &workspace_id, &limits)?;
                    let approval = store.create_budget_approval(
                        &workspace_id,
                        task_id,
                        Some(run_id),
                        agent_id,
                        metric,
                        "重试任务需要预算批准",
                        reason,
                        &actor(&request.payload),
                    )?;
                    Ok(json!({"blocked": true, "reason": reason, "approval": approval}))
                }
            }
        }
        "approval.get" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(store.approval(
                &workspace_id,
                required_string(&request.payload, "approvalId")?,
            )?)
        }
        "budget.authorization.list" => {
            if caller != "user" && caller != "system" {
                return Err(StoreError::Invalid(
                    "only the local coordinator may inspect approved budget authorizations".into(),
                ));
            }
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.available_budget_authorizations(&workspace_id)?))
        }
        "memory.propose" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(super::memory::propose(
                store,
                &workspace_id,
                &actor(&request.payload),
                &required_string(&request.payload, "content")?,
                value_str(&request.payload, "scope").unwrap_or("project"),
                request
                    .payload
                    .get("source")
                    .cloned()
                    .unwrap_or_else(|| json!({}))
            )?))
        }
        "memory.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.list_memories(
                &workspace_id,
                value_str(&request.payload, "status")
            )?))
        }
        "memory.long_term.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.accepted_memories(
                &workspace_id,
                value_bool(&request.payload, "includeInactive", false)
            )?))
        }
        "memory.reference" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(store.reference_memory(
                &workspace_id,
                required_string(&request.payload, "memoryId")?,
                value_str(&request.payload, "taskId"),
                value_str(&request.payload, "artifactId"),
                &actor(&request.payload),
            )?)
        }
        "memory.revoke" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(store.revoke_memory(
                &workspace_id,
                required_string(&request.payload, "memoryId")?,
                &actor(&request.payload),
            )?)
        }
        "memory.resolve" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(super::memory::resolve(
                store,
                &workspace_id,
                &required_string(&request.payload, "proposalId")?,
                &required_string(&request.payload, "status")?,
                &actor(&request.payload),
            )?)
        }
        "timeline.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(super::event_log::page(
                store,
                &workspace_id,
                number_i64(&request.payload, "afterRevision", 0),
                number(&request.payload, "limit", 500),
                value_str(&request.payload, "objectId")
            )?))
        }
        "budget.record" => {
            let workspace_id = required_workspace(store, request)?;
            let usage = Usage {
                workspace_id,
                task_id: value_str(&request.payload, "taskId").map(ToOwned::to_owned),
                run_id: value_str(&request.payload, "runId").map(ToOwned::to_owned),
                metric: required_string(&request.payload, "metric")?.to_owned(),
                amount: request
                    .payload
                    .get("amount")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| StoreError::Invalid("amount is required".into()))?,
                unit: value_str(&request.payload, "unit")
                    .unwrap_or("count")
                    .into(),
                source: value_str(&request.payload, "source")
                    .unwrap_or("local")
                    .into(),
                exact: value_bool(&request.payload, "exact", false),
                idempotency_key: value_str(&request.payload, "idempotencyKey")
                    .map(ToOwned::to_owned),
                created_at: now_string(),
            };
            if usage.metric == "model_cost" && usage.run_id.is_some() {
                store.record_usage_total(usage, &actor(&request.payload))?;
            } else {
                budget::record(store, usage, &actor(&request.payload))?;
            }
            Ok(json!({"recorded": true}))
        }
        "budget.evaluate" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(budget::evaluate(
                store,
                &workspace_id,
                &serde_json::from_value(
                    request
                        .payload
                        .get("limits")
                        .cloned()
                        .unwrap_or_else(|| json!({}))
                )?
            )?))
        }
        "policy.evaluate" => {
            let action: ActionContext = serde_json::from_value(
                request
                    .payload
                    .get("action")
                    .cloned()
                    .unwrap_or_else(|| request.payload.clone()),
            )?;
            let values = request
                .payload
                .get("policy")
                .cloned()
                .unwrap_or_else(policy::default_values);
            let (decision, reason) = policy::evaluate(&values, &action);
            Ok(json!({"decision": decision, "reason": reason}))
        }
        "action.request" | "tool.action.request" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let agent_id = value_str(&request.payload, "agentId");
            let mut action: ActionContext = serde_json::from_value(
                request
                    .payload
                    .get("action")
                    .cloned()
                    .unwrap_or_else(|| request.payload.clone()),
            )?;
            let task = store.task(task_id)?;
            if task.workspace_id != workspace_id {
                return Err(StoreError::NotFound("task not found in workspace".into()));
            }
            action.risk_level = Some(effective_risk_level(
                &task.risk_level,
                action.risk_level.as_deref(),
            ));
            if matches!(
                task.status,
                TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Completed
            ) {
                return Err(StoreError::Conflict {
                    message: format!("task does not allow actions while it is {}", task.status),
                    revision: Some(task.revision),
                });
            }
            if task.workspace_mode == "read_only"
                && matches!(action.category.as_str(), "file_write" | "delete")
            {
                return deny_action_request(
                    store,
                    &workspace_id,
                    task_id,
                    value_str(&request.payload, "runId"),
                    &action,
                    &actor(&request.payload),
                    "read-only task policy rejects file changes",
                );
            }
            if let Some(run_id) = value_str(&request.payload, "runId") {
                let run = store.run_record(&workspace_id, run_id)?;
                if run["taskId"].as_str() != Some(task_id) {
                    return Err(StoreError::Invalid(
                        "action run does not belong to the requested task".into(),
                    ));
                }
            }
            let values = store.effective_policy(&workspace_id, None, Some(task_id), agent_id)?;
            let (decision, reason) = policy::evaluate(&values, &action);
            match decision {
                policy::PolicyDecision::Allow => Ok(json!({"decision": "allow", "reason": reason})),
                policy::PolicyDecision::Deny => deny_action_request(
                    store,
                    &workspace_id,
                    task_id,
                    value_str(&request.payload, "runId"),
                    &action,
                    &actor(&request.payload),
                    &reason,
                ),
                policy::PolicyDecision::NeedsApproval => {
                    let kind = approval_kind_for_category(&action.category);
                    let approval = store.create_approval(
                        &workspace_id,
                        Some(task_id),
                        value_str(&request.payload, "runId"),
                        kind,
                        &format!("需要批准：{}", action.category),
                        &action.description,
                        &actor(&request.payload),
                    )?;
                    hold_for_approval(
                        store,
                        &workspace_id,
                        Some(task_id),
                        value_str(&request.payload, "runId"),
                        &actor(&request.payload),
                    )?;
                    Ok(
                        json!({"decision": "needs_approval", "reason": reason, "approval": approval}),
                    )
                }
            }
        }
        "budget.authorize" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let run_id = required_string(&request.payload, "runId")?;
            let metric = required_string(&request.payload, "metric")?;
            let wait_for_approval = value_bool(&request.payload, "waitForApproval", true);
            if !matches!(metric, "tool_calls" | "model_cost" | "runtime_seconds") {
                return Err(StoreError::Invalid(
                    "unsupported active budget metric".into(),
                ));
            }
            let actor_id = actor(&request.payload);
            let agent_id = value_str(&request.payload, "agentId").unwrap_or(&actor_id);
            if caller != "user" && caller != "system" && agent_id != caller {
                return Err(StoreError::Invalid(
                    "Agent budget authorization must match actorId".into(),
                ));
            }
            let values =
                store.effective_policy(&workspace_id, None, Some(task_id), Some(agent_id))?;
            let limits = budget::BudgetLimits::from_policy(&values);
            let amount = request
                .payload
                .get("amount")
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            let limit = match metric {
                "tool_calls" => limits.tool_calls,
                "model_cost" => limits.model_cost,
                "runtime_seconds" => limits.runtime_seconds,
                _ => unreachable!(),
            };
            let (allowed, used) = store.authorize_budget_usage(
                Usage {
                    workspace_id: workspace_id.clone(),
                    task_id: Some(task_id.to_owned()),
                    run_id: Some(run_id.to_owned()),
                    metric: metric.to_owned(),
                    amount,
                    unit: if metric == "tool_calls" {
                        "call"
                    } else if metric == "model_cost" {
                        "USD"
                    } else {
                        "second"
                    }
                    .into(),
                    source: if metric == "tool_calls" {
                        "codex_tui_dynamic_tool"
                    } else {
                        "live_run_budget"
                    }
                    .into(),
                    exact: true,
                    idempotency_key: Some(format!("tool-call:{}", request.request_id)),
                    created_at: now_string(),
                },
                limit,
                agent_id,
                &actor_id,
            )?;
            if allowed {
                return Ok(
                    json!({"decision": "allow", "reason": "within configured budget", "used": {(metric): used}}),
                );
            }
            let reason = format!("{metric} would exceed the configured limit");
            match limits.on_limit.as_str() {
                "deny" => {
                    store.transition_run(
                        &workspace_id,
                        run_id,
                        RunStatus::Failed,
                        None,
                        &actor_id,
                        Some(&reason),
                    )?;
                    Ok(json!({"decision": "deny", "reason": reason, "used": {(metric): used}}))
                }
                "pause" => {
                    let task = store.task(task_id)?;
                    if !matches!(
                        task.status,
                        TaskStatus::Paused | TaskStatus::Cancelled | TaskStatus::Completed
                    ) {
                        store.transition_task(TaskTransitionInput {
                            task_id: task_id.to_owned(),
                            status: TaskStatus::Paused,
                            expected_revision: Some(task.revision),
                            actor_id: "system".into(),
                            reason: Some(format!("预算限制触发暂停：{reason}")),
                        })?;
                    }
                    cancel_task_runs(store, &workspace_id, task_id, "预算限制触发暂停")?;
                    cancel_pending_task_approvals(store, &workspace_id, task_id)?;
                    transition_task_descendants(store, &workspace_id, task_id, TaskStatus::Paused)?;
                    Ok(json!({"decision": "paused", "reason": reason, "used": {(metric): used}}))
                }
                _ => {
                    let approval = store.create_budget_approval(
                        &workspace_id,
                        task_id,
                        Some(run_id),
                        agent_id,
                        metric,
                        &format!("{metric}预算需要批准"),
                        &reason,
                        &actor_id,
                    )?;
                    hold_for_approval(
                        store,
                        &workspace_id,
                        Some(task_id),
                        Some(run_id),
                        &actor_id,
                    )?;
                    if !wait_for_approval {
                        store.transition_run(
                            &workspace_id,
                            run_id,
                            RunStatus::Failed,
                            None,
                            &actor_id,
                            Some("实时预算已到上限，运行已停止并等待预算审批"),
                        )?;
                        let task = store.task(task_id)?;
                        if task.status == TaskStatus::WaitingUser {
                            store.transition_task(TaskTransitionInput {
                                task_id: task_id.to_owned(),
                                status: TaskStatus::Collaborating,
                                expected_revision: Some(task.revision),
                                actor_id: actor_id.clone(),
                                reason: Some("实时预算已到上限，运行已停止等待审批".into()),
                            })?;
                        }
                    }
                    Ok(json!({"decision": "needs_approval", "reason": reason,
                              "approval": approval, "used": {(metric): used}}))
                }
            }
        }
        "policy.set" => {
            let workspace_id = required_workspace(store, request)?;
            let policy_value = request
                .payload
                .get("values")
                .cloned()
                .unwrap_or_else(policy::default_values);
            let policy = Policy {
                workspace_id,
                project_id: value_str(&request.payload, "projectId").map(ToOwned::to_owned),
                task_id: value_str(&request.payload, "taskId").map(ToOwned::to_owned),
                agent_id: value_str(&request.payload, "agentId").map(ToOwned::to_owned),
                values: policy_value,
                revision: 0,
            };
            Ok(json!(policy::set(store, policy, &actor(&request.payload))?))
        }
        "policy.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(store.policies(&workspace_id)?))
        }
        "policy.effective" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(store.effective_policy(
                &workspace_id,
                value_str(&request.payload, "projectId"),
                value_str(&request.payload, "taskId"),
                value_str(&request.payload, "agentId"),
            )?)
        }
        "scheduler.tick" => {
            let workspace_id = required_workspace(store, request)?;
            let after_created_at = value_str(&request.payload, "afterCreatedAt");
            let after_task_id = value_str(&request.payload, "afterTaskId");
            let after = match (after_created_at, after_task_id) {
                (Some(created_at), Some(task_id)) => Some((created_at, task_id)),
                (None, None) => None,
                _ => {
                    return Err(StoreError::Invalid(
                        "scheduler cursor requires both afterCreatedAt and afterTaskId".into(),
                    ))
                }
            };
            super::scheduler::tick(
                store,
                &workspace_id,
                number(&request.payload, "limit", 500),
                after,
            )
        }
        "timeline.projection" => {
            let workspace_id = required_workspace(store, request)?;
            super::projection::timeline(
                store,
                &workspace_id,
                number_i64(&request.payload, "afterRevision", 0),
                number(&request.payload, "limit", 500),
            )
        }
        "plugin.upsert" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can register a capability package".into(),
                ));
            }
            super::plugin::upsert(
                store,
                &workspace_id,
                request
                    .payload
                    .get("manifest")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
                value_bool(&request.payload, "enabled", false),
                &actor(&request.payload),
            )
        }
        "plugin.set_enabled" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can change workspace capability settings".into(),
                ));
            }
            super::plugin::set_enabled(
                store,
                &workspace_id,
                required_string(&request.payload, "pluginId")?,
                value_bool(&request.payload, "enabled", false),
                &actor(&request.payload),
            )
        }
        "plugin.rollback" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can roll back a capability package".into(),
                ));
            }
            super::plugin::rollback(
                store,
                &workspace_id,
                required_string(&request.payload, "pluginId")?,
                value_str(&request.payload, "version"),
                &actor(&request.payload),
            )
        }
        "plugin.task.configure" => {
            let workspace_id = required_workspace(store, request)?;
            if actor(&request.payload) != "user" {
                return Err(StoreError::Invalid(
                    "only the user can grant capability packages to a task".into(),
                ));
            }
            super::plugin::configure_task(
                store,
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                required_string(&request.payload, "pluginId")?,
                value_bool(&request.payload, "enabled", false),
                string_array(&request.payload, "capabilities"),
                "user",
            )
        }
        "plugin.capability.authorize" => {
            let workspace_id = required_workspace(store, request)?;
            let agent_id = owned_or_actor(&request.payload, "agentId")?;
            super::plugin::authorize_capability(
                store,
                &workspace_id,
                required_string(&request.payload, "taskId")?,
                required_string(&request.payload, "runId")?,
                &agent_id,
                required_string(&request.payload, "pluginId")?,
                required_string(&request.payload, "capability")?,
            )
        }
        "plugin.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(super::plugin::list(
                store,
                &workspace_id,
                value_str(&request.payload, "taskId")
            )?))
        }
        "trigger.upsert" => {
            let workspace_id = required_workspace(store, request)?;
            super::trigger::upsert(
                store,
                &workspace_id,
                value_str(&request.payload, "triggerType").unwrap_or("manual"),
                request
                    .payload
                    .get("config")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
                value_bool(&request.payload, "enabled", true),
                &actor(&request.payload),
            )
        }
        "trigger.list" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!(super::trigger::list(store, &workspace_id)?))
        }
        "project.world_map" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(
                json!({"workspace": store.workspace(&workspace_id)?, "tasks": store.list_tasks(&workspace_id, None, 5000, 0)?, "relations": store.relations(&workspace_id, None)?, "agents": store.list_agents(&workspace_id)?, "artifacts": store.artifacts(&workspace_id, None)?}),
            )
        }
        "agent.evaluate" => {
            let workspace_id = required_workspace(store, request)?;
            super::evaluation::agent_summary(
                store,
                &workspace_id,
                value_str(&request.payload, "agentId"),
            )
        }
        "task.preview" => {
            let workspace_id = required_workspace(store, request)?;
            Ok(json!({
                "workspace": store.workspace(&workspace_id)?,
                "tasks": store.list_tasks(&workspace_id, None, 5000, 0)?,
                "agents": store.list_agents(&workspace_id)?,
                "policy": policy::default_values(),
                "sideEffects": ["file_write", "network", "external_channel", "publish", "delete"],
                "executed": false
            }))
        }
        "task.shadow_review" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            let role = value_str(&request.payload, "role").unwrap_or("安全");
            let approval = store.create_approval(
                &workspace_id,
                Some(task_id),
                None,
                ApprovalKind::Other,
                &format!("{role}影子审查结果"),
                value_str(&request.payload, "detail")
                    .unwrap_or("影子审查 Agent 请求查看任务证据。"),
                value_str(&request.payload, "agentId").unwrap_or("shadow-reviewer"),
            )?;
            Ok(json!({"approval": approval, "isolated": true, "affectsMainResult": false}))
        }
        "external.event" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = value_str(&request.payload, "taskId");
            let source = value_str(&request.payload, "source").unwrap_or("external");
            let nonce = required_string(&request.payload, "nonce")?;
            let action = value_str(&request.payload, "action").unwrap_or("information");
            validate_external_authorization(
                &request.payload,
                &workspace_id,
                source,
                action,
                task_id,
                desktop_secret,
            )?;
            store.consume_external_nonce(&workspace_id, source, nonce, &request.request_id)?;
            if let Some(approval_id) = value_str(&request.payload, "approvalId") {
                let approval = store.approval(&workspace_id, approval_id)?;
                if approval["taskId"].as_str() != task_id
                    || approval["runId"].as_str() != value_str(&request.payload, "runId")
                {
                    return Err(StoreError::Invalid(
                        "external action does not match the approval scope".into(),
                    ));
                }
                let status = match action {
                    "approve" => ApprovalStatus::Approved,
                    "reject" => ApprovalStatus::Rejected,
                    "information" => ApprovalStatus::NeedsInformation,
                    _ => {
                        return Err(StoreError::Invalid(
                            "unknown external approval action".into(),
                        ))
                    }
                };
                let subject = request
                    .payload
                    .pointer("/authorization/subject")
                    .and_then(Value::as_str)
                    .unwrap_or("external");
                let actor_id = format!("external:{}:{}", source, subject);
                if approval["kind"] == ApprovalKind::FinalConfirmation.as_str() {
                    let resolved = store.resolve_final_confirmation(
                        &workspace_id,
                        approval_id,
                        status.clone(),
                        &actor_id,
                        value_str(&request.payload, "content"),
                    )?;
                    if status == ApprovalStatus::NeedsInformation {
                        route_approval_information(
                            store,
                            &workspace_id,
                            approval["taskId"].as_str(),
                            approval_id,
                            value_str(&request.payload, "content"),
                            &actor_id,
                        )?;
                    } else if matches!(status, ApprovalStatus::Rejected | ApprovalStatus::Cancelled)
                    {
                        route_final_confirmation_feedback(
                            store,
                            &workspace_id,
                            approval["taskId"].as_str(),
                            approval_id,
                            status.clone(),
                            value_str(&request.payload, "content"),
                            &actor_id,
                        )?;
                    }
                    return Ok(resolved);
                }
                let resolved = store.resolve_approval(
                    &workspace_id,
                    approval_id,
                    status.clone(),
                    &actor_id,
                    value_str(&request.payload, "content"),
                )?;
                apply_approval_resolution(
                    store,
                    &workspace_id,
                    &approval,
                    &status,
                    value_str(&request.payload, "content"),
                    &actor_id,
                )?;
                Ok(
                    json!({"accepted": true, "approval": resolved, "auditNonce": request.request_id}),
                )
            } else {
                let approval = store.create_approval(
                    &workspace_id,
                    task_id,
                    value_str(&request.payload, "runId"),
                    ApprovalKind::ExternalChannel,
                    &format!("外部渠道：{action}"),
                    value_str(&request.payload, "content").unwrap_or("收到外部补充信息。"),
                    source,
                )?;
                Ok(
                    json!({"accepted": true, "approval": approval, "auditNonce": request.request_id}),
                )
            }
        }
        "task.branch" => {
            let workspace_id = required_workspace(store, request)?;
            let source_id = required_string(&request.payload, "taskId")?;
            store.require_task_in_workspace(source_id, &workspace_id)?;
            let source = store.task(source_id)?;
            let branched = store.create_task(TaskCreateInput {
                workspace_id,
                parent_id: source.parent_id.clone(),
                title: format!("{} · 分支", source.title),
                objective: source.objective.clone(),
                kind: source.kind.clone(),
                owner_agent_id: source.owner_agent_id.clone(),
                success_conditions: source.success_conditions.clone(),
                required_artifacts: source.required_artifacts.clone(),
                risk_level: source.risk_level.clone(),
                auto_complete_allowed: source.auto_complete_allowed,
                workspace_mode: source.workspace_mode.clone(),
                worktree_enabled: source.worktree_enabled,
                actor_id: actor(&request.payload),
            })?;
            let _ = store.add_relation(RelationInput {
                workspace_id: branched.workspace_id.clone(),
                from_task_id: branched.id.clone(),
                to_task_id: source.id.clone(),
                relation_type: RelationType::Merges,
                actor_id: actor(&request.payload),
            });
            Ok(json!({"sourceTaskId": source.id, "branch": branched}))
        }
        "task.replay" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            store.require_task_in_workspace(task_id, &workspace_id)?;
            let after_revision = number_i64(&request.payload, "afterRevision", 0);
            let limit = number(&request.payload, "limit", 500).clamp(1, 4999);
            let mut events = super::event_log::page(
                store,
                &workspace_id,
                after_revision,
                limit + 1,
                Some(task_id),
            )?;
            let has_more = events.len() > limit;
            events.truncate(limit);
            let next_revision = events
                .last()
                .map(|event| event.revision)
                .unwrap_or(after_revision);
            let mut replay = super::projection::replay(&events);
            if let Some(object) = replay.as_object_mut() {
                object.insert("taskId".into(), json!(task_id));
                object.insert("afterRevision".into(), json!(after_revision));
                object.insert("nextRevision".into(), json!(next_revision));
                object.insert("hasMore".into(), json!(has_more));
            }
            Ok(replay)
        }
        "task.complete.check" => {
            let workspace_id = required_workspace(store, request)?;
            let task_id = required_string(&request.payload, "taskId")?;
            store.require_task_in_workspace(task_id, &workspace_id)?;
            completion_check(store, &workspace_id, task_id)
        }
        "backup" => {
            let destination = required_string(&request.payload, "destination")?;
            store.backup_to(destination)?;
            Ok(json!({"backedUp": true}))
        }
        "cancel" => Ok(json!({"cancelled": true, "requestId": request.request_id})),
        operation => Err(StoreError::Invalid(format!(
            "unknown operation: {operation}"
        ))),
    }
}

fn maybe_create_shadow_review(store: &mut CollaborationStore, task: &Task) -> StoreResult<()> {
    if task.title.contains("影子审查") {
        return Ok(());
    }
    let title = task.title.to_lowercase();
    let artifacts = task
        .required_artifacts
        .iter()
        .map(|item| item.to_lowercase())
        .collect::<Vec<_>>();
    let category = if artifacts.iter().any(|item| item == "security_report")
        || title.contains("安全")
        || title.contains("security")
    {
        Some(("security", "安全影子审查", "安全审查", "安全 Agent"))
    } else if artifacts.iter().any(|item| item == "release")
        || title.contains("发布")
        || title.contains("release")
    {
        Some(("release", "发布影子审查", "发布审查", "发布 Agent"))
    } else {
        None
    };
    let Some((policy_key, title_prefix, reviewer_role, base_role)) = category else {
        return Ok(());
    };
    let policy = store.effective_policy(&task.workspace_id, None, Some(&task.id), None)?;
    if !policy
        .pointer(&format!("/shadowReview/{policy_key}"))
        .and_then(Value::as_bool)
        .unwrap_or(true)
    {
        return Ok(());
    }

    let reviewer = store
        .list_agents(&task.workspace_id)?
        .into_iter()
        .find(|agent| agent.role == reviewer_role);
    let reviewer_id = match reviewer {
        Some(agent) => agent.id,
        None => {
            store
                .create_agent(
                    &task.workspace_id,
                    reviewer_role,
                    &format!("{base_role}影子审查"),
                    "独立只读审查、风险识别和证据复核",
                    "system",
                )?
                .id
        }
    };
    let review_task = TaskCreateInput {
        workspace_id: task.workspace_id.clone(),
        parent_id: Some(task.id.clone()),
        title: format!("{title_prefix}：{}", task.title),
        objective: format!(
            "独立审查主任务 {}（{}）。先用 read_collaboration_snapshot 找到父任务产物，再用 read_collaboration_artifact 阅读相关版本和证据。只读分析，不修改项目文件。完成后调用 submit_collaboration_artifact，taskId 保持当前审查任务 ID，并将 targetTaskId 设为主任务 {}，把审查结论作为 artifactType 为 {} 的 required 产物提交。明确列出风险、证据、严重度和建议。审查产物仍需用户或评审者接受后才会满足主任务完成条件。",
            task.id,
            task.title,
            task.id,
            if policy_key == "security" { "security_report" } else { "release" },
        ),
        kind: TaskKind::Exploration,
        owner_agent_id: Some(reviewer_id),
        success_conditions: Vec::new(),
        required_artifacts: Vec::new(),
        risk_level: "high".into(),
        auto_complete_allowed: false,
        workspace_mode: "read_only".into(),
        worktree_enabled: false,
        actor_id: "system".into(),
    };
    store.create_task(review_task)?;
    Ok(())
}

fn cancel_task_runs(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
    reason: &str,
) -> StoreResult<()> {
    let mut offset = 0usize;
    loop {
        let runs = store.list_runs(workspace_id, Some(task_id), None, 5000, offset)?;
        if runs.is_empty() {
            break;
        }
        let count = runs.len();
        for run in runs {
            if matches!(
                run["status"].as_str(),
                Some("queued" | "running" | "waiting" | "blocked")
            ) {
                store.transition_run(
                    workspace_id,
                    run["id"].as_str().unwrap_or_default(),
                    RunStatus::Cancelled,
                    None,
                    "system",
                    Some(reason),
                )?;
            }
        }
        if count < 5000 {
            break;
        }
        offset += count;
    }
    Ok(())
}

fn cancel_pending_task_approvals(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
) -> StoreResult<()> {
    let approvals = store.list_approvals(workspace_id, Some("pending"))?;
    for approval in approvals {
        if approval["taskId"].as_str() == Some(task_id) {
            store.resolve_approval(
                workspace_id,
                approval["id"].as_str().unwrap_or_default(),
                ApprovalStatus::Cancelled,
                "system",
                Some("任务已暂停或取消"),
            )?;
        }
    }
    Ok(())
}

fn transition_task_descendants(
    store: &mut CollaborationStore,
    workspace_id: &str,
    parent_id: &str,
    target: TaskStatus,
) -> StoreResult<()> {
    let mut all_tasks = Vec::new();
    let mut offset = 0usize;
    loop {
        let page = store.list_tasks(workspace_id, None, 5000, offset)?;
        if page.is_empty() {
            break;
        }
        let count = page.len();
        all_tasks.extend(page);
        if count < 5000 {
            break;
        }
        offset += count;
    }
    let mut children = std::collections::HashMap::<String, Vec<Task>>::new();
    for task in all_tasks {
        if let Some(parent) = task.parent_id.as_deref() {
            children.entry(parent.to_owned()).or_default().push(task);
        }
    }
    let mut pending = vec![parent_id.to_owned()];
    let mut visited = std::collections::HashSet::new();
    while let Some(parent) = pending.pop() {
        if !visited.insert(parent.clone()) {
            continue;
        }
        for child in children.get(&parent).into_iter().flatten() {
            pending.push(child.id.clone());
            let next = match target {
                TaskStatus::Paused
                    if !matches!(
                        child.status,
                        TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Cancelled
                    ) =>
                {
                    Some(TaskStatus::Paused)
                }
                TaskStatus::Cancelled
                    if !matches!(child.status, TaskStatus::Completed | TaskStatus::Cancelled) =>
                {
                    Some(TaskStatus::Cancelled)
                }
                TaskStatus::Collaborating if child.status == TaskStatus::Paused => {
                    Some(TaskStatus::Planning)
                }
                _ => None,
            };
            let Some(next) = next else { continue };
            if matches!(next, TaskStatus::Paused | TaskStatus::Cancelled) {
                cancel_task_runs(store, workspace_id, &child.id, "父任务已暂停或取消")?;
                cancel_pending_task_approvals(store, workspace_id, &child.id)?;
            }
            store.transition_task(TaskTransitionInput {
                task_id: child.id.clone(),
                status: next,
                expected_revision: Some(child.revision),
                actor_id: "system".into(),
                reason: Some("由父任务状态联动".into()),
            })?;
        }
    }
    Ok(())
}

fn hold_for_approval(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: Option<&str>,
    run_id: Option<&str>,
    actor_id: &str,
) -> StoreResult<()> {
    if let Some(run_id) = run_id {
        store.transition_run(
            workspace_id,
            run_id,
            RunStatus::Waiting,
            None,
            actor_id,
            Some("等待人工审批"),
        )?;
    }
    if let Some(task_id) = task_id {
        let task = store.task(task_id)?;
        if task.status == TaskStatus::Collaborating {
            store.transition_task(TaskTransitionInput {
                task_id: task_id.to_owned(),
                status: TaskStatus::WaitingUser,
                expected_revision: Some(task.revision),
                actor_id: actor_id.into(),
                reason: Some("等待人工审批".into()),
            })?;
        }
    }
    Ok(())
}

fn resume_after_approval(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: Option<&str>,
    run_id: Option<&str>,
    actor_id: &str,
    _approved: bool,
) -> StoreResult<()> {
    if let Some(task_id) = task_id {
        let task = store.task(task_id)?;
        if matches!(task.status, TaskStatus::Paused | TaskStatus::Cancelled) {
            if let Some(run_id) = run_id {
                store.transition_run(
                    workspace_id,
                    run_id,
                    RunStatus::Cancelled,
                    None,
                    actor_id,
                    Some("任务已暂停或取消"),
                )?;
            }
            return Ok(());
        }
    }
    if let Some(task_id) = task_id {
        let task = store.task(task_id)?;
        if task.status == TaskStatus::WaitingUser {
            store.transition_task(TaskTransitionInput {
                task_id: task_id.to_owned(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: actor_id.into(),
                reason: Some("审批已处理，Agent 继续协作".into()),
            })?;
        }
    }
    if let Some(run_id) = run_id {
        store.transition_run(
            workspace_id,
            run_id,
            RunStatus::Running,
            None,
            actor_id,
            Some("审批已处理"),
        )?;
    }
    Ok(())
}

fn apply_approval_resolution(
    store: &mut CollaborationStore,
    workspace_id: &str,
    approval: &Value,
    status: &ApprovalStatus,
    response: Option<&str>,
    actor_id: &str,
) -> StoreResult<()> {
    if !matches!(
        status,
        ApprovalStatus::Approved
            | ApprovalStatus::Rejected
            | ApprovalStatus::Cancelled
            | ApprovalStatus::NeedsInformation
    ) {
        return Ok(());
    }

    let is_budget = approval["kind"] == ApprovalKind::Budget.as_str();
    let run_id = approval["runId"].as_str();
    if let Some(run_id) = run_id {
        let run = store.run_record(workspace_id, run_id)?;
        let run_status = run["status"].as_str().unwrap_or_default();
        if matches!(
            run_status,
            "completed" | "failed" | "cancelled" | "interrupted"
        ) {
            if run_status != "completed" {
                if let Some(task_id) = approval["taskId"].as_str() {
                    let task = store.task(task_id)?;
                    if task.status == TaskStatus::WaitingUser {
                        store.transition_task(TaskTransitionInput {
                            task_id: task_id.to_owned(),
                            status: TaskStatus::Collaborating,
                            expected_revision: Some(task.revision),
                            actor_id: actor_id.to_owned(),
                            reason: Some("运行已停止，可在处理审批后重试".into()),
                        })?;
                    }
                }
            }
            if status == &ApprovalStatus::NeedsInformation {
                route_approval_information(
                    store,
                    workspace_id,
                    approval["taskId"].as_str(),
                    approval["id"].as_str().unwrap_or_default(),
                    response,
                    actor_id,
                )?;
            }
            return Ok(());
        }
    }
    if is_budget {
        if let Some(run_id) = run_id {
            if matches!(status, ApprovalStatus::Rejected | ApprovalStatus::Cancelled) {
                store.transition_run(
                    workspace_id,
                    run_id,
                    if status == &ApprovalStatus::Cancelled {
                        RunStatus::Cancelled
                    } else {
                        RunStatus::Failed
                    },
                    None,
                    actor_id,
                    Some(if status == &ApprovalStatus::Cancelled {
                        "预算扩展已取消"
                    } else {
                        "预算扩展被拒绝"
                    }),
                )?;
                if let Some(task_id) = approval["taskId"].as_str() {
                    let task = store.task(task_id)?;
                    if task.status == TaskStatus::WaitingUser {
                        store.transition_task(TaskTransitionInput {
                            task_id: task_id.to_owned(),
                            status: TaskStatus::Collaborating,
                            expected_revision: Some(task.revision),
                            actor_id: actor_id.to_owned(),
                            reason: Some("预算扩展未获批准，任务可在调整后重试".into()),
                        })?;
                    }
                }
                return Ok(());
            }
        } else if status != &ApprovalStatus::NeedsInformation {
            // A blocked new run has not paused a run or task.
            return Ok(());
        }
    }

    resume_after_approval(
        store,
        workspace_id,
        approval["taskId"].as_str(),
        run_id,
        actor_id,
        status == &ApprovalStatus::Approved,
    )?;
    if status == &ApprovalStatus::NeedsInformation && (is_budget || run_id.is_none()) {
        route_approval_information(
            store,
            workspace_id,
            approval["taskId"].as_str(),
            approval["id"].as_str().unwrap_or_default(),
            response,
            actor_id,
        )?;
    }
    Ok(())
}

fn route_approval_information(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: Option<&str>,
    approval_id: &str,
    content: Option<&str>,
    actor_id: &str,
) -> StoreResult<()> {
    route_approval_followup(
        store,
        workspace_id,
        task_id,
        approval_id,
        content,
        actor_id,
        &format!("用户补充了审批「{approval_id}」的信息"),
        "将补充信息纳入任务判断并继续协作",
    )
}

fn route_final_confirmation_feedback(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: Option<&str>,
    approval_id: &str,
    status: ApprovalStatus,
    content: Option<&str>,
    actor_id: &str,
) -> StoreResult<()> {
    let (lead, expected_action, default_content) = match status {
        ApprovalStatus::Rejected => (
            format!("用户拒绝了最终确认「{approval_id}」"),
            "依据反馈修订任务产物并重新提交完成结果",
            "请重新检查任务目标和现有成果，完成必要修订后再次提交结果。",
        ),
        ApprovalStatus::Cancelled => (
            format!("用户取消了最终确认「{approval_id}」"),
            "继续协作并确认是否需要修改成果，准备好后重新提交",
            "最终确认已取消。请继续协作，检查是否需要修改成果，并在准备好后重新提交。",
        ),
        _ => return Ok(()),
    };
    route_approval_followup(
        store,
        workspace_id,
        task_id,
        approval_id,
        Some(
            content
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(default_content),
        ),
        actor_id,
        &lead,
        expected_action,
    )
}

fn route_approval_followup(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: Option<&str>,
    approval_id: &str,
    content: Option<&str>,
    actor_id: &str,
    lead: &str,
    expected_action: &str,
) -> StoreResult<()> {
    let (Some(task_id), Some(content)) = (task_id, content) else {
        return Ok(());
    };
    let task = store.task(task_id)?;
    let recipient = task.owner_agent_id.clone().or_else(|| {
        store
            .list_runs(workspace_id, Some(task_id), None, 5000, 0)
            .ok()?
            .into_iter()
            .rev()
            .find_map(|run| run["agentId"].as_str().map(ToOwned::to_owned))
    });
    let Some(recipient) = recipient else {
        return Ok(());
    };
    store.create_message(
        workspace_id,
        task_id,
        "user",
        Some(&recipient),
        MessageType::Decision,
        &format!("{lead}：\n{content}"),
        Some(expected_action),
        "high",
        json!({"approvalId": approval_id, "source": actor_id}),
    )?;
    Ok(())
}

fn completion_check(
    store: &CollaborationStore,
    workspace_id: &str,
    task_id: &str,
) -> StoreResult<Value> {
    let task = store.task(task_id)?;
    let artifacts = store.artifacts(workspace_id, Some(task_id))?;
    let registry_complete =
        super::artifact::required_artifacts_complete(store, workspace_id, task_id)?;
    let success_conditions_complete =
        task.kind == TaskKind::Exploration || !task.success_conditions.is_empty();
    let mut missing = Vec::new();
    if task.kind == TaskKind::Formal {
        for required in &task.required_artifacts {
            let found = artifacts.iter().any(|artifact| {
                let title_matches = artifact["title"]
                    .as_str()
                    .is_some_and(|title| title == required);
                let type_matches = artifact["artifactType"]
                    .as_str()
                    .is_some_and(|kind| kind == required);
                (title_matches || type_matches)
                    && matches!(
                        artifact["status"].as_str(),
                        Some("accepted" | "conditionally_accepted")
                    )
            });
            if !found {
                missing.push(required.clone());
            }
        }
    }
    let required_complete = task.kind == TaskKind::Exploration
        || (success_conditions_complete
            && !task.required_artifacts.is_empty()
            && registry_complete
            && missing.is_empty());
    let unfinished_children = store.unfinished_child_count(task_id)?;
    let pending_messages = store.unfinished_message_count(workspace_id, task_id)?;
    let can_converge = required_complete && unfinished_children == 0 && pending_messages == 0;
    Ok(
        json!({"taskId": task_id, "formal": task.kind == TaskKind::Formal, "successConditionsComplete": success_conditions_complete, "requiredArtifactsComplete": required_complete, "unfinishedChildren": unfinished_children, "pendingMessages": pending_messages, "canConverge": can_converge, "missing": missing}),
    )
}

fn map_error(error: StoreError) -> ErrorObject {
    match error {
        StoreError::NotFound(message) => ErrorObject::not_found(message),
        StoreError::Conflict { message, revision } => ErrorObject::conflict(message, revision),
        StoreError::Invalid(message) => ErrorObject::invalid(message),
        StoreError::Json(error) => ErrorObject::internal(error.to_string()),
        StoreError::Sql(error) => ErrorObject::internal(error.to_string()),
    }
}

fn collaboration_snapshot(
    store: &CollaborationStore,
    request: &Request,
    workspace_id: &str,
    agent_call: bool,
) -> StoreResult<Value> {
    let task_id = value_str(&request.payload, "taskId");
    if !agent_call {
        return Ok(json!({
            "workspace": store.workspace(workspace_id)?,
            "agents": match task_id {
                Some(task_id) => store.list_agents_for_task(workspace_id, task_id)?,
                None => store.list_agents(workspace_id)?,
            },
            "agentTemplates": store.list_agent_templates(workspace_id)?,
            "taskAgentProfiles": match task_id {
                Some(task_id) => store.list_task_agent_profiles(workspace_id, task_id)?,
                None => Vec::new(),
            },
            "tasks": store.list_tasks(workspace_id, value_str(&request.payload, "status"), number(&request.payload, "limit", 500), number(&request.payload, "offset", 0))?,
            "relations": store.relations(workspace_id, task_id)?,
            "messages": store.list_messages(workspace_id, task_id,
                number(&request.payload, "messageLimit", 12), number(&request.payload, "messageOffset", 0))?,
            "artifacts": store.artifacts(workspace_id, task_id)?,
            "approvals": store.list_approvals(workspace_id,
                value_str(&request.payload, "approvalStatus").or(Some("pending")))?,
            "runs": store.list_runs(workspace_id, task_id, value_str(&request.payload, "runStatus"),
                number(&request.payload, "runLimit", 500), number(&request.payload, "runOffset", 0))?,
            "memories": store.list_memories(workspace_id, value_str(&request.payload, "memoryStatus"))?,
            "longTermMemories": store.accepted_memories(workspace_id, false)?,
            "events": super::event_log::page(store, workspace_id,
                number_i64(&request.payload, "afterRevision", 0),
                number(&request.payload, "eventLimit", 500), value_str(&request.payload, "objectId"))?,
            "usage": store.usage_summary(workspace_id)?
        }));
    }

    let task_id = task_id
        .ok_or_else(|| StoreError::Invalid("Agent snapshot requires a task scope".into()))?;
    let ancestors = task_ancestor_ids(store, workspace_id, task_id)?;
    let mut scope_ids = store.task_subtree_ids(workspace_id, task_id)?;
    scope_ids.extend(ancestors.iter().cloned());
    let status = value_str(&request.payload, "status");
    let mut tasks = store
        .task_subtree(
            workspace_id,
            task_id,
            number(&request.payload, "limit", 500),
            number(&request.payload, "offset", 0),
        )?
        .into_iter()
        .filter(|task| status.is_none_or(|status| task.status.as_str() == status))
        .collect::<Vec<_>>();
    for ancestor_id in &ancestors {
        let ancestor = store.task(ancestor_id)?;
        if status.is_none_or(|status| ancestor.status.as_str() == status) {
            tasks.push(ancestor);
        }
    }
    tasks.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    let relations = store
        .relations(workspace_id, None)?
        .into_iter()
        .filter(|relation| {
            relation["fromTaskId"]
                .as_str()
                .is_some_and(|id| scope_ids.contains(id))
                && relation["toTaskId"]
                    .as_str()
                    .is_some_and(|id| scope_ids.contains(id))
        })
        .collect::<Vec<_>>();
    let approvals = store
        .list_approvals(
            workspace_id,
            value_str(&request.payload, "approvalStatus").or(Some("pending")),
        )?
        .into_iter()
        .filter(|approval| {
            approval["taskId"]
                .as_str()
                .is_some_and(|id| scope_ids.contains(id))
        })
        .collect::<Vec<_>>();
    let runs = store
        .list_runs(
            workspace_id,
            None,
            value_str(&request.payload, "runStatus"),
            number(&request.payload, "runLimit", 5000),
            number(&request.payload, "runOffset", 0),
        )?
        .into_iter()
        .filter(|run| {
            run["taskId"]
                .as_str()
                .is_some_and(|id| scope_ids.contains(id))
        })
        .collect::<Vec<_>>();
    let events = super::event_log::page(
        store,
        workspace_id,
        number_i64(&request.payload, "afterRevision", 0),
        number(&request.payload, "eventLimit", 500),
        None,
    )?
    .into_iter()
    .filter(|event| event.object_type == "task" && scope_ids.contains(&event.object_id))
    .collect::<Vec<_>>();
    let message_limit = number(&request.payload, "messageLimit", 12);
    let mut messages = store.list_messages(workspace_id, Some(task_id), message_limit, 0)?;
    for ancestor_id in &ancestors {
        messages.extend(store.list_messages(workspace_id, Some(ancestor_id), message_limit, 0)?);
    }
    messages.sort_by(|left, right| {
        right["createdAt"]
            .as_str()
            .unwrap_or("")
            .cmp(left["createdAt"].as_str().unwrap_or(""))
            .then_with(|| {
                right["id"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(left["id"].as_str().unwrap_or(""))
            })
    });
    messages.truncate(message_limit);
    let mut artifacts = store.artifacts(workspace_id, Some(task_id))?;
    for ancestor_id in &ancestors {
        artifacts.extend(store.artifacts(workspace_id, Some(ancestor_id))?);
    }
    artifacts.sort_by(|left, right| {
        left["createdAt"]
            .as_str()
            .unwrap_or("")
            .cmp(right["createdAt"].as_str().unwrap_or(""))
            .then_with(|| {
                left["id"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["id"].as_str().unwrap_or(""))
            })
    });
    Ok(json!({
        "workspace": store.workspace(workspace_id)?,
        "agents": store.list_agents_for_task(workspace_id, task_id)?,
        "agentTemplates": store.list_agent_templates(workspace_id)?,
        "taskAgentProfiles": store.list_task_agent_profiles(workspace_id, task_id)?,
        "tasks": tasks,
        "relations": relations,
        "messages": messages,
        "artifacts": artifacts,
        "approvals": approvals,
        "runs": runs,
        "memories": store.list_memories(workspace_id, Some("accepted"))?,
        "longTermMemories": store.accepted_memories(workspace_id, false)?,
        "events": events,
        "usage": []
    }))
}

fn task_ancestor_ids(
    store: &CollaborationStore,
    workspace_id: &str,
    task_id: &str,
) -> StoreResult<Vec<String>> {
    let task = store.task(task_id)?;
    if task.workspace_id != workspace_id {
        return Err(StoreError::NotFound("task not found in workspace".into()));
    }
    let mut ancestors = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut next = task.parent_id;
    while let Some(parent_id) = next {
        if !visited.insert(parent_id.clone()) {
            break;
        }
        let parent = store.task(&parent_id)?;
        if parent.workspace_id != workspace_id {
            return Err(StoreError::NotFound(
                "parent task not found in workspace".into(),
            ));
        }
        next = parent.parent_id.clone();
        ancestors.push(parent_id);
    }
    Ok(ancestors)
}

fn agent_task_scope_contains(
    store: &CollaborationStore,
    workspace_id: &str,
    current_task_id: &str,
    target_task_id: &str,
) -> StoreResult<bool> {
    if current_task_id == target_task_id {
        let task = store.task(current_task_id)?;
        return Ok(task.workspace_id == workspace_id);
    }

    let target = store.task(target_task_id)?;
    if target.workspace_id != workspace_id {
        return Ok(false);
    }
    let mut visited = std::collections::HashSet::new();
    let mut next = Some(target_task_id.to_owned());
    while let Some(task_id) = next {
        if !visited.insert(task_id.clone()) {
            break;
        }
        if task_id == current_task_id {
            return Ok(true);
        }
        next = store.task(&task_id)?.parent_id;
    }
    Ok(task_ancestor_ids(store, workspace_id, current_task_id)?
        .iter()
        .any(|ancestor_id| ancestor_id == target_task_id))
}

fn agent_can_submit_to_task(
    store: &CollaborationStore,
    workspace_id: &str,
    current_task_id: &str,
    target_task_id: &str,
) -> StoreResult<bool> {
    if current_task_id == target_task_id {
        let task = store.task(current_task_id)?;
        return Ok(task.workspace_id == workspace_id);
    }
    Ok(task_ancestor_ids(store, workspace_id, current_task_id)?
        .iter()
        .any(|ancestor_id| ancestor_id == target_task_id))
}

fn required_workspace(store: &mut CollaborationStore, request: &Request) -> StoreResult<String> {
    if let Some(id) = request
        .workspace_id
        .as_deref()
        .or_else(|| value_str(&request.payload, "workspaceId"))
    {
        store.require_workspace(id)?;
        return Ok(id.to_owned());
    }
    if let Some(path) = request
        .project_path
        .as_deref()
        .or_else(|| value_str(&request.payload, "projectPath"))
    {
        return store.ensure_workspace(path, None);
    }
    Err(StoreError::Invalid(
        "workspaceId or projectPath is required".into(),
    ))
}
fn actor(payload: &Value) -> String {
    value_str(payload, "actorId").unwrap_or("system").to_owned()
}

fn budget_metric_from_reason(reason: &str) -> &str {
    match reason.split_whitespace().next().unwrap_or_default() {
        "model_cost" => "model_cost",
        "request_count" => "request_count",
        "runtime_seconds" => "runtime_seconds",
        "tool_calls" => "tool_calls",
        _ => "concurrency",
    }
}

fn run_start_blocking_metric(
    store: &CollaborationStore,
    workspace_id: &str,
    limits: &budget::BudgetLimits,
) -> StoreResult<&'static str> {
    let active = store.active_run_count(workspace_id, None, None)? as f64;
    if limits.concurrency.is_some_and(|limit| active >= limit) {
        return Ok("concurrency");
    }
    let request_count = store
        .usage_summary(workspace_id)?
        .iter()
        .filter(|entry| entry["metric"] == "request_count")
        .filter_map(|entry| entry["amount"].as_f64())
        .sum::<f64>();
    if limits
        .request_count
        .is_some_and(|limit| request_count + 1.0 > limit)
    {
        return Ok("request_count");
    }
    Ok("concurrency")
}

fn approval_kind_for_category(category: &str) -> ApprovalKind {
    match category {
        "file_write" => ApprovalKind::FileWrite,
        "command" => ApprovalKind::Command,
        "network" => ApprovalKind::Network,
        "credential" => ApprovalKind::Credential,
        "external_channel" => ApprovalKind::ExternalChannel,
        "publish" => ApprovalKind::Publish,
        "delete" => ApprovalKind::Delete,
        "budget" => ApprovalKind::Budget,
        "conflict" => ApprovalKind::Conflict,
        "final_confirmation" => ApprovalKind::FinalConfirmation,
        _ => ApprovalKind::Other,
    }
}

fn effective_risk_level(task_risk: &str, requested_risk: Option<&str>) -> String {
    let rank = |value: &str| match value {
        "low" => 0,
        "normal" => 1,
        "high" => 2,
        _ => 2,
    };
    match rank(task_risk).max(requested_risk.map(rank).unwrap_or(0)) {
        0 => "low".into(),
        1 => "normal".into(),
        _ => "high".into(),
    }
}

fn deny_action_request(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
    run_id: Option<&str>,
    action: &ActionContext,
    actor_id: &str,
    reason: &str,
) -> StoreResult<Value> {
    let approval = store.create_approval(
        workspace_id,
        Some(task_id),
        run_id,
        approval_kind_for_category(&action.category),
        &format!("操作已被策略拒绝：{}", action.category),
        &format!("{}\n\n拒绝原因：{}", action.description, reason),
        actor_id,
    )?;
    let resolved = store.resolve_approval(
        workspace_id,
        &approval.id,
        ApprovalStatus::Rejected,
        actor_id,
        Some(reason),
    )?;
    Ok(json!({"decision": "deny", "reason": reason, "approval": resolved}))
}

fn validate_external_authorization(
    payload: &Value,
    workspace_id: &str,
    source: &str,
    action: &str,
    task_id: Option<&str>,
    desktop_secret: Option<&[u8]>,
) -> StoreResult<()> {
    let authorization = payload
        .get("authorization")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            StoreError::Invalid("external event requires an authorization ticket".into())
        })?;
    let subject = authorization
        .get("subject")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty() && value.len() <= 96)
        .ok_or_else(|| StoreError::Invalid("authorization subject is invalid".into()))?;
    authorization
        .get("source")
        .and_then(Value::as_str)
        .filter(|value| *value == source)
        .ok_or_else(|| {
            StoreError::Invalid("authorization source does not match event source".into())
        })?;
    let scopes = authorization
        .get("scopes")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::Invalid("authorization scopes are required".into()))?;
    if !scopes.iter().any(|scope| {
        scope
            .as_str()
            .is_some_and(|scope| scope == "*" || scope == "approval" || scope == action)
    }) {
        return Err(StoreError::Invalid(format!(
            "authorization subject {subject} is not allowed to perform {action}"
        )));
    }
    let issued_at = authorization
        .get("issuedAt")
        .and_then(Value::as_i64)
        .ok_or_else(|| StoreError::Invalid("authorization issuedAt is required".into()))?;
    let expires_at = authorization
        .get("expiresAt")
        .and_then(Value::as_i64)
        .ok_or_else(|| StoreError::Invalid("authorization expiresAt is required".into()))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    if issued_at > now + 30 || expires_at <= now || expires_at - issued_at > 15 * 60 {
        return Err(StoreError::Invalid(
            "authorization ticket is expired or has an invalid lifetime".into(),
        ));
    }
    let signature = authorization
        .get("signature")
        .and_then(Value::as_str)
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| StoreError::Invalid("authorization signature is invalid".into()))?;
    if let Some(ticket_task_id) = authorization.get("taskId").and_then(Value::as_str) {
        if task_id != Some(ticket_task_id) {
            return Err(StoreError::Invalid(
                "authorization task does not match event task".into(),
            ));
        }
    }
    let from_environment;
    let secret = if let Some(secret) = desktop_secret {
        secret
    } else {
        from_environment =
            std::env::var("NULLWAVE_COLLABORATION_WEBHOOK_SECRET").map_err(|_| {
                StoreError::Invalid("external authorization secret is not configured".into())
            })?;
        from_environment.as_bytes()
    };
    if secret.len() < 32 || secret.len() > 4096 {
        return Err(StoreError::Invalid(
            "external authorization secret has an invalid length".into(),
        ));
    }
    let canonical = canonical_external_payload(
        payload,
        workspace_id,
        source,
        action,
        task_id,
        subject,
        issued_at,
        expires_at,
        scopes,
    )?;
    let mut decoded = [0u8; 32];
    for (index, chunk) in signature.as_bytes().chunks_exact(2).enumerate() {
        let text = std::str::from_utf8(chunk)
            .map_err(|_| StoreError::Invalid("authorization signature is invalid".into()))?;
        decoded[index] = u8::from_str_radix(text, 16)
            .map_err(|_| StoreError::Invalid("authorization signature is invalid".into()))?;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret)
        .map_err(|_| StoreError::Invalid("external authorization secret is invalid".into()))?;
    mac.update(canonical.as_bytes());
    mac.verify_slice(&decoded).map_err(|_| {
        StoreError::Invalid("external authorization signature did not verify".into())
    })?;
    Ok(())
}

fn canonical_external_payload(
    payload: &Value,
    workspace_id: &str,
    source: &str,
    action: &str,
    task_id: Option<&str>,
    subject: &str,
    issued_at: i64,
    expires_at: i64,
    scopes: &[Value],
) -> StoreResult<String> {
    let mut normalized = scopes
        .iter()
        .filter_map(Value::as_str)
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    normalized.sort();
    normalized.dedup();
    let mut canonical = serde_json::Map::new();
    canonical.insert("action".into(), json!(action));
    canonical.insert(
        "approvalId".into(),
        payload.get("approvalId").cloned().unwrap_or(Value::Null),
    );
    canonical.insert(
        "content".into(),
        json!(payload.get("content").and_then(Value::as_str).unwrap_or("")),
    );
    canonical.insert("expiresAt".into(), json!(expires_at));
    canonical.insert("issuedAt".into(), json!(issued_at));
    canonical.insert(
        "nonce".into(),
        json!(payload.get("nonce").and_then(Value::as_str).unwrap_or("")),
    );
    canonical.insert(
        "runId".into(),
        payload.get("runId").cloned().unwrap_or(Value::Null),
    );
    canonical.insert("schemaVersion".into(), json!(1));
    canonical.insert("scopes".into(), json!(normalized));
    canonical.insert("source".into(), json!(source));
    canonical.insert("subject".into(), json!(subject));
    canonical.insert("taskId".into(), task_id.map_or(Value::Null, |id| json!(id)));
    canonical.insert("workspaceId".into(), json!(workspace_id));
    Ok(Value::Object(canonical).to_string())
}
fn owned_or_actor(payload: &Value, key: &str) -> StoreResult<String> {
    let actor_id = actor(payload);
    let Some(owner) = value_str(payload, key) else {
        return Ok(actor_id);
    };
    if owner != actor_id {
        return Err(StoreError::Invalid(format!(
            "{key} must match actorId to prevent actor impersonation"
        )));
    }
    Ok(owner.to_owned())
}
fn required_string<'a>(payload: &'a Value, key: &str) -> StoreResult<&'a str> {
    value_str(payload, key)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| StoreError::Invalid(format!("{key} is required")))
}
fn value_str<'a>(payload: &'a Value, key: &str) -> Option<&'a str> {
    payload.get(key).and_then(Value::as_str)
}
fn value_i64(payload: &Value, key: &str) -> Option<i64> {
    payload.get(key).and_then(Value::as_i64)
}
fn value_bool(payload: &Value, key: &str, default: bool) -> bool {
    payload.get(key).and_then(Value::as_bool).unwrap_or(default)
}
fn number(payload: &Value, key: &str, default: usize) -> usize {
    payload
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(default)
        .min(5000)
}
fn number_i64(payload: &Value, key: &str, default: i64) -> i64 {
    payload
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or(default)
        .max(0)
}
fn string_array(payload: &Value, key: &str) -> Vec<String> {
    payload
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hmac::{Hmac, Mac};
    use serde_json::json;
    use sha2::Sha256;

    fn request(request_id: &str, operation: &str, workspace_id: &str, payload: Value) -> Request {
        Request {
            schema_version: SCHEMA_VERSION,
            request_id: request_id.into(),
            operation: operation.into(),
            workspace_id: Some(workspace_id.into()),
            project_path: None,
            payload,
        }
    }

    fn workspace(store: &mut CollaborationStore, path: &str, id: &str) -> String {
        store.ensure_workspace(path, Some(id)).unwrap()
    }

    fn active_agent_run(
        store: &mut CollaborationStore,
        workspace_id: &str,
        task_id: &str,
        role: &str,
        capabilities: &[&str],
    ) -> (Agent, String) {
        super::super::plugin::ensure_builtin(store, workspace_id).unwrap();
        let agent = store
            .create_agent(workspace_id, role, role, "test capability grant", "user")
            .unwrap();
        let mut granted = store
            .task_plugin_assignment(
                workspace_id,
                task_id,
                super::super::plugin::BUILTIN_COLLABORATION_PLUGIN_ID,
            )
            .ok()
            .flatten()
            .and_then(|assignment| assignment["capabilities"].as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| value.as_str().map(ToOwned::to_owned))
            .collect::<Vec<_>>();
        for capability in capabilities {
            if !granted.iter().any(|existing| existing == capability) {
                granted.push((*capability).to_owned());
            }
        }
        super::super::plugin::configure_task(
            store,
            workspace_id,
            task_id,
            super::super::plugin::BUILTIN_COLLABORATION_PLUGIN_ID,
            true,
            granted,
            "user",
        )
        .unwrap();
        let run = store
            .start_run(workspace_id, task_id, &agent.id, json!({}), &agent.id)
            .unwrap();
        store
            .transition_run(
                workspace_id,
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();
        (agent, run.id)
    }
    #[test]
    fn health_request_is_idempotent() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let request = Request {
            schema_version: SCHEMA_VERSION,
            request_id: "health-1".into(),
            operation: "health".into(),
            workspace_id: None,
            project_path: None,
            payload: json!({}),
        };
        let first = handle_request(&mut store, request.clone());
        let second = handle_request(&mut store, request);
        assert_eq!(
            serde_json::to_string(&first).unwrap(),
            serde_json::to_string(&second).unwrap()
        );
    }

    #[test]
    fn agent_child_task_inherits_parent_workspace_mode_and_cannot_escalate() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/task-mode-inheritance",
            "workspace-task-mode",
        );
        let parent = handle_request(
            &mut store,
            request(
                "task-mode-parent",
                "task.create",
                &workspace_id,
                json!({"title":"Read only parent","objective":"Review safely","kind":"exploration","workspaceMode":"read_only","actorId":"user"}),
            ),
        );
        assert!(parent.ok, "{parent:?}");
        let parent_id = parent.result.unwrap()["id"].as_str().unwrap().to_owned();
        let (agent, run_id) = active_agent_run(
            &mut store,
            &workspace_id,
            &parent_id,
            "development",
            &["task.create_child"],
        );

        let inherited = handle_request(
            &mut store,
            request(
                "task-mode-inherited-child",
                "task.create",
                &workspace_id,
                json!({"taskId":parent_id.clone(),"parentId":parent_id.clone(),"title":"Read only child","objective":"Continue the review","kind":"exploration","pluginId":"internal.collaboration","capability":"task.create_child","runId":run_id,"actorId":agent.id.clone()}),
            ),
        );
        assert!(inherited.ok, "{inherited:?}");
        assert_eq!(inherited.result.unwrap()["workspaceMode"], "read_only");

        let escalated = handle_request(
            &mut store,
            request(
                "task-mode-escalated-child",
                "task.create",
                &workspace_id,
                json!({"taskId":parent_id,"parentId":parent_id,"title":"Writable child","objective":"Attempt access escalation","kind":"exploration","workspaceMode":"shared_write","pluginId":"internal.collaboration","capability":"task.create_child","runId":run_id,"actorId":agent.id}),
            ),
        );
        assert!(!escalated.ok);
        assert!(escalated.error.unwrap().message.contains("broader access"));
    }

    #[test]
    fn task_replay_returns_ordered_cursor_pages_and_reconstructed_state() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(&mut store, "/tmp/task-replay", "workspace-task-replay");
        let created = handle_request(
            &mut store,
            request(
                "replay-task-create",
                "task.create",
                &workspace_id,
                json!({"title":"Replay task","objective":"Verify event projection","kind":"exploration","actorId":"user"}),
            ),
        );
        assert!(created.ok, "{created:?}");
        let task_id = created.result.unwrap()["id"].as_str().unwrap().to_owned();
        let task = store.task(&task_id).unwrap();
        store
            .transition_task(TaskTransitionInput {
                task_id: task_id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "developer".into(),
                reason: Some("start work".into()),
            })
            .unwrap();

        let first = handle_request(
            &mut store,
            request(
                "replay-page-one",
                "task.replay",
                &workspace_id,
                json!({"taskId":task_id,"limit":1}),
            ),
        );
        assert!(first.ok, "{first:?}");
        let first = first.result.unwrap();
        assert_eq!(first["events"][0]["type"], "task.created");
        assert_eq!(first["projectedState"]["status"], "planning");
        assert_eq!(first["hasMore"], true);

        let next_revision = first["nextRevision"].as_i64().unwrap();
        let second = handle_request(
            &mut store,
            request(
                "replay-page-two",
                "task.replay",
                &workspace_id,
                json!({"taskId":task_id,"afterRevision":next_revision,"limit":1}),
            ),
        );
        assert!(second.ok, "{second:?}");
        let second = second.result.unwrap();
        assert_eq!(second["events"][0]["type"], "task.transitioned");
        assert_eq!(second["events"][0]["payload"]["to"], "collaborating");
        assert_eq!(second["hasMore"], false);
    }

    #[test]
    fn structured_agent_message_routes_claim_and_link_responses() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/message-routing",
            "workspace-message-routing",
        );
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Route an Agent request".into(),
                objective: "Deliver a linked Agent response".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let (sender, sender_run) = active_agent_run(
            &mut store,
            &workspace_id,
            &task.id,
            "development",
            &["message.send", "message.claim", "message.acknowledge"],
        );
        let (recipient, recipient_run) = active_agent_run(
            &mut store,
            &workspace_id,
            &task.id,
            "review",
            &["message.claim", "message.respond"],
        );
        let created = handle_request(
            &mut store,
            request(
                "message-route-create",
                "message.create",
                &workspace_id,
                json!({
                    "taskId": task.id,
                    "senderId": sender.id,
                    "recipientId": recipient.id,
                    "messageType": "request",
                    "content": "Please review the proposed approach",
                    "pluginId": "internal.collaboration",
                    "capability": "message.send",
                    "runId": sender_run,
                    "actorId": sender.id
                }),
            ),
        );
        assert!(created.ok, "{created:?}");
        let message_id = created.result.unwrap()["id"].as_str().unwrap().to_owned();
        let pending = handle_request(
            &mut store,
            request(
                "message-route-pending",
                "message.pending",
                &workspace_id,
                json!({"limit": 100}),
            ),
        );
        assert_eq!(pending.result.unwrap()[0]["id"], message_id);
        let claimed = handle_request(
            &mut store,
            request(
                "message-route-claim",
                "message.claim",
                &workspace_id,
                json!({"taskId":task.id,"messageId": message_id, "agentId": recipient.id,"pluginId":"internal.collaboration","capability":"message.claim","runId":recipient_run,"actorId": recipient.id}),
            ),
        );
        assert!(claimed.ok, "{claimed:?}");
        let responded = handle_request(
            &mut store,
            request(
                "message-route-respond",
                "message.respond",
                &workspace_id,
                json!({
                    "messageId": message_id,
                    "taskId": task.id,
                    "senderId": recipient.id,
                    "messageType": "review",
                    "content": "The approach is sound",
                    "pluginId": "internal.collaboration",
                    "capability": "message.respond",
                    "runId": recipient_run,
                    "actorId": recipient.id
                }),
            ),
        );
        assert!(responded.ok, "{responded:?}");
        let reply = responded.result.unwrap()["reply"].clone();
        assert_eq!(reply["replyToId"], message_id);
        assert_eq!(reply["status"], "open");
        let reply_id = reply["id"].as_str().unwrap().to_owned();
        let claimed = handle_request(
            &mut store,
            request(
                "message-route-reply-claim",
                "message.claim",
                &workspace_id,
                json!({"taskId":task.id,"messageId": reply_id, "agentId": sender.id,"pluginId":"internal.collaboration","capability":"message.claim","runId":sender_run,"actorId": sender.id}),
            ),
        );
        assert!(claimed.ok, "{claimed:?}");
        let acknowledged = handle_request(
            &mut store,
            request(
                "message-route-reply-ack",
                "message.acknowledge",
                &workspace_id,
                json!({"taskId":task.id,"messageId": reply_id, "agentId": sender.id,"pluginId":"internal.collaboration","capability":"message.acknowledge","runId":sender_run,"actorId": sender.id}),
            ),
        );
        assert!(acknowledged.ok, "{acknowledged:?}");
        assert_eq!(
            store
                .unfinished_message_count(&workspace_id, task.id.as_str())
                .unwrap(),
            0
        );
    }

    #[test]
    fn formal_task_cannot_complete_without_accepted_artifact() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "workspace".into(),
                operation: "workspace.ensure".into(),
                workspace_id: None,
                project_path: Some("/tmp/formal".into()),
                payload: json!({}),
            },
        );
        let workspace_id = workspace.result.unwrap().as_object().unwrap()["workspaceId"]
            .as_str()
            .unwrap()
            .to_owned();
        let task = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "formal-task".into(),
                operation: "task.create".into(),
                workspace_id: Some(workspace_id.clone()),
                project_path: None,
                payload: json!({"title":"formal","objective":"Complete the formal work and verify it","kind":"formal","successConditions":["pass"],"requiredArtifacts":["code"],"actorId":"user"}),
            },
        );
        let task_id = task.result.unwrap().as_object().unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let result = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "formal-complete".into(),
                operation: "task.transition".into(),
                workspace_id: Some(workspace_id),
                project_path: None,
                payload: json!({"taskId":task_id,"status":"completed","actorId":"user"}),
            },
        );
        assert!(!result.ok);
    }

    #[test]
    fn cancelling_a_task_cancels_active_runs_and_persists_the_task_state() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = store
            .ensure_workspace("/tmp/task-cancel-test", Some("workspace-task-cancel"))
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "cancel test".into(),
                objective: "cancel associated run".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let agent = store
            .create_agent(&workspace_id, "开发", "开发 Agent", "", "user")
            .unwrap();
        let run = store
            .start_run(&workspace_id, &task.id, &agent.id, json!({}), "user")
            .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();

        let result = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "cancel-task-and-run".into(),
                operation: "task.cancel".into(),
                workspace_id: Some(workspace_id.clone()),
                project_path: None,
                payload: json!({"taskId": task.id, "actorId": "user"}),
            },
        );
        assert!(result.ok, "cancel should succeed: {result:?}");
        assert_eq!(store.task(&task.id).unwrap().status, TaskStatus::Cancelled);
        let run = store
            .list_runs(&workspace_id, Some(&task.id), None, 10, 0)
            .unwrap();
        assert_eq!(run[0]["status"], "cancelled");
    }

    #[test]
    fn pausing_and_resuming_a_task_updates_descendants_and_runs() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(&mut store, "/tmp/task-tree", "workspace-task-tree");
        let parent = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "parent".into(),
                objective: "Coordinate child tasks and their runs".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let child = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: Some(parent.id.clone()),
                title: "child".into(),
                objective: "Implement the assigned child work".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let agent = store
            .create_agent(&workspace_id, "开发", "开发 Agent", "", "user")
            .unwrap();
        let run = store
            .start_run(&workspace_id, &child.id, &agent.id, json!({}), "user")
            .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();

        let paused = handle_request(
            &mut store,
            request(
                "pause-tree",
                "task.pause",
                &workspace_id,
                json!({"taskId": parent.id}),
            ),
        );
        assert!(paused.ok, "{paused:?}");
        assert_eq!(store.task(&parent.id).unwrap().status, TaskStatus::Paused);
        assert_eq!(store.task(&child.id).unwrap().status, TaskStatus::Paused);
        assert_eq!(
            store.run_record(&workspace_id, &run.id).unwrap()["status"],
            "cancelled"
        );

        let resumed = handle_request(
            &mut store,
            request(
                "resume-tree",
                "task.resume",
                &workspace_id,
                json!({"taskId": parent.id}),
            ),
        );
        assert!(resumed.ok, "{resumed:?}");
        assert_eq!(
            store.task(&parent.id).unwrap().status,
            TaskStatus::Collaborating
        );
        assert_eq!(store.task(&child.id).unwrap().status, TaskStatus::Planning);
    }

    #[test]
    fn security_tasks_create_a_read_only_shadow_review_child() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(&mut store, "/tmp/shadow-review", "workspace-shadow-review");
        let created = handle_request(
            &mut store,
            request(
                "security-task",
                "task.create",
                &workspace_id,
                json!({
                    "title": "安全改造",
                    "objective": "修复并审查路径校验",
                    "kind": "formal",
                    "successConditions": ["风险得到处理"],
                    "requiredArtifacts": ["security_report"],
                    "riskLevel": "high",
                    "actorId": "user"
                }),
            ),
        );
        assert!(created.ok, "{created:?}");
        let parent_id = created.result.unwrap()["id"].as_str().unwrap().to_owned();
        let tasks = store.list_tasks(&workspace_id, None, 20, 0).unwrap();
        let review = tasks
            .iter()
            .find(|task| task.parent_id.as_deref() == Some(&parent_id))
            .unwrap();
        assert_eq!(review.kind, TaskKind::Exploration);
        assert_eq!(review.workspace_mode, "read_only");
        let reviewer = store
            .list_agents(&workspace_id)
            .unwrap()
            .into_iter()
            .find(|agent| agent.id == review.owner_agent_id.clone().unwrap())
            .unwrap();
        assert_eq!(reviewer.role, "安全审查");
        assert!(review.objective.contains(&parent_id));
        assert!(review.objective.contains("targetTaskId"));
    }

    #[test]
    fn action_requests_respect_task_workspace_and_run_scope() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(&mut store, "/tmp/action-policy", "workspace-action-policy");
        let read_only = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "read-only reviewer".into(),
                objective: "Review the project without writing files".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let (reviewer, read_only_run) = active_agent_run(
            &mut store,
            &workspace_id,
            &read_only.id,
            "reviewer",
            &["action.request"],
        );
        let read_only_result = handle_request(
            &mut store,
            request(
                "read-only-write",
                "action.request",
                &workspace_id,
                json!({"taskId":read_only.id,"runId":read_only_run,"pluginId":"internal.collaboration","capability":"action.request","category":"file_write","description":"edit source","actorId":reviewer.id}),
            ),
        );
        assert!(read_only_result.ok, "{read_only_result:?}");
        assert_eq!(
            read_only_result.result.as_ref().unwrap()["decision"],
            "deny"
        );
        assert_eq!(
            read_only_result.result.as_ref().unwrap()["approval"]["status"],
            "rejected"
        );

        let writable = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "writable task".into(),
                objective: "Make an authorized file change".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let (developer, writable_run) = active_agent_run(
            &mut store,
            &workspace_id,
            &writable.id,
            "developer",
            &["action.request"],
        );
        let allowed = handle_request(
            &mut store,
            request(
                "writable-file-change",
                "action.request",
                &workspace_id,
                json!({"taskId":writable.id,"runId":writable_run,"pluginId":"internal.collaboration","capability":"action.request","category":"file_write","description":"edit source","actorId":developer.id}),
            ),
        );
        assert_eq!(allowed.result.unwrap()["decision"], "allow");

        let high_risk = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "high risk task".into(),
                objective: "Perform a sensitive change".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "high".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let (high_risk_agent, high_risk_run) = active_agent_run(
            &mut store,
            &workspace_id,
            &high_risk.id,
            "developer",
            &["action.request"],
        );
        let downgraded_risk = handle_request(
            &mut store,
            request(
                "high-risk-write",
                "action.request",
                &workspace_id,
                json!({"taskId":high_risk.id,"runId":high_risk_run,"pluginId":"internal.collaboration","capability":"action.request","category":"file_write","description":"change a sensitive file","riskLevel":"low","actorId":high_risk_agent.id}),
            ),
        );
        assert_eq!(
            downgraded_risk.result.unwrap()["decision"],
            "needs_approval"
        );

        let mismatched_run = handle_request(
            &mut store,
            request(
                "wrong-run-scope",
                "action.request",
                &workspace_id,
                json!({"taskId":writable.id,"runId":"run-elsewhere","pluginId":"internal.collaboration","capability":"action.request","category":"command","description":"run command","actorId":developer.id}),
            ),
        );
        assert_eq!(mismatched_run.error.unwrap().code, "not_found");
    }

    #[test]
    fn tool_budget_requires_approval_and_resumes_the_waiting_run() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(&mut store, "/tmp/tool-budget", "workspace-tool-budget");
        let policy = handle_request(
            &mut store,
            request(
                "budget-policy",
                "policy.set",
                &workspace_id,
                json!({"values":{"budget":{"toolCalls":1,"onLimit":"approval"}},"actorId":"user"}),
            ),
        );
        assert!(policy.ok, "{policy:?}");
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "budget task".into(),
                objective: "Exercise the tool-call budget".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let agent = store
            .create_agent(&workspace_id, "开发", "开发 Agent", "", "user")
            .unwrap();
        let run = store
            .start_run(&workspace_id, &task.id, &agent.id, json!({}), "user")
            .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();
        let gate_payload = json!({"taskId":task.id,"runId":run.id,"agentId":agent.id,"metric":"tool_calls","actorId":agent.id});
        let first = handle_request(
            &mut store,
            request(
                "tool-budget-1",
                "budget.authorize",
                &workspace_id,
                gate_payload.clone(),
            ),
        );
        assert_eq!(first.result.unwrap()["decision"], "allow");
        let second = handle_request(
            &mut store,
            request(
                "tool-budget-2",
                "budget.authorize",
                &workspace_id,
                gate_payload,
            ),
        );
        assert_eq!(
            second.result.as_ref().unwrap()["decision"],
            "needs_approval"
        );
        assert_eq!(
            store.task(&task.id).unwrap().status,
            TaskStatus::WaitingUser
        );
        assert_eq!(
            store.run_record(&workspace_id, &run.id).unwrap()["status"],
            "waiting"
        );
        let approval_id = second.result.unwrap()["approval"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let resolved = handle_request(
            &mut store,
            request(
                "approve-budget",
                "approval.resolve",
                &workspace_id,
                json!({"approvalId":approval_id,"status":"approved","actorId":"user"}),
            ),
        );
        assert!(resolved.ok, "{resolved:?}");
        assert_eq!(
            store.task(&task.id).unwrap().status,
            TaskStatus::Collaborating
        );
        assert_eq!(
            store.run_record(&workspace_id, &run.id).unwrap()["status"],
            "running"
        );
        let approved_call = handle_request(
            &mut store,
            request(
                "tool-budget-approved-call",
                "budget.authorize",
                &workspace_id,
                json!({"taskId":task.id,"runId":run.id,"agentId":agent.id,"metric":"tool_calls","actorId":agent.id}),
            ),
        );
        assert_eq!(approved_call.result.unwrap()["decision"], "allow");
        let used = store
            .usage_summary(&workspace_id)
            .unwrap()
            .iter()
            .find(|item| item["metric"] == "tool_calls")
            .unwrap()["amount"]
            .as_f64()
            .unwrap();
        assert_eq!(used, 2.0);
    }

    #[test]
    fn live_runtime_budget_accounts_deltas_and_consumes_one_approved_segment() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/live-runtime-budget",
            "workspace-live-runtime-budget",
        );
        let policy = handle_request(
            &mut store,
            request(
                "live-runtime-policy",
                "policy.set",
                &workspace_id,
                json!({"values":{"budget":{"runtimeSeconds":1,"onLimit":"approval"}},"actorId":"user"}),
            ),
        );
        assert!(policy.ok, "{policy:?}");
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Live runtime budget".into(),
                objective: "Count runtime while an Agent is active".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let transitioned = handle_request(
            &mut store,
            request(
                "live-runtime-task-start",
                "task.transition",
                &workspace_id,
                json!({"taskId":task.id,"status":"collaborating","actorId":"user"}),
            ),
        );
        assert!(transitioned.ok, "{transitioned:?}");
        let (agent, run_id) =
            active_agent_run(&mut store, &workspace_id, &task.id, "developer", &[]);
        let use_budget = |request_id: &str, amount: f64| {
            request(
                request_id,
                "budget.authorize",
                &workspace_id,
                json!({"taskId":task.id,"runId":run_id,"agentId":agent.id,"metric":"runtime_seconds","amount":amount,"actorId":agent.id}),
            )
        };
        let first = handle_request(&mut store, use_budget("live-runtime-first", 0.6));
        assert_eq!(first.result.unwrap()["decision"], "allow");
        let blocked = handle_request(&mut store, use_budget("live-runtime-blocked", 0.5));
        assert_eq!(
            blocked.result.as_ref().unwrap()["decision"],
            "needs_approval"
        );
        let approval_id = blocked.result.unwrap()["approval"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            store.approval(&workspace_id, &approval_id).unwrap()["detail"]
                .as_str()
                .unwrap()
                .contains("runtime_seconds")
        );
        let approved = handle_request(
            &mut store,
            request(
                "live-runtime-approve",
                "approval.resolve",
                &workspace_id,
                json!({"approvalId":approval_id,"status":"approved","actorId":"user"}),
            ),
        );
        assert!(approved.ok, "{approved:?}");
        let resumed = handle_request(&mut store, use_budget("live-runtime-approved", 0.5));
        assert_eq!(resumed.result.unwrap()["decision"], "allow");
        let exceeded_again = handle_request(&mut store, use_budget("live-runtime-next", 0.1));
        assert_eq!(
            exceeded_again.result.as_ref().unwrap()["decision"],
            "needs_approval"
        );
    }

    #[test]
    fn rejecting_a_live_budget_approval_stops_its_run_without_resuming_it() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/rejected-live-budget",
            "workspace-rejected-live-budget",
        );
        let policy = handle_request(
            &mut store,
            request(
                "rejected-live-budget-policy",
                "policy.set",
                &workspace_id,
                json!({"values":{"budget":{"runtimeSeconds":1,"onLimit":"approval"}},"actorId":"user"}),
            ),
        );
        assert!(policy.ok, "{policy:?}");
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Rejected runtime budget".into(),
                objective: "Stop cleanly when a runtime extension is rejected".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let (agent, run_id) =
            active_agent_run(&mut store, &workspace_id, &task.id, "developer", &[]);
        let blocked = handle_request(
            &mut store,
            request(
                "rejected-live-budget-use",
                "budget.authorize",
                &workspace_id,
                json!({"taskId":task.id,"runId":run_id,"agentId":agent.id,"metric":"runtime_seconds","amount":1.1,"actorId":agent.id}),
            ),
        );
        let approval_id = blocked.result.unwrap()["approval"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let rejected = handle_request(
            &mut store,
            request(
                "rejected-live-budget-resolution",
                "approval.resolve",
                &workspace_id,
                json!({"approvalId":approval_id,"status":"rejected","response":"停止当前运行","actorId":"user"}),
            ),
        );
        assert!(rejected.ok, "{rejected:?}");
        assert_eq!(
            store.run_record(&workspace_id, &run_id).unwrap()["status"],
            "failed"
        );
        assert_eq!(
            store.task(&task.id).unwrap().status,
            TaskStatus::Collaborating
        );
    }

    #[test]
    fn approved_run_start_budget_grant_allows_one_retry_without_duplicate_approvals() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/run-start-budget",
            "workspace-run-start-budget",
        );
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Run start budget".into(),
                objective: "Start once after the user approves the budget".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let agent = store
            .create_agent(&workspace_id, "developer", "Developer", "", "user")
            .unwrap();
        let policy = handle_request(
            &mut store,
            request(
                "run-start-budget-policy",
                "policy.set",
                &workspace_id,
                json!({"values":{"budget":{"requestCount":0,"onLimit":"approval"}},"actorId":"user"}),
            ),
        );
        assert!(policy.ok, "{policy:?}");
        let start_payload = json!({"taskId":task.id,"agentId":agent.id,"actorId":"user","input":{"objective":"start"}});
        let blocked = handle_request(
            &mut store,
            request(
                "run-start-budget-first",
                "run.start",
                &workspace_id,
                start_payload.clone(),
            ),
        );
        let first_approval_id = blocked.result.as_ref().unwrap()["approval"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(blocked.result.as_ref().unwrap()["blocked"], true);
        assert_eq!(store.task(&task.id).unwrap().status, TaskStatus::Planning);
        let duplicate = handle_request(
            &mut store,
            request(
                "run-start-budget-duplicate",
                "run.start",
                &workspace_id,
                start_payload,
            ),
        );
        assert!(duplicate.ok, "{duplicate:?}");
        assert_eq!(
            duplicate.result.as_ref().unwrap()["approval"]["id"],
            first_approval_id
        );
        let approved = handle_request(
            &mut store,
            request(
                "run-start-budget-approve",
                "approval.resolve",
                &workspace_id,
                json!({"approvalId":first_approval_id,"status":"approved","actorId":"user"}),
            ),
        );
        assert!(approved.ok, "{approved:?}");
        let authorizations = store
            .available_budget_authorizations(&workspace_id)
            .unwrap();
        assert_eq!(authorizations.len(), 1);
        assert_eq!(authorizations[0]["taskId"], task.id);
        assert_eq!(authorizations[0]["agentId"], agent.id);
        assert_eq!(authorizations[0]["metric"], "request_count");
        let retried = handle_request(
            &mut store,
            request(
                "run-start-budget-retry",
                "run.start",
                &workspace_id,
                json!({"taskId":task.id,"agentId":agent.id,"actorId":"user","input":{"objective":"start"}}),
            ),
        );
        assert!(
            retried.ok && retried.result.as_ref().unwrap()["id"].is_string(),
            "{retried:?}"
        );
        assert!(!store
            .available_budget_metrics(&workspace_id, &task.id, &agent.id)
            .unwrap()
            .contains("request_count"));
        assert!(store
            .available_budget_authorizations(&workspace_id)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn approved_retry_budget_does_not_resume_failed_run_as_running() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/run-retry-budget",
            "workspace-run-retry-budget",
        );
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Run retry budget".into(),
                objective: "Retry after approving a request budget".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let agent = store
            .create_agent(&workspace_id, "developer", "Developer", "", "user")
            .unwrap();
        let policy = handle_request(
            &mut store,
            request(
                "run-retry-budget-policy",
                "policy.set",
                &workspace_id,
                json!({"values":{"budget":{"requestCount":1,"onLimit":"approval"}},"actorId":"user"}),
            ),
        );
        assert!(policy.ok, "{policy:?}");
        let started = handle_request(
            &mut store,
            request(
                "run-retry-budget-initial-start",
                "run.start",
                &workspace_id,
                json!({"taskId":task.id,"agentId":agent.id,"actorId":"user","input":{}}),
            ),
        );
        let run_id = started.result.unwrap()["id"].as_str().unwrap().to_owned();
        assert!(
            handle_request(
                &mut store,
                request(
                    "run-retry-budget-fail",
                    "run.transition",
                    &workspace_id,
                    json!({"runId":run_id,"status":"failed","actorId":agent.id}),
                ),
            )
            .ok
        );
        let blocked = handle_request(
            &mut store,
            request(
                "run-retry-budget-blocked",
                "run.retry",
                &workspace_id,
                json!({"runId":run_id,"actorId":"user"}),
            ),
        );
        let approval_id = blocked.result.as_ref().unwrap()["approval"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let approved = handle_request(
            &mut store,
            request(
                "run-retry-budget-approve",
                "approval.resolve",
                &workspace_id,
                json!({"approvalId":approval_id,"status":"approved","actorId":"user"}),
            ),
        );
        assert!(approved.ok, "{approved:?}");
        assert_eq!(
            store.run_record(&workspace_id, &run_id).unwrap()["status"],
            "failed"
        );
        let retried = handle_request(
            &mut store,
            request(
                "run-retry-budget-retry",
                "run.retry",
                &workspace_id,
                json!({"runId":run_id,"actorId":"user"}),
            ),
        );
        assert_eq!(retried.result.as_ref().unwrap()["status"], "queued");
        assert_eq!(retried.result.as_ref().unwrap()["attempt"], 2);
    }

    #[test]
    fn agent_can_create_a_revision_only_for_its_own_related_artifact() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/artifact-revision-scope",
            "workspace-artifact-revision-scope",
        );
        let parent = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Parent task".into(),
                objective: "Own a required artifact".into(),
                kind: TaskKind::Formal,
                owner_agent_id: None,
                success_conditions: vec!["done".into()],
                required_artifacts: vec!["code_change".into()],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let child = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: Some(parent.id.clone()),
                title: "Revision task".into(),
                objective: "Revise the parent's artifact".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let (producer, run_id) = active_agent_run(
            &mut store,
            &workspace_id,
            &child.id,
            "developer",
            &["artifact.submit"],
        );
        let artifact = store
            .submit_artifact(
                &workspace_id,
                &parent.id,
                &producer.id,
                ArtifactType::CodeChange,
                "Implementation",
                "version one",
                true,
                json!({}),
            )
            .unwrap();
        let payload = json!({
            "taskId": child.id,
            "capabilityTaskId": child.id,
            "artifactId": artifact["id"],
            "producerId": producer.id,
            "expectedVersion": 1,
            "content": "version two",
            "runId": run_id,
            "pluginId": "internal.collaboration",
            "capability": "artifact.submit",
            "actorId": producer.id
        });
        let revised = handle_request(
            &mut store,
            request(
                "artifact-revision-related",
                "artifact.version.create",
                &workspace_id,
                payload.clone(),
            ),
        );
        assert!(revised.ok, "{revised:?}");
        assert_eq!(revised.result.unwrap()["version"], 2);
        let accepted_revision = store
            .review_artifact(
                &workspace_id,
                artifact["id"].as_str().unwrap(),
                "reviewer-user",
                2,
                ReviewResult::Accepted,
                "Revision fixes the requested changes",
            )
            .unwrap();
        assert_eq!(accepted_revision["artifactStatus"], "accepted");
        assert_eq!(
            store
                .artifact_detail(&workspace_id, artifact["id"].as_str().unwrap())
                .unwrap()["versions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let forged = handle_request(
            &mut store,
            request(
                "artifact-revision-forged-producer",
                "artifact.version.create",
                &workspace_id,
                json!({
                    "taskId": child.id,
                    "capabilityTaskId": child.id,
                    "artifactId": artifact["id"],
                    "producerId": "some-other-agent",
                    "expectedVersion": 2,
                    "content": "forged revision",
                    "runId": run_id,
                    "pluginId": "internal.collaboration",
                    "capability": "artifact.submit",
                    "actorId": producer.id
                }),
            ),
        );
        assert!(!forged.ok);
        assert_eq!(
            store
                .artifact_detail(&workspace_id, artifact["id"].as_str().unwrap())
                .unwrap()["versions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn rejected_final_confirmation_routes_feedback_before_completion_retries() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/final-confirmation-rejection",
            "workspace-final-rejection",
        );
        let agent = store
            .create_agent(
                &workspace_id,
                "开发",
                "实现 Agent",
                "修订实现和验证结果",
                "user",
            )
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Revise after final review".into(),
                objective: "Complete the work after user review".into(),
                kind: TaskKind::Exploration,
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
        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let run = store
            .start_run(&workspace_id, &task.id, &agent.id, json!({}), "user")
            .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                RunStatus::Completed,
                Some(json!({"summary": "Initial result"})),
                &agent.id,
                None,
            )
            .unwrap();
        let waiting = store
            .request_final_confirmation(&workspace_id, &task.id, &agent.id, Some(task.revision))
            .unwrap();
        let approval_id = waiting["approvalId"].as_str().unwrap();

        let response = handle_request(
            &mut store,
            request(
                "reject-final-confirmation",
                "approval.resolve",
                &workspace_id,
                json!({
                    "approvalId": approval_id,
                    "status": "rejected",
                    "response": "请补上失败场景验证。",
                    "actorId": "user"
                }),
            ),
        );
        assert!(response.ok, "{response:?}");
        assert_eq!(
            store.task(&task.id).unwrap().status,
            TaskStatus::Collaborating
        );
        let messages = store.pending_messages(&workspace_id, 10, None).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["recipientId"], agent.id);
        assert!(messages[0]["content"]
            .as_str()
            .unwrap()
            .contains("请补上失败场景验证。"));
        assert!(store
            .completion_candidates(&workspace_id, 10, None)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn structured_writes_reject_actor_impersonation() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "impersonation-workspace".into(),
                operation: "workspace.ensure".into(),
                workspace_id: None,
                project_path: Some("/tmp/impersonation".into()),
                payload: json!({}),
            },
        );
        let workspace_id = workspace.result.unwrap()["workspaceId"]
            .as_str()
            .unwrap()
            .to_owned();
        let task = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "impersonation-task".into(),
                operation: "task.create".into(),
                workspace_id: Some(workspace_id.clone()),
                project_path: None,
                payload: json!({
                    "title": "身份测试",
                    "objective": "Verify that the actor identity cannot be forged",
                    "kind": "exploration",
                    "actorId": "user"
                }),
            },
        );
        let task_id = task.result.unwrap()["id"].as_str().unwrap().to_owned();
        let message = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "impersonation-message".into(),
                operation: "message.create".into(),
                workspace_id: Some(workspace_id),
                project_path: None,
                payload: json!({
                    "taskId": task_id,
                    "senderId": "user",
                    "actorId": "agent-attacker",
                    "messageType": "progress",
                    "content": "伪造身份"
                }),
            },
        );
        assert!(!message.ok);
    }

    #[test]
    fn task_plugin_grants_require_user_actor() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/plugin-grant-actor",
            "workspace-plugin-grant-actor",
        );
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Task plugin scope".into(),
                objective: "Verify task capability grants are user managed".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        super::super::plugin::upsert(
            &mut store,
            &workspace_id,
            json!({
                "id": "internal.reader", "name": "Reader", "version": "1.0.0",
                "minProtocolVersion": 1, "maxProtocolVersion": 1,
                "capabilities": ["artifact.read"], "dependencies": []
            }),
            true,
            "user",
        )
        .unwrap();

        let response = handle_request(
            &mut store,
            request(
                "plugin-grant-agent-write",
                "plugin.task.configure",
                &workspace_id,
                json!({
                    "taskId": task.id,
                    "pluginId": "internal.reader",
                    "enabled": true,
                    "capabilities": ["artifact.read"],
                    "actorId": "agent-developer"
                }),
            ),
        );
        assert!(!response.ok);
        let ungated_message = handle_request(
            &mut store,
            request(
                "plugin-grant-message-without-capability",
                "message.create",
                &workspace_id,
                json!({
                    "taskId": task.id,
                    "senderId": "agent-developer",
                    "actorId": "agent-developer",
                    "messageType": "progress",
                    "content": "this request must be capability gated"
                }),
            ),
        );
        assert!(!ungated_message.ok);
    }

    #[test]
    fn template_invites_create_agents_scoped_to_the_selected_task() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/task-agent-invite",
            "workspace-task-agent-invite",
        );
        store.ensure_default_agent_templates(&workspace_id).unwrap();
        let create_task = |store: &mut CollaborationStore, title: &str| {
            store
                .create_task(TaskCreateInput {
                    workspace_id: workspace_id.clone(),
                    parent_id: None,
                    title: title.into(),
                    objective: "Keep a template invitation in one task channel".into(),
                    kind: TaskKind::Exploration,
                    owner_agent_id: None,
                    success_conditions: vec![],
                    required_artifacts: vec![],
                    risk_level: "normal".into(),
                    auto_complete_allowed: false,
                    workspace_mode: "read_only".into(),
                    worktree_enabled: false,
                    actor_id: "user".into(),
                })
                .unwrap()
        };
        let selected_task = create_task(&mut store, "Selected channel");
        let other_task = create_task(&mut store, "Other channel");
        let template = store.list_agent_templates(&workspace_id).unwrap().remove(0);
        let invited = handle_request(
            &mut store,
            request(
                "task-template-invite",
                "agent.invite",
                &workspace_id,
                json!({
                    "templateId": template.id,
                    "taskId": selected_task.id,
                    "actorId": "user"
                }),
            ),
        );
        assert!(invited.ok, "{invited:?}");
        let agent = invited.result.unwrap();
        let agent_id = agent["id"].as_str().unwrap();
        assert_eq!(agent["scopeTaskId"], selected_task.id);
        assert!(store
            .list_agents_for_task(&workspace_id, &selected_task.id)
            .unwrap()
            .iter()
            .any(|candidate| candidate.id == agent_id));
        assert!(!store
            .list_agents_for_task(&workspace_id, &other_task.id)
            .unwrap()
            .iter()
            .any(|candidate| candidate.id == agent_id));

        let resolved_elsewhere = handle_request(
            &mut store,
            request(
                "task-template-resolve-other",
                "task.agent.resolve",
                &workspace_id,
                json!({"taskId": other_task.id, "agentId": agent_id, "actorId": "user"}),
            ),
        );
        assert!(!resolved_elsewhere.ok);
    }

    #[test]
    fn agent_snapshot_includes_related_ancestors_but_hides_siblings() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = workspace(
            &mut store,
            "/tmp/agent-snapshot-scope",
            "workspace-agent-snapshot-scope",
        );
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Private task".into(),
                objective: "Only share this task and its children".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let child = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: Some(task.id.clone()),
                title: "Child task".into(),
                objective: "Stay within the parent scope".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let sibling = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Sibling secret".into(),
                objective: "Remain outside this Agent snapshot".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let parent_artifact = store
            .submit_artifact(
                &workspace_id,
                &task.id,
                "agent-product",
                ArtifactType::SecurityReport,
                "Parent security evidence",
                "Review the parent task's security evidence.",
                true,
                json!({"source": "test"}),
            )
            .unwrap();
        let parent_artifact_id = parent_artifact["id"].as_str().unwrap().to_owned();
        let (agent, run_id) = active_agent_run(
            &mut store,
            &workspace_id,
            &child.id,
            "reviewer",
            &[
                "collaboration.read",
                "artifact.read",
                "artifact.review",
                "artifact.submit",
            ],
        );
        let other_agent = store
            .create_agent(&workspace_id, "developer", "Developer", "", "user")
            .unwrap();
        let other_run = store
            .start_run(
                &workspace_id,
                &sibling.id,
                &other_agent.id,
                json!({}),
                "user",
            )
            .unwrap();
        store
            .create_approval(
                &workspace_id,
                Some(&sibling.id),
                Some(&other_run.id),
                ApprovalKind::Network,
                "Sibling approval",
                "must remain hidden from another task's Agent",
                "user",
            )
            .unwrap();

        let response = handle_request(
            &mut store,
            request(
                "agent-scoped-snapshot",
                "collaboration.snapshot",
                &workspace_id,
                json!({
                    "taskId": child.id,
                    "runId": run_id,
                    "agentId": agent.id,
                    "pluginId": "internal.collaboration",
                    "capability": "collaboration.read",
                    "actorId": agent.id
                }),
            ),
        );
        assert!(response.ok, "{response:?}");
        let snapshot = response.result.unwrap();
        let task_ids = snapshot["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value["id"].as_str())
            .collect::<Vec<_>>();
        assert!(task_ids.contains(&task.id.as_str()));
        assert!(task_ids.contains(&child.id.as_str()));
        assert!(!task_ids.contains(&sibling.id.as_str()));
        assert!(snapshot["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|artifact| {
                artifact["id"] == parent_artifact_id && artifact["taskId"] == task.id
            }));
        assert!(snapshot["approvals"].as_array().unwrap().is_empty());
        assert_eq!(snapshot["usage"], json!([]));
        assert!(snapshot["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|run| run["taskId"] != sibling.id));

        let parent_artifact_read = handle_request(
            &mut store,
            request(
                "read-parent-artifact-from-review-task",
                "artifact.get",
                &workspace_id,
                json!({
                    "taskId": child.id,
                    "artifactId": parent_artifact_id,
                    "runId": run_id,
                    "pluginId": "internal.collaboration",
                    "capability": "artifact.read",
                    "actorId": agent.id
                }),
            ),
        );
        assert!(parent_artifact_read.ok, "{parent_artifact_read:?}");

        let parent_artifact_review = handle_request(
            &mut store,
            request(
                "review-parent-artifact-from-review-task",
                "artifact.review",
                &workspace_id,
                json!({
                    "taskId": child.id,
                    "artifactId": parent_artifact_id,
                    "version": 1,
                    "reviewerId": agent.id,
                    "result": "accepted",
                    "comment": "Parent artifact is accessible to its child reviewer.",
                    "runId": run_id,
                    "pluginId": "internal.collaboration",
                    "capability": "artifact.review",
                    "actorId": agent.id
                }),
            ),
        );
        assert!(parent_artifact_review.ok, "{parent_artifact_review:?}");

        let parent_review_artifact = handle_request(
            &mut store,
            request(
                "submit-review-to-parent-task",
                "artifact.submit",
                &workspace_id,
                json!({
                    "taskId": task.id,
                    "capabilityTaskId": child.id,
                    "runId": run_id,
                    "producerId": agent.id,
                    "artifactType": "security_report",
                    "title": "Independent security review",
                    "content": "The reviewed evidence is acceptable.",
                    "required": true,
                    "pluginId": "internal.collaboration",
                    "capability": "artifact.submit",
                    "actorId": agent.id
                }),
            ),
        );
        assert!(parent_review_artifact.ok, "{parent_review_artifact:?}");
        let submitted_id = parent_review_artifact.result.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let submitted_detail = store.artifact_detail(&workspace_id, &submitted_id).unwrap();
        assert_eq!(submitted_detail["artifact"]["taskId"], task.id);

        let sibling_review_artifact = handle_request(
            &mut store,
            request(
                "submit-review-to-sibling-task",
                "artifact.submit",
                &workspace_id,
                json!({
                    "taskId": sibling.id,
                    "capabilityTaskId": child.id,
                    "runId": run_id,
                    "producerId": agent.id,
                    "artifactType": "security_report",
                    "title": "Out of scope review",
                    "content": "This must be rejected.",
                    "required": true,
                    "pluginId": "internal.collaboration",
                    "capability": "artifact.submit",
                    "actorId": agent.id
                }),
            ),
        );
        assert!(!sibling_review_artifact.ok);
    }

    #[test]
    fn workspace_ensure_registers_builtin_collaboration_capabilities_without_resetting_user_choice()
    {
        let mut store = CollaborationStore::in_memory().unwrap();
        let ensured = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "builtin-plugin-workspace".into(),
                operation: "workspace.ensure".into(),
                workspace_id: None,
                project_path: Some("/tmp/builtin-plugin".into()),
                payload: json!({}),
            },
        );
        assert!(ensured.ok, "{ensured:?}");
        let workspace_id = ensured.result.unwrap()["workspaceId"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(store.list_agents(&workspace_id).unwrap().is_empty());
        assert_eq!(store.list_agent_templates(&workspace_id).unwrap().len(), 8);
        let packages = super::super::plugin::list(&store, &workspace_id, None).unwrap();
        assert_eq!(
            packages
                .iter()
                .find(|plugin| plugin["id"] == "internal.collaboration")
                .unwrap()["enabled"],
            true
        );
        super::super::plugin::set_enabled(
            &mut store,
            &workspace_id,
            "internal.collaboration",
            false,
            "user",
        )
        .unwrap();

        let repeated = handle_request(
            &mut store,
            Request {
                schema_version: SCHEMA_VERSION,
                request_id: "builtin-plugin-workspace-again".into(),
                operation: "workspace.ensure".into(),
                workspace_id: Some(workspace_id.clone()),
                project_path: Some("/tmp/builtin-plugin".into()),
                payload: json!({}),
            },
        );
        assert!(repeated.ok, "{repeated:?}");
        assert_eq!(
            store
                .plugin(&workspace_id, "internal.collaboration")
                .unwrap()["enabled"],
            false
        );
        assert!(store.list_agents(&workspace_id).unwrap().is_empty());
        assert_eq!(store.list_agent_templates(&workspace_id).unwrap().len(), 8);
    }

    #[test]
    fn desktop_wechat_approvals_are_project_scoped_and_single_use() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let ws = store.ensure_workspace("/tmp/desktop-wechat", None).unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: ws.clone(),
                parent_id: None,
                title: "测试".into(),
                objective: "确认授权".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let secret = [42; 48];
        for (i, action) in ["approve", "reject"].iter().enumerate() {
            let item = store
                .create_approval(
                    &ws,
                    Some(&task.id),
                    None,
                    ApprovalKind::Network,
                    "网络",
                    "访问",
                    "agent",
                )
                .unwrap();
            let send = |s: &mut CollaborationStore, workspace: &str, nonce: &str| {
                submit_wechat_approval(s, workspace, &item.id, action, "", "user", nonce, &secret)
            };
            assert!(send(&mut store, "other", "invalid").is_err());
            if i > 0 {
                assert!(send(&mut store, &ws, "first").is_err())
            }
            send(&mut store, &ws, if i == 0 { "first" } else { "second" }).unwrap();
            assert!(send(&mut store, &ws, "duplicate").is_err());
            assert_eq!(
                store.approval(&ws, &item.id).unwrap()["resolvedBy"],
                "external:wechat:user"
            );
        }
    }

    #[test]
    fn external_authorization_rejects_invalid_expired_replayed_and_cross_task_tickets() {
        let secret = "x".repeat(48);
        std::env::set_var("NULLWAVE_COLLABORATION_WEBHOOK_SECRET", &secret);
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = store
            .ensure_workspace("/tmp/external-auth", Some("workspace-external-auth"))
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "审批任务".into(),
                objective: "验证外部审批授权".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let approval = store
            .create_approval(
                &workspace_id,
                Some(&task.id),
                None,
                ApprovalKind::Network,
                "网络访问",
                "允许抓取资料",
                "agent-1",
            )
            .unwrap();
        let now = current_seconds();
        let mut valid = json!({
            "source": "wechat",
            "nonce": "nonce-valid",
            "action": "approve",
            "taskId": task.id,
            "approvalId": approval.id,
            "content": "",
        });
        valid["authorization"] = sign_external_ticket(
            &valid,
            &workspace_id,
            "wechat",
            "approve",
            Some(&task.id),
            "wechat-user",
            now - 1,
            now + 300,
            &["approval"],
            &secret,
        );
        let accepted = handle_request(
            &mut store,
            external_request("external-valid", &workspace_id, valid),
        );
        assert!(accepted.ok, "valid ticket should be accepted: {accepted:?}");

        let mut wrong_signature = json!({
            "source": "wechat",
            "nonce": "nonce-bad-signature",
            "action": "approve",
            "taskId": task.id,
            "approvalId": approval.id,
            "content": "",
        });
        wrong_signature["authorization"] = json!({
            "subject": "wechat-user",
            "source": "wechat",
            "scopes": ["approval"],
            "issuedAt": now - 1,
            "expiresAt": now + 300,
            "taskId": task.id,
            "signature": "0".repeat(64)
        });
        let rejected_signature = handle_request(
            &mut store,
            external_request("external-bad-signature", &workspace_id, wrong_signature),
        );
        assert!(!rejected_signature.ok);

        let mut expired = json!({
            "source": "wechat",
            "nonce": "nonce-expired",
            "action": "approve",
            "taskId": task.id,
            "approvalId": approval.id,
            "content": "",
        });
        expired["authorization"] = sign_external_ticket(
            &expired,
            &workspace_id,
            "wechat",
            "approve",
            Some(&task.id),
            "wechat-user",
            now - 600,
            now - 1,
            &["approval"],
            &secret,
        );
        let rejected_expired = handle_request(
            &mut store,
            external_request("external-expired", &workspace_id, expired),
        );
        assert!(!rejected_expired.ok);

        let replay = handle_request(
            &mut store,
            external_request(
                "external-replay",
                &workspace_id,
                json!({
                    "source": "wechat",
                    "nonce": "nonce-valid",
                    "action": "reject",
                    "taskId": task.id,
                    "approvalId": approval.id,
                    "content": "",
                    "authorization": sign_external_ticket(
                        &json!({"nonce":"nonce-valid","approvalId":approval.id,"content":""}),
                        &workspace_id,
                        "wechat",
                        "reject",
                        Some(&task.id),
                        "wechat-user",
                        now - 1,
                        now + 300,
                        &["approval"],
                        &secret
                    )
                }),
            ),
        );
        assert!(!replay.ok, "a nonce must not be accepted twice");

        let other_task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "另一任务".into(),
                objective: "验证任务作用域".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let other_approval = store
            .create_approval(
                &workspace_id,
                Some(&other_task.id),
                None,
                ApprovalKind::Network,
                "另一审批",
                "作用域测试",
                "agent-1",
            )
            .unwrap();
        let mut cross_task = json!({
            "source": "wechat",
            "nonce": "nonce-cross-task",
            "action": "approve",
            "taskId": other_task.id,
            "approvalId": other_approval.id,
            "content": "",
        });
        cross_task["authorization"] = sign_external_ticket(
            &cross_task,
            &workspace_id,
            "wechat",
            "approve",
            Some(&task.id),
            "wechat-user",
            now - 1,
            now + 300,
            &["approval"],
            &secret,
        );
        let rejected_scope = handle_request(
            &mut store,
            external_request("external-cross-task", &workspace_id, cross_task),
        );
        assert!(!rejected_scope.ok);
    }

    #[test]
    fn external_more_resumes_waiting_run_and_delivers_information_to_agent() {
        let secret = "x".repeat(48);
        std::env::set_var("NULLWAVE_COLLABORATION_WEBHOOK_SECRET", &secret);
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = store
            .ensure_workspace("/tmp/external-more", Some("workspace-external-more"))
            .unwrap();
        let agent = store
            .create_agent(&workspace_id, "developer", "Developer", "", "user")
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Continue after supplementary information".into(),
                objective: "Process approval information and continue the task".into(),
                kind: TaskKind::Exploration,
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
        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id,
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let run = store
            .start_run(&workspace_id, &task.id, &agent.id, json!({}), "user")
            .unwrap();
        store
            .transition_run(
                &workspace_id,
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();
        let approval = store
            .create_approval(
                &workspace_id,
                Some(&task.id),
                Some(&run.id),
                ApprovalKind::Network,
                "网络访问需要批准",
                "准备查询官方文档",
                &agent.id,
            )
            .unwrap();
        hold_for_approval(
            &mut store,
            &workspace_id,
            Some(&task.id),
            Some(&run.id),
            &agent.id,
        )
        .unwrap();

        let now = current_seconds();
        let mut payload = json!({
            "source": "wechat",
            "nonce": "nonce-more-resume",
            "action": "information",
            "taskId": task.id,
            "runId": run.id,
            "approvalId": approval.id,
            "content": "只查询项目官方文档，不访问第三方镜像。"
        });
        payload["authorization"] = sign_external_ticket(
            &payload,
            &workspace_id,
            "wechat",
            "information",
            Some(&task.id),
            "wechat-user",
            now - 1,
            now + 300,
            &["approval"],
            &secret,
        );
        let response = handle_request(
            &mut store,
            external_request("external-more-resume", &workspace_id, payload),
        );
        assert!(
            response.ok,
            "valid information response should be accepted: {response:?}"
        );
        assert_eq!(
            store.approval(&workspace_id, &approval.id).unwrap()["status"],
            "needs_information"
        );
        assert_eq!(
            store.task(&task.id).unwrap().status,
            TaskStatus::Collaborating
        );
        assert_eq!(
            store.run_record(&workspace_id, &run.id).unwrap()["status"],
            "running"
        );
        let messages = store.pending_messages(&workspace_id, 10, None).unwrap();
        assert!(
            messages.is_empty(),
            "the live approval waiter returns information to the Agent directly"
        );
        assert_eq!(
            store.approval(&workspace_id, &approval.id).unwrap()["response"],
            "只查询项目官方文档，不访问第三方镜像。"
        );
    }

    fn current_seconds() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    fn external_request(request_id: &str, workspace_id: &str, payload: Value) -> Request {
        Request {
            schema_version: SCHEMA_VERSION,
            request_id: request_id.into(),
            operation: "external.event".into(),
            workspace_id: Some(workspace_id.into()),
            project_path: None,
            payload,
        }
    }

    fn sign_external_ticket(
        payload: &Value,
        workspace_id: &str,
        source: &str,
        action: &str,
        task_id: Option<&str>,
        subject: &str,
        issued_at: i64,
        expires_at: i64,
        scopes: &[&str],
        secret: &str,
    ) -> Value {
        let scopes = scopes.iter().map(|value| json!(value)).collect::<Vec<_>>();
        let canonical = canonical_external_payload(
            payload,
            workspace_id,
            source,
            action,
            task_id,
            subject,
            issued_at,
            expires_at,
            &scopes,
        )
        .unwrap();
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(canonical.as_bytes());
        let signature = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let mut ticket = json!({
            "subject": subject,
            "source": source,
            "scopes": scopes,
            "issuedAt": issued_at,
            "expiresAt": expires_at,
            "signature": signature,
        });
        if let Some(task_id) = task_id {
            ticket["taskId"] = json!(task_id);
        }
        ticket
    }
}
