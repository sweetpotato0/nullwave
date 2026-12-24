//! A reader shares the existing stdio connection but never sends turn requests.
//! Fetch a bounded tail, then poll only the newest page while visible.
use super::*;
use std::{collections::VecDeque, path::Path, sync::atomic::Ordering};

const PAGE: &str = "follow-page";
const READ: &str = "follow-read";
// Keep the complete usable history in memory. The byte budget below remains
// the hard limit, while this row limit prevents a malformed session from
// allocating an unbounded number of list entries.
pub(super) const MAX_TURNS: usize = HISTORY_BUDGET / ROW_COST;
const MAX_HISTORY: usize = 64 * 1024 * 1024;

pub(super) struct Reader {
    id: String,
    visible: Arc<AtomicBool>,
    request: Option<(&'static str, Instant)>,
    next: Instant,
    legacy: bool,
    verified: bool,
    turns: VecDeque<Value>,
    bytes: usize,
    pages: Vec<Value>,
    page_bytes: usize,
    cursors: Vec<String>,
    failed: bool,
}

impl Reader {
    pub(super) fn new(id: String, visible: Arc<AtomicBool>) -> Self {
        Self {
            id,
            visible,
            request: None,
            next: Instant::now(),
            legacy: false,
            verified: false,
            turns: VecDeque::new(),
            bytes: 0,
            pages: vec![],
            page_bytes: 0,
            cursors: vec![],
            failed: false,
        }
    }

    fn request(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let (id, method, params) = if self.legacy || !self.verified {
            (
                READ,
                "thread/read",
                json!({"threadId":self.id, "includeTurns":self.legacy}),
            )
        } else {
            let mut value = json!({"threadId":self.id, "sortDirection":"desc", "itemsView":"full",
                "limit":if self.turns.is_empty() {64} else {4}});
            if let Some(cursor) = self.cursors.last() {
                value["cursor"] = json!(cursor);
            }
            (PAGE, "thread/turns/list", value)
        };
        self.request = Some((id, Instant::now()));
        queue(out, json!({"id":id, "method":method, "params":params}))
    }

    pub(super) fn poll(&mut self, out: &mut Vec<u8>) -> Result<()> {
        if let Some((_, start)) = self.request {
            ensure!(start.elapsed() < Duration::from_secs(20), "同步会话超时");
        } else if self.visible.load(Ordering::Acquire) && self.next <= Instant::now() {
            self.request(out)?;
        }
        Ok(())
    }

    pub(super) fn receive(
        &mut self,
        mut msg: Value,
        root: &Path,
        out: &mut Vec<u8>,
        tx: &async_channel::Sender<Event>,
    ) -> Result<()> {
        let Some((expected, _)) = self.request else {
            return Ok(());
        };
        if msg["id"].as_str() != Some(expected) || !msg["method"].is_null() {
            return Ok(());
        }
        self.request = None;
        self.next = Instant::now() + Duration::from_secs(1);
        if !msg["error"].is_null() {
            self.cursors.clear();
            self.pages.clear();
            self.page_bytes = 0;
            let problem = msg["error"]["message"].as_str().unwrap_or("读取会话失败");
            if expected == PAGE
                && (msg["error"]["code"] == -32601
                    || ["unknown method", "method not found"]
                        .iter()
                        .any(|s| problem.to_lowercase().contains(s)))
            {
                self.legacy = true;
                return self.request(out);
            }
            self.failed = true;
            self.next += Duration::from_secs(2);
            return emit(
                tx,
                Event::ReadOnly(Some(problem.chars().take(256).collect())),
            );
        }
        if expected == READ {
            let t = &mut msg["result"]["thread"];
            ensure!(
                t["id"].as_str() == Some(self.id.as_str()),
                "返回的会话与请求不符"
            );
            if let Some(cwd) = t["cwd"].as_str() {
                ensure!(Path::new(cwd) == root, "会话目录不匹配");
            }
            self.verified = true;
            if let Some(model) = t["model"].as_str() {
                emit(
                    tx,
                    Event::Model(
                        Some(model.to_owned()),
                        t["reasoningEffort"].as_str().map(str::to_owned),
                    ),
                )?;
            }
            if !self.legacy {
                return self.request(out);
            }
            let turns = t["turns"].as_array_mut().context("Codex 未返回历史回合")?;
            self.pages.extend(turns.drain(..).rev().take(MAX_TURNS));
        } else {
            let turns = msg["result"]["data"]
                .as_array_mut()
                .context("Codex 未返回回合列表")?;
            let anchor = self.turns.back().and_then(|t| t["id"].as_str());
            let mut found = false;
            let mut budget_reached = false;
            for turn in turns.drain(..) {
                let size = serde_json::to_vec(&turn)?.len();
                // Bound the aggregate history page while still admitting a
                // single arbitrarily large newest turn. This keeps a large
                // individual transcript message readable after resume.
                if self.page_bytes > 0 && self.page_bytes.saturating_add(size) > MAX_HISTORY {
                    budget_reached = true;
                    break;
                }
                self.page_bytes = self.page_bytes.saturating_add(size);
                found = anchor.is_some_and(|id| turn["id"] == id);
                self.pages.push(turn);
                if found || self.pages.len() == MAX_TURNS {
                    break;
                }
            }
            let cursor = &msg["result"]["nextCursor"];
            if !found && !budget_reached && self.pages.len() < MAX_TURNS && !cursor.is_null() {
                let next = cursor.as_str().context("无效的历史游标")?;
                ensure!(
                    !next.is_empty()
                        && next.len() <= 4096
                        && self.cursors.len() < 4096
                        && !self.cursors.iter().any(|s| s == next),
                    "历史游标无效或重复"
                );
                self.cursors.push(next.into());
                return self.request(out);
            }
            if found && self.pages.len() == 1 && self.pages.last() == self.turns.back() {
                self.reset();
                return self.recovered(tx);
            }
            if found {
                if let Some(old) = self.turns.pop_back() {
                    self.bytes = self.bytes.saturating_sub(serde_json::to_vec(&old)?.len());
                }
            } else {
                self.turns.clear();
                self.bytes = 0;
            }
        }
        if self.legacy {
            if self.turns.iter().eq(self.pages.iter().rev()) && !self.turns.is_empty() {
                self.reset();
                return self.recovered(tx);
            }
            self.turns.clear();
            self.bytes = self
                .pages
                .iter()
                .map(serde_json::to_vec)
                .collect::<Result<Vec<_>, _>>()?
                .iter()
                .map(Vec::len)
                .sum();
        } else {
            self.bytes += self.page_bytes;
        }
        self.turns.extend(self.pages.drain(..).rev());
        // Keep at least the newest complete turn even when that one turn
        // alone exceeds the aggregate background-history budget.
        while self.turns.len() > 1 && (self.turns.len() > MAX_TURNS || self.bytes > MAX_HISTORY) {
            let Some(old) = self.turns.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(serde_json::to_vec(&old)?.len());
        }
        self.reset();
        self.recovered(tx)?;
        if !self.visible.load(Ordering::Acquire) {
            self.turns.clear();
            self.bytes = 0;
            return Ok(());
        }
        // An item yields at most one text event and one attachment event.
        // Publish a complete frame so slow image decoding never blanks the view.
        let (sink, frames) = async_channel::bounded(2);
        let mut events = Vec::new();
        for (turn, item) in self
            .turns
            .iter()
            .rev()
            .flat_map(|turn| {
                turn["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .rev()
                    .map(move |item| (turn, item))
            })
            .take(MAX_TURNS)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if tx.is_closed() {
                return Ok(());
            }
            transcript_item(item, turn["id"].as_str().unwrap_or_default(), false, &sink)?;
            while let Ok(event) = frames.try_recv() {
                events.push(event);
            }
        }
        emit(tx, Event::Snapshot(events))
    }
    fn reset(&mut self) {
        self.pages.clear();
        self.page_bytes = 0;
        self.cursors.clear();
    }
    fn recovered(&mut self, tx: &async_channel::Sender<Event>) -> Result<()> {
        if std::mem::take(&mut self.failed) {
            emit(tx, Event::ReadOnly(None))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn turn(id: &str, text: &str) -> Value {
        json!({"id":id,"items":[{"type":"agentMessage","text":text}]})
    }

    #[test]
    fn occupied_writer_preserves_unsent_text_and_refuses_all_writes() -> Result<()> {
        let mut protocol = Protocol::default();
        let (sink, events) = async_channel::bounded(2);
        let mut out = vec![];
        protocol.receive(
            json!({"id":2,"error":{"message":"Thread already has an active writer"}}),
            Path::new("/project"),
            Some("original"),
            &mut out,
            &sink,
        )?;
        let mut chat = Chat {
            id: Some("original".into()),
            busy: true,
            awaiting: Some(Submission {
                text: "不要丢失".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        chat.handle(events.try_recv()?);
        assert_eq!(chat.draft, "不要丢失");
        assert!(chat.read_only && !chat.busy);
        assert!(chat.request(Request::Send("test".into())).is_err());
        assert!(chat.enqueue().is_err());
        assert!(protocol.send(Request::Review, &mut out).is_err());
        assert!(out.is_empty());
        assert!(!chat.begin_switch(Switch::Retry)?);
        assert_eq!(chat.switching, Some(Switch::Retry));
        Ok(())
    }

    #[test]
    fn regression_follow_keeps_first_turn_and_all_items() -> Result<()> {
        let mut reader = Reader::new("a".into(), Arc::new(AtomicBool::new(true)));
        reader.verified = true;
        let (sink, events) = async_channel::bounded(2);
        let mut out = vec![];
        reader.poll(&mut out)?;
        let rows: Vec<_> = (0..410)
            .rev()
            .map(|n| turn(&n.to_string(), &format!("row {n}")))
            .collect();
        reader.receive(
            json!({"id":PAGE,"result":{"data":rows}}),
            Path::new("/p"),
            &mut out,
            &sink,
        )?;
        let mut chat = Chat {
            read_only: true,
            ..Default::default()
        };
        chat.handle(events.try_recv()?);
        assert_eq!(chat.messages.first().unwrap().1, "row 0");
        assert_eq!(chat.messages.last().unwrap().1, "row 409");
        Ok(())
    }
    #[test]
    fn reader_checks_owner_and_updates_only_the_changed_tail() -> Result<()> {
        let visible = Arc::new(AtomicBool::new(false));
        let mut reader = Reader::new("a".into(), visible.clone());
        let root = Path::new("/project");
        let (sink, events) = async_channel::bounded(8);
        let mut out = Vec::new();
        reader.poll(&mut out)?;
        assert!(out.is_empty());
        visible.store(true, Ordering::Release);
        for (id, cwd) in [("b", "/project"), ("a", "/elsewhere"), ("a", "/project")] {
            reader.poll(&mut out)?;
            let call: Value = serde_json::from_slice(&out)?;
            assert_eq!(call["method"], "thread/read");
            assert_eq!(call["params"]["threadId"], "a");
            out.clear();
            let result = reader.receive(
                json!({"id":READ,"result":{"thread":{"id":id,"cwd":cwd}}}),
                root,
                &mut out,
                &sink,
            );
            if id != "a" || cwd != "/project" {
                assert!(result.is_err() && events.is_empty());
                reader.next = Instant::now();
            } else {
                result?;
            }
        }
        assert_eq!(
            serde_json::from_slice::<Value>(&out)?["method"],
            "thread/turns/list"
        );
        out.clear();
        reader.receive(
            json!({"id":PAGE,"result":{"data":[turn("2","半")],"nextCursor":"next"}}),
            root,
            &mut out,
            &sink,
        )?;
        assert!(events.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&out)?["params"]["cursor"],
            "next"
        );
        reader.receive(
            json!({"id":PAGE,"result":{"data":[turn("1","旧")]}}),
            root,
            &mut out,
            &sink,
        )?;
        let mut chat = Chat {
            read_only: true,
            draft: "本地草稿".into(),
            ..Default::default()
        };
        chat.handle(events.try_recv()?);
        assert_eq!(chat.messages.len(), 2);
        for data in [
            json!([turn("2", "半")]),
            json!([turn("3", "新"), turn("2", "完整")]),
        ] {
            reader.next = Instant::now();
            reader.poll(&mut out)?;
            reader.receive(
                json!({"id":PAGE,"result":{"data":data}}),
                root,
                &mut out,
                &sink,
            )?;
        }
        chat.handle(events.try_recv()?);
        assert!(events.is_empty());
        assert_eq!(
            chat.messages
                .iter()
                .map(|r| r.1.as_str())
                .collect::<Vec<_>>(),
            ["旧", "完整", "新"]
        );
        assert_eq!(chat.draft, "本地草稿");
        Ok(())
    }

    #[test]
    fn repeated_cursor_is_rejected_and_legacy_read_is_bounded() -> Result<()> {
        let root = Path::new("/p");
        let (sink, events) = async_channel::bounded(2);
        let mut out = Vec::new();
        for legacy in [false, true] {
            let mut r = Reader::new("a".into(), Arc::new(AtomicBool::new(true)));
            r.verified = true;
            r.poll(&mut out)?;
            out.clear();
            if !legacy {
                let page = json!({"id":PAGE,"result":{"data":[],"nextCursor":"x"}});
                r.receive(page.clone(), root, &mut out, &sink)?;
                assert!(r.receive(page, root, &mut out, &sink).is_err());
                assert!(events.is_empty());
            } else {
                r.receive(
                    json!({"id":PAGE,"error":{"code":-32601}}),
                    root,
                    &mut out,
                    &sink,
                )?;
                let call: Value = serde_json::from_slice(&out)?;
                assert_eq!(call["params"]["includeTurns"], true);
                r.receive(json!({"id":READ,"result":{"thread":{"id":"a","turns":vec![turn("1","test");65]}}}),root,&mut out,&sink)?;
                assert!(matches!(events.try_recv()?, Event::Snapshot(events) if events.len()==65));
            }
        }
        Ok(())
    }

    #[test]
    fn transfer_requires_idle_slot_and_matching_unsubscribe_ack() -> Result<()> {
        let mut chat = Chat {
            busy: true,
            id: Some("a".into()),
            ..Default::default()
        };
        assert!(chat.begin_switch(Switch::Desktop).is_err());
        chat.busy = false;
        let (sender, requests) = sync_channel(1);
        chat.tx = Some(sender);
        assert!(chat.begin_switch(Switch::Desktop)?);
        assert!(!chat.writable() && !chat.released);
        let mut p = Protocol {
            thread: Some("a".into()),
            ..Default::default()
        };
        let mut out = vec![];
        p.send(requests.try_recv()?, &mut out)?;
        assert_eq!(
            serde_json::from_slice::<Value>(&out)?,
            json!({"id":"release","method":"thread/unsubscribe","params":{"threadId":"a"}})
        );
        let (tx, events) = async_channel::bounded(2);
        let root = Path::new("/a");
        p.receive(
            json!({"id":"other","result":{"status":"unsubscribed"}}),
            root,
            None,
            &mut out,
            &tx,
        )?;
        assert!(!p.released && events.is_empty());
        assert!(
            p.receive(
                json!({"id":"release","result":{"status":"unknown"}}),
                root,
                None,
                &mut out,
                &tx
            )
            .is_err()
        );
        assert!(!p.released && events.is_empty());
        p.receive(
            json!({"id":"release","result":{"status":"unsubscribed"}}),
            root,
            None,
            &mut out,
            &tx,
        )?;
        chat.handle(events.try_recv()?);
        assert!(chat.released && !chat.writable() && chat.tx.is_some());
        chat.handle(Event::Closed);
        assert!(chat.tx.is_none() && chat.switching == Some(Switch::Desktop));
        Ok(())
    }
}
