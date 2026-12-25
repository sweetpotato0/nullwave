use super::*;
use crate::app::file_actions::Pending;

fn file_input(
    app: &NullwaveApp,
    field: Field,
    hint: &'static str,
    cx: &Context<NullwaveApp>,
) -> Div {
    div()
        .h(px(34.))
        .px(px(9.))
        .rounded(px(7.))
        .bg(rgb(theme_base()))
        .border_1()
        .border_color(rgb(if app.field == field {
            theme_accent()
        } else {
            theme_edge()
        }))
        .child(app.input(field, hint, cx))
}

fn icon_button(
    art: &mut Artwork,
    window: &mut Window,
    cx: &Context<NullwaveApp>,
    icon: &'static str,
    name: &'static str,
    accent: Option<u32>,
    enabled: bool,
    run: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    let tint = accent.unwrap_or_else(theme_muted);
    let button = if enabled {
        action(name, name, cx, run)
    } else {
        row()
            .id(name)
            .role(Role::Button)
            .aria_label(name)
            .justify_center()
    };
    button
        .flex_none()
        .w(px(27.))
        .h(px(26.))
        .rounded(px(7.))
        .bg(rgba((tint << 8) | if accent.is_some() { 33 } else { 18 }))
        .border_1()
        .border_color(rgba((tint << 8) | if accent.is_some() { 115 } else { 48 }))
        .child(art.element(
            Art::Symbol(icon, 11, accent.unwrap_or_else(theme_text)),
            17.,
            17.,
            window,
        ))
}

fn small_tool(
    art: &mut Artwork,
    window: &mut Window,
    cx: &Context<NullwaveApp>,
    icon: &'static str,
    name: &'static str,
    on: bool,
    run: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    action(name, name, cx, run)
        .w(px(20.))
        .h(px(23.))
        .child(art.element(
            Art::Symbol(icon, 11, if on { theme_accent() } else { theme_muted() }),
            16.,
            16.,
            window,
        ))
}

pub(super) fn file_icon(path: &std::path::Path) -> Art {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let [purple, blue, green, yellow, pink] = theme_palette().swatches;
    let (glyph, color) = match name.as_str() {
        "readme" | "readme.md" | "readme.markdown" | "readme.txt" => ("info", blue),
        "license" | "license.md" | "license.txt" | "licence" | "copying" => ("license", yellow),
        "changelog" | "changelog.md" | "history.md" => ("clock", blue),
        "cargo.toml" => ("rust", 0xf1a57c),
        "go.mod" | "go.sum" | "go.work" => ("go2", 0x60d7ef),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig" | ".gitkeep" => {
            ("git", 0xff8657)
        }
        "package.json" | "package-lock.json" | ".npmrc" | ".npmignore" => ("npm", 0xff737e),
        "tsconfig.json" | "jsconfig.json" => ("tsconfig", 0x61b4ff),
        "pyproject.toml" | "requirements.txt" | "pipfile" => ("python", 0x61b4ff),
        "makefile" | "gnumakefile" | "cmakelists.txt" => ("makefile", yellow),
        "dockerfile" | "containerfile" | "docker-compose.yml" | ".dockerignore" => {
            ("docker", 0x61b4ff)
        }
        _ => match name
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .unwrap_or_default()
        {
            "rs" => ("rust", 0xf1a57c),
            "swift" => ("swift", 0xff8657),
            "java" => ("java", 0xff8657),
            "kt" | "kts" => ("kotlin", purple),
            "c" | "h" => ("c", blue),
            "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => ("cpp", blue),
            "cs" => ("c-sharp", purple),
            "m" | "mm" => ("apple", theme_text()),
            "py" | "pyi" | "pyw" => ("python", 0x61b4ff),
            "rb" | "rake" => ("ruby", 0xff737e),
            "php" => ("php", purple),
            "go" => ("go2", 0x60d7ef),
            "js" | "mjs" | "cjs" => ("javascript", 0xf7df55),
            "ts" | "mts" | "cts" => ("typescript", 0x61b4ff),
            "tsx" | "jsx" => ("react", 0x60d7ef),
            "vue" => ("vue", 0x51d6a1),
            "svelte" => ("svelte", 0xff8657),
            "css" | "less" => ("css", 0x61b4ff),
            "scss" | "sass" => ("sass", pink),
            "html" | "htm" | "xhtml" => ("html", 0xff8657),
            "xml" | "plist" => ("xml", blue),
            "svg" | "svgz" => ("svg", yellow),
            "png" | "jpg" | "jpeg" | "gif" | "ico" | "webp" | "tiff" | "bmp" => ("image", purple),
            "pdf" => ("pdf", 0xff737e),
            "md" | "mdown" | "markdown" | "mdx" => ("markdown", blue),
            "cfg" | "toml" | "ini" | "env" => ("config", theme_text()),
            "json" | "jsonl" | "jsonc" => ("json", yellow),
            "yaml" | "yml" => ("yml", blue),
            "sh" | "zsh" | "bash" | "fish" | "command" => ("shell", green),
            "sql" | "db" | "sqlite" => ("db", pink),
            "csv" => ("csv", green),
            "lock" => ("lock", yellow),
            "tar" | "gz" | "zip" => ("zip", yellow),
            "diff" | "patch" => return Art::Symbol("plus.forwardslash.minus", 12, yellow),
            _ => return Art::Symbol("doc.text", 12, theme_muted()),
        },
    };
    Art::FileGlyph(glyph, color)
}

impl NullwaveApp {
    pub(in crate::app) fn open_entry(
        &mut self,
        index: usize,
        reference: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        let Some(row) = b.entries.get(index) else {
            return;
        };
        let path = row.path.clone();
        let line = row.line;
        let column = row.column;
        let query = matches!(b.source, Source::Content(_)).then(|| b.query.clone());
        b.cursor = Some(index);
        if row.folder {
            if !b.tree.expanded.remove(&path) {
                b.tree.expanded.insert(path.clone());
            }
            b.reveal = Some(path);
            self.focus(Field::None);
            self.list(Source::Root, cx);
        } else if reference {
            if !self.request_file_action(Pending::Reference(path.clone()), window, cx) {
                self.reference_file(path, cx);
            }
        } else {
            if b.quick_open {
                b.quick_open = false;
                b.query.clear();
                self.list(Source::Root, cx);
            }
            self.focus(Field::None);
            if !self.request_file_action(
                Pending::Preview(path.clone(), line, column, query.clone()),
                window,
                cx,
            ) {
                self.preview(path, line, column, query, cx);
            }
        }
    }
    pub(in crate::app) fn reference_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(parent) = &self.file_owner {
            let Some(root) = self.project().map(|p| p.root.clone()) else {
                return;
            };
            let delivered = parent.update(cx, |app, cx| {
                let Some(index) = app.projects.iter().position(|p| p.root == root) else {
                    return false;
                };
                app.select(index, cx);
                app.reference_file(path, cx);
                let _ = app.main_window.update(cx, |_, w, _| w.activate_window());
                cx.notify();
                true
            });
            if !delivered.unwrap_or(false) {
                self.notice = "主窗口中未打开此项目".into();
            }
            return;
        }
        let token = match composer::reference(&path) {
            Ok(t) => t,
            Err(e) => {
                self.notice = e.to_string();
                return;
            }
        };
        if self.project().is_some_and(|p| p.selected.is_none()) {
            self.act(Action::NewChat, cx);
        }
        let Some(p) = self.project_mut() else { return };
        let Some(id) = p.selected else { return };
        if let Some(Kind::Cli(tool, _)) = p.slot(id).map(|s| &s.kind) {
            let text = if TOOLS[*tool].0 == "shell" {
                format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
            } else {
                token
            };
            let Some(t) = self.terminal_mut(id) else {
                self.notice = "终端尚未就绪".into();
                return;
            };
            if let Err(e) = t.write(format!(" {text} ").into_bytes(), true) {
                self.notice = e.to_string();
                return;
            }
            self.activate(id, cx);
        } else if let Some(c) = p.chat_mut() {
            let gap = if c.draft.is_empty() || c.draft.ends_with(char::is_whitespace) {
                ""
            } else {
                " "
            };
            let text = format!("{gap}{token} ");
            if c.draft.len() + text.len() > 65536 {
                self.notice = "草稿超过 64 KiB".into();
                return;
            }
            c.draft.push_str(&text);
            p.files = false;
            p.browser.cancel();
            self.focus(Field::Composer);
            self.selection = usize::MAX..usize::MAX;
        }
    }

    fn tree(&mut self, width: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let p = &self.projects[self.current.unwrap()];
        let b = &p.browser;
        let changes = b.source == Source::Changes;
        let search = self.input(
            Field::Find,
            if b.contents {
                "搜索文件内容"
            } else {
                "搜索文件名"
            },
            cx,
        );
        let art = &mut self.art;
        let mut bar = row()
            .flex_none()
            .h(px(42.))
            .px(px(6.))
            .gap(px(if width < 209. { 2. } else { 6. }))
            .rounded(px(10.))
            .bg(rgb(blend(
                theme_panel(),
                if theme_palette().light {
                    theme_text()
                } else {
                    0xffffff
                },
                0.019,
            )))
            .border_1()
            .border_color(rgba((theme_muted() << 8) | 59));
        for (is_git, symbol, name) in [
            (false, "folder", "项目文件"),
            (true, "arrow.triangle.branch", "Git 改动"),
        ] {
            let active = changes == is_git;
            let tint = if active {
                theme_accent()
            } else {
                theme_muted()
            };
            bar = bar.child(
                action(name, name, cx, move |app, w, cx| {
                    let target = if is_git {
                        Source::Changes
                    } else {
                        Source::Root
                    };
                    let action = Pending::List(target);
                    if !(app
                        .project()
                        .is_some_and(|p| (p.browser.source == Source::Changes) != is_git)
                        && app.request_file_action(action.clone(), w, cx))
                    {
                        app.perform_pending(action, w, cx);
                    }
                })
                .w(px(if !is_git && width >= 210. { 38. } else { 29. }))
                .h(px(26.))
                .rounded(px(7.))
                .bg(rgba((tint << 8) | if active { 38 } else { 9 }))
                .border_1()
                .border_color(rgba((tint << 8) | if active { 140 } else { 31 }))
                .child(art.element(
                    Art::Symbol(
                        symbol,
                        12,
                        if active { theme_text() } else { theme_muted() },
                    ),
                    15.,
                    16.,
                    window,
                ))
                .aria_selected(active),
            );
        }
        if !self.files_only {
            bar = bar.child(small_tool(
                art,
                window,
                cx,
                "macwindow",
                "在独立窗口打开文件浏览",
                false,
                |app, _, cx| app.open_file_window(cx),
            ));
        }
        bar = bar
            .child(div().flex_1())
            .child(small_tool(
                art,
                window,
                cx,
                "magnifyingglass",
                "搜索文件或内容",
                false,
                |app, _, cx| {
                    if let Some(p) = app.project_mut() {
                        p.browser.contents = false;
                        p.browser.collapsed = false;
                    }
                    app.focus(Field::Find);
                    app.search(cx)
                },
            ))
            .child(
                row()
                    .gap(px(2.))
                    .child(small_tool(
                        art,
                        window,
                        cx,
                        if b.tree.hidden { "eye.fill" } else { "eye" },
                        if b.tree.hidden {
                            "隐藏点文件"
                        } else {
                            "显示点文件"
                        },
                        b.tree.hidden,
                        |a, _, cx| {
                            if let Some(p) = a.project_mut() {
                                p.browser.tree.hidden = !p.browser.tree.hidden;
                                if p.browser.source == Source::Root {
                                    a.list(Source::Root, cx);
                                }
                            }
                        },
                    ))
                    .child(small_tool(
                        art,
                        window,
                        cx,
                        if b.tree.ignored {
                            "eye.slash.fill"
                        } else {
                            "eye.slash"
                        },
                        if b.tree.ignored {
                            "隐藏 Git 忽略项"
                        } else {
                            "显示 Git 忽略项"
                        },
                        b.tree.ignored,
                        |a, _, cx| {
                            if let Some(p) = a.project_mut() {
                                p.browser.tree.ignored = !p.browser.tree.ignored;
                                if p.browser.source == Source::Root {
                                    a.list(Source::Root, cx);
                                }
                            }
                        },
                    ))
                    .child(small_tool(
                        art,
                        window,
                        cx,
                        "arrow.clockwise",
                        "刷新文件和改动",
                        false,
                        |app, _, cx| {
                            let Some(index) = app.current else { return };
                            let b = &mut app.projects[index].browser;
                            b.tree.invalidate();
                            let reload = b
                                .document
                                .as_ref()
                                .filter(|_| !b.editing() && b.source != Source::Changes)
                                .map(|d| (d.path.clone(), b.line));
                            let source = b.source.clone();
                            app.branch(index, cx);
                            app.list(source, cx);
                            if let Some((path, line)) = reload {
                                app.preview(path, line, None, None, cx);
                            }
                        },
                    )),
            );
        let mut tree = col()
            .h_full()
            .flex_none()
            .w(px(width))
            .rounded(px(12.))
            .overflow_hidden()
            .px(px(7.))
            .pt(px(7.))
            .gap(px(6.))
            .bg(rgb(theme_panel()))
            .child(bar);
        let mut area = col()
            .flex_1()
            .p(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgba((theme_muted() << 8) | 46))
            .overflow_hidden();
        let title = if changes {
            "Git 改动"
        } else {
            "项目目录"
        };
        let header = action("file-root", title, cx, |a, _, _| {
            if let Some(p) = a.project_mut() {
                p.browser.collapsed = !p.browser.collapsed;
            }
        })
        .w_full()
        .justify_start()
        .flex_none()
        .h(px(28.))
        .px(px(5.))
        .gap(px(7.))
        .child(art.element(
            Art::Symbol(
                if b.collapsed {
                    "chevron.right"
                } else {
                    "chevron.down"
                },
                8,
                theme_muted(),
            ),
            9.,
            12.,
            window,
        ))
        .child(art.element(
            Art::Symbol(
                if changes {
                    "arrow.triangle.branch"
                } else {
                    "folder"
                },
                13,
                if changes {
                    AMBER
                } else {
                    theme_palette().swatches[2]
                },
            ),
            16.,
            17.,
            window,
        ))
        .child(
            label(title, 11., theme_text())
                .font_weight(Weight::SEMIBOLD)
                .flex_none(),
        )
        .child(div().flex_1())
        .when(!p.branch.is_empty(), |d| {
            d.child(
                label(p.branch.clone(), 9., theme_muted())
                    .font_family(MONO)
                    .px(px(5.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(rgba((theme_muted() << 8) | 23)),
            )
        })
        .child(
            label(
                if changes {
                    b.entries.len().to_string()
                } else {
                    p.name.clone()
                },
                9.,
                theme_muted(),
            )
            .font_family(MONO),
        );
        area = area.child(header);
        if !changes && !b.quick_open {
            let mut picker = row()
                .h(px(20.))
                .rounded(px(5.))
                .flex_none()
                .bg(theme_highlight(21))
                .p(px(1.));
            for (contents, text) in [(false, "文件"), (true, "内容")] {
                picker = picker.child(
                    action(
                        ("file-mode", contents as usize),
                        text,
                        cx,
                        move |app, _, cx| {
                            if let Some(p) = app.project_mut() {
                                p.browser.contents = contents;
                                p.browser.collapsed = false;
                            }
                            app.focus(Field::Find);
                            app.search(cx);
                        },
                    )
                    .w(px(if width < 196. { 28. } else { 41. }))
                    .h(px(18.))
                    .rounded(px(4.))
                    .when(contents == b.contents, |d| d.bg(theme_highlight(38)))
                    .child(label(text, 10., theme_text())),
                );
            }
            area = area.child(
                row()
                    .w_full()
                    .flex_none()
                    .h(px(30.))
                    .gap(px(5.))
                    .px(px(4.))
                    .text_size(px(11.))
                    .child(art.element(
                        Art::Symbol("magnifyingglass", 10, theme_muted()),
                        12.,
                        14.,
                        window,
                    ))
                    .child(search)
                    .when(!b.query.is_empty(), |d| {
                        d.child(
                            action("file-search-clear", "清空搜索", cx, |a, _, cx| {
                                if let Some(p) = a.project_mut() {
                                    p.browser.query.clear();
                                }
                                a.focus(Field::Find);
                                a.search(cx)
                            })
                            .child(label("×", 12., theme_muted())),
                        )
                    })
                    .child(picker),
            );
        }
        if b.quick_open || b.collapsed {
            return tree.child(area);
        }
        if !b.problem.is_empty() {
            area = area.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(AMBER))
                    .child(b.problem.clone()),
            );
        } else if b.entries.is_empty() {
            area = area.child(
                label(
                    if b.loading {
                        "正在读取…"
                    } else if changes {
                        "工作区干净"
                    } else if !b.query.is_empty() {
                        "没有匹配结果"
                    } else {
                        "目录为空"
                    },
                    11.,
                    theme_muted(),
                )
                .p(px(12.)),
            );
        } else {
            if b.contents && !b.query.is_empty() {
                let files = b
                    .entries
                    .iter()
                    .map(|e| &e.path)
                    .collect::<std::collections::HashSet<_>>()
                    .len();
                area = area.child(
                    label(
                        format!("{files} 个文件，{} 处匹配（最多 200 行）", b.entries.len()),
                        10.,
                        theme_muted(),
                    )
                    .py(px(5.)),
                );
            }
            area = area.child(self.file_rows(false, cx));
        }
        tree = tree.child(area);
        tree
    }

    fn file_rows(&self, quick: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = self.project().unwrap().instance;
        let b = &self.project().unwrap().browser;
        let entries = b.entries.clone();
        let path = b.document.as_ref().map(|d| d.path.clone());
        let nested = b.source != Source::Root;
        let changes = b.source == Source::Changes;
        let content_search = !quick && matches!(b.source, Source::Content(_));
        let cursor = b.cursor;
        let expanded = b.tree.expanded.clone();
        let entity = cx.weak_entity();
        let scale = self.scale as f32 / 100.;
        let font = self.font_size * 0.78 * scale;
        let height = (27. * scale).max(self.typography.line(font) + 9. * scale);
        let family = self.typography.family();
        uniform_list(
            if quick { "quick-results" } else { "file-list" },
            entries.len(),
            move |range, window, cx| {
                range
                    .map(|i| {
                        let entry = &entries[i];
                        let group_start = content_search
                            && (i == 0
                                || entries
                                    .get(i - 1)
                                    .is_none_or(|previous| previous.path != entry.path));
                        let selected = cursor == Some(i)
                            || (!quick
                                && Some(&entry.path) == path.as_ref()
                                && entry.line.is_none());
                        let name = if nested && !quick {
                            entry.path.as_os_str()
                        } else {
                            entry.path.file_name().unwrap_or_default()
                        }
                        .to_string_lossy()
                        .into_owned();
                        let context_path = entry.path.clone();
                        let folder = entry.folder;
                        let line = entry.line;
                        let depth = if nested {
                            0
                        } else {
                            entry.path.components().count().saturating_sub(1)
                        };
                        let click = entity.clone();
                        let insert = entity.clone();
                        let context_menu_owner = entity.clone();
                        let icon = if entry.folder {
                            Art::Symbol("folder", 12, theme_palette().swatches[1])
                        } else {
                            file_icon(&entry.path)
                        };
                        let glyph = entity
                            .update(cx, |app, _| app.art.element(icon, 15., 15., window))
                            .ok();
                        row()
                            .id(("file", i))
                            .w_full()
                            .group("file-row")
                            .aria_selected(selected)
                            .h(px(if quick {
                                32.
                            } else if content_search {
                                48.
                            } else if entry.line.is_some() {
                                42.
                            } else {
                                height
                            }))
                            .gap(px(5.))
                            .pl(px(5. + (depth.min(12) as f32) * 11.))
                            .pr(px(5.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .role(Role::Button)
                            .aria_label(name.clone())
                            .when(selected && !changes, |d| {
                                d.bg(rgba((theme_accent() << 8) | 30))
                                    .border_1()
                                    .border_color(rgba((theme_accent() << 8) | 88))
                            })
                            .when(selected && changes, |d| d.bg(rgb(theme_raised())))
                            .hover(|d| d.bg(rgb(theme_edge())))
                            .on_click(move |_, window, cx| {
                                let _ = click.update(cx, |app, cx| {
                                    window.focus(&app.focus, cx);
                                    app.open_entry(i, false, window, cx);
                                    cx.notify()
                                });
                            })
                            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                let _ = context_menu_owner.update(cx, |app, cx| {
                                    app.project_menu_at(
                                        owner,
                                        file_actions::MenuTarget::Entry {
                                            path: context_path.clone(),
                                            folder,
                                            line,
                                        },
                                        event,
                                        cx,
                                    );
                                });
                            })
                            .when(!nested, |d| {
                                d.child(
                                    label(
                                        if !entry.folder {
                                            ""
                                        } else if expanded.contains(&entry.path) {
                                            "⌄"
                                        } else {
                                            "›"
                                        },
                                        10.,
                                        theme_muted(),
                                    )
                                    .w(px(8.))
                                    .flex_none(),
                                )
                            })
                            .when(changes, |d| {
                                d.child(
                                    label(
                                        entry
                                            .status
                                            .split_whitespace()
                                            .next()
                                            .unwrap_or_default()
                                            .to_string(),
                                        11.,
                                        AMBER,
                                    )
                                    .font_family(MONO)
                                    .w(px(16.))
                                    .text_center(),
                                )
                            })
                            .children(glyph)
                            .child(if let Some(line) = entry.line {
                                col()
                                    .flex_1()
                                    .gap(px(3.))
                                    .child(label(
                                        if content_search {
                                            if group_start {
                                                entry.path.display().to_string()
                                            } else {
                                                format!("L{line}")
                                            }
                                        } else {
                                            format!(
                                                "{name}:{line}{}",
                                                entry
                                                    .column
                                                    .map_or(String::new(), |column| format!(
                                                        ":{column}"
                                                    ))
                                            )
                                        },
                                        11.,
                                        if content_search && group_start {
                                            theme_text()
                                        } else {
                                            theme_muted()
                                        },
                                    ))
                                    .child(if content_search {
                                        reading::source_line(
                                            &entry.excerpt,
                                            0,
                                            "    ",
                                            &[],
                                            entry.hit.as_ref(),
                                        )
                                        .into_any_element()
                                    } else {
                                        label(entry.excerpt.clone(), 10., theme_muted())
                                            .into_any_element()
                                    })
                            } else {
                                label(
                                    name,
                                    if nested && !changes { 12. } else { font },
                                    if entry.ignored {
                                        theme_muted()
                                    } else {
                                        theme_text()
                                    },
                                )
                                .font_family(family.clone())
                                .flex_1()
                            })
                            .when(quick, |d| {
                                d.child(label(
                                    entry
                                        .path
                                        .parent()
                                        .unwrap_or(std::path::Path::new(""))
                                        .display()
                                        .to_string(),
                                    11.,
                                    theme_muted(),
                                ))
                            })
                            .when(changes, |d| {
                                d.children(entry.status.split_whitespace().skip(1).map(|token| {
                                    label(
                                        token.to_owned(),
                                        10.,
                                        if token.starts_with('+') {
                                            theme_palette().swatches[2]
                                        } else {
                                            theme_palette().swatches[4]
                                        },
                                    )
                                    .font_family(MONO)
                                }))
                            })
                            .when(!changes && !quick && !entry.folder, |d| {
                                d.child(
                                    div()
                                        .id(("mention", i))
                                        .role(Role::Button)
                                        .aria_label("引用文件")
                                        .opacity(0.)
                                        .group_hover("file-row", |s| s.opacity(1.))
                                        .text_color(rgb(theme_muted()))
                                        .hover(|d| d.text_color(rgb(theme_accent())))
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            let _ = insert.update(cx, |app, cx| {
                                                w.focus(&app.focus, cx);
                                                app.open_entry(i, true, w, cx);
                                                cx.notify();
                                            });
                                        })
                                        .child("@"),
                                )
                            })
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&b.tree_scroll)
        .flex_1()
        .w_full()
    }
    fn editing_controls(&mut self, width: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let p = &self.projects[self.current.unwrap()];
        let b = &p.browser;
        let doc = b.shown();
        let art = &mut self.art;
        let mut controls = row()
            .flex_none()
            .gap(px(if width >= 790. { 7. } else { 5. }));
        let lens = store::flag("nullwave.plugin.gitLens.enabled", false);
        let image = doc.is_some_and(|d| d.image.is_some()) && b.editor.is_none();
        let changing = b.source == Source::Changes;
        let editable =
            doc.is_some_and(|d| !d.diff && !d.is_library() && (!image || !d.text.is_empty()));
        if !image || editable {
            if b.editing() {
                controls = controls
                    .child(icon_button(
                        art,
                        window,
                        cx,
                        "checkmark",
                        if b.saving { "保存中" } else { "保存" },
                        Some(0x4ade80),
                        !b.saving,
                        |a, w, cx| a.save(w, cx),
                    ))
                    .child(icon_button(
                        art,
                        window,
                        cx,
                        "arrow.uturn.backward",
                        "退出编辑",
                        None,
                        !b.saving,
                        |a, w, cx| a.exit_editor(w, cx),
                    ));
            } else {
                controls = controls.child(icon_button(
                    art,
                    window,
                    cx,
                    "pencil",
                    "编辑文件",
                    None,
                    editable,
                    |a, w, cx| a.edit_document(w, cx),
                ));
            }
            controls = controls.child(icon_button(
                art,
                window,
                cx,
                "wand.and.stars",
                "格式化文件",
                Some(0x4ade80),
                editable && !b.saving,
                |a, w, cx| a.format_document(w, cx),
            ));
        }
        if doc.is_some_and(|document| {
            !document.diff && lsp::Language::for_path(&document.path).is_some()
        }) {
            controls = controls.child(icon_button(
                art,
                window,
                cx,
                "arrow.turn.down.right",
                "转到定义 · F12",
                Some(theme_accent()),
                true,
                |app, window, cx| app.go_to_definition(window, cx),
            ));
        }
        if image {
            controls = controls.child(icon_button(
                art,
                window,
                cx,
                "eye",
                "快速预览",
                None,
                true,
                |app, window, cx| {
                    if let Some(img) = app
                        .project()
                        .and_then(|p| p.browser.document.as_ref()?.image.clone())
                    {
                        let bounds = Bounds::centered(None, size(px(800.), px(600.)), cx);
                        let owner = window.window_handle();
                        let task = cx.open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds)),
                                ..Default::default()
                            },
                            move |w, cx| {
                                cx.new(|cx| {
                                    let focus = cx.focus_handle();
                                    w.focus(&focus, cx);
                                    ImagePreview { img, focus }
                                })
                            },
                        );
                        cx.spawn(async move |app, cx| {
                            if let Err(e) = task.await {
                                let _ = app.update(cx, |app, cx| {
                                    if app.main_window == owner {
                                        app.notice = e.to_string();
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .detach();
                    }
                },
            ));
        } else {
            let mut zoom = row()
                .flex_none()
                .p(px(1.))
                .rounded(px(7.))
                .border_1()
                .border_color(rgba((theme_muted() << 8) | 54))
                .bg(rgba((theme_muted() << 8) | 17));
            for (name, icon, delta) in [
                ("缩小字号", "minus", -10),
                ("恢复 100%", "textformat.size", 0),
                ("放大字号", "plus", 10),
            ] {
                zoom = zoom.child(
                    action(
                        name,
                        format!("{name}（当前 {}%）", b.zoom),
                        cx,
                        move |app, _, _| app.document_zoom(delta),
                    )
                    .w(px(25.))
                    .h(px(25.))
                    .child(if icon == "textformat.size" {
                        label("AA", 8., theme_text())
                            .w(px(17.))
                            .h(px(15.))
                            .items_center()
                            .justify_center()
                    } else {
                        div().child(art.element(
                            Art::Symbol(icon, 10, theme_text()),
                            17.,
                            15.,
                            window,
                        ))
                    }),
                );
            }
            controls = controls.child(zoom).child(icon_button(
                art,
                window,
                cx,
                if b.copied { "checkmark" } else { "doc.on.doc" },
                if b.copied { "已复制" } else { "复制" },
                None,
                doc.is_some(),
                |a, _, cx| a.copy_document(cx),
            ));
        }
        if lens {
            for (key, icon, name, action, show) in [
                (
                    "history",
                    "clock.arrow.circlepath",
                    "提交历史",
                    Action::GitLensHistory,
                    doc.is_some_and(|d| !d.is_library()) && !changing && !b.editing(),
                ),
                (
                    "graph",
                    "point.3.connected.trianglepath.dotted",
                    "提交图",
                    Action::GitLensGraph,
                    true,
                ),
            ] {
                if show && store::flag(&format!("nullwave.plugin.gitLens.{key}"), true) {
                    controls = controls.child(icon_button(
                        art,
                        window,
                        cx,
                        icon,
                        name,
                        None,
                        true,
                        move |a, _, cx| a.act(action, cx),
                    ));
                }
            }
        }
        controls.child(icon_button(
            art,
            window,
            cx,
            "at",
            "引用当前文件",
            Some(theme_accent()),
            doc.is_some_and(|d| !d.is_library()),
            |a, w, cx| {
                if let Some(d) = a.project().and_then(|p| p.browser.document.clone()) {
                    if !a.request_file_action(Pending::Reference(d.path.clone()), w, cx) {
                        a.reference_file(d.path.clone(), cx);
                    }
                }
            },
        ))
    }

    fn file_header(&mut self, width: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let single = width >= 790.;
        let controls = self.editing_controls(width, window, cx);
        let p = &self.projects[self.current.unwrap()];
        let b = &p.browser;
        let d = b.shown();
        let icon = d.map_or_else(
            || {
                if b.source == Source::Changes {
                    Art::Symbol("plus.forwardslash.minus", 12, theme_palette().swatches[3])
                } else {
                    Art::Symbol("doc.text", 12, theme_muted())
                }
            },
            |d| file_icon(&d.path),
        );
        let title = d.map_or_else(|| p.name.clone(), |d| d.path.display().to_string());
        let art = &mut self.art;
        let mut bar = row()
            .flex_none()
            .h(px(if single { 47. } else { 35. }))
            .px(px(10.))
            .gap(px(7.))
            .child(art.element(icon, 15., 15., window))
            .when(d.is_some_and(|d| d.is_library()), |bar| {
                bar.child(label("库源码 · 只读", 11., theme_accent()).flex_none())
            })
            .child(
                label(title, 12., theme_text())
                    .min_w_0()
                    .line_clamp(1)
                    .font_family(MONO)
                    .font_weight(Weight::SEMIBOLD)
                    .flex_1(),
            );
        if let Some(summary) = d.and_then(|d| d.diff_label.as_ref()) {
            bar = bar.child(
                label(summary.clone(), 10., theme_muted())
                    .font_weight(Weight::MEDIUM)
                    .font_family(MONO)
                    .px(px(7.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(rgba((theme_muted() << 8) | 23)),
            );
        }
        let mut header = col().flex_none();
        let mut extra = None;
        if single {
            bar = bar.child(controls);
        } else {
            extra = Some(
                row()
                    .id("file-controls")
                    .w_full()
                    .flex_none()
                    .h(px(36.))
                    .pb(px(7.))
                    .px(px(9.))
                    .overflow_x_scroll()
                    .child(div().flex_1())
                    .child(controls),
            );
        }
        bar = bar
            .child(small_tool(
                art,
                window,
                cx,
                "ellipsis.circle",
                "预览选项",
                true,
                |a, w, cx| a.preview_menu(w, cx),
            ))
            .child(small_tool(
                art,
                window,
                cx,
                "scope",
                "定位当前文件",
                false,
                |a, _, cx| a.locate_file(cx),
            ))
            .child(small_tool(
                art,
                window,
                cx,
                "xmark",
                "关闭文件窗口",
                false,
                |a, w, cx| a.close_files(w, cx),
            ));
        header = header
            .pt(px(4.))
            .child(bar)
            .children(extra)
            .child(div().h(px(1.)).mx(px(8.)).bg(rgb(theme_edge())));
        if b.find.visible {
            let f = &b.find;
            let mut search = row()
                .flex_none()
                .h(px(37.))
                .gap(px(4.))
                .px(px(8.))
                .rounded(px(9.))
                .bg(rgb(theme_panel()))
                .text_size(px(12.))
                .child(self.input(Field::DocumentFind, "查找", cx));
            for (i, (text, active)) in [("Aa", f.case_sensitive), ("ab", f.whole), (".*", f.regex)]
                .into_iter()
                .enumerate()
            {
                search = search.child(
                    action(
                        ("document-find", i),
                        ["区分大小写", "全词匹配", "正则表达式"][i],
                        cx,
                        move |a, _, cx| {
                            if let Some(p) = a.project_mut() {
                                let f = &mut p.browser.find;
                                match i {
                                    0 => f.case_sensitive = !f.case_sensitive,
                                    1 => f.whole = !f.whole,
                                    _ => f.regex = !f.regex,
                                }
                                a.focus(Field::DocumentFind);
                                a.find_matches(cx);
                            }
                        },
                    )
                    .size(px(23.))
                    .when(active, |d| d.bg(rgba((theme_accent() << 8) | 42)))
                    .child(text),
                );
            }
            search = search.child(
                label(
                    format!(
                        "{}/{}",
                        if f.hits.is_empty() { 0 } else { f.index + 1 },
                        f.hits.len()
                    ),
                    10.,
                    theme_muted(),
                )
                .font_family(MONO),
            );
            for (name, text, delta) in [
                ("上一个", "⌃", -1),
                ("下一个", "⌄", 1),
                ("关闭查找", "×", 0),
            ] {
                search = search.child(
                    action(name, name, cx, move |a, _, cx| {
                        if delta != 0 {
                            a.step_find(delta, cx)
                        } else if let Some(p) = a.project_mut() {
                            p.browser.find = Default::default();
                            a.focus(Field::None);
                        }
                    })
                    .size(px(20.))
                    .child(text),
                );
            }
            header = header
                .child(search)
                .when(f.invalid, |d| d.child(label("正则表达式无效", 11., AMBER)));
        }
        header
    }

    fn update_source_caret(&mut self, window: &Window, cx: &mut Context<Self>) {
        let active = window.is_visible()
            && window.is_window_active()
            && self.panel.is_none()
            && self.field == Field::None;
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        if !active
            || b.line.is_none()
            || b.editor.is_some()
            || b.reference_peek.is_some()
            || b.quick_open
            || b.gitlens_view != GitLensView::None
            || b.document
                .as_ref()
                .is_none_or(|d| d.image.is_some() || (d.reading.is_some() && !b.markdown_source))
        {
            b.reset_caret();
            return;
        }
        if b.caret_timer.is_none() {
            let instance = p.instance;
            b.caret_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    let Some(p) = app.projects.iter_mut().find(|p| p.instance == instance) else {
                        return;
                    };
                    p.browser.caret_timer = None;
                    if p.files && p.browser.editor.is_none() {
                        p.browser.caret_hidden = !p.browser.caret_hidden;
                        cx.notify();
                    }
                });
            }));
        }
    }

    pub(super) fn browser(
        &mut self,
        l: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let b = &self.project().unwrap().browser;
        if b.editor.is_none()
            && b.preview_source()
            && raw_window_handle::HasWindowHandle::window_handle(window).is_ok()
        {
            self.mount_editor(false, window, cx);
        }
        self.update_source_caret(window, cx);
        let browser = row()
            .size_full()
            .relative()
            .child(self.tree(l.tree, window, cx))
            .child(divider(Drag::Tree, cx));
        let header = self.file_header(l.width - l.tree - 8., window, cx);
        let b = &self.project().unwrap().browser;
        let mut body = col()
            .flex_1()
            .h_full()
            .min_w_0()
            .rounded(px(12.))
            .bg(rgb(theme_base()))
            .overflow_hidden()
            .child(header);
        if let Some(editor) = &b.editor
            && self.panel.is_none()
            && !b.quick_open
            && b.reference_peek.is_none()
            && b.gitlens_view == GitLensView::None
        {
            editor.update_blame(b.blame.as_ref());
            body = body.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(14.))
                    .child(editor.view.clone()),
            );
        } else if let Some(doc) = b.document.clone() {
            let hit = b
                .find
                .hits
                .get(b.find.index)
                .filter(|_| b.find.visible && b.gitlens_view == GitLensView::None)
                .cloned();
            if let Some(image) = &doc.image {
                body = body.child(
                    div().flex_1().min_h_0().p(px(12.)).child(
                        gpui::img(image.clone())
                            .size_full()
                            .object_fit(gpui::ObjectFit::Contain),
                    ),
                );
            } else if let Some(data) = doc.reading.clone().filter(|_| !b.markdown_source)
                && let Some(state) = &b.reading_view
            {
                let reader = reading::Reader {
                    selection: None,
                    data,
                    app: cx.weak_entity(),
                    style: self.typography.clone(),
                    size: self.font_size * b.zoom as f32 / 100.,
                    wrap: self.word_wrap,
                    file: true,
                    inspector: false,
                    hit,
                };
                body = body.child(
                    gpui::list(
                        state.clone(),
                        cx.processor(move |app, i, _, cx| {
                            reader.row(i, app, cx).into_any_element()
                        }),
                    )
                    .flex_1()
                    .w_full(),
                );
            } else {
                let selected = b.line;
                let selected_column = b.column;
                let reveal_column = b.reveal_column.clone();
                let caret_visible = !b.caret_hidden;
                let size = self.font_size * b.zoom as f32 / 100.;
                let line_height = self.typography.line(size);
                let family = self.typography.family();
                let weight = self.typography.font_weight();
                let word_wrap = self.word_wrap;
                let gutter =
                    (((doc.starts.len().to_string().len() + 2) as f32) * size * 0.62).max(36.);
                let diff = doc.diff;
                body = body.child(div().h(px(9.)).flex_none());
                let indent = " ".repeat(self.tab_size);
                let entity = cx.entity();
                let n = doc.starts.len();
                let wrapped = &b.wrapped;
                let blame = b.blame.clone().filter(|_| !diff && b.editor.is_none());
                let display = move |i: usize| {
                    let text = doc.line(i);
                    let ink = if doc.diff {
                        let colors = theme_palette().swatches;
                        if ["--- ", "+++ ", "@@"].iter().any(|p| text.starts_with(p)) {
                            colors[0]
                        } else if text.starts_with('+') {
                            colors[2]
                        } else if text.starts_with('-') {
                            colors[4]
                        } else {
                            theme_text()
                        }
                    } else {
                        theme_text()
                    };
                    let column = (selected == Some(i + 1)).then_some(selected_column.unwrap_or(1));
                    let (line, caret) = reading::source_line_with_cursor(
                        text,
                        doc.starts[i],
                        &indent,
                        &doc.syntax,
                        hit.as_ref(),
                        column,
                    );
                    let layout = line.layout().clone();
                    let caret_layout = layout.clone();
                    let scroll = reveal_column
                        .clone()
                        .filter(|_| !word_wrap && column.is_some());
                    let select = entity.clone();
                    let source = doc.clone();
                    let navigation_indent = indent.clone();
                    let navigation_hit = hit.clone();
                    row()
                        .id(("document-line", i))
                        .cursor_text()
                        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                            let command = event.modifiers.platform;
                            let index = if command {
                                layout.index_for_position(event.position)
                            } else if let Some(line) = layout.line_layout_for_index(0) {
                                line.closest_index_for_position(
                                    event.position - layout.bounds().origin,
                                    layout.line_height(),
                                )
                            } else {
                                Err(0)
                            };
                            let text = source.line(i);
                            let byte = reading::source_byte_at_display_index(
                                text,
                                source.starts[i],
                                &navigation_indent,
                                navigation_hit.as_ref(),
                                column,
                                index.unwrap_or_else(|i| i),
                            );
                            let col = text[..byte].encode_utf16().count() + 1;
                            select.update(cx, |app, cx| {
                                let Some(p) = app.project_mut().filter(|p| {
                                    p.files
                                        && p.browser
                                            .document
                                            .as_ref()
                                            .is_some_and(|d| Arc::ptr_eq(d, &source))
                                }) else {
                                    return;
                                };
                                let b = &mut p.browser;
                                if b.line != Some(i + 1) {
                                    b.reveal_column = None;
                                }
                                b.line = Some(i + 1);
                                b.column = Some(col);
                                b.reset_caret();
                                b.blame_popup = None;
                                app.focus(Field::None);
                                window.focus(&app.focus, cx);
                                if command && index.is_ok() && byte < text.len() {
                                    app.go_to_definition_from_click(window, cx);
                                }
                                cx.notify();
                            });
                        })
                        .min_h(px(line_height))
                        .items_start()
                        .gap(px(6.))
                        .font_family(family.clone())
                        .font_weight(weight)
                        .when(diff, |d| d.pl(px(12.)))
                        .when(!diff, |d| {
                            d.child(
                                label((i + 1).to_string(), size * 0.79, theme_muted())
                                    .flex_none()
                                    .w(px(gutter + 4.))
                                    .pr(px(5.))
                                    .line_height(px(line_height))
                                    .border_r_1()
                                    .border_color(rgb(theme_edge()))
                                    .text_right(),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .when(selected != Some(i + 1) || blame.is_none(), |d| d.flex_1())
                                .when(selected == Some(i + 1) && blame.is_some(), |d| {
                                    d.max_w_full().flex_shrink_0()
                                })
                                .text_size(px(size))
                                .line_height(px(line_height))
                                .text_color(rgb(ink))
                                .when(word_wrap, |d| d.whitespace_normal())
                                .id(("source-text", i))
                                .when(!word_wrap, |d| d.whitespace_nowrap().overflow_x_scroll())
                                .when_some(scroll.as_ref(), |d, (handle, _)| d.track_scroll(handle))
                                .relative()
                                .child(line)
                                .when_some(caret.filter(|_| caret_visible), |d, caret| {
                                    d.child(
                                        gpui::canvas(
                                            |_, _, _| (),
                                            move |_, _, w, _| {
                                                let pos = caret_layout
                                                    .position_for_index(caret)
                                                    .unwrap_or(caret_layout.bounds().origin);
                                                if let Some((handle, pending)) = &scroll
                                                    && pending.replace(false)
                                                {
                                                    let bounds = handle.bounds();
                                                    if pos.x < bounds.left()
                                                        || pos.x + px(2.) > bounds.right()
                                                    {
                                                        let x = (pos.x
                                                            - caret_layout.bounds().left()
                                                            - bounds.size.width * 0.5)
                                                            .max(px(0.))
                                                            .min(handle.max_offset().x);
                                                        handle.set_offset(point(-x, px(0.)));
                                                        w.request_animation_frame();
                                                    }
                                                }
                                                w.paint_quad(gpui::fill(
                                                    Bounds::new(
                                                        pos,
                                                        gpui::size(px(1.25), px(line_height)),
                                                    ),
                                                    rgb(theme_accent()),
                                                ));
                                            },
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                }),
                        )
                        .when_some(
                            blame
                                .as_ref()
                                .and_then(|lines| lines.get(i))
                                .filter(|_| selected == Some(i + 1)),
                            |d, item| {
                                let owner = entity.clone();
                                let annotation = format!(
                                    "{}, {} · {} · {}",
                                    item.author,
                                    gitlens::date(&item.timestamp, true),
                                    item.summary,
                                    item.commit.chars().take(7).collect::<String>()
                                );
                                d.child(
                                    label(annotation.clone(), (size * 0.79).max(9.), theme_muted())
                                        .id(("blame", i))
                                        .role(Role::Button)
                                        .aria_label(annotation)
                                        .ml(px(8.))
                                        .min_w_0()
                                        .max_w(px(520.))
                                        .line_height(px(line_height))
                                        .opacity(0.76)
                                        .hover(|d| d.opacity(1.))
                                        .cursor_pointer()
                                        .on_click(move |e, _, cx| {
                                            cx.stop_propagation();
                                            let pos = e.position();
                                            owner.update(cx, |a, cx| {
                                                if let Some(p) = a.project_mut() {
                                                    p.browser.blame_popup =
                                                        Some((i, pos.x.into(), pos.y.into()));
                                                }
                                                cx.notify();
                                            });
                                        }),
                                )
                            },
                        )
                        .into_any_element()
                };
                if word_wrap {
                    let state = wrapped.clone().unwrap_or_else(|| {
                        gpui::ListState::new(n, gpui::ListAlignment::Top, px(100.))
                    });
                    body = body.child(
                        gpui::list(state, move |i, _, _| display(i))
                            .flex_1()
                            .w_full(),
                    );
                } else {
                    body = body.child(
                        uniform_list("document", n, move |range, _, _| {
                            range.map(&display).collect::<Vec<_>>()
                        })
                        .track_scroll(&b.scroll)
                        .flex_1()
                        .w_full(),
                    );
                }
            }
        } else {
            body = body.child(col().flex_1().justify_center().items_center().child(label(
                if b.source == Source::Changes {
                    "选择文件以查看差异"
                } else {
                    "选择文件以预览"
                },
                13.,
                theme_muted(),
            )));
        }
        let mut browser = browser.child(body);
        if let Some(peek) = &b.reference_peek {
            browser = browser.child(references::panel(peek, self, l, cx));
        }
        if b.quick_open {
            browser = browser.child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .justify_center()
                    .bg(rgba(0x00000066))
                    .child(
                        col()
                            .w(px(680f32.min(l.width - 24.)))
                            .h(px(440f32.min(l.height - 24.)))
                            .rounded(px(14.))
                            .p(px(16.))
                            .gap(px(10.))
                            .bg(rgb(theme_panel()))
                            .shadow_lg()
                            .child(file_input(self, Field::Find, "按名称搜索文件", cx))
                            .child(self.file_rows(true, cx))
                            .when(!b.problem.is_empty(), |d| {
                                d.child(label(b.problem.clone(), 11., AMBER))
                            }),
                    ),
            );
        }
        browser
    }
}

struct ImagePreview {
    img: Arc<gpui::RenderImage>,
    focus: FocusHandle,
}
impl Render for ImagePreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(theme_base()))
            .track_focus(&self.focus)
            .on_key_down(|e, w, _| {
                if e.keystroke.key == "escape"
                    || e.keystroke.key == "space"
                    || (e.keystroke.key == "w" && e.keystroke.modifiers.platform)
                {
                    w.remove_window();
                }
            })
            .child(
                gpui::img(self.img.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            )
    }
}
