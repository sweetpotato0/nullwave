use super::*;
use chat::Event as ChatEvent;
use router::Target;

const CHANGED: &str = "会话已切换或本机已接手，已停止跟踪。";
const BLOCKED: &str = "需要登录、授权或补充信息，请在 Mac 处理。";
const FAILED: &str = "Agent 执行失败，请在 Mac 查看详情。";
const BUSY: &str = "会话正在执行，请稍后重试或发 /i 查看进度。";

pub(super) struct Turn {
    target: Target,
    context: String,
    prompt: String,
    created: Instant,
    token: Uuid,
    stopped: bool,
    notified: bool,
    tracking: Tracking,
}
enum Tracking {
    Native {
        start: Instant,
        started: bool,
        answer: String,
        streaming: bool,
    },
    Cli {
        input: Uuid,
        baseline: Option<Vec<String>>,
    },
}

fn needs_attention(lines: &[String]) -> bool {
    let tail = lines
        .iter()
        .rev()
        .take(8)
        .map(|s| s.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    [
        "do you trust",
        "trust this",
        "trust the files",
        "yes, allow",
        "yes, proceed",
        "requires approval",
        "would you like to",
        "press enter to confirm",
        "enter to confirm",
        "sign in to",
        "please log in",
        "login required",
        "enter your api key",
        "enter the code",
        "[y/n]",
        "(y/n)",
        "确认授权",
        "是否允许",
        "请登录",
    ]
    .iter()
    .any(|s| tail.contains(s))
}
fn excerpt(before: &[String], after: &[String], prompt: &str) -> String {
    let appended = after.starts_with(before);
    let start = if appended { before.len() } else { 0 };
    let mut lines = after[start..]
        .iter()
        .filter(|line| {
            let cleaned = line.trim_matches(|c| " >❯›│┃╰╭─".contains(c));
            !cleaned.is_empty() && cleaned != prompt && (appended || !before.contains(line))
        })
        .rev()
        .take(80)
        .collect::<Vec<_>>();
    lines.reverse();
    protocol::chunks(
        &lines
            .into_iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .concat()
}

impl Controller {
    fn reply(&mut self, id: Uuid, text: &str, finished: bool) {
        let Some(t) = self.turns.get(&id) else { return };
        let context = t.context.clone();
        let body = protocol::chunks(&format!("【{}】\n{text}", t.target.label)).concat();
        if finished {
            let t = self.turns.remove(&id).unwrap();
            self.recent.retain(|(old, _)| old.slot != id);
            self.recent.push_back((t.target, body.clone()));
            if self.recent.len() > 20 {
                self.recent.pop_front();
            }
        }
        self.enqueue(context, body, false);
    }
    pub(in crate::app) fn observe(&mut self, id: Uuid, event: &ChatEvent, chat: &Chat) {
        if let ChatEvent::Ready(thread) = event {
            for t in self
                .sessions
                .iter_mut()
                .chain(self.target.iter_mut())
                .chain(self.turns.get_mut(&id).map(|t| &mut t.target))
            {
                if t.slot == id && t.conversation.is_none() {
                    t.conversation = Some(thread.clone())
                }
            }
        }
        let Some(turn) = self.turns.get_mut(&id) else {
            return;
        };
        let Tracking::Native {
            start,
            started,
            answer,
            streaming,
        } = &mut turn.tracking
        else {
            return;
        };
        if Some(*start) != chat.started_at {
            self.reply(id, CHANGED, true);
            return;
        }
        let mut finished = true;
        let result = match event {
            ChatEvent::Started(prompt) if !*started && *prompt == turn.prompt => {
                *started = true;
                return;
            }
            ChatEvent::Started(_) => CHANGED,
            ChatEvent::Text(role, s)
                if *started && matches!(role.as_str(), "Codex" | "Claude Code") =>
            {
                *answer = s[..s.floor_char_boundary(16000)].into();
                *streaming = false;
                return;
            }
            ChatEvent::Append(s) if *started => {
                if !*streaming {
                    answer.clear();
                    *streaming = true;
                }
                answer.push_str(&s[..s.floor_char_boundary(16000 - answer.len())]);
                return;
            }
            ChatEvent::StreamEnd => {
                *streaming = false;
                return;
            }
            ChatEvent::Approval(..) | ChatEvent::Input(_) if !turn.notified => {
                turn.notified = true;
                finished = false;
                BLOCKED
            }
            ChatEvent::ApprovalCancelled | ChatEvent::Resolved(_) => {
                turn.notified = false;
                return;
            }
            ChatEvent::Cancelled => "任务已结束。",
            ChatEvent::Error(_) | ChatEvent::Closed | ChatEvent::ReadOnly(_) => FAILED,
            ChatEvent::Done if turn.stopped || chat.stopping => "任务已结束。",
            ChatEvent::Done if !*started => CHANGED,
            ChatEvent::Done if answer.is_empty() => "任务结束，没有文字回复。",
            ChatEvent::Done => {
                let s = std::mem::take(answer);
                self.reply(id, &s, true);
                return;
            }
            _ => return,
        };
        self.reply(id, result, finished);
    }
}
impl NullwaveApp {
    pub(super) fn wechat_status(&self, t: &Target) -> String {
        let Some((_, slot)) = t.resolve(self) else {
            return CHANGED.into();
        };
        let state = match &slot.kind {
            Kind::Chat(c) if c.pending.is_some() || !c.questions.is_empty() => "等待在 Mac 确认",
            _ if self.wechat.turns.contains_key(&t.slot) => "正在跟踪微信任务",
            Kind::Chat(c) if c.busy => "执行中",
            Kind::Cli(_, None) => "尚未启动或已退出",
            Kind::Cli(_, Some(term)) if term.exit.is_some() => "尚未启动或已退出",
            _ => "就绪",
        };
        let permission = match store::string("nullwave.agents.permissionMode").as_deref() {
            Some("unrestricted") => "全部允许",
            Some("workspace") => "工作区读写",
            _ => "遵循工具默认",
        };
        format!("{}\n{state}\n权限 · {permission}", t.label)
    }
    pub(super) fn start_wechat_turn(
        &mut self,
        mut target: Target,
        prompt: &str,
        context: String,
        cx: &mut Context<Self>,
    ) -> String {
        let id = target.slot;
        if self.wechat.turns.contains_key(&id) {
            return BUSY.into();
        }
        if self.wechat.turns.len() >= 4 {
            return "已有 4 个微信任务在执行，请稍后重试。".into();
        }
        let Some((i, slot)) = target.resolve(self) else {
            return CHANGED.into();
        };
        let tracking = match &slot.kind {
            Kind::Chat(c) => {
                if c.pending.is_some() || !c.questions.is_empty() {
                    return BLOCKED.into();
                }
                if c.busy || !c.queued.is_empty() {
                    return BUSY.into();
                }
                if self
                    .request_slot(id, Some(Request::Send(prompt.into())), cx)
                    .is_err()
                {
                    return "会话未取得写入连接，请在 Mac 检查后重试。".into();
                }
                let Some(Kind::Chat(c)) = self.projects[i].slot(id).map(|s| &s.kind) else {
                    return CHANGED.into();
                };
                let Some(start) = c.started_at else {
                    return FAILED.into();
                };
                Tracking::Native {
                    start,
                    started: false,
                    answer: String::new(),
                    streaming: false,
                }
            }
            Kind::Cli(..) => {
                if prompt.starts_with(['!', '/']) {
                    return "CLI 仅接受普通文字。终端指令请在 Mac 执行。".into();
                }
                if self.prepare_terminal(i, id, cx).is_err() {
                    return "终端不可用，请在 Mac 检查或重启。".into();
                }
                let Some(Kind::Cli(_, Some(term))) = self.projects[i].slot(id).map(|s| &s.kind)
                else {
                    return CHANGED.into();
                };
                if term.draft {
                    return "终端有未发送的草稿，请先在 Mac 处理。".into();
                }
                target.launch = Some(term.launch);
                for t in self
                    .wechat
                    .sessions
                    .iter_mut()
                    .chain(self.wechat.target.iter_mut())
                    .filter(|s| s.slot == id)
                {
                    t.launch = target.launch;
                }
                Tracking::Cli {
                    input: term.input_version,
                    baseline: None,
                }
            }
        };
        let token = Uuid::new_v4();
        let ack = format!("已收到 · {}", target.label);
        self.wechat.turns.insert(
            id,
            Turn {
                target,
                context,
                prompt: prompt.into(),
                token,
                created: Instant::now(),
                stopped: false,
                notified: false,
                tracking,
            },
        );
        cx.spawn(async move |app, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                if !app
                    .update(cx, |app, cx| {
                        if !app.wechat.turns.get(&id).is_some_and(|t| t.token == token) {
                            return false;
                        }
                        if let Some((reply, done)) = app.track_wechat(id) {
                            app.wechat.reply(id, &reply, done);
                            cx.notify();
                            return !done;
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        ack
    }
    fn track_wechat(&mut self, id: Uuid) -> Option<(String, bool)> {
        let turn = self.wechat.turns.get(&id)?;
        let Some((i, _)) = turn.target.resolve(self) else {
            return Some((CHANGED.into(), true));
        };
        if turn.created.elapsed() > Duration::from_secs(3600) {
            return Some(("等待回复超时，已停止跟踪。请在 Mac 查看任务。".into(), true));
        }
        let turn = self.wechat.turns.get_mut(&id)?;
        let slot = self.projects[i].slot_mut(id)?;
        let message = match (&mut turn.tracking, &mut slot.kind) {
            (Tracking::Native { start, .. }, Kind::Chat(c)) if c.started_at == Some(*start) => {
                return None;
            }
            (Tracking::Cli { input, baseline }, Kind::Cli(_, Some(term)))
                if term.input_version == *input =>
            {
                let quiet = term.last_output.map(|t| t.elapsed()).unwrap_or_default();
                if baseline.is_none() && turn.created.elapsed() > Duration::from_secs(30) {
                    return Some((
                        "启动超时，本次消息未发送。请在 Mac 检查登录和终端状态。".into(),
                        true,
                    ));
                }
                if term.exit.is_none() && quiet < Duration::from_millis(600) {
                    return None;
                }
                let lines = term.agent_frame();
                if let Some(before) = baseline {
                    if needs_attention(&lines) {
                        if !turn.notified {
                            turn.notified = true;
                            return Some((BLOCKED.into(), false));
                        }
                        return None;
                    }
                    turn.notified = false;
                    if term.exit.is_none() && quiet < Duration::from_secs(4) {
                        return None;
                    }
                    let answer = excerpt(before, &lines, &turn.prompt);
                    if answer.is_empty() {
                        if term.exit.is_none() {
                            return None;
                        }
                        "终端未返回可提取的文字，请在 Mac 查看。"
                    } else {
                        let title = if term.exit.is_some() {
                            "终端摘录"
                        } else {
                            "终端摘录（尚未确认执行结束）"
                        };
                        return Some((format!("{title}\n{answer}"), true));
                    }
                } else if term.exit.is_some() {
                    "终端不可用，请在 Mac 检查或重启。"
                } else if lines.is_empty() {
                    return None;
                } else if needs_attention(&lines) {
                    BLOCKED
                } else if term.submit_agent(&turn.prompt).is_err() {
                    CHANGED
                } else {
                    *baseline = Some(lines);
                    return None;
                }
            }
            _ => CHANGED,
        };
        Some((message.into(), true))
    }
    pub(super) fn stop_wechat_turn(&mut self, target: Target, cx: &mut Context<Self>) -> String {
        let id = target.slot;
        let Some((i, _)) = target.resolve(self) else {
            return CHANGED.into();
        };
        let Some(t) = self.wechat.turns.get(&id) else {
            return "此会话没有正在跟踪的微信任务。".into();
        };
        if t.stopped {
            return "已请求中断。".into();
        }
        let slot = self.projects[i].slot_mut(id).unwrap();
        match (&t.tracking, &mut slot.kind) {
            (Tracking::Native { start, .. }, Kind::Chat(c))
                if Some(*start) == c.started_at && c.busy =>
            {
                if self.request_slot(id, Some(Request::Stop), cx).is_err() {
                    return CHANGED.into();
                }
                self.wechat.turns.get_mut(&id).unwrap().stopped = true;
            }
            (Tracking::Cli { input, baseline }, Kind::Cli(tool, Some(term)))
                if term.input_version == *input && t.target.launch == Some(term.launch) =>
            {
                if baseline.is_none() {
                    self.wechat.turns.remove(&id);
                    return "已取消待发送的任务。".into();
                }
                if term.exit.is_some()
                    || term
                        .write(vec![if *tool <= 1 { 27 } else { 3 }], false)
                        .is_err()
                {
                    return CHANGED.into();
                }
                term.draft = false;
                self.wechat.turns.remove(&id);
                return "已向 CLI 发送中断按键，请在 Mac 确认状态。".into();
            }
            _ => return CHANGED.into(),
        }
        format!("已请求中断 · {}", target.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redact_terminal_history_and_prompt_and_detect_attention() {
        let old = vec!["old".into()];
        assert_eq!(
            excerpt(
                &old,
                &["old".into(), "❯ request".into(), "answer".into()],
                "request"
            ),
            "answer"
        );
        assert_eq!(
            excerpt(
                &old,
                &["request".into(), "old".into(), "answer".into()],
                "request"
            ),
            "answer"
        );
        assert!(needs_attention(&["Do you trust this workspace?".into()]));
    }
    #[test]
    fn restored_history_is_never_returned_as_a_new_turn() {
        let mut w = Controller::default();
        let p = Project::new("/tmp".into());
        let slot = Slot::new(Kind::Chat(Chat::default()));
        let target = Target::new(&p, &slot, &Default::default()).unwrap();
        let start = Instant::now();
        let chat = Chat {
            started_at: Some(start),
            ..Default::default()
        };
        w.turns.insert(
            slot.id,
            Turn {
                target,
                context: "ctx".into(),
                prompt: "new".into(),
                created: start,
                token: Uuid::new_v4(),
                stopped: false,
                notified: false,
                tracking: Tracking::Native {
                    start,
                    started: false,
                    answer: String::new(),
                    streaming: false,
                },
            },
        );
        for event in [
            ChatEvent::Text("Codex".into(), "old".into()),
            ChatEvent::Started("new".into()),
            ChatEvent::Append("one".into()),
            ChatEvent::StreamEnd,
            ChatEvent::Append("two".into()),
            ChatEvent::Done,
        ] {
            w.observe(slot.id, &event, &chat);
        }
        assert!(w.turns.is_empty());
        assert!(w.recent[0].1.ends_with("\ntwo"));
        assert!(!w.recent[0].1.contains("old"));
    }
}
