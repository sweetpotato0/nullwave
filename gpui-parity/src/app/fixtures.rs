//! Offline state shared by the offscreen and native-window comparison runners.
use super::*;

impl Browser {
    pub(super) fn seed_document(&mut self, name: &str) {
        let (path, source, diff) = match name.trim_end_matches("-small") {
            "desktop-files-code"
            | "desktop-files-edit"
            | "desktop-files-graph"
            | "desktop-files-history"
            | "desktop-files-compare" => {
                ("main.rs", include_str!("../../fixtures/source.txt"), false)
            }
            "desktop-files-markdown" => (
                "README.md",
                include_str!("../../fixtures/reading.md"),
                false,
            ),
            "desktop-files-diff" => ("main.rs", include_str!("../../fixtures/change.diff"), true),
            _ => return,
        };
        self.zoom = 100;
        self.loaded = true;
        self.source = if diff { Source::Changes } else { Source::Root };
        let names: &[&str] = if diff {
            &["main.rs"]
        } else {
            &["src", "main.rs", "README.md"]
        };
        self.entries = Arc::new(
            names
                .iter()
                .map(|&name| Entry {
                    path: name.into(),
                    folder: name == "src",
                    ignored: false,
                    line: None,
                    column: None,
                    hit: None,
                    excerpt: String::new(),
                    status: if diff {
                        "M +1 −1".into()
                    } else {
                        String::new()
                    },
                })
                .collect(),
        );
        let document = Document::new(path.into(), diff, source.to_owned());
        self.wrapped = Some(gpui::ListState::new(
            document.starts.len(),
            gpui::ListAlignment::Top,
            px(100.),
        ));
        self.reading_view = document.reading_state();
        self.document = Some(Arc::new(document));
        self.gitlens_view = match name {
            "desktop-files-graph" => GitLensView::Graph,
            "desktop-files-history" => GitLensView::History,
            "desktop-files-compare" => GitLensView::Compare,
            _ => return,
        };
        let patch = Arc::new(Document::new(
            PathBuf::new(),
            true,
            include_str!("../../fixtures/change.diff").into(),
        ));
        let hash = |n: usize| n.to_string().repeat(40);
        if self.gitlens_view == GitLensView::Compare {
            self.gitlens_base = hash(1);
            self.gitlens_head = "HEAD".into();
            self.lens.comparison = Some(patch);
            return;
        }
        self.gitlens_commits = Arc::new(
            [
                "合并文档改动",
                "更新工作区名称",
                "补充使用说明",
                "初始化项目",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, summary)| GitCommit {
                hash: hash(i + 1),
                parents: match i {
                    0 => format!("{} {}", hash(2), hash(3)),
                    3 => String::new(),
                    _ => hash(4),
                },
                author: "Nullwave".into(),
                timestamp: "1735000000".into(),
                summary: summary.into(),
                decorations: if i == 0 {
                    "HEAD -> main".into()
                } else {
                    String::new()
                },
            })
            .collect(),
        );
        self.lens.selected = Some(0);
        self.gitlens_document = Some(patch);
        if self.gitlens_view == GitLensView::Graph {
            self.lens.tracks = Arc::new(gitlens::topology(&self.gitlens_commits));
            self.lens.graph_width = 2;
            self.lens.files = Arc::new(vec![
                ("M".into(), "main.rs".into()),
                ("A".into(), "docs/README.md".into()),
            ]);
            self.lens.file = Some(0);
        }
    }
}

impl NullwaveApp {
    pub(super) fn seed_session_tools(&mut self, name: &str) {
        if name == "desktop-chat-rename-filled" {
            self.rename_session();
            return;
        }
        if name.starts_with("desktop-chat-menu") || name == "desktop-chat-reviews-filled" {
            let (project, id) = self.active_owner().unwrap();
            self.session_menu_at(
                session_actions::Target {
                    project,
                    entry: session_actions::EntryId::Live(id),
                },
                (121., if name.contains("-small") { 376. } else { 417. }),
            );
            self.session_menu.reviews = name.contains("-reviews");
            return;
        }
        if name.starts_with("desktop-chat-activity") || name == "desktop-chat-resources-filled" {
            let now = std::time::Instant::now();
            let mut reading = meter::Reading {
                total: 1 << 34,
                upload: Some(12700.),
                download: Some(2600000.),
                ..Default::default()
            };
            for (i, level) in [
                12., 20., 55., 72., 64., 51., 61., 53., 50., 36., 29., 22., 20., 12., 15., 41.,
                25., 56., 27.,
            ]
            .into_iter()
            .enumerate()
            {
                reading.cpu = Some(level);
                reading.trend[i] = level;
                reading.length = i + 1;
                reading.used = Some(8000000000 + i as u64 * 80000000);
                self.monitor
                    .history
                    .push_back((now - Duration::from_secs((18 - i as u64) * 3), reading));
            }
            self.telemetry = Some(reading);
            if name == "desktop-chat-resources-filled" {
                self.panel = Some(Panel::Resources);
                return;
            }
            self.side_width = if name.contains("-wide") {
                380.
            } else if name.contains("-small") {
                176.
            } else {
                244.
            };
            let p = &mut self.projects[0];
            let now = jiff::Timestamp::now().as_second() - 978307200;
            p.history = (1..=12)
                .map(|i| History {
                    id: format!("old-{i}"),
                    title: format!("第 {i} 条记录 · 核对很长的会话标题与右侧更新时间"),
                    metadata: [
                        ("updatedAt".into(), json!(now - 3600 * i)),
                        ("model".into(), json!("gpt-5.5")),
                    ]
                    .into_iter()
                    .collect(),
                })
                .collect();
            let chat = p.chat_mut().unwrap();
            chat.busy = true;
            let reply = chat.messages.pop().unwrap();
            chat.handle(chat::Event::Work(chat::Operation::parse(&json!({"id":"op","type":"commandExecution","command":"cat main.rs","commandActions":[{"type":"read","path":"main.rs"}],"status":"completed","exitCode":0}),"turn",false).unwrap()));
            chat.messages.push(reply);
            chat.messages.push((
                "Codex".into(),
                "**检查结果**\n\n- 更新 `main.rs`\n- 同步说明文件".into(),
            ));
            return;
        }
        let p = &mut self.projects[0];
        let Some(chat) = p.chat_mut() else { return };
        if name.starts_with("desktop-chat-stats") {
            chat.reported_model = Some("gpt-5.5".into());
            chat.effort = Some("high".into());
            chat.context_window = Some(128000);
            chat.tokens = 64200;
            chat.live_usage.push((
                64200,
                store::RolloutUsageSample {
                    date: 0.,
                    model: "gpt-5.5".into(),
                    total: 32000,
                    input: Some(30000),
                    cached: Some(24000),
                    written: None,
                    output: Some(2000),
                },
            ));
            self.panel = Some(Panel::SessionUsage);
        } else if name == "desktop-chat-handoff-filled" {
            self.panel = Some(Panel::Handoff);
            self.tools[0] = Some("/fixture/codex".into());
            self.prepare_handoff();
        } else if name.starts_with("desktop-chat-sources") || name == "desktop-chat-summary-filled"
        {
            self.inspector_fraction = 0.55;
            self.inspector_stacked = false;
            p.inspector
                .select_owner(p.selected.unwrap(), p.root.clone());
            p.inspector.sources = Some(Arc::new(vec![
                inspector::Reference {
                    title: "README.md".into(),
                    detail: "/Projects/Nullwave/README.md".into(),
                    target: inspector::Target::File("README.md".into(), None),
                },
                inspector::Reference {
                    title: "example.org".into(),
                    detail: "https://example.org/guide".into(),
                    target: inspector::Target::Web("https://example.org/guide".into()),
                },
            ]));
            if name == "desktop-chat-summary-filled" {
                p.inspector.changes = Some(Ok((3, 42, 8)));
                p.inspector.branch = "main".into();
                self.panel = Some(Panel::Summary);
            } else {
                p.inspector.sources_open = true;
            }
        } else if name == "desktop-overview-states-filled" {
            chat.busy = true;
            for (title, done) in [("确认文档范围", false), ("核对使用说明", true)] {
                let mut chat = Chat {
                    title: title.into(),
                    completed: done,
                    ..Default::default()
                };
                chat.messages.push(("你".into(), title.into()));
                if !done {
                    chat.questions.push_back(chat::Questions {
                        id: json!(1),
                        items: vec![],
                    });
                }
                p.slots.push(Slot::new(Kind::Chat(chat)));
            }
        }
    }
}
