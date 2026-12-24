//! Transfer an idle native thread only after the server has acknowledged
//! unsubscribe and its process has been reaped. A changed selection cancels it.
use super::*;
use chat::Switch;

fn desktop_address(id: &str) -> Option<String> {
    (id.len() == 36 && Uuid::parse_str(id).is_ok()).then(|| format!("codex://threads/{id}"))
}

pub(super) fn installed() -> bool {
    NSURL::URLWithString(&NSString::from_str("codex://threads")).is_some_and(|url| {
        NSWorkspace::sharedWorkspace()
            .URLForApplicationToOpenURL(&url)
            .is_some()
    })
}

impl NullwaveApp {
    pub(super) fn resume_selected(&mut self, cx: &mut Context<Self>) {
        if self.project().is_some_and(|p| {
            !p.files
                && p.chat().is_some_and(|chat| {
                    chat.id.is_some() && chat.tx.is_none() && chat.switching.is_none()
                })
        }) {
            self.chat_request(None, cx);
        }
    }

    pub(super) fn desktop_button(&self) -> bool {
        self.desktop_installed
            && self.project().and_then(Project::active).is_some_and(|s| {
                s.collaboration_run.is_none()
                    && matches!(&s.kind, Kind::Chat(c) if c.agent==schedule::Agent::Codex
                && c.id.as_deref().and_then(desktop_address).is_some())
            })
    }

    pub(super) fn open_cli_session(&mut self, cx: &mut Context<Self>) {
        self.switch_client(Switch::Cli, cx);
    }
    pub(super) fn switch_client(&mut self, target: Switch, cx: &mut Context<Self>) {
        let Some((_, id)) = self.active_owner() else {
            return;
        };
        if self.tools[0].is_none()
            || self
                .project()
                .and_then(Project::active)
                .is_some_and(|s| s.collaboration_run.is_some())
        {
            self.notice = "请选择已连接的普通 Codex 会话".into();
            return;
        }
        if target == Switch::Desktop && !self.desktop_button() {
            self.notice = "未找到 Codex 客户端或会话 ID 无效".into();
            return;
        }
        let Some(chat) = self.chat_mut() else { return };
        match chat.begin_switch(target) {
            Err(e) => self.notice = e.to_string(),
            Ok(true) => {
                self.focus(Field::None);
                self.notice = "正在切换会话连接…".into();
            }
            Ok(false) => self.finish_switch(id, cx),
        }
        cx.notify();
    }

    pub(super) fn finish_switch(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let active = self.active_owner().is_some_and(|(_, slot)| slot == id)
            && self.project().is_some_and(|p| !p.files);
        let Some(Kind::Chat(c)) = self
            .projects
            .iter_mut()
            .find_map(|p| p.slot_mut(id))
            .map(|s| &mut s.kind)
        else {
            return;
        };
        let Some(target) = c.switching.take() else {
            return;
        };
        if !active {
            return;
        }
        if !c.released {
            self.notice = "未确认释放此会话，已取消切换".into();
            return;
        }
        let Some(thread) = c.id.clone() else { return };
        c.read_only = target != Switch::Retry;
        c.read_error = None;
        self.notice.clear();
        match target {
            Switch::Desktop => {
                let opened = desktop_address(&thread)
                    .and_then(|address| NSURL::URLWithString(&NSString::from_str(&address)))
                    .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url));
                if !opened {
                    self.notice = "macOS 无法打开 Codex 客户端".into();
                    self.chat_mut().unwrap().read_only = false;
                }
            }
            Switch::Cli => {
                let p = self.project_mut().unwrap();
                let root = p.session_root().clone();
                let mut slot = Slot::new(Kind::Cli(0, None));
                slot.pending_args = Some(vec![
                    "resume".into(),
                    thread,
                    "--cd".into(),
                    root.display().to_string(),
                ]);
                slot.execution_root = Some(root);
                let terminal = slot.id;
                p.slots.push(slot);
                self.activate(terminal, cx);
                return;
            }
            Switch::Retry => self.focus(Field::Composer),
        }
        self.resume_selected(cx);
    }
}

#[test]
fn desktop_urls_only_accept_plain_thread_ids() {
    let id = "11111111-1111-1111-1111-111111111111";
    assert_eq!(
        desktop_address(id).unwrap(),
        format!("codex://threads/{id}")
    );
    for text in [
        "",
        "a",
        "../threads",
        &format!("{id}?q=foo"),
        &format!("{{{id}}}"),
    ] {
        assert!(desktop_address(text).is_none());
    }
}
