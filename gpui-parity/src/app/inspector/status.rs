use super::*;
use store::RolloutUsageSample;

#[derive(Default)]
pub(in crate::app) struct Usage {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub total: Option<u64>,
    pub estimated: bool,
    pub last: Option<RolloutUsageSample>,
    pub window: Option<u64>,
    pub started: Option<f64>,
}
fn positive(v: Option<i64>) -> Option<u64> {
    v.and_then(|n| n.try_into().ok())
}
impl Usage {
    pub fn hit(&self) -> Option<u64> {
        let data = self.last.as_ref()?;
        let input = positive(data.input).filter(|v| *v > 0)?;
        let cached = positive(data.cached).filter(|&n| n <= input)?;
        Some((cached as f64 * 100. / input as f64).round() as u64)
    }
    pub fn used(&self) -> Option<u64> {
        positive(Some(self.last.as_ref()?.total))
    }
    pub fn fraction(&self) -> Option<f32> {
        Some((self.used()? as f32 / self.window.filter(|v| *v > 0)? as f32).min(1.))
    }
    pub fn elapsed(&self, source: &str) -> String {
        let Some(at) = self.started else {
            return source.to_owned();
        };
        let mins = ((schedule::now() - at) / 60.).max(0.) as u64;
        let time = if mins >= 1440 {
            format!("{}d{}h", mins / 1440, (mins / 60) % 24)
        } else if mins >= 60 {
            format!("{}h{}m", mins / 60, mins % 60)
        } else {
            format!("{mins}m")
        };
        format!("{source} · {time}")
    }
}
impl Slot {
    pub(in crate::app) fn tool(&self) -> (usize, &'static str) {
        match &self.kind {
            Kind::Cli(i, _) => (*i, TOOLS[*i].1),
            Kind::Chat(chat) => (
                usize::from(chat.agent == schedule::Agent::Claude),
                chat.agent.title(),
            ),
        }
    }
    pub(in crate::app) fn metrics(&self) -> Usage {
        let Kind::Chat(c) = &self.kind else {
            let total = match &self.kind {
                Kind::Cli(_, Some(t)) if t.estimate.quarters > 0 => {
                    Some((t.estimate.quarters + 2) / 4)
                }
                _ => None,
            };
            return Usage {
                total,
                estimated: true,
                ..Default::default()
            };
        };
        let disk = c.disk_usage.as_ref();
        let previous = disk.and_then(|d| d.total);
        let live = c.tokens > 0 && c.tokens >= previous.unwrap_or_default();
        let last = c
            .live_usage
            .last()
            .filter(|(n, _)| live && *n == c.tokens)
            .map(|(_, s)| s.clone())
            .or_else(|| disk.and_then(|u| u.last.clone()));
        let model = c
            .model
            .clone()
            .or_else(|| c.reported_model.clone())
            .or_else(|| disk.and_then(|u| u.model.clone()))
            .or_else(|| {
                last.as_ref()
                    .map(|s| s.model.clone())
                    .filter(|s| !s.is_empty() && s != "未标记模型")
            });
        let total = if live { Some(c.tokens) } else { previous };
        Usage {
            model,
            effort: c
                .effort
                .clone()
                .or_else(|| disk.and_then(|d| d.effort.clone())),
            total: total.or_else(|| {
                (c.estimate.total > 0 || c.messages.is_empty()).then_some(c.estimate.total)
            }),
            estimated: total.is_none(),
            last,
            window: c
                .context_window
                .filter(|_| live || previous.is_none())
                .or_else(|| disk.and_then(|u| u.window)),
            started: disk.and_then(|d| d.started),
        }
    }
}

#[derive(Default)]
pub(in crate::app) struct Handoff {
    pub owner: Option<(Uuid, Uuid)>,
    pub brief: String,
    pub tool: usize,
    pub problem: String,
}

fn suffix(s: &str, n: usize) -> &str {
    s.char_indices()
        .rev()
        .nth(n.saturating_sub(1))
        .map_or(s, |(i, _)| &s[i..])
}
fn brief(slot: &Slot, root: &std::path::Path) -> String {
    let mut parts = vec![
        "请在同一项目中接手以下工作。".to_owned(),
        format!("项目目录：{}", root.display()),
        format!("来源会话：{}", slot.label()),
    ];
    match &slot.kind {
        Kind::Chat(chat) => {
            if let Some(id) = &chat.id {
                parts.push(format!("{} 会话 ID：{id}", slot.tool().1));
            }
            if let Some((_, text)) = chat.messages.iter().find(|(r, _)| r == "你") {
                parts.push(format!(
                    "最初任务：\n{}",
                    text.chars().take(1500).collect::<String>()
                ));
            }
            for (role, text) in chat.messages.iter().rev().take(8).rev() {
                let (label, n) = match role.as_str() {
                    "你" => ("用户", 1800),
                    "Codex" | "Claude Code" => ("助手", 1800),
                    _ => ("工具记录", 500),
                };
                parts.push(format!("{label}：\n{}", suffix(text, n)));
            }
        }
        Kind::Cli(_, Some(t)) => {
            let prompts = t.prompts().collect::<Vec<_>>();
            let recent = prompts
                .iter()
                .rev()
                .take(5)
                .rev()
                .map(|s| suffix(s, 1200))
                .collect::<Vec<_>>()
                .join("\n");
            if !recent.is_empty() {
                parts.push(format!("最近输入：\n{recent}"));
            }
            let output = t.contents();
            if !output.is_empty() {
                parts.push(format!("终端信息：\n{}", suffix(&output, 2800)));
            }
        }
        _ => {}
    }
    let mut result = parts.join("\n\n");
    result.truncate(result.floor_char_boundary(65536));
    result
}

impl NullwaveApp {
    pub(in crate::app) fn refresh_session_usage(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.inspector_owner() else {
            return;
        };
        let p = self.project_mut().unwrap();
        let Some(thread) = p.chat().and_then(|c| c.id.clone()) else {
            return;
        };
        let Some(history) = p.history.iter().find(|h| h.id == thread).cloned() else {
            return;
        };
        let root = p.inspector.root.clone();
        let token = p.inspector.usage_request.next();
        let check = token.clone();
        let query = thread.clone();
        let task = cx.background_spawn(async move {
            let mut usage = Usage {
                model: history
                    .metadata
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                started: history.metadata.get("createdAt").and_then(Value::as_f64),
                ..Default::default()
            };
            if let Ok(logs) = store::rollout_usage_latest(&[(root, vec![history])], &|| {
                check.load(Ordering::Acquire)
            }) && let Some(log) = logs.into_iter().find(|row| row.id == query)
            {
                usage.model = log.latest_model.or(usage.model);
                usage.effort = log.latest_effort;
                usage.total = positive(log.total_usage.map(|u| u.total).or(log.latest_total));
                usage.window = positive(log.context_window);
                usage.last = log.last_usage;
            }
            usage
        });
        cx.spawn(async move |app, cx| {
            let result = task.await;
            let _ = app.update(cx, |app, cx| {
                if app.active_owner() == Some(owner)
                    && let Some(p) = app.project_mut()
                    && p.inspector.usage_request.accepts(&token)
                {
                    p.inspector.usage_request.cancel();
                    let Some(chat) = p
                        .chat_mut()
                        .filter(|chat| chat.id.as_ref() == Some(&thread))
                    else {
                        return;
                    };
                    chat.disk_usage = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(in crate::app) fn handoff_tools(&self) -> Vec<usize> {
        (0..TOOLS.len())
            .filter(|&i| i != 2 && self.visible & (1 << i) != 0)
            .collect()
    }
    pub(in crate::app) fn prepare_handoff(&mut self) {
        let Some((p, slot)) = self.project().and_then(|p| Some((p, p.active()?))) else {
            self.panel = None;
            return;
        };
        let tools = self.handoff_tools();
        self.handoff = Handoff {
            owner: self.active_owner(),
            brief: brief(slot, slot.execution_root.as_ref().unwrap_or(&p.root)),
            tool: tools
                .iter()
                .copied()
                .find(|&i| self.tools[i].is_some())
                .unwrap_or_else(|| tools.first().copied().unwrap_or(0)),
            ..Default::default()
        };
        self.focus(Field::Handoff);
    }
    pub(in crate::app) fn submit_handoff(&mut self, cx: &mut Context<Self>) {
        let tool = self.handoff.tool;
        if self.panel != Some(Panel::Handoff)
            || self.active_owner() != self.handoff.owner
            || self.handoff.owner.is_none()
        {
            return;
        }
        if !self.handoff_tools().contains(&tool) || self.tools[tool].is_none() {
            self.handoff.problem = "请选择已安装的 Agent".into();
            return;
        }
        let text = self.handoff.brief.trim().to_owned();
        if text.is_empty() || text.len() > 65536 || text.contains('\0') {
            self.handoff.problem = "请填写有效的交接内容".into();
            return;
        }
        if tool == 0 {
            self.act(Action::NewChat, cx);
            self.chat_mut().unwrap().draft = text;
            self.send(cx);
        } else {
            // Pass the user's confirmed task as a single argument, never as
            // shell input or keystrokes in a login/approval prompt.
            if text.starts_with('-') || text.len() > 8192 {
                self.handoff.problem = "CLI 交接内容不能以 - 开头，且不能超过 8 KiB".into();
                return;
            }
            let mut slot = Slot::new(Kind::Cli(tool, None));
            slot.pending_args = Some(vec![text]);
            let id = slot.id;
            self.project_mut().unwrap().slots.push(slot);
            self.activate(id, cx);
        }
        self.handoff = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(total: i64) -> RolloutUsageSample {
        RolloutUsageSample {
            date: 0.,
            model: "live".into(),
            total,
            input: Some(100),
            cached: Some(41),
            written: None,
            output: Some(20),
        }
    }
    #[test]
    fn selects_newest_cumulative_total_without_adding_disk_twice() {
        let mut chat = Chat::default();
        chat.disk_usage = Some(Usage {
            window: Some(1000),
            total: Some(1000),
            last: Some(sample(300)),
            ..Default::default()
        });
        chat.tokens = 950;
        chat.live_usage.push((950, sample(120)));
        chat.context_window = Some(2000);
        let mut slot = Slot::new(Kind::Chat(chat));
        assert_eq!(slot.metrics().fraction(), Some(0.3));
        if let Kind::Chat(c) = &mut slot.kind {
            c.handle(chat::Event::Usage(1100, Some(sample(200))));
        }
        let m = slot.metrics();
        assert_eq!(m.total, Some(1100));
        assert_eq!(m.fraction(), Some(0.1));
        assert_eq!(m.hit(), Some(41));
        assert_eq!(m.model.as_deref(), Some("live"));
    }
    #[test]
    fn handoff_keeps_original_task_and_limits_recent_tool_output() {
        let mut chat = Chat::default();
        chat.messages.push(("你".into(), "最开始".into()));
        for _ in 0..9 {
            chat.messages.push(("命令".into(), "行".repeat(1000)));
        }
        chat.draft = "别发送这个草稿".into();
        let text = brief(
            &Slot::new(Kind::Chat(chat)),
            std::path::Path::new("/tmp/例子"),
        );
        assert!(text.contains("最初任务：\n最开始"));
        assert!(!text.contains("别发送这个草稿"));
        assert_eq!(text.matches('行').count(), 4000);
    }
}
