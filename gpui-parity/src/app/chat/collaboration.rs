//! Runs on the conversation transport thread. A pending human decision is
//! polled between reads, so cancellation and stdout/stderr keep flowing.
use super::*;
use std::sync::LazyLock;
use workbench_core::collaboration::{plugin, protocol, store::CollaborationStore};

static TOOLS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("collaboration.json")).expect("invalid embedded tool schemas")
});
pub(super) fn definitions() -> Value {
    json!([{"type":"namespace","name":"codex_tui","description":"Manage tasks in the current Nullwave collaboration room.","tools":*TOOLS}])
}

struct Call {
    op: &'static str,
    payload: Value,
}
struct Pending {
    id: Value,
    turn: String,
    approval: String,
    retry: Option<Call>,
    native: bool,
    check_at: Instant,
}
#[derive(Default)]
pub(super) struct Tools {
    pending: Option<Pending>,
    cancelled: bool,
}

enum Outcome {
    Reply(Value),
    Wait(String, Option<Call>),
}

fn validated_args(tool: &str, args: &Value) -> Result<Value> {
    let schema = &TOOLS
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == tool)
        .context("未知协作工具")?["inputSchema"];
    let args = if let Some(encoded) = args.as_str() {
        ensure!(encoded.len() <= protocol::MAX_CONTENT_BYTES, "工具参数过大");
        serde_json::from_str(encoded)?
    } else {
        args.clone()
    };
    let object = args.as_object().context("工具参数必须是对象")?;
    ensure!(
        protocol::validate_payload(
            &args,
            matches!(
                tool,
                "send_collaboration_message"
                    | "respond_collaboration_message"
                    | "submit_collaboration_artifact"
                    | "revise_collaboration_artifact"
            )
        ),
        "工具参数过大"
    );
    for key in schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        ensure!(object.contains_key(key), "缺少参数 {key}");
    }
    for (key, value) in object {
        let field = &schema["properties"][key];
        let valid = match field["type"].as_str() {
            Some("string") => value.as_str().is_some_and(|s| {
                s.len() >= field["minLength"].as_u64().unwrap_or(0) as usize
                    && s.len()
                        <= field["maxLength"]
                            .as_u64()
                            .unwrap_or(protocol::MAX_STRING_BYTES as u64)
                            as usize
            }),
            Some("array") => value.as_array().is_some_and(|a| {
                a.len() <= field["maxItems"].as_u64().unwrap_or(256) as usize
                    && a.iter().all(|v| {
                        v.as_str().is_some_and(|s| {
                            s.len() <= field["items"]["maxLength"].as_u64().unwrap_or(4096) as usize
                        })
                    })
            }),
            Some("integer") => value
                .as_i64()
                .is_some_and(|i| i >= field["minimum"].as_i64().unwrap_or(0)),
            Some("boolean") => value.is_boolean(),
            Some("object") => value.is_object(),
            _ => false,
        };
        ensure!(
            valid && field["enum"].as_array().is_none_or(|a| a.contains(value)),
            "参数无效 {key}"
        );
    }
    Ok(args)
}
impl CollaborationPolicy {
    fn call(&self, tool: &str, args: &Value) -> Result<Call> {
        let mut p = validated_args(tool, args)?;
        for field in ["taskId", "parentTaskId"] {
            ensure!(
                p.get(field).is_none_or(|v| v == &self.task_id),
                "协作工具只能操作当前任务"
            );
        }
        ensure!(
            p.get("runId").is_none_or(|v| v == &self.run_id),
            "运行标识不匹配"
        );
        p["taskId"] = json!(self.task_id);
        let (op, grant) = match tool {
            "create_subtask" => {
                p["parentId"] = json!(self.task_id);
                p.as_object_mut()
                    .unwrap()
                    .entry("kind")
                    .or_insert(json!("exploration"));
                ("task.create", "task.create_child")
            }
            "invite_collaboration_agent" => {
                p["agentCapability"] = p["capability"].take();
                ("agent.invite", "agent.invite")
            }
            "send_collaboration_message" => ("message.create", "message.send"),
            "respond_collaboration_message" => {
                p["senderId"] = json!(self.agent_id);
                ("message.respond", "message.respond")
            }
            "ack_collaboration_message" => {
                p["agentId"] = json!(self.agent_id);
                ("message.acknowledge", "message.acknowledge")
            }
            "submit_collaboration_artifact" => {
                if let Some(target) = p.as_object_mut().unwrap().remove("targetTaskId") {
                    p["taskId"] = target;
                }
                ("artifact.submit", "artifact.submit")
            }
            "revise_collaboration_artifact" => {
                p["producerId"] = json!(self.agent_id);
                ("artifact.version.create", "artifact.submit")
            }
            "review_collaboration_artifact" => {
                p["reviewerId"] = json!(self.agent_id);
                ("artifact.review", "artifact.review")
            }
            "read_collaboration_artifact" => ("artifact.get", "artifact.read"),
            "propose_project_memory" => ("memory.propose", "memory.propose"),
            "read_collaboration_snapshot" => {
                p["limit"] = json!(500);
                p["messageLimit"] = json!(12);
                p["eventLimit"] = json!(100);
                ("collaboration.snapshot", "collaboration.read")
            }
            "bind_collaboration_worktree" => ("task.worktree.bind", "worktree.bind"),
            "create_collaboration_worktree" => ("task.worktree.create", "worktree.create"),
            "cleanup_collaboration_worktree" => ("task.worktree.cleanup", "worktree.cleanup"),
            "request_collaboration_action" => {
                p["agentId"] = json!(self.agent_id);
                p["requested_path"] = p["requestedPath"].take();
                p["risk_level"] = p["riskLevel"].take();
                ("action.request", "action.request")
            }
            _ => anyhow::bail!("未知协作工具"),
        };
        p["actorId"] = json!(self.agent_id);
        p["runId"] = json!(self.run_id);
        p["capabilityTaskId"] = json!(self.task_id);
        p["pluginId"] = json!(plugin::BUILTIN_COLLABORATION_PLUGIN_ID);
        p["capability"] = json!(grant);
        Ok(Call { op, payload: p })
    }
    fn active(&self, db: &CollaborationStore, thread: &str) -> Result<String> {
        let task = db.task(&self.task_id)?;
        ensure!(
            db.workspace(&task.workspace_id)?["projectPath"]
                == self.project.to_str().context("项目路径无效")?,
            "协作项目不匹配"
        );
        let run = db.run_record(&task.workspace_id, &self.run_id)?;
        ensure!(
            run["status"] == "running"
                && run["taskId"] == self.task_id
                && run["agentId"] == self.agent_id
                && run["input"]["sessionThreadId"] == thread,
            "协作运行已失效"
        );
        Ok(task.workspace_id)
    }
    fn execute(&self, thread: &str, call: Call, native: bool) -> Result<Outcome> {
        let mut db = store::collaboration_store(&self.data)?;
        let workspace = self.active(&db, thread)?;
        if !native {
            let budget = store::collaboration_request(
                &mut db,
                &workspace,
                "budget.authorize",
                json!({"actorId":self.agent_id,"agentId":self.agent_id,"taskId":self.task_id,"runId":self.run_id,"metric":"tool_calls"}),
            )?;
            if budget["decision"] == "needs_approval" {
                return Ok(Outcome::Wait(approval_id(&budget)?, Some(call)));
            }
            ensure!(
                budget["decision"] == "allow",
                "{}",
                budget["reason"].as_str().unwrap_or("协作预算未授权")
            );
        }
        let result = store::collaboration_request(&mut db, &workspace, call.op, call.payload)?;
        if call.op == "action.request" && result["decision"] == "needs_approval" {
            return Ok(Outcome::Wait(approval_id(&result)?, None));
        }
        Ok(Outcome::Reply(result))
    }
}
fn approval_id(value: &Value) -> Result<String> {
    Ok(value["approval"]["id"]
        .as_str()
        .context("缺少审批标识")?
        .to_owned())
}
fn reply(id: &Value, native: bool, result: Result<Value>, out: &mut Vec<u8>) -> Result<()> {
    let response = if native {
        let allow = result.is_ok_and(|v| v["decision"] == "allow");
        json!({"decision":if allow{"accept"}else{"decline"}})
    } else {
        let (success, mut text) = match result {
            Ok(value) => (true, value.to_string()),
            Err(e) => (false, e.to_string().chars().take(256).collect()),
        };
        let success = if text.len() > 384 * 1024 {
            text = "工具返回内容过大，请缩小读取范围".into();
            false
        } else {
            success
        };
        json!({"success":success,"contentItems":[{"type":"inputText","text":text}]})
    };
    queue(out, json!({"id":id,"result":response}))
}
impl Protocol {
    pub(super) fn handle_tool(
        &mut self,
        method: &str,
        id: &Value,
        p: &Value,
        out: &mut Vec<u8>,
        tx: &async_channel::Sender<Event>,
    ) -> Result<()> {
        let native = method != "item/tool/call";
        let result = (|| -> Result<Outcome> {
            let policy = self
                .collaboration_policy
                .as_ref()
                .context("当前会话没有协作任务")?;
            let thread = self.thread.as_deref().context("会话尚未连接")?;
            ensure!(
                !self.tools.cancelled
                    && self.turn.is_some()
                    && self.turn.as_deref() == p["turnId"].as_str()
                    && p["threadId"] == thread,
                "会话或轮次已失效"
            );
            ensure!(self.tools.pending.is_none(), "请先处理待审批请求");
            let call = if native {
                let category = if method == "item/fileChange/requestApproval" {
                    "file_write"
                } else if !p["networkApprovalContext"].is_null() {
                    "network"
                } else {
                    "command"
                };
                let mut args = json!({"taskId":policy.task_id,"description":p.to_string(),"category":category});
                if let Some(path) = p["grantRoot"].as_str().or_else(|| p["cwd"].as_str()) {
                    args["requestedPath"] = json!(path);
                }
                policy.call("request_collaboration_action", &args)?
            } else {
                ensure!(
                    p["namespace"].is_null() || p["namespace"] == "codex_tui",
                    "未知工具命名空间"
                );
                policy.call(p["tool"].as_str().context("缺少工具名称")?, &p["arguments"])?
            };
            policy.execute(thread, call, native)
        })();
        self.tool_outcome(id, native, result, out, tx)
    }
    fn tool_outcome(
        &mut self,
        id: &Value,
        native: bool,
        result: Result<Outcome>,
        out: &mut Vec<u8>,
        tx: &async_channel::Sender<Event>,
    ) -> Result<()> {
        match result {
            Ok(Outcome::Wait(approval, retry)) => {
                self.tools.pending = Some(Pending {
                    id: id.clone(),
                    turn: self.turn.clone().context("轮次已结束")?,
                    approval,
                    retry,
                    native,
                    check_at: Instant::now() + Duration::from_secs(1),
                });
                emit(
                    tx,
                    Event::Text("协作".into(), "请在任务协作室的待处理事项中审批。".into()),
                )?;
            }
            Ok(Outcome::Reply(v)) => reply(id, native, Ok(v), out)?,
            Err(error) => return reply(id, native, Err(error), out),
        }
        emit(tx, Event::RoomChanged)
    }
    pub(super) fn poll_approval(
        &mut self,
        out: &mut Vec<u8>,
        tx: &async_channel::Sender<Event>,
    ) -> Result<()> {
        if self
            .tools
            .pending
            .as_ref()
            .is_none_or(|p| p.check_at > Instant::now())
        {
            return Ok(());
        }
        let mut pending = self.tools.pending.take().unwrap();
        if self.turn.as_deref() != Some(&pending.turn) || self.tools.cancelled {
            return Ok(());
        }
        let result = (|| -> Result<Option<Outcome>> {
            let policy = self
                .collaboration_policy
                .as_ref()
                .context("协作任务已失效")?;
            let db = store::collaboration_store(&policy.data)?;
            let workspace = db.task(&policy.task_id)?.workspace_id;
            let approval = db.approval(&workspace, &pending.approval)?;
            ensure!(
                approval["runId"] == policy.run_id && approval["taskId"] == policy.task_id,
                "审批对象不匹配"
            );
            if approval["status"] == "pending" {
                return Ok(None);
            }
            let thread = self.thread.as_deref().context("会话已关闭")?;
            let approved = approval["status"] == "approved";
            if approved {
                if db.run_record(&workspace, &policy.run_id)?["status"] == "waiting" {
                    return Ok(None);
                }
                policy.active(&db, thread)?;
            }
            if let Some(call) = pending.retry.take() {
                ensure!(approved, "工具调用预算审批未获批准");
                return policy.execute(thread, call, false).map(Some);
            }
            let decision = if approved {
                "allow"
            } else if approval["status"] == "needs_information" {
                "needs_information"
            } else {
                "deny"
            };
            Ok(Some(Outcome::Reply(
                json!({"decision":decision,"approval":approval}),
            )))
        })();
        match result {
            Ok(None) => {
                pending.check_at = Instant::now() + Duration::from_secs(1);
                self.tools.pending = Some(pending);
                Ok(())
            }
            other => self.tool_outcome(
                &pending.id,
                pending.native,
                other.map(Option::unwrap),
                out,
                tx,
            ),
        }
    }
    pub(super) fn cancel_tools(&mut self) {
        self.tools.pending = None;
        self.tools.cancelled = true;
    }
}
