//! Claude Code's stream-json variant uses the same bounded transport as Codex.
use super::*;
use std::{
    io::{Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::Command,
};
use uuid::Uuid;

pub(super) struct Claude {
    id: String,
    pub ready: bool,
    approval: Option<(Value, Value)>,
    last: String,
}
impl Claude {
    pub fn new(resume: Option<&str>) -> Result<Self> {
        let id = resume
            .map(Uuid::parse_str)
            .transpose()?
            .unwrap_or_else(Uuid::new_v4)
            .to_string();
        Ok(Self {
            id,
            ready: false,
            approval: None,
            last: String::new(),
        })
    }
    pub fn command(
        &self,
        root: &Path,
        exe: &Path,
        first: &Request,
        resume: bool,
    ) -> Result<Command> {
        let mut cmd = Command::new(exe);
        cmd.current_dir(root).args([
            "--print",
            "--verbose",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--permission-mode",
            match super::permission_mode().as_str() {
                "workspace" => "acceptEdits",
                "unrestricted" => "bypassPermissions",
                _ => "default",
            },
            "--permission-prompt-tool",
            "stdio",
            if resume { "--resume" } else { "--session-id" },
            &self.id,
        ]);
        if let Request::Scheduled(_, Some(model), _) = first {
            cmd.arg("--model").arg(model);
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        cmd.env(
            "PATH",
            std::env::join_paths(
                exe.parent()
                    .map(Path::to_owned)
                    .into_iter()
                    .chain(std::env::split_paths(&path).filter(|p| p.is_absolute())),
            )?,
        );
        Ok(cmd)
    }
    pub fn history(&self, root: &Path, tx: &async_channel::Sender<Event>) -> Result<()> {
        let Some(base) = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".claude")))
        else {
            return Ok(());
        };
        let Ok(dirs) = std::fs::read_dir(base.join("projects")) else {
            return Ok(());
        };
        for entry in dirs.take(1024).flatten() {
            if tx.is_closed() {
                break;
            }
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(mut file) = std::fs::File::options()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(entry.path().join(format!("{}.jsonl", self.id)))
            else {
                continue;
            };
            let meta = file.metadata()?;
            if !meta.is_file() {
                continue;
            }
            let size = 8 * 1024 * 1024;
            file.seek(SeekFrom::Start(meta.len().saturating_sub(size)))?;
            let mut buf = Vec::new();
            file.take(size).read_to_end(&mut buf)?;
            for line in buf.split(|b| *b == b'\n') {
                let Ok(row) = serde_json::from_slice::<Value>(line) else {
                    continue;
                };
                if row["sessionId"] != self.id
                    || row["cwd"].as_str() != root.to_str()
                    || row["isMeta"] == true
                    || row["isSidechain"] == true
                {
                    continue;
                }
                let role = match row["type"].as_str() {
                    Some("user") => "你",
                    Some("assistant") => "Claude Code",
                    _ => continue,
                };
                let text = content(&row);
                if role == "你" {
                    let mut parts = super::super::inspector::Parts::default();
                    let mut unavailable = false;
                    for part in row["message"]["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(128)
                    {
                        if part["type"] == "image" {
                            unavailable |= !parts.restore_image(part);
                        }
                    }
                    restored_prompt(text, parts, unavailable, tx)?;
                } else if !text.is_empty() {
                    emit(tx, Event::Text(role.into(), text))?
                }
            }
            break;
        }
        Ok(())
    }
    pub fn send(&mut self, r: Request, out: &mut Vec<u8>) -> Result<()> {
        let msg = match r {
            Request::Release
            | Request::Steer { .. }
            | Request::Queue(_)
            | Request::QueueWithId { .. }
            | Request::QueueRemove(_)
            | Request::QueueReorder(_)
            | Request::QueueStart(_)
            | Request::QueueList
            | Request::Review
            | Request::Skills(_)
            | Request::ComposerRpc { .. }
            | Request::Answer(..) => {
                anyhow::bail!("请求仅支持 Codex")
            }
            Request::Compose(p) => {
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                let mut content:Vec<_>=p.images.iter().map(|i|json!({"type":"image","source":{"type":"base64","media_type":i.mime,"data":STANDARD.encode(&i.bytes)}})).collect();
                if !p.text.is_empty() {
                    content.push(json!({"type":"text","text":p.text}))
                }
                json!({"type":"user","session_id":self.id,"parent_tool_use_id":null,"uuid":Uuid::new_v4(),"message":{"role":"user","content":content}})
            }
            Request::Send(text) | Request::Scheduled(text, ..) => {
                json!({"type":"user","session_id":self.id,"parent_tool_use_id":null,"uuid":Uuid::new_v4(),"message":{"role":"user","content":text}})
            }
            Request::Stop => {
                json!({"type":"control_request","request_id":Uuid::new_v4(),"request":{"subtype":"interrupt"}})
            }
            Request::Decision(id, allow) => {
                ensure!(
                    self.approval.as_ref().is_some_and(|a| a.0 == id),
                    "审批请求已失效"
                );
                let input = self.approval.take().unwrap().1;
                let response = if allow {
                    json!({"behavior":"allow","updatedInput":input})
                } else {
                    json!({"behavior":"deny","message":"用户拒绝此操作。"})
                };
                json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":response}})
            }
        };
        queue(out, msg)
    }
    pub fn receive(
        &mut self,
        row: Value,
        out: &mut Vec<u8>,
        tx: &async_channel::Sender<Event>,
    ) -> Result<bool> {
        if let Some(id) = row["session_id"].as_str() {
            ensure!(id.eq_ignore_ascii_case(&self.id), "Claude 会话标识不匹配");
            if !self.ready {
                self.ready = true;
                emit(tx, Event::Ready(self.id.clone()))?
            }
        }
        match row["type"].as_str() {
            Some("control_request") => {
                let r = &row["request"];
                let id = &row["request_id"];
                if !id.is_string() || self.approval.is_some() || r["subtype"] != "can_use_tool" {
                    queue(
                        out,
                        json!({"type":"control_response","response":{"subtype":"error","request_id":id,"error":"Unsupported control request"}}),
                    )?;
                } else {
                    self.approval = Some((id.clone(), r["input"].clone()));
                    emit(
                        tx,
                        Event::Approval(
                            id.clone(),
                            format!(
                                "允许使用 {}？\n{}",
                                r["tool_name"].as_str().unwrap_or("工具"),
                                r["input"]
                            ),
                        ),
                    )?;
                }
            }
            Some("control_cancel_request")
                if self
                    .approval
                    .as_ref()
                    .is_some_and(|a| a.0 == row["request_id"]) =>
            {
                self.approval = None;
                emit(tx, Event::ApprovalCancelled)?;
            }
            Some("assistant") => {
                let text = content(&row);
                if !text.is_empty() {
                    self.last = text.clone();
                    emit(tx, Event::Text("Claude Code".into(), text))?
                }
            }
            Some("result") if row["parent_tool_use_id"].is_null() => {
                let text = row["result"].as_str().unwrap_or_default();
                if row["is_error"] == true || row["subtype"] != "success" {
                    emit(
                        tx,
                        Event::Error(if text.is_empty() {
                            "Claude Code 运行失败。".into()
                        } else {
                            text.into()
                        }),
                    )?;
                } else {
                    if !text.is_empty() && text != self.last {
                        emit(tx, Event::Text("Claude Code".into(), text.into()))?
                    }
                    emit(tx, Event::Done)?;
                }
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
}
fn content(row: &Value) -> String {
    let parts = &row["message"]["content"];
    if let Some(t) = parts.as_str() {
        return t.to_owned();
    }
    parts
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_and_nested_results_are_scoped() -> Result<()> {
        let mut c = Claude::new(None)?;
        let (tx, rx) = async_channel::bounded(8);
        let mut out = vec![];
        let req = json!({"type":"control_request","session_id":c.id,"request_id":"a","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file":"tmp"}}});
        c.receive(req, &mut out, &tx)?;
        assert!(matches!(rx.try_recv()?, Event::Ready(_)));
        assert!(matches!(rx.try_recv()?, Event::Approval(..)));
        assert!(
            c.send(Request::Decision(json!("wrong"), true), &mut out)
                .is_err()
        );
        c.send(Request::Decision(json!("a"), false), &mut out)?;
        assert_eq!(
            serde_json::from_slice::<Value>(&out)?["response"]["response"]["behavior"],
            "deny"
        );
        assert!(!c.receive(
            json!({"type":"result","parent_tool_use_id":"sub"}),
            &mut out,
            &tx
        )?);
        assert!(c.receive(
            json!({"type":"result","subtype":"success","result":"完成"}),
            &mut out,
            &tx
        )?);
        assert!(matches!(rx.try_recv()?,Event::Text(_,v) if v=="完成"));
        assert!(matches!(rx.try_recv()?, Event::Done));
        Ok(())
    }
}
