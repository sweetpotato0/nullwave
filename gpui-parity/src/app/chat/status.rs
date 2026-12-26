//! The Codex CLI builds its transient status line from turn events. Keep it
//! separate from transcript rows and from the lifetime of the composer view.
use super::*;

#[derive(Default)]
pub(in crate::app) struct TurnStatus {
    pub(super) header: Option<String>,
    waiting_since: Option<Instant>,
    waited: Duration,
}

impl TurnStatus {
    fn set_waiting(&mut self, waiting: bool, now: Instant) {
        if waiting {
            self.waiting_since.get_or_insert(now);
        } else if let Some(since) = self.waiting_since.take() {
            self.waited += now.saturating_duration_since(since);
        }
    }
}

impl Chat {
    pub(super) fn update_status_wait(&mut self) {
        self.status.set_waiting(
            self.pending.is_some() || !self.questions.is_empty(),
            Instant::now(),
        );
    }

    pub(in crate::app) fn working_status(&self) -> Option<(String, Duration)> {
        if self.agent != Agent::Codex
            || !self.writable()
            || !self.busy
            || self.connecting
            || self.stopping
            || self.stream_open
            || self.status.waiting_since.is_some()
        {
            return None;
        }
        let active_item = self
            .work
            .values()
            .rev()
            .flat_map(|group| group.items.iter().rev())
            .find(|op| op.running && self.turn.as_deref() == Some(op.turn.as_str()));
        Some((
            active_item.map_or_else(
                || {
                    self.status
                        .header
                        .clone()
                        .unwrap_or_else(|| "Working".into())
                },
                Operation::status_header,
            ),
            self.started_at?
                .elapsed()
                .saturating_sub(self.status.waited),
        ))
    }
}

// Only the public summary is used here. Raw content and textDelta are never
// status input. Keep at most one bounded summary part per connection.
#[derive(Default)]
pub(super) struct Summary {
    item: String,
    index: u64,
    text: String,
}

const MAX_PART: usize = 4096;

fn heading(part: &str) -> Option<String> {
    part[..part.floor_char_boundary(MAX_PART)]
        .lines()
        .rev()
        .find_map(|line| {
            let line = line.trim().trim_start_matches('#').trim();
            if matches!(line, "" | "*" | "<" | "<!" | "<!-") || line.starts_with("<!--") {
                return None;
            }
            let text = if let Some(bold) = line.strip_prefix("**") {
                let (title, rest) = bold.split_once("**")?;
                format!("{title}{rest}")
            } else {
                line.to_owned()
            };
            let title: String = text.chars().filter(|c| !c.is_control()).take(160).collect();
            (!title.is_empty()).then_some(title)
        })
}

impl Summary {
    pub(super) fn delta(&mut self, p: &Value) -> Option<String> {
        let item = p["itemId"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)?;
        let index = p["summaryIndex"].as_u64().unwrap_or_default();
        let delta = p["delta"].as_str()?;
        if self.item != item || self.index != index {
            self.item = item.into();
            self.index = index;
            self.text.clear();
        }
        let end = delta.floor_char_boundary(MAX_PART - self.text.len());
        if end == 0 {
            return None;
        }
        self.text.push_str(&delta[..end]);
        heading(&self.text)
    }

    pub(super) fn complete(&mut self, item: &Value) -> Option<String> {
        self.text.clear();
        item["summary"]
            .as_array()?
            .iter()
            .rev()
            .take(32)
            .find_map(|part| heading(part.as_str()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_turn_and_server_queue_share_the_status_lifecycle() -> Result<()> {
        let (tx, _rx) = sync_channel(4);
        let mut chat = Chat {
            tx: Some(tx),
            ..Default::default()
        };
        assert!(chat.working_status().is_none());
        chat.request(Request::Send("检查项目".into()))?;
        let start = chat.started_at;
        chat.handle(Event::Turn("a".into()));
        assert_eq!(chat.started_at, start);
        assert_eq!(chat.run_version, 1);
        assert_eq!(chat.working_status().unwrap().0, "Working");
        chat.handle(Event::Append("上".into()));
        chat.handle(Event::StatusHeader("检查项目".into()));
        chat.handle(Event::Turn("a".into()));
        assert!(chat.working_status().is_none());
        chat.handle(Event::Append("下".into()));
        chat.handle(Event::StreamEnd);
        assert_eq!(chat.working_status().unwrap().0, "检查项目");
        assert_eq!(chat.messages, [("Codex".into(), "上下".into())]);
        chat.handle(Event::Done);
        assert!(chat.working_status().is_none());
        chat.handle(Event::Turn("queued".into()));
        assert_eq!(chat.run_version, 2);
        assert_eq!(chat.working_status().unwrap().0, "Working");
        chat.handle(Event::Work(Operation::parse(
            &json!({
                "type":"commandExecution","id":"cmd","status":"inProgress",
                "commandActions":[{"type":"read","path":"src/main.rs"},{"type":"read","path":"src/lib.rs"}]
            }), "queued", true,
        ).unwrap()));
        assert_eq!(chat.working_status().unwrap().0, "Reading main.rs, lib.rs");
        chat.handle(Event::Work(Operation::parse(
            &json!({"type":"commandExecution","id":"mixed","status":"inProgress",
                "command":"git status && rg TODO",
                "commandActions":[{"type":"run","command":"git status"},{"type":"search","path":".","query":"TODO"}]}),
            "queued", true,
        ).unwrap()));
        assert_eq!(chat.working_status().unwrap().0, "Running command");
        chat.request(Request::Stop)?;
        assert!(chat.working_status().is_none());
        chat.handle(Event::Cancelled);
        assert!(chat.working_status().is_none());
        Ok(())
    }

    #[test]
    fn overlapping_approval_and_input_pause_one_clock() -> Result<()> {
        let (tx, _rx) = sync_channel(2);
        let mut chat = Chat {
            tx: Some(tx),
            ..Default::default()
        };
        chat.handle(Event::Turn("a".into()));
        let start = Instant::now() - Duration::from_secs(65);
        chat.started_at = Some(start);
        chat.handle(Event::Approval(json!(1), "执行？".into()));
        chat.status.waiting_since = Some(start + Duration::from_secs(5));
        chat.handle(Event::Input(Questions {
            id: json!(2),
            items: vec![],
        }));
        chat.request(Request::Decision(json!(1), true))?;
        assert!(chat.working_status().is_none());
        chat.handle(Event::Resolved(json!(2)));
        assert_eq!(chat.started_at, Some(start));
        assert_eq!(chat.working_status().unwrap().1.as_secs(), 5);
        chat.handle(Event::Error("失败".into()));
        assert!(chat.working_status().is_none());
        Ok(())
    }

    #[test]
    fn status_only_uses_public_summaries_of_the_live_turn() -> Result<()> {
        let mut protocol = Protocol {
            thread: Some("x".into()),
            request_id: 4,
            ..Default::default()
        };
        let (tx, rx) = async_channel::bounded(16);
        let mut out = Vec::new();
        for message in [
            json!({"method":"turn/started","params":{"threadId":"x","turn":{"id":"a"}}}),
            json!({"id":4,"result":{"turn":{"id":"a"}}}),
            json!({"method":"item/reasoning/textDelta","params":{"threadId":"x","turnId":"a","itemId":"r","delta":"ignore"}}),
            json!({"method":"item/reasoning/summaryTextDelta","params":{"threadId":"x","turnId":"b","itemId":"r","delta":"ignore"}}),
            json!({"method":"item/reasoning/summaryTextDelta","params":{"threadId":"x","turnId":"a","itemId":"r","summaryIndex":0,"delta":"**检查"}}),
            json!({"method":"item/reasoning/summaryTextDelta","params":{"threadId":"x","turnId":"a","itemId":"r","summaryIndex":0,"delta":"文件**"}}),
            json!({"method":"item/completed","params":{"threadId":"x","turnId":"a","item":{"id":"r","type":"reasoning","summary":["## 核对目录\n\n"],"content":["ignore"]}}}),
            json!({"method":"turn/completed","params":{"threadId":"x","turn":{"id":"a","status":"completed"}}}),
            json!({"id":6,"result":{"turn":{"id":"a"}}}),
            json!({"method":"item/reasoning/summaryTextDelta","params":{"threadId":"x","turnId":"a","itemId":"r","delta":"late"}}),
        ] {
            protocol.receive(message, std::path::Path::new("/tmp"), None, &mut out, &tx)?;
        }
        assert!(matches!(rx.try_recv()?, Event::Turn(id) if id=="a"));
        assert!(matches!(rx.try_recv()?, Event::StatusHeader(s) if s=="检查文件"));
        assert!(matches!(rx.try_recv()?, Event::StatusHeader(s) if s=="核对目录"));
        assert!(matches!(rx.try_recv()?, Event::Done));
        assert!(rx.is_empty());
        assert!(protocol.turn.is_none());
        Ok(())
    }
}
