//! The project launcher owns only the form. Project activation and session
//! creation use the same code as opening a folder from the sidebar.
use super::*;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Start {
    Workbench,
    Terminal(usize),
}

impl Start {
    pub fn index(self) -> usize {
        match self {
            Self::Workbench => 0,
            Self::Terminal(i) => i,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Workbench => "Codex 工作台",
            Self::Terminal(i) => TOOLS[i].1,
        }
    }
    pub fn tint(self) -> u32 {
        match self {
            Self::Workbench => theme_accent(),
            Self::Terminal(0 | 1) => AMBER,
            Self::Terminal(i) if theme_palette().light => [
                0, 0, 0x176650, 0x245f91, 0x805a12, 0x70509a, 0x146292, 0x246743,
            ][i],
            Self::Terminal(i) => [
                0, 0, 0x8ee7ce, 0x9cd7ff, 0xf3dfa0, 0xcab7f8, 0x67c7ff, 0x9fe3c1,
            ][i],
        }
    }
    fn action(self) -> Action {
        match self {
            Self::Workbench => Action::NewChat,
            Self::Terminal(i) => Action::Launch(i),
        }
    }
    pub fn options(visible: u8) -> impl Iterator<Item = Self> {
        std::iter::once(Self::Workbench).chain(
            [0, 2, 1, 3, 4, 5, 6, 7]
                .into_iter()
                .filter(move |&i| i == 2 || visible & (1 << i) != 0)
                .map(Self::Terminal),
        )
    }
}

#[derive(Default)]
pub(super) struct Form {
    pub name: String,
    pub location: Option<PathBuf>,
    pub message: Option<String>,
    pub selected: Option<Start>,
    pub hovered: Option<Start>,
    pub busy: bool,
}

impl Form {
    pub fn selection(&self, visible: u8, tools: &[Option<PathBuf>; 8]) -> Option<Start> {
        let available = |s: &Start| tools[s.index()].is_some();
        self.selected
            .filter(|s| available(s) && Start::options(visible).any(|v| v == *s))
            .or_else(|| {
                if visible & 1 != 0 && tools[0].is_some() {
                    Some(Start::Terminal(0))
                } else {
                    Start::options(visible).find(available)
                }
            })
    }
}

fn location(saved: Option<PathBuf>, project: Option<PathBuf>, home: PathBuf) -> PathBuf {
    saved
        .filter(|p| p.is_absolute() && p.is_dir())
        .or_else(|| project.and_then(|p| p.parent().map(Path::to_path_buf)))
        .or_else(|| Some(home.join("Documents")).filter(|p| p.is_dir()))
        .unwrap_or(home)
}

fn folder(parent: &Path, name: &str) -> Result<PathBuf> {
    let name = name.trim();
    ensure!(
        !matches!(name, "" | "." | "..") && !name.contains(['/', '\0', '\n', '\r']),
        "请输入单个文件夹名称。"
    );
    ensure!(parent.is_absolute(), "请选择项目位置。");
    Ok(parent.join(name))
}

pub(super) fn create_directory(path: &Path) -> Result<PathBuf> {
    use rustix::fs::{self, Mode, OFlags};
    let name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("请输入单个文件夹名称。"))?;
    let parent = path
        .parent()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| anyhow::anyhow!("请选择项目位置。"))?
        .canonicalize()?;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let dir = fs::open(&parent, flags, Mode::empty())?;
    match fs::mkdirat(&dir, name, Mode::from_raw_mode(0o777)) {
        Ok(()) => (),
        Err(rustix::io::Errno::EXIST) => anyhow::bail!("此位置已有同名文件或文件夹。"),
        Err(err) => anyhow::bail!("无法创建项目 · {err}"),
    }
    let child = fs::openat(&dir, name, flags, Mode::empty())?;
    let root = parent.join(name).canonicalize()?;
    let actual = fs::stat(&root)?;
    let created = fs::fstat(&child)?;
    ensure!(
        root.parent() == Some(parent.as_path())
            && actual.st_ino == created.st_ino
            && actual.st_dev == created.st_dev,
        "目录已发生变化，请重新选择位置。"
    );
    Ok(root)
}

impl NullwaveApp {
    pub(super) fn show_new_project(&mut self, cx: &mut Context<Self>) {
        self.toggle(Panel::NewProject, cx);
        self.new_project = Form::default();
        self.focus(Field::ProjectName);
        let token = self.panel_revision.next();
        let project = self.project().map(|p| p.root.clone());
        let saved = (!self.isolated)
            .then(|| store::string("oneProjectLocation"))
            .flatten()
            .map(PathBuf::from);
        let task = cx.background_spawn(async move {
            location(
                saved,
                project,
                std::env::home_dir().unwrap_or_else(|| "/".into()),
            )
        });
        cx.spawn(async move |this, cx| {
            let path = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel == Some(Panel::NewProject) && app.panel_revision.accepts(&token) {
                    app.new_project.location = Some(path);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn submit_new_project(&mut self, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::NewProject)
            || self.new_project.busy
            || !self.loaded
            || !self.marked.is_empty()
        {
            return;
        }
        let Some(location) = &self.new_project.location else {
            return;
        };
        match folder(location, &self.new_project.name) {
            Err(e) => {
                self.new_project.message = Some(e.to_string());
                self.focus(Field::ProjectName);
            }
            Ok(path) => {
                let next = self
                    .new_project
                    .selection(self.visible, &self.tools)
                    .map(Start::action);
                self.new_project.message = None;
                self.open(path, next, true, cx)
            }
        }
    }

    pub(super) fn pick_project_folder(&mut self, existing: bool, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::NewProject)
            || self.new_project.busy
            || self.new_project.location.is_none()
            || (existing && !self.loaded)
        {
            return;
        }
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        let Some(owner) = NSApplication::sharedApplication(mtm).keyWindow() else {
            return;
        };
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setAllowsMultipleSelection(false);
        let initial = if existing {
            self.project().map(|p| &p.root)
        } else {
            self.new_project.location.as_ref()
        };
        if let Some(url) = initial.and_then(NSURL::from_directory_path) {
            panel.setDirectoryURL(Some(&url));
        }
        panel.setPrompt(Some(&NSString::from_str(if existing {
            "打开项目"
        } else {
            "选择位置"
        })));
        let token = self.panel_revision.next();
        self.new_project.busy = true;
        let (send, recv) = async_channel::bounded(1);
        let callback = block2::RcBlock::new(move |response| {
            let _ = send.try_send(response == NSModalResponseOK);
        });
        panel.beginSheetModalForWindow_completionHandler(&owner, &callback);
        cx.spawn(async move |this, cx| {
            let path = if recv.recv().await == Ok(true) {
                panel.URL().and_then(|url| url.to_file_path())
            } else {
                None
            };
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::NewProject) || !app.panel_revision.accepts(&token) {
                    return;
                }
                app.new_project.busy = false;
                app.focus(Field::ProjectName);
                if let Some(path) = path {
                    app.new_project.message = None;
                    if existing {
                        let next = app
                            .new_project
                            .selection(app.visible, &app.tools)
                            .map(Start::action);
                        app.open(path, next, false, cx);
                    } else {
                        if !app.isolated
                            && let Some(value) = path.to_str()
                        {
                            store::set_string("oneProjectLocation", value);
                        }
                        app.new_project.location = Some(path);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_folder_never_overwrites_or_follows_an_existing_link() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().canonicalize()?;
        for name in [
            "", " ", ".", " .. ", "/tmp", "../foo", "sub/a", "a/", "a\0b", "a\nb",
        ] {
            assert!(folder(&dir, name).is_err(), "{name:?}");
        }
        let path = folder(&dir, "  中文 项目  ")?;
        assert_eq!(create_directory(&path)?, dir.join("中文 项目"));
        std::fs::write(path.join("keep"), b"content")?;
        assert!(create_directory(&path).is_err());
        let link = dir.join("link");
        std::os::unix::fs::symlink(&path, &link)?;
        assert!(create_directory(&link).is_err());
        assert_eq!(std::fs::read(path.join("keep"))?, b"content");
        assert!(create_directory(&dir.join("missing/child")).is_err());
        Ok(())
    }
    #[test]
    fn remembers_only_a_valid_folder_and_defaults_to_the_projects_parent() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().to_path_buf();
        let project = Some(dir.join("work/project"));
        assert_eq!(
            location(Some(dir.clone()), project.clone(), "/".into()),
            dir
        );
        assert_eq!(
            location(Some(dir.join("missing")), project, "/".into()),
            dir.join("work")
        );
        assert_eq!(location(None, None, dir.clone()), dir);
        Ok(())
    }
    #[test]
    fn tool_selection_respects_visibility_and_availability() {
        let mut form = Form::default();
        let mut tools = [const { None }; 8];
        assert_eq!(form.selection(255, &tools), None);
        tools[2] = Some("/bin/zsh".into());
        assert_eq!(form.selection(0, &tools), Some(Start::Terminal(2)));
        tools[0] = Some("/fixture/codex".into());
        assert_eq!(form.selection(255, &tools), Some(Start::Terminal(0)));
        assert_eq!(form.selection(0, &tools), Some(Start::Workbench));
        form.selected = Some(Start::Terminal(1));
        tools[1] = Some("/fixture/claude".into());
        assert_eq!(form.selection(255, &tools), form.selected);
        assert_eq!(form.selection(1, &tools), Some(Start::Terminal(0)));
        assert!(matches!(Start::Workbench.action(), Action::NewChat));
        assert!(matches!(Start::Terminal(0).action(), Action::Launch(0)));
    }
}
