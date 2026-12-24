mod approvals;
mod keychain;
mod protocol;
mod router;
mod transport;
mod turns;

use super::*;
use protocol::{INPUT_LIMIT, Letter, Outcome};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;
use transport::{Connection, Event, Outgoing};

pub(super) const PREFERENCE: &str = "nullwave.plugin.wechatClawBot.enabled";
pub(super) use router::{AGENTS, COMMANDS, INTRO, NOTE};

#[derive(Default, PartialEq)]
pub(super) enum State {
    #[default]
    Idle,
    Loading,
    Waiting,
    Scanned,
    Verifying(bool),
    Connected(String),
    Expired,
    Failed(&'static str),
}
impl State {
    pub fn connected(&self) -> bool {
        matches!(self, Self::Connected(_))
    }
    pub fn label(&self) -> &str {
        match self {
            Self::Idle => "等待生成二维码",
            Self::Loading => "正在获取二维码",
            Self::Waiting => "请用微信扫码",
            Self::Scanned => "已扫码，请在微信确认",
            Self::Verifying(false) => "等待微信配对码",
            Self::Verifying(true) => "配对码有误，请重试",
            Self::Connected(_) => "已连接",
            Self::Expired => "二维码已过期",
            Self::Failed(message) => message,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Popup {
    #[default]
    None,
    Account,
    Create,
    Projects,
    Agents,
}
#[derive(Default)]
pub(super) struct Controller {
    pub enabled: bool,
    pub state: State,
    pub qr: Option<(String, Arc<gpui::Image>)>,
    pub code: String,
    pub message: String,
    pub sending: bool,
    pub sent: bool,
    pub copied: bool,
    pub send_error: Option<String>,
    pub receive_error: Option<String>,
    pub popup: Popup,
    pub new_project: Option<Uuid>,
    pub new_agent: usize,
    pub creation_error: Option<String>,
    generation: Uuid,
    connection: Option<Connection>,
    context: Option<String>,
    project: Option<Uuid>,
    target: Option<router::Target>,
    projects: Vec<Uuid>,
    sessions: Vec<router::Target>,
    turns: HashMap<Uuid, turns::Turn>,
    recent: VecDeque<(router::Target, String)>,
    approvals: Vec<Value>,
    approval_request: Uuid,
}
impl Controller {
    pub fn can_reply(&self) -> bool {
        self.state.connected() && self.context.is_some()
    }
    pub fn can_send(&self) -> bool {
        self.can_reply()
            && !self.sending
            && !self.message.trim().is_empty()
            && self.message.len() <= INPUT_LIMIT
    }
    pub fn valid_code(&self) -> bool {
        matches!(self.state, State::Verifying(_))
            && (1..=12).contains(&self.code.len())
            && self.code.bytes().all(|b| b.is_ascii_digit())
    }
    fn enqueue(&mut self, context: String, text: String, manual: bool) -> bool {
        if self.connection.as_ref().is_some_and(|c| {
            c.outbox
                .try_send(Outgoing {
                    context,
                    text,
                    manual,
                })
                .is_ok()
        }) {
            true
        } else {
            self.send_error = Some("发送队列已满".into());
            false
        }
    }
    fn sent(&mut self, item: Outgoing, result: Outcome<()>) {
        if item.manual {
            self.sending = false;
            self.sent = result.is_ok();
            if result.is_err() && self.message.is_empty() {
                self.message = item.text
            }
        }
        if result == Err(protocol::INVALID_CONTEXT) && self.context.as_ref() == Some(&item.context)
        {
            self.context = None;
        }
        self.send_error = result.err().map(|e| format!("发送失败 · {e}"));
    }
    fn select_project(&mut self, id: Uuid) {
        if self.project != Some(id) {
            self.approvals.clear();
            self.approval_request = Uuid::new_v4();
            self.sessions.clear();
            self.project = Some(id);
        }
        self.target = None;
    }
}

impl NullwaveApp {
    pub(super) fn reset_wechat(&mut self, enabled: bool) {
        self.wechat = Controller {
            enabled,
            generation: Uuid::new_v4(),
            ..Default::default()
        };
        if matches!(self.field, Field::WeChatCode | Field::WeChatMessage) {
            self.focus(Field::None)
        }
    }
    pub(super) fn start_wechat(&mut self, restore: bool, cx: &mut Context<Self>) {
        self.reset_wechat(true);
        if self.isolated {
            self.wechat.state = State::Failed("隔离运行时不会连接微信。");
            cx.notify();
            return;
        }
        let (connection, events) = match Connection::start(restore) {
            Ok(pair) => pair,
            Err(e) => {
                self.wechat.state = State::Failed(e);
                cx.notify();
                return;
            }
        };
        self.wechat.connection = Some(connection);
        self.wechat.state = State::Loading;
        let generation = self.wechat.generation;
        cx.spawn(async move |app, cx| {
            while let Ok(event) = events.recv().await {
                if !app
                    .update(cx, |app, cx| {
                        if generation != app.wechat.generation {
                            return false;
                        }
                        app.wechat_event(event, cx);
                        cx.notify();
                        generation == app.wechat.generation
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn toggle_wechat(&mut self, cx: &mut Context<Self>) {
        let on = !self.wechat.enabled;
        if !self.isolated {
            store::set_flag(PREFERENCE, on)
        }
        if on {
            self.plugin_open[1] = true;
            self.start_wechat(true, cx)
        } else {
            self.reset_wechat(false);
            cx.notify()
        }
    }
    pub(super) fn verify_wechat(&mut self, cx: &mut Context<Self>) {
        if self.wechat.valid_code()
            && self
                .wechat
                .connection
                .as_ref()
                .is_some_and(|c| c.code.try_send(self.wechat.code.clone()).is_ok())
        {
            self.wechat.code.clear();
            self.wechat.state = State::Scanned;
            self.focus(Field::None);
            cx.notify();
        }
    }
    pub(super) fn send_wechat(&mut self, cx: &mut Context<Self>) {
        if self.wechat.can_send()
            && self.wechat.enqueue(
                self.wechat.context.clone().unwrap(),
                self.wechat.message.trim().to_owned(),
                true,
            )
        {
            self.wechat.sending = true;
            self.wechat.sent = false;
            self.wechat.message.clear();
            self.selection = 0..0;
            cx.notify();
        }
    }
    fn wechat_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::State(state) => {
                if matches!(state, State::Failed(_) | State::Expired) {
                    self.reset_wechat(true);
                }
                if state.connected() {
                    self.wechat.qr = None
                }
                if state != self.wechat.state {
                    self.wechat.code.clear();
                    self.wechat.copied = false;
                    if self.field == Field::WeChatCode {
                        self.focus(Field::None)
                    }
                }
                self.wechat.state = state;
            }
            Event::Qr(s, img) => {
                self.wechat.qr = Some((s, img));
                self.wechat.state = State::Waiting;
            }
            Event::ReceiveError(error) => self.wechat.receive_error = error,
            Event::Letter(mut letter) => {
                if !self.wechat.state.connected() {
                    return;
                }
                self.wechat.context = Some(letter.context.clone());
                if self
                    .wechat
                    .connection
                    .as_ref()
                    .is_none_or(|c| c.outbox.len() >= 30)
                {
                    self.wechat.send_error = Some("消息过多，已暂停接收新指令".into());
                    return;
                }
                let response = match letter.text.take() {
                    Some(text) => self.route_wechat(&text, &letter, cx),
                    None => "仅支持私聊文字。发送 /h 查看指令和示例。".into(),
                };
                self.wechat.enqueue(letter.context, response, false);
            }
            Event::Sent(item, result) => {
                let show = item.manual && result.is_ok();
                self.wechat.sent(item, result);
                if show {
                    self.clear_wechat_feedback(cx)
                }
            }
        }
    }
    pub(super) fn clear_wechat_feedback(&self, cx: &mut Context<Self>) {
        let generation = self.wechat.generation;
        let copied = self.guide_copied;
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = app.update(cx, |app, cx| {
                if generation == app.wechat.generation {
                    app.wechat.sent = false;
                    app.wechat.copied = false;
                    if app.guide_copied == copied {
                        app.guide_copied = None
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verification_is_ascii_only_and_only_while_requested() {
        let mut w = Controller::default();
        w.code = "00102".into();
        assert!(!w.valid_code());
        w.state = State::Verifying(false);
        assert!(w.valid_code());
        for invalid in ["", "１２", "a1", "1234567890123"] {
            w.code = invalid.into();
            assert!(!w.valid_code());
        }
    }
    #[test]
    fn failed_send_does_not_clobber_new_context_or_draft() {
        let mut w = Controller {
            context: Some("new".into()),
            message: "draft".into(),
            sending: true,
            ..Default::default()
        };
        w.sent(
            Outgoing {
                context: "old".into(),
                text: "failed".into(),
                manual: true,
            },
            Err(protocol::INVALID_CONTEXT),
        );
        assert_eq!(w.context.as_deref(), Some("new"));
        assert_eq!(w.message, "draft");
        assert!(!w.sending);
        w.message.clear();
        w.sent(
            Outgoing {
                context: "new".into(),
                text: "restore".into(),
                manual: true,
            },
            Err(protocol::INVALID_CONTEXT),
        );
        assert!(w.context.is_none());
        assert_eq!(w.message, "restore");
    }
}
