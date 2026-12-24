use super::*;

pub(in crate::app) const INTRO: &str =
    "在微信 ClawBot 私聊里发 /n 新建会话，再直接发文字交代任务。";
pub(in crate::app) const NOTE: &str =
    "新会话会自动选中。首次使用 Mac 当前项目，之后沿用微信选中的项目。登录和审批请在 Mac 完成。";
pub(in crate::app) const COMMANDS: [(&str, &str, &str); 14] = [
    (
        "新建会话",
        "/n",
        "新建 Codex 会话，换用 Claude 发 /n claude",
    ),
    ("", "/a", "查看所有 Agent 的新建指令"),
    ("切换会话和项目", "/c", "使用 Mac 当前选中的会话"),
    ("", "/s", "列出会话，发 /s 1 选择第 1 个"),
    ("", "/p", "列出项目，发 /p 1 选择第 1 个"),
    (
        "发送和管理任务",
        "/m 总结项目结构",
        "提交任务，也可以直接发文字",
    ),
    ("", "/i", "查看当前会话的进度和权限"),
    ("", "/r", "重发当前会话上次微信任务的结果"),
    ("", "/x", "停止当前会话的微信任务"),
    ("", "/q", "查看当前项目的协作审批"),
    ("", "/ok", "批准审批，例如 /ok 1"),
    ("", "/no", "拒绝审批，例如 /no 1"),
    ("", "/more", "补充审批信息，例如 /more 1 说明"),
    ("", "/h", "查看全部指令"),
];
pub(in crate::app) const AGENTS: [(&str, &str, usize); 9] = [
    ("codex", "Codex · 原生", 0),
    ("codex-cli", "Codex CLI", 0),
    ("claude", "Claude Code · 原生", 1),
    ("claude-cli", "Claude Code CLI", 1),
    ("kimi", "Kimi Code CLI", 3),
    ("grok", "Grok CLI", 4),
    ("antigravity", "Antigravity CLI", 5),
    ("cursor", "Cursor CLI", 6),
    ("codebuddy", "CodeBuddy CLI", 7),
];
fn help() -> String {
    let mut s = INTRO.to_owned();
    for (title, cmd, info) in COMMANDS {
        if !title.is_empty() {
            s.push_str(&format!("\n\n{title}"))
        }
        s.push_str(&format!("\n{cmd}  {info}"));
    }
    format!("{s}\n\n{NOTE}")
}
pub(super) fn numbered<T>(s: &str, items: &[T]) -> Option<usize> {
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<usize>()
        .ok()?
        .checked_sub(1)
        .filter(|i| *i < items.len())
}
fn parse(raw: &str) -> Result<(&str, &str), String> {
    if raw.len() > INPUT_LIMIT {
        return Err("文字过长，请控制在 8192 字节内。".into());
    }
    if raw
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err("文字中包含不支持的控制字符。".into());
    }
    let text = raw.trim();
    if text.is_empty() {
        return Ok(("/h", ""));
    }
    if !text.starts_with('/') {
        return Ok(("/m", text));
    }
    let (cmd, arg) = text
        .split_once(char::is_whitespace)
        .map(|(a, b)| (a, b.trim()))
        .unwrap_or((text, ""));
    match cmd {
        "/n" | "/s" | "/p" | "/m" | "/ok" | "/no" | "/more" => {}
        "/a" | "/c" | "/i" | "/r" | "/x" | "/h" | "/q" if !arg.is_empty() => {
            return Err(format!("请单独发送 {cmd}。用 /h 查看示例。"));
        }
        "/a" | "/c" | "/i" | "/r" | "/x" | "/h" | "/q" => {}
        _ => return Err("未知指令。发送 /h 查看可用指令。".into()),
    }
    Ok((cmd, arg))
}
fn label(s: &str) -> String {
    s.chars()
        .take(40)
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
#[derive(Clone)]
pub(super) struct Target {
    pub project: Uuid,
    pub slot: Uuid,
    pub agent: usize,
    pub title: String,
    pub label: String,
    pub conversation: Option<String>,
    pub launch: Option<Uuid>,
}

impl Target {
    pub(super) fn new(p: &Project, s: &Slot, schedule: &scheduling::ScheduleUI) -> Option<Self> {
        if s.collaboration_run.is_some() || schedule.owns_slot(s.id) {
            return None;
        }
        let (agent, conversation, launch) = match &s.kind {
            Kind::Chat(c) => (
                if c.agent == schedule::Agent::Codex {
                    0
                } else {
                    2
                },
                c.id.clone(),
                None,
            ),
            Kind::Cli(tool, t) => (
                AGENTS
                    .iter()
                    .position(|a| a.2 == *tool && a.1.ends_with(" CLI"))?,
                None,
                t.as_ref().map(|t| t.launch),
            ),
        };
        let title = format!("{} · {}", AGENTS[agent].0, label(s.label()));
        Some(Self {
            project: p.instance,
            slot: s.id,
            agent,
            label: format!("{} · {title}", label(&p.name)),
            title,
            conversation,
            launch,
        })
    }
    pub fn resolve<'a>(&self, app: &'a NullwaveApp) -> Option<(usize, &'a Slot)> {
        let (i, p) = app
            .projects
            .iter()
            .enumerate()
            .find(|(_, p)| p.instance == self.project)?;
        let slot = p.slot(self.slot)?;
        let current = Self::new(p, slot, &app.schedule)?;
        (current.agent == self.agent
            && (self.conversation.is_none() || self.conversation == current.conversation)
            && (self.launch.is_none() || self.launch == current.launch))
            .then_some((i, slot))
    }
}

impl NullwaveApp {
    pub(in crate::app) fn wechat_selection(
        &self,
    ) -> (Option<usize>, Option<(&'static str, String)>, bool) {
        let w = &self.wechat;
        let p = self
            .projects
            .iter()
            .position(|p| Some(p.instance) == w.project);
        let title = w
            .target
            .as_ref()
            .and_then(|t| Some((AGENTS[t.agent].0, t.resolve(self)?.1.label().to_owned())));
        (p, title, w.target.is_some())
    }
    pub(in crate::app) fn open_wechat_create(&mut self) {
        self.wechat.new_project = self
            .wechat_selection()
            .0
            .or(self.current)
            .and_then(|i| self.projects.get(i))
            .or(self.projects.first())
            .map(|p| p.instance);
        self.wechat.new_agent = 0;
        self.wechat.creation_error = None;
        self.wechat.popup = Popup::Create;
        self.focus(Field::None);
    }
    pub(in crate::app) fn confirm_wechat_create(&mut self, cx: &mut Context<Self>) {
        if let Some(project) = self.wechat.new_project {
            match self.create_wechat_session(project, self.wechat.new_agent) {
                Ok(_) => self.wechat.popup = Popup::None,
                Err(e) => self.wechat.creation_error = Some(e),
            }
        }
        cx.notify();
    }
    fn create_wechat_session(&mut self, project: Uuid, agent: usize) -> Result<String, String> {
        if !self.wechat.state.connected() {
            return Err("微信连接已断开，请重新连接后再试。".into());
        }
        let p = self
            .projects
            .iter_mut()
            .find(|p| p.instance == project)
            .ok_or("项目已关闭，请重新选择项目。")?;
        let (_, _, tool) = AGENTS[agent];
        if self.tools[tool].is_none() {
            return Err(format!(
                "未找到 {}，请在 Mac 的「Agent 管理」中安装或配置路径。",
                TOOLS[tool].1
            ));
        }
        let slot = Slot::new(match agent {
            0 | 2 => Kind::Chat(Chat {
                agent: if agent == 0 {
                    schedule::Agent::Codex
                } else {
                    schedule::Agent::Claude
                },
                ..Default::default()
            }),
            _ => Kind::Cli(tool, None),
        });
        let target =
            Target::new(p, &slot, &self.schedule).ok_or("创建会话失败，请检查 Mac 工作台。")?;
        p.slots.push(slot);
        self.wechat.select_project(project);
        let reply = format!(
            "已新建并选中 {}\n直接发文字开始任务，例如「总结项目结构」。",
            target.label
        );
        self.wechat.target = Some(target);
        Ok(reply)
    }
    fn active_wechat_project(&mut self) -> Option<usize> {
        if self.wechat.project.is_none() {
            self.wechat.project = self.project().map(|p| p.instance)
        }
        self.projects
            .iter()
            .position(|p| Some(p.instance) == self.wechat.project)
    }
    fn choose_wechat_project(&self) -> String {
        if self.projects.is_empty() {
            "请先在 Mac 打开一个项目，再发 /p 查看列表。"
        } else {
            "请先发 /p 查看项目编号，再发 /p 1 选择第 1 个项目。"
        }
        .into()
    }
    fn choose_wechat_session(&mut self, resend: bool) -> String {
        let mut reason = if self.wechat.target.is_some() {
            "原会话已关闭或发生变化。"
        } else {
            "还没选择会话。"
        }
        .to_string();
        if resend {
            reason.push_str("选好后，请重新发送任务。")
        }
        let Some(i) = self.active_wechat_project() else {
            return format!("{reason}\n{}", self.choose_wechat_project());
        };
        format!(
            "{reason}\n\n/n  在「{}」新建 Codex 会话\n/c  继续 Mac 当前会话\n/s  查看会话，发 /s 1 选第 1 个\n\n/a  其他 Agent    /p  切换项目    /h  帮助",
            label(&self.projects[i].name)
        )
    }
    fn list_wechat_sessions(&mut self) -> String {
        self.wechat.sessions.clear();
        let Some(i) = self.active_wechat_project() else {
            return self.choose_wechat_project();
        };
        let p = &self.projects[i];
        let name = label(&p.name);
        let mut slots = p
            .slots
            .iter()
            .filter_map(|s| Target::new(p, s, &self.schedule));
        self.wechat.sessions = slots.by_ref().take(48).collect();
        if self.wechat.sessions.is_empty() {
            return format!("{name} 还没有会话。\n发 /n 新建 Codex 会话，或发 /a 查看其他 Agent。");
        }
        let mut reply = format!("{name} · 发送 /s 1 选择第 1 个会话");
        for (i, t) in self.wechat.sessions.iter().enumerate() {
            reply.push_str(&format!("\n{}. {}", i + 1, t.title));
            if self
                .wechat
                .target
                .as_ref()
                .is_some_and(|s| s.slot == t.slot)
            {
                reply.push_str(" ✓")
            }
        }
        reply.push_str("\n\n发送 /n 新建会话。");
        if slots.next().is_some() {
            reply.push_str("\n其余会话请在 Mac 选中后发送 /c。")
        }
        reply
    }
    fn select_wechat(&mut self, t: Target) -> String {
        let reply = format!("已选中 {}\n直接发文字开始任务，发 /i 查看进度。", t.label);
        self.wechat.select_project(t.project);
        self.wechat.target = Some(t);
        reply
    }
    pub(super) fn route_wechat(
        &mut self,
        raw: &str,
        letter: &Letter,
        cx: &mut Context<Self>,
    ) -> String {
        let (cmd, arg) = match parse(raw) {
            Ok(v) => v,
            Err(e) => return e,
        };
        match cmd {
            "/h" => help(),
            "/p" if arg.is_empty() => {
                self.wechat.projects = self.projects.iter().take(48).map(|p| p.instance).collect();
                if self.wechat.projects.is_empty() {
                    return self.choose_wechat_project();
                }
                let mut reply = "已打开的项目".to_string();
                for (i, p) in self.projects.iter().take(48).enumerate() {
                    reply.push_str(&format!("\n{}. {}", i + 1, label(&p.name)))
                }
                reply.push_str("\n\n发送 /p 1 选择第 1 个项目。");
                if self.projects.len() > 48 {
                    reply.push_str("\n其余项目请在 Mac 选中会话后发送 /c。")
                }
                reply
            }
            "/p" => {
                let Some(id) = numbered(arg, &self.wechat.projects)
                    .map(|i| self.wechat.projects[i])
                    .filter(|id| self.projects.iter().any(|p| p.instance == *id))
                else {
                    return self.choose_wechat_project();
                };
                self.wechat.select_project(id);
                self.list_wechat_sessions()
            }
            "/s" if arg.is_empty() => self.list_wechat_sessions(),
            "/s" => {
                let Some(t) = numbered(arg, &self.wechat.sessions)
                    .map(|i| self.wechat.sessions[i].clone())
                    .filter(|t| t.resolve(self).is_some())
                else {
                    return "编号无效或会话已关闭，请重新发送 /s。".into();
                };
                self.select_wechat(t)
            }
            "/c" => {
                let Some(t) = self
                    .project()
                    .and_then(|p| Target::new(p, p.active()?, &self.schedule))
                else {
                    return "Mac 当前没有选中可用的 Agent 会话。\n发 /s 查看会话，或发 /n 新建。"
                        .into();
                };
                self.wechat.sessions.clear();
                self.select_wechat(t)
            }
            "/n" | "/a" => {
                let active = self.active_wechat_project();
                if cmd == "/a" {
                    let mut reply = active
                        .map(|i| {
                            format!(
                                "在「{}」新建会话，发送下列任一指令。",
                                label(&self.projects[i].name)
                            )
                        })
                        .unwrap_or_else(|| self.choose_wechat_project());
                    for (id, title, _) in AGENTS {
                        reply.push_str(&format!(
                            "\n/n{}  {title}",
                            if id == "codex" {
                                String::new()
                            } else {
                                format!(" {id}")
                            }
                        ));
                    }
                    return format!("{reply}\n新会话会自动选中，直接发文字即可。");
                }
                let Some(agent) = AGENTS
                    .iter()
                    .position(|a| a.0 == if arg.is_empty() { "codex" } else { arg })
                else {
                    return "未识别这个 Agent。发送 /a 查看选项，例如 /n claude。".into();
                };
                let Some(i) = active else {
                    return self.choose_wechat_project();
                };
                self.create_wechat_session(self.projects[i].instance, agent)
                    .unwrap_or_else(|e| e)
            }
            "/q" | "/ok" | "/no" | "/more" => {
                let Some(i) = self.active_wechat_project() else {
                    return self.choose_wechat_project();
                };
                self.wechat_approval(i, cmd, arg, letter, cx)
            }
            "/m" if arg.is_empty() => "直接发文字即可，也可以发送 /m 总结项目结构。".into(),
            _ => {
                let Some(target) = self
                    .wechat
                    .target
                    .clone()
                    .filter(|t| t.resolve(self).is_some())
                else {
                    let choice = self.choose_wechat_session(cmd == "/m");
                    return if cmd == "/i" {
                        format!("微信已连接。\n{choice}")
                    } else {
                        choice
                    };
                };
                match cmd {
                    "/r" => self
                        .wechat
                        .recent
                        .iter()
                        .rev()
                        .find(|(t, _)| t.slot == target.slot && t.resolve(self).is_some())
                        .map(|(_, s)| s.clone())
                        .unwrap_or_else(|| "此会话还没有微信任务结果。".into()),
                    "/i" => self.wechat_status(&target),
                    "/x" => self.stop_wechat_turn(target, cx),
                    _ => self.start_wechat_turn(target, arg, letter.context.clone(), cx),
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_match_the_guide_and_reject_unknown_or_control_input() {
        for (_, example, _) in COMMANDS {
            assert!(parse(example).is_ok());
            assert!(help().contains(example))
        }
        for bad in ["/N", "/s2", "/x 1", "/h x", "/unknown", "test\x1b[31m"] {
            assert!(parse(bad).is_err())
        }
        assert_eq!(parse("  你好 ").unwrap(), ("/m", "你好"));
        assert_eq!(parse("/m  你\n好").unwrap(), ("/m", "你\n好"));
        for bad in ["0", "+1", "-1", "2", "1 2"] {
            assert!(numbered(bad, &[0]).is_none())
        }
    }
    #[test]
    fn shell_is_excluded_from_agent_list() {
        let p = Project::new("/tmp".into());
        let scheduler = scheduling::ScheduleUI::default();
        assert!(Target::new(&p, &Slot::new(Kind::Cli(2, None)), &scheduler).is_none());
        for (i, (id, _, tool)) in AGENTS.iter().enumerate() {
            if *id == "codex" || *id == "claude" {
                continue;
            }
            assert_eq!(
                Target::new(&p, &Slot::new(Kind::Cli(*tool, None)), &scheduler)
                    .unwrap()
                    .agent,
                i
            );
        }
    }
}
