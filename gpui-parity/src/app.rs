//! Interactive Nullwave desktop. The parity runner mounts this same root view.
mod activity;
mod chat;
mod composer;
mod editor;
mod file_actions;
mod file_link;
mod files;
mod fixtures;
mod gallery;
mod gitlens;
mod inline_images;
mod input;
mod inspector;
pub(crate) mod interaction;
mod lsp;
mod markdown;
pub(crate) mod meter;
mod new_project;
pub(crate) mod palette;
mod restore;
mod room;
mod schedule;
mod scheduling;
mod session_actions;
mod shell_history;
mod sidebar;
mod store;
mod syntax;
mod terminal;
mod text_selection;
mod transfer;
mod typography;
mod usage;
mod view;
mod wechat;
mod zoom;

use crate::{
    Control,
    quartz::artwork::{Art, Artwork},
};
use anyhow::{Result, ensure};
use chat::{Chat, Request};
use editor::Editor;
use files::{Document, Entry, Source};
use gpui::{
    App, Bounds, ClipboardItem, Context, FocusHandle, KeyBinding, MouseButton, PathPromptOptions,
    Render, Window, WindowBounds, WindowOptions, actions, div, point, prelude::*, px, rgb, rgba,
    size,
};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSString, NSURL};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNUserNotificationCenter,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use store::{History, SavedProject, Shelf};
pub(crate) use terminal::TOOLS;
use terminal::Terminal;
use uuid::Uuid;
use workbench_core::git as core_git;

const AMBER: u32 = 0xf2a950;
const MONO: &str = ".AppleSystemUIFontMonospaced";

#[derive(Clone, Copy)]
struct ThemePalette {
    name: &'static str,
    base: u32,
    side: u32,
    accent: u32,
    swatches: [u32; 5],
    text: u32,
    muted: u32,
    raised: u32,
    edge: u32,
    light: bool,
}
const THEMES: [ThemePalette; 18] = [
    ThemePalette {
        name: "Obsidian",
        base: 0x090b0e,
        side: 0x101318,
        accent: 0x5ce1e6,
        swatches: [0xa799f6, 0x5ce1e6, 0x4ade80, 0xf2a950, 0xf87171],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Phosphor",
        base: 0x0b100e,
        side: 0x101612,
        accent: 0x82cdb9,
        swatches: [0xb1a5ec, 0x82cdb9, 0xb5ff69, 0xeac484, 0xf39c74],
        text: 0xe4eae0,
        muted: 0x91a095,
        raised: 0x1a231b,
        edge: 0x2b372e,
        light: false,
    },
    ThemePalette {
        name: "Catppuccin Mocha",
        base: 0x1e1e2e,
        side: 0x1b1b29,
        accent: 0x89b4fa,
        swatches: [0xcba6f7, 0x89b4fa, 0xa6e3a1, 0xf9e2af, 0xf38ba8],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Tokyo Night Night",
        base: 0x1a1b26,
        side: 0x16161e,
        accent: 0x7aa2f7,
        swatches: [0xbb9af7, 0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Dracula",
        base: 0x282a36,
        side: 0x21222c,
        accent: 0x8be9fd,
        swatches: [0xbd93f9, 0x8be9fd, 0x50fa7b, 0xf1fa8c, 0xff79c6],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Nord",
        base: 0x2e3440,
        side: 0x292e39,
        accent: 0x81a1c1,
        swatches: [0xb48ead, 0x81a1c1, 0xa3be8c, 0xebcb8b, 0xbf616a],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Gruvbox Dark",
        base: 0x282828,
        side: 0x232323,
        accent: 0x83a598,
        swatches: [0xd3869b, 0x83a598, 0xb8bb26, 0xfabd2f, 0xfb4934],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Rosé Pine",
        base: 0x191724,
        side: 0x16141f,
        accent: 0x9ccfd8,
        swatches: [0xc4a7e7, 0x9ccfd8, 0x31748f, 0xf6c177, 0xeb6f92],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Kanagawa Wave",
        base: 0x1f1f28,
        side: 0x191922,
        accent: 0x7e9cd8,
        swatches: [0x957fb8, 0x7e9cd8, 0x98bb6c, 0xe6c384, 0xe46876],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "One Dark",
        base: 0x282c34,
        side: 0x21252b,
        accent: 0x61afef,
        swatches: [0xc678dd, 0x61afef, 0x98c379, 0xe5c07b, 0xe06c75],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Solarized Dark",
        base: 0x002b36,
        side: 0x073642,
        accent: 0x268bd2,
        swatches: [0xd33682, 0x268bd2, 0x859900, 0xb58900, 0xdc322f],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Material Ocean",
        base: 0x0f111a,
        side: 0x171b2a,
        accent: 0x82aaff,
        swatches: [0xc792ea, 0x82aaff, 0xc3e88d, 0xffcb6b, 0xff5370],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Ayu Mirage",
        base: 0x1f2430,
        side: 0x171b24,
        accent: 0x5ccfe6,
        swatches: [0xd4bfff, 0x5ccfe6, 0xbae67e, 0xffcc66, 0xf28779],
        text: 0xedf1f7,
        muted: 0x7f8c9f,
        raised: 0x171b22,
        edge: 0x252c38,
        light: false,
    },
    ThemePalette {
        name: "Alabaster",
        base: 0xeceff3,
        side: 0xf7f8fa,
        accent: 0x0d9488,
        swatches: [0x6d28d9, 0x0d9488, 0x16a34a, 0xd97706, 0xdc2626],
        text: 0x141923,
        muted: 0x5b6677,
        raised: 0xffffff,
        edge: 0xd5dce6,
        light: true,
    },
    ThemePalette {
        name: "纸白",
        base: 0xf5f3ed,
        side: 0xe9e7df,
        accent: 0x287f85,
        swatches: [0x7765a8, 0x287f85, 0x427a42, 0xa05d27, 0xb04452],
        text: 0x302c25,
        muted: 0x70695c,
        raised: 0xfbfaf6,
        edge: 0xd9d4c8,
        light: true,
    },
    ThemePalette {
        name: "雾蓝",
        base: 0xeaf1f7,
        side: 0xdce7f0,
        accent: 0x3974b8,
        swatches: [0x6556a5, 0x3974b8, 0x3c805c, 0x9a6a30, 0xb04c62],
        text: 0x1c2c3d,
        muted: 0x596e83,
        raised: 0xf7faff,
        edge: 0xb9c9da,
        light: true,
    },
    ThemePalette {
        name: "薄荷奶油",
        base: 0xeaf4ed,
        side: 0xdcebe1,
        accent: 0x287c78,
        swatches: [0x735da7, 0x287c78, 0x438044, 0x98702f, 0xb24f62],
        text: 0x20352a,
        muted: 0x5e7465,
        raised: 0xf5fbf6,
        edge: 0xc0d2c5,
        light: true,
    },
    ThemePalette {
        name: "暖沙",
        base: 0xf4ede2,
        side: 0xe9dfd0,
        accent: 0x347781,
        swatches: [0x76559b, 0x347781, 0x587640, 0xa05c26, 0xb34b50],
        text: 0x352b21,
        muted: 0x756957,
        raised: 0xfbf5ec,
        edge: 0xd6c7b2,
        light: true,
    },
];
// All windows render the same workbench appearance. Resolve the system
// appearance once per frame, never through UserDefaults for each text run.
static THEME_INDEX: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Appearance {
    preferred: usize,
    follow: bool,
    preview: Option<usize>,
}

impl Appearance {
    fn index(name: &str) -> usize {
        THEMES
            .iter()
            .position(|scheme| scheme.name == name)
            .unwrap_or_default()
    }

    fn effective(&self, dark: bool) -> usize {
        if let Some(preview) = self.preview {
            preview
        } else if self.follow && THEMES[self.preferred].light == dark {
            if dark { 0 } else { Self::index("Alabaster") }
        } else {
            self.preferred
        }
    }

    fn hover(&mut self, index: usize, inside: bool) {
        if inside {
            self.preview = Some(index);
        } else if self.preview == Some(index) {
            self.preview = None;
        }
    }

    fn select(&mut self, index: usize) {
        self.preferred = index;
        self.follow = false;
        self.preview = None;
    }

    fn render(&self, window: &Window) {
        let dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        THEME_INDEX.store(self.effective(dark), Ordering::Release);
    }
}

pub(crate) fn theme_index() -> usize {
    THEME_INDEX.load(Ordering::Acquire)
}

pub(crate) fn theme_is_light() -> bool {
    theme_palette().light
}

fn theme_palette() -> ThemePalette {
    THEMES[theme_index()]
}

// Quartz chrome was originally authored with the Obsidian semantic colors.
pub(crate) fn chrome_color(ink: u32) -> u32 {
    let theme = theme_palette();
    match ink {
        0x090b0e => theme.base,
        0x101318 => theme.side,
        0x171b22 => theme.raised,
        0x252c38 => theme.edge,
        0xedf1f7 => theme.text,
        0x7f8c9f => theme.muted,
        0x5ce1e6 => theme.accent,
        0x4ade80 => theme.swatches[2],
        0xf2a950 => theme.swatches[3],
        0xf87171 => theme.swatches[4],
        _ => ink,
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;

    #[test]
    fn leaving_previous_card_preserves_new_preview_and_preference() {
        let mut state = Appearance {
            preferred: Appearance::index("Nord"),
            follow: true,
            preview: None,
        };
        let light = Appearance::index("Alabaster");
        assert_eq!(state.effective(false), light);
        assert_eq!(THEMES[state.effective(true)].name, "Nord");
        state.hover(2, true);
        state.hover(3, true);
        state.hover(2, false);
        assert_eq!(state.effective(false), 3);
        state.hover(3, false);
        assert_eq!(state.effective(false), light);
        assert_eq!(THEMES[state.effective(true)].name, "Nord");
        assert!(state.follow);
    }

    #[test]
    fn applying_theme_discards_preview_and_stops_following_system() {
        let mut state = Appearance {
            preferred: Appearance::index("纸白"),
            follow: true,
            preview: None,
        };
        assert_eq!(state.effective(true), 0);
        assert_eq!(state.effective(false), state.preferred);
        state.hover(4, true);
        state.select(4);
        state.hover(4, false);
        assert!(!state.follow);
        assert_eq!(state.preview, None);
        assert_eq!(state.effective(false), 4);
        assert_eq!(Appearance::index("unknown"), 0);
    }
}

fn theme_accent() -> u32 {
    theme_palette().accent
}
fn theme_success() -> u32 {
    theme_palette().swatches[2]
}
fn theme_base() -> u32 {
    theme_palette().base
}
fn theme_text() -> u32 {
    theme_palette().text
}
fn theme_muted() -> u32 {
    theme_palette().muted
}
fn theme_panel() -> u32 {
    theme_palette().side
}
fn theme_edge() -> u32 {
    theme_palette().edge
}
fn theme_raised() -> u32 {
    theme_palette().raised
}
/// A small surface highlight that keeps the same contrast in light and dark themes.
/// Existing views use this for controls and borders that were originally authored
/// as translucent white on the dark Obsidian palette.
fn theme_highlight(alpha: u8) -> gpui::Rgba {
    let ink = if theme_palette().light {
        theme_text()
    } else {
        0xffffff
    };
    rgba((ink << 8) | u32::from(alpha))
}
fn theme_tint(ink: u32, alpha: u8) -> gpui::Rgba {
    rgba((ink << 8) | u32::from(alpha))
}

actions!(
    nullwave,
    [
        Save,
        Quit,
        FindInFile,
        FindNext,
        FindPrevious,
        ToggleFiles,
        CloseTab,
        OpenByName,
        SearchContent,
        GoToDefinition,
        FindReferences
    ]
);
#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    NewProject,
    Overview,
    Usage,
    Room,
    Scheduled,
    Archive,
    Settings,
    Commands,
    Prompts,
    Tools,
    Resources,
    Summary,
    SessionUsage,
    Handoff,
    SessionMenu,
    ProjectMenu,
    Rename,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ScheduleTab {
    #[default]
    Tasks,
    Runs,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum OverviewFilter {
    #[default]
    All,
    Running,
    Waiting,
    Done,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum UsagePeriod {
    #[default]
    Overview,
    Today,
    Yesterday,
    SevenDays,
    ThirtyDays,
    Year,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum UsageMeasure {
    #[default]
    Requests,
    Tokens,
    Sessions,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum UsageGroup {
    #[default]
    Model,
    Project,
    Agent,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SettingsSection {
    #[default]
    Appearance,
    Agents,
    Permissions,
    Collaboration,
    Workspace,
    Plugins,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SystemPermissionStatus {
    #[default]
    Checking,
    NotRequested,
    Managed,
    Needed,
    Allowed,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SystemPermissionAction {
    Refresh,
    RequestNotifications,
    OpenNotifications,
    OpenFiles,
    OpenScreenCapture,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum GitLensView {
    #[default]
    None,
    History,
    Graph,
    Compare,
}
#[derive(Clone)]
struct GitCommit {
    hash: String,
    parents: String,
    author: String,
    timestamp: String,
    summary: String,
    decorations: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum RoomSection {
    #[default]
    Tasks,
    Inbox,
    Discussion,
    TaskGraph,
    Agents,
    Artifacts,
    Memory,
    Timeline,
    Capabilities,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Field {
    #[default]
    None,
    Filter,
    Find,
    DocumentFind,
    Composer,
    Command,
    SessionTitle,
    Handoff,
    ProjectName,
    Answer(usize),
    FontSearch,
    WeChatCode,
    WeChatMessage,
    ScheduleName,
    SchedulePrompt,
    ScheduleModel,
    RoomSearch,
    RoomTitle,
    RoomObjective,
    RoomSuccess,
    RoomAgentRole,
    RoomAgentName,
    RoomAgentCapability,
    RoomAgentModel,
    RoomMessage,
    RoomReviewComment,
    GitLensQuery,
    GitLensHead,
    CollaborationBudget(usize),
    Terminal(Uuid),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    LensCommits,
    LensFiles,
    Inspector,
    Sidebar,
    Tree,
    Split,
}
#[derive(Clone, Copy)]
enum Action {
    Open,
    Create,
    Sidebar,
    Panel(Panel),
    Launch(usize),
    NewChat,
    Files,
    Find(bool),
    Changes,
    Split,
    Step(isize),
    Home,
    Focus,
    CloseTab,
    RoomNew,
    RoomCreate,
    RoomToggleAgentMenu,
    RoomStartAgent(usize),
    RoomInvite,
    RoomInviteSubmit,
    RoomInviteTemplate(usize),
    RoomProfileEdit(usize),
    RoomProfileSubmit,
    RoomProfileReset,
    RoomSaveAgentTemplate,
    RoomSend,
    RoomLoadEarlier,
    RoomLoadMoreTasks,
    RoomReply(usize),
    RoomOpenSession(usize),
    RoomBreadcrumbBack,
    RoomToggleMention,
    RoomMention(usize),
    RoomArtifactLoad(usize),
    RoomArtifactReview(usize, &'static str),
    RoomMemoryResolve(usize, &'static str),
    RoomMemoryRevoke(usize),
    RoomPluginEnabled(usize, bool),
    RoomPluginTaskEnabled(usize, bool),
    RoomPluginCapability(usize, usize, bool),
    RoomPluginRollback(usize),
    SystemPermission(SystemPermissionAction),
    GitLensHistory,
    GitLensGraph,
    GitLensCompare,
    GitLensCompareRun,
    GitLensCommitDiff(usize),
    ArchiveProject,
    ArchiveSlot(Uuid),
    ArchiveRestoreProject(usize),
    ArchiveRestoreThread(usize),
    ArchiveRestoreTerminal(usize),
    ArchiveDeleteProject(usize),
    ArchiveDeleteThread(usize),
    ArchiveDeleteTerminal(usize),
    ArchiveConfirmDelete,
    ArchiveCancelDelete,
    CopySessionId,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RoomTransition {
    Pause,
    Resume,
    Cancel,
}

#[derive(Clone)]
struct ArchivedThreadRef {
    project: PathBuf,
    row: History,
}

#[derive(Clone)]
struct ArchivedTerminalRef {
    project: PathBuf,
    tab: store::Tab,
}

#[derive(Clone)]
enum ArchiveDeleteTarget {
    Project(PathBuf),
    Thread(ArchivedThreadRef),
    Terminal(ArchivedTerminalRef),
}

// Keep the requested item with the directory lookup. A superseded or failed
// open must never restore an old selection on a subsequent visit.
enum PendingArchiveRestore {
    Thread(ArchivedThreadRef),
    Terminal(ArchivedTerminalRef),
}
const WHEEL: [usize; 8] = [2, 1, 0, 3, 4, 5, 6, 7];
pub(crate) fn visible_tools(mask: u8) -> Vec<usize> {
    WHEEL
        .into_iter()
        .filter(|i| *i == 2 || mask & (1 << i) != 0)
        .collect()
}

#[derive(Default)]
struct RoomDraft {
    message: String,
    reply: Option<String>,
    mentions: std::collections::HashSet<String>,
}

fn near_bottom(scroll: &gpui::ScrollHandle) -> bool {
    scroll.max_offset().y + scroll.offset().y <= px(36.)
}

// Both pages are newest first. Joining at a shared ID preserves row order for
// equal timestamps. Without overlap keep the fresh cursor so no gap is skipped.
fn merge_messages(fresh: &mut Vec<Value>, previous: Vec<Value>, has_more: bool) -> bool {
    if fresh.len() < 50 {
        return false;
    }
    let Some(tail) = fresh.last().and_then(|m| m["id"].as_str()) else {
        return true;
    };
    let Some(join) = previous.iter().position(|m| m["id"] == tail) else {
        return true;
    };
    fresh.extend(previous.into_iter().skip(join + 1));
    has_more
}

#[test]
fn room_refresh_keeps_paged_history_and_its_cursor() {
    let page = |from, to| {
        (from..to)
            .rev()
            .map(|i: i32| json!({"id":i.to_string(), "createdAt":"same"}))
            .collect::<Vec<_>>()
    };
    let mut rows = page(54, 104);
    assert!(!merge_messages(&mut rows, page(0, 100), false));
    assert_eq!(rows, page(0, 104));
    let mut next = page(55, 105);
    assert!(merge_messages(&mut next, rows, true));
    assert_eq!(next, page(0, 105));
    let mut gap = page(180, 230);
    assert!(merge_messages(&mut gap, next, false));
    assert_eq!(gap, page(180, 230));
    let mut short = page(0, 12);
    assert!(!merge_messages(&mut short, gap, true));
    assert_eq!(short, page(0, 12));
}

fn archive_threads(saved: &SavedProject) -> Vec<ArchivedThreadRef> {
    let mut ids = saved
        .metadata
        .get("archivedThreads")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| !id.is_empty())
        .collect::<std::collections::BTreeSet<_>>();
    let mut rows = Vec::new();
    let mut push = |row: History| {
        rows.push(ArchivedThreadRef {
            project: saved.path.clone(),
            row,
        })
    };
    for row in saved.history_index.iter().flatten() {
        if ids.remove(row.id.as_str()) {
            push(row.clone());
        }
    }
    for entry in saved
        .metadata
        .get("archivedSessionEntries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Ok(row) = serde_json::from_value::<History>(entry.clone())
            && ids.remove(row.id.as_str())
        {
            push(row);
        }
    }
    for id in ids {
        push(History {
            id: id.into(),
            title: "已归档会话".into(),
            ..Default::default()
        });
    }
    rows
}

fn collaboration_recipients(content: &str, selected: &[String], agents: &[Value]) -> Vec<String> {
    let content = content.to_lowercase();
    let mut recipients = selected
        .iter()
        .filter(|id| {
            agents
                .iter()
                .any(|agent| agent["id"].as_str() == Some(id.as_str()))
        })
        .cloned()
        .collect::<Vec<_>>();
    recipients.extend(agents.iter().filter_map(|agent| {
        let id = agent["id"].as_str()?;
        let name = agent["name"].as_str()?;
        content_mentions_agent(&content, name).then(|| id.to_owned())
    }));
    recipients.sort();
    recipients.dedup();
    recipients
}

fn content_mentions_agent(content: &str, name: &str) -> bool {
    let mention = format!("@{}", name.to_lowercase());
    content.match_indices(&mention).any(|(start, matched)| {
        let end = start + matched.len();
        let boundary_before = content[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let boundary_after = content[end..]
            .chars()
            .next()
            .is_none_or(|character| !character.is_alphanumeric() && character != '_');
        boundary_before && boundary_after
    })
}

fn collaboration_run_matches(
    run: &CollaborationRunLink,
    task_id: &str,
    agent_id: Option<&str>,
) -> bool {
    run.task_id == task_id
        && !run.finished
        && agent_id.is_none_or(|agent_id| run.agent_id == agent_id)
}

#[derive(Default)]
struct Revision(Option<Arc<AtomicBool>>);
impl Revision {
    fn next(&mut self) -> Arc<AtomicBool> {
        self.cancel();
        let token = Arc::new(AtomicBool::new(false));
        self.0 = Some(token.clone());
        token
    }
    fn cancel(&mut self) {
        if let Some(token) = self.0.take() {
            token.store(true, Ordering::Release)
        }
    }
    fn accepts(&self, token: &Arc<AtomicBool>) -> bool {
        self.0.as_ref().is_some_and(|t| Arc::ptr_eq(t, token)) && !token.load(Ordering::Acquire)
    }
}
impl Drop for Revision {
    fn drop(&mut self) {
        self.cancel()
    }
}
#[derive(Default)]
struct Browser {
    source: Source,
    tree: files::Tree,
    collapsed: bool,
    tree_scroll: gpui::UniformListScrollHandle,
    cursor: Option<usize>,
    reveal: Option<PathBuf>,
    quick_open: bool,
    markdown_source: bool,
    formatting: Revision,
    copying: Revision,
    copied: bool,
    find: file_actions::Find,
    pending_action: Option<file_actions::Pending>,
    query: String,
    contents: bool,
    scroll: gpui::UniformListScrollHandle,
    wrapped: Option<gpui::ListState>,
    reading_view: Option<gpui::ListState>,
    lens: gitlens::Lens,
    blaming: Revision,
    blame_popup: Option<(usize, f32, f32)>,
    line: Option<usize>,
    column: Option<usize>,
    entries: Arc<Vec<Entry>>,
    listing: Revision,
    reading: Revision,
    navigation: Revision,
    reference_peek: Option<file_actions::ReferencePeek>,
    caret_timer: Option<gpui::Task<()>>,
    caret_hidden: bool,
    reveal_column: Option<(gpui::ScrollHandle, std::rc::Rc<std::cell::Cell<bool>>)>,
    loading: bool,
    loaded: bool,
    problem: String,
    document: Option<Arc<Document>>,
    blame: Option<Arc<Vec<GitLensBlame>>>,
    editor: Option<Editor>,
    saving: bool,
    zoom: i32,
    gitlens_view: GitLensView,
    gitlens_commits: Arc<Vec<GitCommit>>,
    gitlens_document: Option<Arc<Document>>,
    gitlens_problem: String,
    gitlens_base: String,
    gitlens_head: String,
}
#[derive(Clone)]
struct GitLensBlame {
    commit: String,
    author: String,
    timestamp: String,
    summary: String,
}
fn parse_git_blame(bytes: &[u8]) -> Vec<GitLensBlame> {
    bytes
        .split(|byte| *byte == 0)
        .collect::<Vec<_>>()
        .chunks_exact(4)
        .map(|fields| GitLensBlame {
            commit: String::from_utf8_lossy(fields[0]).into_owned(),
            author: String::from_utf8_lossy(fields[1]).into_owned(),
            timestamp: String::from_utf8_lossy(fields[2]).into_owned(),
            summary: String::from_utf8_lossy(fields[3]).into_owned(),
        })
        .collect()
}
fn parse_gitlens_commits(bytes: &[u8], graph: bool) -> Result<Vec<GitCommit>> {
    let mut fields = Vec::new();
    let mut offset = 0;
    while offset < bytes.len() {
        ensure!(fields.len() < 1800, "GitLens 记录过多");
        let colon = bytes[offset..]
            .iter()
            .position(|byte| *byte == b':')
            .map(|index| offset + index)
            .ok_or_else(|| anyhow::anyhow!("GitLens 长度前缀无效"))?;
        ensure!(
            colon > offset
                && colon - offset <= 10
                && bytes[offset..colon].iter().all(u8::is_ascii_digit),
            "GitLens 长度前缀无效"
        );
        let length = std::str::from_utf8(&bytes[offset..colon])?.parse::<usize>()?;
        let start = colon + 1;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| anyhow::anyhow!("GitLens 字段超出范围"))?;
        fields.push(String::from_utf8_lossy(&bytes[start..end]).into_owned());
        offset = end;
    }
    let width = if graph { 6 } else { 4 };
    ensure!(fields.len() % width == 0, "GitLens 记录不完整");
    let mut commits = Vec::with_capacity(fields.len() / width);
    for row in fields.chunks_exact(width) {
        commits.push(if graph {
            GitCommit {
                hash: row[0].clone(),
                parents: row[1].clone(),
                author: row[2].clone(),
                timestamp: row[3].clone(),
                summary: row[4].clone(),
                decorations: row[5].clone(),
            }
        } else {
            GitCommit {
                hash: row[0].clone(),
                parents: String::new(),
                author: row[1].clone(),
                timestamp: row[2].clone(),
                summary: row[3].clone(),
                decorations: String::new(),
            }
        });
    }
    Ok(commits)
}
impl Browser {
    fn cancel(&mut self) {
        self.pending_action = None;
        self.close_lens();
        self.blaming.cancel();
        self.formatting.cancel();
        self.find = Default::default();
        self.quick_open = false;
        self.listing.cancel();
        self.reading.cancel();
        self.navigation.cancel();
        if self.loading {
            self.loaded = false;
            self.loading = false;
        }
    }
    fn dirty(&self) -> bool {
        self.saving
            || self
                .editor
                .as_ref()
                .zip(self.document.as_ref())
                .is_some_and(|(e, d)| e.editable() && e.value() != d.text.as_ref())
    }
}
struct Slot {
    id: Uuid,
    kind: Kind,
    terminal_spec: Option<store::Tab>,
    pending_args: Option<Vec<String>>,
    execution_root: Option<PathBuf>,
    collaboration_run: Option<CollaborationRunLink>,
}
#[derive(Clone)]
struct CollaborationRunLink {
    run_id: String,
    task_id: String,
    agent_id: String,
    workspace_mode: String,
    file_write_mode: String,
    finished: bool,
}
#[derive(Clone)]
struct RoomBreadcrumb {
    project_root: PathBuf,
    task_id: String,
    task_title: String,
    agent_name: String,
    slot_id: Uuid,
}
enum Kind {
    Cli(usize, Option<Box<Terminal>>),
    Chat(Chat),
}
impl Slot {
    fn new(kind: Kind) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            terminal_spec: None,
            pending_args: None,
            execution_root: None,
            collaboration_run: None,
        }
    }
    fn label(&self) -> &str {
        match &self.kind {
            Kind::Cli(i, _) => self
                .terminal_spec
                .as_ref()
                .and_then(|t| t.name.as_deref())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(TOOLS[*i].1),
            Kind::Chat(c) if !c.title.is_empty() => &c.title,
            Kind::Chat(_) => "新会话",
        }
    }
    fn key(&self) -> String {
        match &self.kind {
            Kind::Cli(..) => self.id.to_string(),
            Kind::Chat(c) => c.id.clone().unwrap_or_else(|| self.id.to_string()),
        }
    }
}
struct Project {
    instance: Uuid,
    root: PathBuf,
    name: String,
    branch: String,
    folded: bool,
    inspector: inspector::Inspector,
    browser: Browser,
    files: bool,
    slots: Vec<Slot>,
    selected: Option<Uuid>,
    split: Option<Uuid>,
    split_open: bool,
    draft: String,
    history: Vec<History>,
    history_loaded: bool,
    history_error: bool,
    status: activity::ProjectStatus,
    retained: SavedProject,
    history_request: Revision,
    branch_request: Revision,
}
impl Project {
    fn new(root: PathBuf) -> Self {
        let name = root
            .file_name()
            .unwrap_or(root.as_os_str())
            .to_string_lossy()
            .into_owned();
        Self {
            instance: Uuid::new_v4(),
            retained: SavedProject {
                path: root.clone(),
                ..Default::default()
            },
            root,
            name,
            branch: String::new(),
            folded: false,
            inspector: Default::default(),
            browser: Browser {
                zoom: store::integer("nullwave.filePreviewZoom", 100).clamp(60, 180) as i32,
                ..Default::default()
            },
            files: false,
            slots: vec![],
            selected: None,
            split: None,
            split_open: false,
            draft: String::new(),
            history: vec![],
            history_loaded: false,
            history_error: false,
            status: Default::default(),
            history_request: Revision::default(),
            branch_request: Revision::default(),
        }
    }
    fn slot(&self, id: Uuid) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }
    fn slot_mut(&mut self, id: Uuid) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.id == id)
    }
    fn active(&self) -> Option<&Slot> {
        self.selected.and_then(|id| self.slot(id))
    }
    fn chat_mut(&mut self) -> Option<&mut Chat> {
        if let Kind::Chat(c) = &mut self.slot_mut(self.selected?)?.kind {
            Some(c)
        } else {
            None
        }
    }
}
pub(crate) struct NullwaveApp {
    focus: FocusHandle,
    field: Field,
    composer_image_menu: bool,
    gallery: Option<gallery::Gallery>,
    thumbnails: inline_images::Thumbnails,
    activity_preview: Option<chat::ActivityPreview>,
    decoding_image: bool,
    selection: std::ops::Range<usize>,
    marked: String,
    input_state: input::InputState,
    projects: Vec<Project>,
    current: Option<usize>,
    archives: Vec<SavedProject>,
    archive_delete: Option<ArchiveDeleteTarget>,
    shelf_metadata: store::Metadata,
    data: Option<PathBuf>,
    data_dir_migrating: bool,
    restore: bool,
    ready: bool,
    open_revision: Revision,
    art: Artwork,
    pinned_projects: Vec<PathBuf>,
    index_scroll: gpui::ScrollHandle,
    launch_scroll: gpui::ScrollHandle,
    sidebar: bool,
    side_width: f32,
    inspector_fraction: f32,
    inspector_top: f32,
    inspector_stacked: bool,
    handoff: inspector::Handoff,
    session_menu: session_actions::Menu,
    project_menu: Option<file_actions::ProjectMenu>,
    tree_width: f32,
    files_only: bool,
    file_owner: Option<gpui::WeakEntity<NullwaveApp>>,
    file_windows: std::collections::HashMap<PathBuf, gpui::WindowHandle<NullwaveApp>>,
    split_height: f32,
    scale: u16,
    font_size: f32,
    typography: typography::Typography,
    menu_status: Option<meter::Status>,
    main_window: gpui::AnyWindowHandle,
    main_visible: bool,
    desktop_installed: bool,
    visible_chat: Option<Arc<AtomicBool>>,
    language_server: lsp::Controller,
    plugin_open: [bool; 3],
    wechat: wechat::Controller,
    wechat_guide: bool,
    guide_copied: Option<usize>,
    drag: Option<Drag>,
    filter: String,
    new_project: new_project::Form,
    command: String,
    command_cursor: usize,
    command_hover: Option<usize>,
    command_scroll: gpui::ScrollHandle,
    panel: Option<Panel>,
    panel_revision: Revision,
    room_message_revision: Revision,
    room_refresh: Revision,
    room_prepend_height: Option<gpui::Pixels>,
    room_task_revision: Revision,
    policy_sync: Revision,
    collaboration: Vec<store::CollaborationTaskRow>,
    collaboration_usage: Vec<store::CollaborationUsageRow>,
    collaboration_snapshot: Option<store::CollaborationWorkspaceData>,
    room_pending_agent_tasks: std::collections::HashSet<(PathBuf, String, Option<String>)>,
    room_starting_agent_tasks: std::collections::HashSet<(PathBuf, String, Option<String>)>,
    room_has_more_messages: bool,
    room_loading_more_messages: bool,
    room_loading_more_tasks: bool,
    room_form: bool,
    room_invite_form: bool,
    room_title: String,
    room_objective: String,
    room_success: String,
    room_formal: bool,
    room_required_artifacts: u16,
    room_risk: String,
    room_workspace_mode: String,
    room_worktree_enabled: bool,
    room_auto_complete_allowed: bool,
    room_agent_role: String,
    room_agent_name: String,
    room_agent_capability: String,
    room_agent_model: String,
    room_model_options: Vec<Value>,
    room_model_loading: bool,
    room_model_error: Option<String>,
    room_model_picker_open: bool,
    room_model_request: Option<(Uuid, String)>,
    room_agent_template_id: Option<String>,
    room_agent_edit_id: Option<String>,
    room_agent_has_profile: bool,
    room_template_editing: bool,
    room_agent_menu: bool,
    room_task_id: Option<String>,
    room_breadcrumb: Option<RoomBreadcrumb>,
    room_project: Option<PathBuf>,
    room: room::State,
    room_drafts: std::collections::HashMap<(PathBuf, String), RoomDraft>,
    picker: composer::Picker,
    room_scroll: gpui::ScrollHandle,
    room_message: String,
    room_reply_to_id: Option<String>,
    room_mentions: std::collections::HashSet<String>,
    room_mention_picker_open: bool,
    room_mention_query: String,
    room_review_comment: String,
    room_artifact_details: std::collections::HashMap<String, Value>,
    schedule_tab: ScheduleTab,
    scheduler: Option<schedule::Worker>,
    schedule: scheduling::ScheduleUI,
    isolated: bool,
    overview_filter: OverviewFilter,
    overview_scroll: gpui::ScrollHandle,
    usage: usage::Dashboard,
    settings_window: Option<gpui::AnyWindowHandle>,
    opening_settings: bool,
    settings_section: SettingsSection,
    notification_permission: SystemPermissionStatus,
    screen_capture_permission: SystemPermissionStatus,
    collaboration_budget: [String; 5],
    collaboration_budget_on_limit: String,
    appearance: Appearance,
    backdrop_name: String,
    word_wrap: bool,
    tab_size: usize,
    agent_installations: Vec<terminal::AgentInstallation>,
    agent_busy: terminal::Operations,
    agent_checks: terminal::Operations,
    agent_menu: Option<(usize, bool)>,
    agent_recheck: bool,
    agent_checked: Option<String>,
    agent_status: std::collections::HashMap<String, String>,
    agent_scan_busy: bool,
    room_section: RoomSection,
    notice: String,
    tools: [Option<PathBuf>; 8],
    loaded: bool,
    still: bool,
    aurora: bool,
    backdrop_phase: f32,
    backdrop_frame_pending: bool,
    open_state: Control,
    meter_task: Option<gpui::Task<()>>,
    telemetry: Option<meter::Reading>,
    monitor: meter::Monitor,
    wheel_origin: Option<(f32, f32)>,
    visible: u8,
    tool_cursor: usize,
    frame_pending: bool,
    trace: (f64, f64, f64),
}
impl NullwaveApp {
    fn empty(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let theme_name = store::string("oneTheme").unwrap_or_else(|| "Obsidian".into());
        let follows_system = store::flag("oneFollowSystemAppearance", false);
        let appearance = Appearance {
            preferred: Appearance::index(&theme_name),
            follow: follows_system,
            preview: None,
        };
        appearance.render(window);
        cx.observe_window_appearance(window, |app, _, cx| {
            if app.appearance.follow {
                cx.notify();
            }
        })
        .detach();
        Self {
            focus,
            field: Field::None,
            composer_image_menu: false,
            gallery: None,
            thumbnails: Default::default(),
            activity_preview: None,
            decoding_image: false,
            selection: usize::MAX..usize::MAX,
            marked: String::new(),
            input_state: Default::default(),
            projects: vec![],
            current: None,
            archives: vec![],
            archive_delete: None,
            shelf_metadata: Default::default(),
            data: None,
            data_dir_migrating: false,
            restore: false,
            ready: false,
            open_revision: Revision::default(),
            art: Artwork::default(),
            pinned_projects: Vec::new(),
            index_scroll: Default::default(),
            launch_scroll: Default::default(),
            sidebar: true,
            side_width: 244.,
            inspector_fraction: store::number("nullwave.conversationLeadingFraction", 0.55),
            inspector_top: store::number("nullwave.conversationTopFraction", 0.55),
            inspector_stacked: store::string("nullwave.conversationSplitAxis").as_deref()
                == Some("stacked"),
            handoff: Default::default(),
            session_menu: Default::default(),
            project_menu: None,
            tree_width: store::number("nullwave.fileTreeWidth", 211.),
            files_only: false,
            file_owner: None,
            file_windows: Default::default(),
            split_height: 215.,
            scale: 100,
            font_size: 18.,
            typography: Default::default(),
            menu_status: None,
            main_window: window.window_handle(),
            main_visible: true,
            desktop_installed: false,
            visible_chat: None,
            language_server: lsp::Controller::new([
                store::flag(lsp::PREFERENCE, false),
                store::flag(lsp::GO_PREFERENCE, false),
                store::flag(lsp::PYTHON_PREFERENCE, false),
            ]),
            plugin_open: [false, true, false],
            wechat: Default::default(),
            wechat_guide: false,
            guide_copied: None,
            drag: None,
            filter: String::new(),
            new_project: Default::default(),
            command: String::new(),
            command_cursor: 1,
            command_hover: None,
            command_scroll: Default::default(),
            panel: None,
            panel_revision: Revision::default(),
            room_message_revision: Revision::default(),
            room_refresh: Revision::default(),
            room_prepend_height: None,
            room_task_revision: Revision::default(),
            policy_sync: Revision::default(),
            collaboration: vec![],
            collaboration_usage: vec![],
            collaboration_snapshot: None,
            room_pending_agent_tasks: Default::default(),
            room_starting_agent_tasks: Default::default(),
            room_has_more_messages: false,
            room_loading_more_messages: false,
            room_loading_more_tasks: false,
            room_form: false,
            room_invite_form: false,
            room_title: String::new(),
            room_objective: String::new(),
            room_success: String::new(),
            room_formal: true,
            room_required_artifacts: 1 << 2,
            room_risk: "normal".into(),
            room_workspace_mode: "shared_write".into(),
            room_worktree_enabled: false,
            room_auto_complete_allowed: false,
            room_agent_role: String::new(),
            room_agent_name: String::new(),
            room_agent_capability: String::new(),
            room_agent_model: String::new(),
            room_model_options: Vec::new(),
            room_model_loading: false,
            room_model_error: None,
            room_model_picker_open: false,
            room_model_request: None,
            room_agent_template_id: None,
            room_agent_edit_id: None,
            room_agent_has_profile: false,
            room_template_editing: false,
            room_agent_menu: false,
            room_task_id: None,
            room_breadcrumb: None,
            room_project: None,
            room: Default::default(),
            room_drafts: Default::default(),
            picker: Default::default(),
            room_scroll: Default::default(),
            room_message: String::new(),
            room_reply_to_id: None,
            room_mentions: Default::default(),
            room_mention_picker_open: false,
            room_mention_query: String::new(),
            room_review_comment: String::new(),
            room_artifact_details: Default::default(),
            schedule_tab: ScheduleTab::Tasks,
            scheduler: None,
            schedule: Default::default(),
            isolated: false,
            overview_filter: OverviewFilter::default(),
            overview_scroll: Default::default(),
            usage: Default::default(),
            settings_window: None,
            opening_settings: false,
            settings_section: SettingsSection::default(),
            notification_permission: SystemPermissionStatus::default(),
            screen_capture_permission: SystemPermissionStatus::default(),
            collaboration_budget: [
                store::string("nullwave.collaboration.budget.modelCost").unwrap_or_default(),
                store::string("nullwave.collaboration.budget.requestCount").unwrap_or_default(),
                store::string("nullwave.collaboration.budget.runtimeSeconds").unwrap_or_default(),
                store::string("nullwave.collaboration.budget.concurrency").unwrap_or_default(),
                store::string("nullwave.collaboration.budget.toolCalls").unwrap_or_default(),
            ],
            collaboration_budget_on_limit: store::string("nullwave.collaboration.budget.onLimit")
                .filter(|value| ["approval", "pause", "deny"].contains(&value.as_str()))
                .unwrap_or_else(|| "approval".into()),
            appearance,
            backdrop_name: store::string("oneBackdrop").unwrap_or_else(|| "光学极光".into()),
            word_wrap: store::flag("nullwave.fileWordWrap", true),
            tab_size: {
                let size = store::integer("nullwave.editorTabSize", 4);
                if [2, 4, 8].contains(&size) { size } else { 4 }
            },
            agent_installations: Vec::new(),
            agent_busy: Default::default(),
            agent_checks: Default::default(),
            agent_menu: None,
            agent_recheck: false,
            agent_checked: None,
            agent_status: Default::default(),
            agent_scan_busy: false,
            room_section: RoomSection::default(),
            notice: String::new(),
            tools: Default::default(),
            loaded: false,
            still: true,
            aurora: true,
            backdrop_phase: 0.,
            backdrop_frame_pending: false,
            open_state: Control::Rest,
            meter_task: None,
            telemetry: None,
            monitor: Default::default(),
            wheel_origin: None,
            visible: 255,
            tool_cursor: 0,
            frame_pending: false,
            trace: (0., 0., 0.),
        }
    }
    pub(crate) fn fixture(
        window: &mut Window,
        cx: &mut Context<Self>,
        sample: crate::Sample,
    ) -> Self {
        let mut this = Self::empty(window, cx);
        this.aurora = sample.scene != crate::Scene::PlainDesktop;
        this.isolated = true;
        this.appearance = Appearance::default();
        this.backdrop_name = if this.aurora {
            "光学极光"
        } else {
            "纯净深色"
        }
        .into();
        this.still = true;
        this.side_width = 244.;
        this.scale = 100;
        this.tree_width = 211.;
        this.font_size = 18.;
        this.word_wrap = true;
        this.tab_size = 4;
        match sample.name {
            name if name.starts_with("desktop-chat")
                || name.starts_with("desktop-files")
                || name == "desktop-overview-filled"
                || name == "desktop-overview-states-filled" =>
            {
                let mut project = Project::new("/Projects/Nullwave".into());
                project.files = name.starts_with("desktop-files");
                if project.files {
                    project.browser.seed_document(name);
                } else {
                    let mut chat = Chat::default();
                    chat.id = Some("fixture-thread".into());
                    if name.ends_with("-filled") {
                        chat.title = "整理项目文档".into();
                        chat.messages = vec![
                            ("你".into(), "整理项目文档".into()),
                            ("Codex".into(), "已整理项目文档，并更新了使用说明。".into()),
                        ];
                    }
                    let slot = Slot::new(Kind::Chat(chat));
                    project.selected = Some(slot.id);
                    project.slots.push(slot);
                }
                this.projects.push(project);
                this.current = Some(0);
                if name == "desktop-files-edit" {
                    this.edit_document(window, cx);
                    assert!(
                        this.project().unwrap().browser.editor.is_some(),
                        "native editor was not attached"
                    );
                }
                this.seed_session_tools(name);
                if name == "desktop-overview-filled" || name == "desktop-overview-states-filled" {
                    this.panel = Some(Panel::Overview);
                }
                if name == "desktop-chat-prompts-filled" {
                    this.panel = Some(Panel::Prompts);
                }
            }
            "desktop-project" | "desktop-project-small" => {
                this.projects
                    .push(Project::new("/Projects/Nullwave".into()));
                this.current = Some(0);
            }
            "desktop-archive" | "desktop-archive-filled" | "desktop-archive-small" => {
                this.panel = Some(Panel::Archive);
                if sample.name.ends_with("-filled") {
                    this.archives.push(serde_json::from_value(json!({
                        "path":"/Projects/Nullwave", "archivedThreads":["example"],
                        "archivedSessionEntries":[{"id":"example","title":"整理项目文档"}],
                        "archivedTerminals":[{"id":Uuid::nil(),"tool":"shell","name":"本地终端"}]
                    })).unwrap());
                }
            }
            "desktop-prompts" => this.panel = Some(Panel::Prompts),
            "desktop-new-project" | "desktop-new-project-small" => {
                this.panel = Some(Panel::NewProject);
                this.new_project.location = Some("/Users".into());
                this.tools[0] = Some("/fixture/codex".into());
                this.tools[2] = Some("/bin/zsh".into());
                this.loaded = true;
                this.focus(Field::ProjectName);
            }
            "desktop-overview" | "desktop-overview-small" => this.panel = Some(Panel::Overview),
            "desktop-usage" | "desktop-usage-small" => {
                this.panel = Some(Panel::Usage);
                this.usage.loading = true;
            }
            "desktop-scheduled" => this.panel = Some(Panel::Scheduled),
            "desktop-room" | "desktop-room-small" => this.panel = Some(Panel::Room),
            name if name.starts_with("desktop-settings") => {
                this.settings_window = Some(window.window_handle());
                this.settings_section = match name {
                    "desktop-settings-agents" => {
                        this.agent_scan_busy = true;
                        this.agent_checks = TOOLS
                            .iter()
                            .filter(|t| t.0 != "shell")
                            .map(|t| (t.0, Arc::new(AtomicBool::new(false))))
                            .collect();
                        SettingsSection::Agents
                    }
                    "desktop-settings-permissions" => {
                        this.screen_capture_permission = SystemPermissionStatus::Needed;
                        SettingsSection::Permissions
                    }
                    "desktop-settings-workspace" => SettingsSection::Workspace,
                    "desktop-settings-plugins" => SettingsSection::Plugins,
                    "desktop-settings-collaboration" => SettingsSection::Collaboration,
                    _ => SettingsSection::Appearance,
                };
            }
            "desktop-palette" => this.act(Action::Panel(Panel::Commands), cx),
            "desktop-wheel" => {
                this.tools[2] = Some("/bin/zsh".into());
                this.act(Action::Panel(Panel::Tools), cx)
            }
            "desktop-hidden" => this.act(Action::Sidebar, cx),
            _ => {}
        }
        this
    }
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        initial: Option<PathBuf>,
        isolated: bool,
    ) -> Self {
        let mut this = Self::empty(window, cx);
        this.restore = store::flag("gpui.restore", store::flag("oneRestore", true));
        this.still = store::flag("gpui.still", store::flag("oneStill", false));
        this.still = store::flag("oneStill", this.still);
        this.aurora = store::flag("gpui.aurora", this.backdrop_name != "纯净深色");
        this.isolated = isolated;
        this.font_size = store::number("oneFontSize", 18.).clamp(10., 26.);
        this.typography = typography::Typography::load();
        if !isolated {
            this.data = store::data_dir();
            this.pinned_projects = store::pinned_projects();
            (this.scale, this.side_width) = store::index_layout();
            if let Some(ids) =
                store::string("gpui.agents").or_else(|| store::string("nullwave.agent.visible"))
            {
                this.visible = TOOLS
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| ids.split(',').any(|id| id == t.0))
                    .fold(0, |mask, (i, _)| mask | (1 << i));
            }
        }
        let data = this.data.clone();
        let restore = this.restore;
        let task = cx.background_spawn(async move {
            let tools = terminal::discover_all();
            let shelf = data.map(|d| store::restore(&d, restore)).transpose();
            (tools, shelf, transfer::installed())
        });
        cx.spawn(async move |this, cx| {
            let (tools, shelf, desktop_installed) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.desktop_installed = desktop_installed;
                this.tools = tools;
                this.loaded = true;
                match shelf {
                    Ok(Some(shelf)) => {
                        this.shelf_metadata = shelf.metadata;
                        this.archives = shelf.archived_projects.unwrap_or_default();
                        for saved in shelf.projects {
                            if saved.path.is_absolute()
                                && !this.projects.iter().any(|p| p.root == saved.path)
                            {
                                this.projects.push(Project::restore(saved));
                            }
                        }
                        if this.current.is_none() {
                            this.current = this
                                .projects
                                .iter()
                                .position(|p| Some(&p.root) == shelf.selected_project.as_ref())
                                .or_else(|| this.projects.len().checked_sub(1));
                        }
                    }
                    Err(e) => {
                        this.data = None;
                        this.notice = format!("读取工作区失败 · {e}")
                    }
                    _ => {}
                }
                this.ready = true;
                if !this.isolated && store::flag(wechat::PREFERENCE, false) && !this.wechat.enabled
                {
                    this.start_wechat(true, cx);
                }
                this.start_scheduler(cx);
                if let Some(path) = initial {
                    this.open(path, None, false, cx)
                } else if let Some(i) = this.current {
                    this.branch(i, cx);
                    this.discover_history(i, cx);
                    this.resume_selected(cx);
                    this.sync_inspector(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
        this.main_visible = window.is_visible();
        if !isolated && store::flag("showMenuBarNetworkSpeed", true) {
            this.set_menu_status(true, cx);
        } else {
            this.meter(window.is_visible(), cx);
        }
        cx.observe_window_visibility(window, |app, _, window, cx| {
            app.main_visible = window.is_visible();
            if app.panel == Some(Panel::Resources) {
                app.panel_revision.cancel();
                app.monitor_resources(cx);
            }
            if let Some(visible) = &app.visible_chat {
                visible.store(app.main_visible, Ordering::Release);
            }
            app.meter(app.main_visible || app.menu_status.is_some(), cx);
            cx.notify()
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = weak.update(cx, |app, cx| app.quit(cx));
            false
        });
        cx.on_app_quit(|app, cx| {
            for token in app.agent_checks.values().chain(app.agent_busy.values()) {
                token.store(true, Ordering::Release);
            }
            app.wechat = Default::default();
            let save = app.snapshot();
            let worker = app.scheduler.take();
            app.projects.clear();
            let task = cx.background_spawn(async move {
                if let Some(worker) = worker {
                    worker.shutdown()
                }
                if let Some((dir, shelf)) = save
                    && let Err(e) = store::persist(&dir, shelf)
                {
                    eprintln!("保存工作区失败 {e}")
                }
            });
            async move { task.await }
        })
        .detach();
        this
    }
    fn project(&self) -> Option<&Project> {
        self.projects.get(self.current?)
    }
    fn project_mut(&mut self) -> Option<&mut Project> {
        self.projects.get_mut(self.current?)
    }
    fn snapshot(&self) -> Option<(PathBuf, Shelf)> {
        if !self.ready || !self.restore {
            return None;
        }
        Some((
            self.data.clone()?,
            Shelf {
                projects: self.projects.iter().map(Project::snapshot).collect(),
                selected_project: self.project().map(|p| p.root.clone()),
                archived_projects: Some(self.archives.clone()),
                metadata: self.shelf_metadata.clone(),
            },
        ))
    }
    fn quit(&mut self, cx: &mut Context<Self>) {
        if self.files_only {
            if self.project().is_some_and(|p| p.browser.dirty()) {
                self.notice = "有未保存的编辑，请先保存或退出编辑".into();
                cx.notify();
            } else if let Some(owner) = &self.file_owner {
                let _ = owner.update(cx, |a, cx| a.quit(cx));
            }
            return;
        }
        for handle in self.file_windows.values() {
            if handle
                .read(cx)
                .is_ok_and(|a| a.projects.iter().any(|p| p.browser.dirty()))
            {
                let _ = handle.update(cx, |a, w, cx| {
                    w.activate_window();
                    a.notice = "有未保存的编辑，请先保存或退出编辑".into();
                    cx.notify();
                });
                return;
            }
        }
        if let Some(i) = self.projects.iter().position(|p| p.browser.dirty()) {
            self.select(i, cx);
            self.projects[i].files = true;
            self.notice = "有未保存的编辑，请先保存或放弃修改".into();
            cx.notify();
        } else {
            cx.quit()
        }
    }
    fn focus(&mut self, field: Field) {
        if self.field != field {
            self.marked.clear();
            self.input_state = Default::default();
            self.selection = usize::MAX..usize::MAX;
            self.field = field;
            if field != Field::RoomSearch {
                self.room.quick_open_candidates = None;
            }
            if field != Field::Composer {
                self.composer_image_menu = false;
                self.picker = Default::default();
            }
        }
    }

    fn open_slot(&mut self, i: usize, id: Uuid, cx: &mut Context<Self>) {
        if self.projects.get(i).and_then(|p| p.slot(id)).is_none() {
            return;
        }
        // Do not start file, blame or inspector requests for the previous
        // selection only to cancel them in activate() in the same click.
        self.select_project(i, false, cx);
        self.activate(id, cx);
    }
    fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        self.select_project(i, true, cx);
    }
    fn select_project(&mut self, i: usize, restore_view: bool, cx: &mut Context<Self>) {
        if i >= self.projects.len() {
            return;
        }
        if self.current != Some(i)
            && let Some(p) = self.project_mut()
        {
            p.browser.cancel();
            p.inspector.cancel();
            self.language_server.deactivate_project();
        }
        self.current = Some(i);
        self.projects[i].folded = false;
        self.panel = None;
        self.activity_preview = None;
        self.panel_revision.cancel();
        self.notice.clear();
        self.focus(Field::None);
        if self.projects[i].branch.is_empty() && self.projects[i].branch_request.0.is_none() {
            self.branch(i, cx)
        }
        self.discover_history(i, cx);
        if !restore_view {
            return;
        }
        self.sync_inspector(cx);
        if self.projects[i].files && !self.projects[i].browser.loaded {
            self.list(self.projects[i].browser.source.clone(), cx);
        }
        self.load_blame(cx);
        cx.notify();
    }
    fn branch(&mut self, i: usize, cx: &mut Context<Self>) {
        let root = self.projects[i].root.clone();
        let token = self.projects[i].branch_request.next();
        let cancel = token.clone();
        let task = cx.background_spawn(async move {
            workbench_core::branch(&root, &|| cancel.load(Ordering::Acquire)).unwrap_or_default()
        });
        cx.spawn(async move |this, cx| {
            let branch = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.projects.get_mut(i)
                    && p.branch_request.accepts(&token)
                {
                    p.branch_request.cancel();
                    p.branch = branch;
                    cx.notify()
                }
            });
        })
        .detach();
    }
    fn discover_history(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get_mut(i) else {
            return;
        };
        if project.history_loaded || project.history_request.0.is_some() {
            return;
        }
        let root = project.root.clone();
        project.history_error = false;
        let token = project.history_request.next();
        let cancel = token.clone();
        let task = cx.background_spawn(async move {
            let mut rows = store::history_for_project(&root, &|| cancel.load(Ordering::Acquire))?;
            // read_history queries the canonical cwd. Restore the project's spelling for aliases.
            for row in &mut rows {
                row.metadata.insert("cwd".into(), json!(root));
            }
            anyhow::Ok(rows)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(project) = app.projects.get_mut(i) else {
                    return;
                };
                if !project.history_request.accepts(&token) {
                    return;
                }
                project.history_request.cancel();
                match result {
                    Ok(rows) => {
                        project.history_loaded = true;
                        project.merge_history(rows);
                    }
                    Err(error) if error.to_string() != "已取消" => {
                        project.history_loaded = false;
                        project.history_error = true;
                        if app.current == Some(i) {
                            app.notice = format!("读取会话历史失败 · {error}");
                        }
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn choose(&mut self, action: Option<Action>, cx: &mut Context<Self>) {
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("打开项目".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = request.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |app, cx| app.open(path, action, false, cx));
            }
        })
        .detach();
    }
    fn open(&mut self, path: PathBuf, next: Option<Action>, create: bool, cx: &mut Context<Self>) {
        self.open_with_restore(path, next, create, None, cx);
    }
    fn open_with_restore(
        &mut self,
        path: PathBuf,
        next: Option<Action>,
        create: bool,
        pending: Option<PendingArchiveRestore>,
        cx: &mut Context<Self>,
    ) {
        let launcher = (self.panel == Some(Panel::NewProject)).then(|| {
            self.new_project.busy = true;
            self.panel_revision.next()
        });
        let token = self.open_revision.next();
        let cancelled = token.clone();
        let dismissed = launcher.clone();
        let task = cx.background_spawn(async move {
            (|| -> Result<PathBuf> {
                ensure!(
                    !cancelled.load(Ordering::Acquire)
                        && !dismissed.is_some_and(|v| v.load(Ordering::Acquire)),
                    "已取消"
                );
                if create {
                    return new_project::create_directory(&path);
                }
                let root = path.canonicalize()?;
                ensure!(root.is_dir(), "所选项目必须是目录");
                Ok(root)
            })()
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if !app.open_revision.accepts(&token)
                    || launcher.as_ref().is_some_and(|id| {
                        app.panel != Some(Panel::NewProject) || !app.panel_revision.accepts(id)
                    })
                {
                    return;
                }
                if launcher.is_some() {
                    app.new_project.busy = false;
                }
                match result {
                    Ok(root) => {
                        let i = app
                            .projects
                            .iter()
                            .position(|p| p.root == root)
                            .unwrap_or_else(|| {
                                let p = if let Some(i) =
                                    app.archives.iter().position(|s| s.path == root)
                                {
                                    Project::restore(app.archives.remove(i))
                                } else {
                                    Project::new(root.clone())
                                };
                                app.projects.push(p);
                                app.projects.len() - 1
                            });
                        app.filter.clear();
                        app.select(i, cx);
                        match pending {
                            Some(PendingArchiveRestore::Thread(item)) if item.project == root => {
                                app.restore_thread_in_project(i, item.row, cx);
                            }
                            Some(PendingArchiveRestore::Terminal(item)) if item.project == root => {
                                app.restore_terminal_in_project(i, item.tab, cx);
                            }
                            _ => {}
                        }
                        if let Some(action) = next {
                            app.act(action, cx)
                        }
                    }
                    Err(e) if launcher.is_some() => app.new_project.message = Some(e.to_string()),
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        self.notice.clear();
        if !matches!(
            action,
            Action::Panel(_)
                | Action::RoomNew
                | Action::RoomCreate
                | Action::RoomToggleAgentMenu
                | Action::RoomStartAgent(_)
                | Action::RoomInvite
                | Action::RoomInviteSubmit
                | Action::RoomInviteTemplate(_)
                | Action::RoomProfileEdit(_)
                | Action::RoomProfileSubmit
                | Action::RoomProfileReset
                | Action::RoomSaveAgentTemplate
                | Action::RoomSend
                | Action::RoomLoadEarlier
                | Action::RoomLoadMoreTasks
                | Action::RoomReply(_)
                | Action::RoomOpenSession(_)
                | Action::RoomBreadcrumbBack
                | Action::RoomToggleMention
                | Action::RoomMention(_)
                | Action::RoomArtifactLoad(_)
                | Action::RoomArtifactReview(_, _)
                | Action::RoomMemoryResolve(_, _)
                | Action::RoomMemoryRevoke(_)
                | Action::RoomPluginEnabled(_, _)
                | Action::RoomPluginTaskEnabled(_, _)
                | Action::RoomPluginCapability(_, _, _)
                | Action::RoomPluginRollback(_)
                | Action::SystemPermission(_)
                | Action::GitLensHistory
                | Action::GitLensGraph
                | Action::GitLensCompare
                | Action::GitLensCompareRun
                | Action::GitLensCommitDiff(_)
                | Action::ArchiveSlot(_)
                | Action::ArchiveRestoreProject(_)
                | Action::ArchiveRestoreThread(_)
                | Action::ArchiveRestoreTerminal(_)
                | Action::ArchiveDeleteProject(_)
                | Action::ArchiveDeleteThread(_)
                | Action::ArchiveDeleteTerminal(_)
                | Action::ArchiveConfirmDelete
                | Action::ArchiveCancelDelete
        ) {
            self.panel = None;
            self.panel_revision.cancel();
        }
        self.focus(Field::None);
        match action {
            Action::Open => self.choose(None, cx),
            Action::Create => self.show_new_project(cx),
            Action::Sidebar => self.sidebar = !self.sidebar,
            Action::Panel(panel) => self.toggle(panel, cx),
            Action::RoomNew => self.room_new(),
            Action::RoomCreate => self.room_create(cx),
            Action::RoomToggleAgentMenu => {
                self.room_agent_menu = !self.room_agent_menu;
                cx.notify();
            }
            Action::RoomStartAgent(index) => self.room_start_agent(index, cx),
            Action::RoomInvite => self.room_invite(cx),
            Action::RoomInviteSubmit | Action::RoomProfileSubmit => self.room_agent_submit(cx),
            Action::RoomInviteTemplate(index) => self.room_choose_agent_template(index, cx),
            Action::RoomProfileEdit(index) => self.room_edit_agent_profile(index, cx),
            Action::RoomProfileReset => self.room_reset_agent_profile(cx),
            Action::RoomSaveAgentTemplate => self.room_save_agent_template(cx),
            Action::RoomSend => self.room_send(cx),
            Action::RoomLoadEarlier => self.room_load_earlier_messages(cx),
            Action::RoomLoadMoreTasks => self.room_load_more_tasks(cx),
            Action::RoomReply(index) => {
                self.room_reply(index, cx);
            }
            Action::RoomOpenSession(index) => self.room_open_session(index, cx),
            Action::RoomBreadcrumbBack => self.room_breadcrumb_back(cx),
            Action::RoomToggleMention => {
                self.room_mention_picker_open = !self.room_mention_picker_open;
                self.room_mention_query.clear();
                cx.notify();
            }
            Action::RoomMention(index) => {
                self.room_mention(index, cx);
            }
            Action::RoomArtifactLoad(index) => self.room_load_artifact(index, cx),
            Action::RoomArtifactReview(index, result) => {
                self.room_review_artifact(index, result, cx)
            }
            Action::RoomMemoryResolve(index, status) => self.room_resolve_memory(index, status, cx),
            Action::RoomMemoryRevoke(index) => self.room_revoke_memory(index, cx),
            Action::RoomPluginEnabled(index, enabled) => {
                self.room_plugin_enabled(index, enabled, cx)
            }
            Action::RoomPluginTaskEnabled(index, enabled) => {
                self.room_plugin_task_enabled(index, enabled, cx)
            }
            Action::RoomPluginCapability(plugin, capability, enabled) => {
                self.room_plugin_capability(plugin, capability, enabled, cx)
            }
            Action::RoomPluginRollback(index) => self.room_plugin_rollback(index, cx),
            Action::SystemPermission(permission) => match permission {
                SystemPermissionAction::Refresh => self.refresh_system_permissions(cx),
                SystemPermissionAction::RequestNotifications => {
                    self.request_system_notifications(cx)
                }
                _ => self.open_system_preferences(permission),
            },
            Action::GitLensHistory => self.gitlens_history(false, cx),
            Action::GitLensGraph => self.gitlens_history(true, cx),
            Action::GitLensCompare => self.gitlens_compare(cx),
            Action::GitLensCompareRun => self.gitlens_compare_run(cx),
            Action::GitLensCommitDiff(index) => self.gitlens_commit_diff(index, cx),
            Action::ArchiveProject => self.archive_current(cx),
            Action::ArchiveSlot(id) => self.archive_slot(id, cx),
            Action::ArchiveRestoreProject(index) => self.restore_archived_project(index, cx),
            Action::ArchiveRestoreThread(index) => self.restore_archived_thread(index, cx),
            Action::ArchiveRestoreTerminal(index) => self.restore_archived_terminal(index, cx),
            Action::ArchiveDeleteProject(index) => {
                self.archive_delete = self
                    .archives
                    .get(index)
                    .map(|p| ArchiveDeleteTarget::Project(p.path.clone()));
            }
            Action::ArchiveDeleteThread(index) => {
                self.archive_delete = self
                    .archived_threads()
                    .into_iter()
                    .nth(index)
                    .map(ArchiveDeleteTarget::Thread);
            }
            Action::ArchiveDeleteTerminal(index) => {
                self.archive_delete = self
                    .archived_terminals()
                    .into_iter()
                    .nth(index)
                    .map(ArchiveDeleteTarget::Terminal);
            }
            Action::ArchiveConfirmDelete => self.confirm_archive_delete(cx),
            Action::ArchiveCancelDelete => self.archive_delete = None,
            Action::CopySessionId => {
                if let Some(id) = self.project().and_then(Project::active).map(Slot::key) {
                    cx.write_to_clipboard(ClipboardItem::new_string(id));
                    self.notice = "已复制会话 ID".into();
                }
            }
            Action::Home => {
                if let Some(p) = self.project_mut() {
                    p.files = false;
                    p.selected = None;
                    p.browser.cancel()
                }
            }
            _ if self.current.is_none() => self.choose(Some(action), cx),
            Action::Find(contents) => {
                let p = self.project_mut().unwrap();
                p.files = true;
                p.browser.contents = contents;
                p.browser.quick_open = !contents;
                p.browser.query.clear();
                p.browser.collapsed = false;
                let range = 0..0;
                self.focus(Field::Find);
                self.selection = range;
                self.search(cx)
            }
            Action::Files | Action::Changes => {
                let p = self.project_mut().unwrap();
                let changes = matches!(action, Action::Changes);
                if (p.files || changes) && p.browser.dirty() {
                    self.notice = "有未保存的编辑，请先保存或退出编辑".into();
                    cx.notify();
                    return;
                }
                if p.files && !changes {
                    p.files = false;
                    p.browser.editor = None;
                    p.browser.document = None;
                    p.browser.blame = None;
                    p.browser.find = Default::default();
                    p.browser.reading.cancel();
                    p.browser.cancel()
                } else {
                    p.files = true;
                    p.browser.tree.invalidate();
                    let source = if changes {
                        Source::Changes
                    } else {
                        p.browser.source.clone()
                    };
                    self.list(source, cx)
                }
            }
            Action::Launch(i) => self.launch(i, false, cx),
            Action::NewChat => {
                if self.current.is_none() {
                    self.choose(Some(Action::NewChat), cx);
                    return;
                }
                let p = self.project_mut().unwrap();
                let slot = Slot::new(Kind::Chat(Chat::default()));
                let id = slot.id;
                p.slots.push(slot);
                self.activate(id, cx)
            }
            Action::Split => {
                let p = self.project_mut().unwrap();
                if p.split_open {
                    p.split_open = false;
                    let primary = if p.files {
                        Field::None
                    } else {
                        match p.active() {
                            Some(Slot {
                                id,
                                kind: Kind::Cli(..),
                                ..
                            }) => Field::Terminal(*id),
                            _ => Field::Composer,
                        }
                    };
                    self.focus(primary);
                } else if let Some(id) = p.split {
                    self.activate(id, cx)
                } else {
                    self.launch(2, true, cx)
                }
            }
            Action::Step(delta) => {
                if let Some(id) = self.project().and_then(|p| p.adjacent_session(delta)) {
                    self.activate(id, cx)
                }
            }
            Action::Focus => {
                if let Some(id) = self.project().and_then(|p| p.selected) {
                    self.activate(id, cx)
                } else {
                    self.focus(Field::Composer)
                }
            }
            Action::CloseTab => {
                let p = self.project_mut().unwrap();
                if p.files {
                    p.files = false;
                    p.browser.cancel()
                } else if let Some(id) = p.selected {
                    self.close_session(
                        self.current.unwrap(),
                        session_actions::EntryId::Live(id),
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }
    fn palette(&self) -> palette::Palette {
        let mut list =
            palette::Palette::new(self.current.is_some(), &self.command, self.command_cursor);
        list.placeholder &= self.marked.is_empty();
        list.hovered = self.command_hover;
        list.offset = -f32::from(self.command_scroll.offset().y);
        list
    }
    fn show_settings(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Commands) {
            self.panel = None;
        }
        if self.opening_settings {
            return;
        }
        if let Some(handle) = self.settings_window
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        self.opening_settings = true;
        let app = cx.entity();
        let bounds = Bounds::centered(None, size(px(1080.), px(760.)), cx);
        let task = cx.open_window(
            WindowOptions {
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Nullwave 设置".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(980.), px(660.))),
                use_display_p3: false,
                ..Default::default()
            },
            move |window, cx| {
                let owner = app.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    let _ = owner.update(cx, |a, cx| a.close_preferences(cx));
                    true
                });
                app.update(cx, |a, cx| {
                    a.settings_window = Some(window.window_handle());
                    window.focus(&a.focus, cx);
                    cx.notify();
                });
                app
            },
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |a, cx| {
                a.opening_settings = false;
                if let Err(error) = result {
                    a.notice = format!("无法打开设置 · {error}");
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn toggle(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if panel == Panel::Settings {
            self.show_settings(cx);
            return;
        }
        if self.panel == Some(Panel::SessionUsage)
            && panel != Panel::SessionUsage
            && let Some(project) = self.project_mut()
        {
            project.inspector.cancel_usage();
        }
        self.archive_delete = None;
        self.panel_revision.cancel();
        self.room_message_revision.cancel();
        self.room_task_revision.cancel();
        self.room_loading_more_messages = false;
        self.room_loading_more_tasks = false;
        self.room_refresh.cancel();
        self.room.opening = None;
        self.room.loading = false;
        self.room.pending.clear();
        self.collaboration_usage.clear();
        self.usage = Default::default();
        if self.panel == Some(panel) {
            if panel == Panel::SessionUsage
                && let Some(project) = self.project_mut()
            {
                project.inspector.cancel_usage();
            }
            self.panel = None;
            self.schedule.close();
            self.room_form = false;
            self.focus(Field::None);
            return;
        }
        self.panel = Some(panel);
        if panel == Panel::Resources {
            self.monitor_resources(cx);
        } else if panel == Panel::Summary {
            self.load_summary(cx);
        } else if panel == Panel::SessionUsage {
            self.refresh_session_usage(cx);
        } else if panel == Panel::Handoff {
            self.prepare_handoff();
        }
        if panel == Panel::Overview {
            self.overview_filter = OverviewFilter::All;
            self.overview_scroll = Default::default();
        }
        if panel == Panel::Tools {
            self.wheel_origin = None;
            self.tool_cursor = 0;
        }
        if panel == Panel::Commands {
            self.command.clear();
            self.command_cursor = 1;
            self.command_hover = None;
            self.command_scroll = Default::default();
            self.focus(Field::Command)
        }
        if panel == Panel::Scheduled {
            self.schedule.close();
            self.schedule.scope = None;
            self.schedule_tab = ScheduleTab::Tasks;
        } else if panel == Panel::Room {
            self.sync_collaboration_policy(cx);
            self.refresh_room(cx);
        } else if panel == Panel::Usage {
            self.refresh_usage(cx);
        }
    }

    fn sync_collaboration_policy(&mut self, cx: &mut Context<Self>) {
        let (Some(dir), Some(project)) =
            (self.data.clone(), self.project().map(|p| p.root.clone()))
        else {
            return;
        };
        let values = store::collaboration_policy_values();
        let token = self.policy_sync.next();
        let worker_token = token.clone();
        let task = cx.background_spawn(async move {
            if worker_token.load(Ordering::Acquire) {
                return Ok(());
            }
            store::collaboration_set_policy(&dir, &project, values)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.policy_sync.accepts(&token) {
                    if let Err(error) = result {
                        app.notice = format!("无法应用任务协作室策略 · {error}");
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn refresh_system_permissions(&mut self, cx: &mut Context<Self>) {
        self.notification_permission = SystemPermissionStatus::Checking;
        self.screen_capture_permission = if objc2_core_graphics::CGPreflightScreenCaptureAccess() {
            SystemPermissionStatus::Allowed
        } else {
            SystemPermissionStatus::Needed
        };
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let (sender, receiver) = async_channel::bounded(1);
        let callback = block2::RcBlock::new(
            move |settings: std::ptr::NonNull<objc2_user_notifications::UNNotificationSettings>| {
                // SAFETY: UserNotifications supplies a live settings object for this callback.
                let status = unsafe { settings.as_ref() }.authorizationStatus();
                let _ = sender.try_send(status);
            },
        );
        center.getNotificationSettingsWithCompletionHandler(&callback);
        cx.spawn(async move |this, cx| {
            let Ok(status) = receiver.recv().await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.notification_permission = match status {
                    UNAuthorizationStatus::Authorized
                    | UNAuthorizationStatus::Provisional
                    | UNAuthorizationStatus::Ephemeral => SystemPermissionStatus::Allowed,
                    UNAuthorizationStatus::NotDetermined => SystemPermissionStatus::NotRequested,
                    _ => SystemPermissionStatus::Needed,
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn request_system_notifications(&mut self, cx: &mut Context<Self>) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let (sender, receiver) = async_channel::bounded(1);
        let callback = block2::RcBlock::new(
            move |_: objc2::runtime::Bool, _: *mut objc2_foundation::NSError| {
                let _ = sender.try_send(());
            },
        );
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert
                | UNAuthorizationOptions::Sound
                | UNAuthorizationOptions::Badge,
            &callback,
        );
        cx.spawn(async move |this, cx| {
            let _ = receiver.recv().await;
            let _ = this.update(cx, |app, cx| app.refresh_system_permissions(cx));
        })
        .detach();
    }

    fn open_system_preferences(&mut self, pane: SystemPermissionAction) {
        let bundle_id = NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|value| value.to_string())
            .unwrap_or_default();
        let address = match pane {
            SystemPermissionAction::OpenNotifications => format!(
                "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={bundle_id}"
            ),
            SystemPermissionAction::OpenFiles => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles".into()
            }
            SystemPermissionAction::OpenScreenCapture => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
                    .into()
            }
            _ => return,
        };
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(&address)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn set_gitlens_preference(&mut self, key: &'static str, enabled: bool, cx: &mut Context<Self>) {
        store::set_flag(&format!("nullwave.plugin.gitLens.{key}"), enabled);
        if key == "enabled" || key == "blame" {
            for p in &mut self.projects {
                let b = &mut p.browser;
                b.blaming.cancel();
                b.blame = None;
                b.blame_popup = None;
                if key == "enabled" && !enabled {
                    b.close_lens();
                }
            }
            self.load_blame(cx);
        }
        cx.notify();
    }

    fn refresh_agents(&mut self, cx: &mut Context<Self>) {
        if self.agent_scan_busy {
            return;
        }
        self.agent_scan_busy = true;
        self.agent_checks = TOOLS
            .iter()
            .filter(|t| t.0 != "shell")
            .map(|t| (t.0, Arc::new(AtomicBool::new(false))))
            .collect();
        let checks = self.agent_checks.clone();
        let task = cx.background_spawn(async move { terminal::scan_agents(&checks) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.agent_scan_busy = false;
                match result {
                    Ok(mut rows) => {
                        app.agent_checked = Some(jiff::Zoned::now().strftime("%H:%M").to_string());
                        rows.retain(|r| app.agent_checks.contains_key(r.id.as_str()));
                        app.agent_installations
                            .retain(|r| !app.agent_checks.contains_key(r.id.as_str()));
                        app.agent_installations.extend(rows);
                        for (index, (id, _, _)) in TOOLS.iter().enumerate() {
                            if !app.agent_checks.contains_key(id) {
                                continue;
                            }
                            let selected = store::string(&format!("nullwave.agent.path.{id}"));
                            app.tools[index] = selected
                                .filter(|path| {
                                    app.agent_installations.iter().any(|row| {
                                        row.id == *id
                                            && row.path.as_ref().is_some_and(|candidate| {
                                                candidate.to_string_lossy() == path.as_str()
                                            })
                                    })
                                })
                                .map(PathBuf::from)
                                .or_else(|| {
                                    app.agent_installations
                                        .iter()
                                        .find(|row| row.id == *id)
                                        .and_then(|row| row.path.clone())
                                });
                        }
                        app.notice = "已检查本机 Agent 版本与安装路径".into();
                    }
                    Err(error) => app.notice = format!("检查 Agent 失败 · {error}"),
                }
                app.agent_checks.clear();
                if std::mem::take(&mut app.agent_recheck) {
                    app.refresh_agents(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_agent_path(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("添加版本".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match request.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.notice = format!("无法选择 Agent 路径 · {error}");
                        cx.notify();
                    });
                    return;
                }
                Ok(Ok(None)) | Err(_) => None,
            };
            let Some(path) = path else { return };
            let task = cx.background_spawn(async move { store::add_agent_path(id, &path) });
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(path) => {
                        app.rescan_agents(cx);
                        app.notice = format!("已添加 {} 的安装路径", path.display());
                    }
                    Err(error) => app.notice = format!("无法添加 Agent 路径 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_agent_tool(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !terminal::supports_automatic_install(id) {
            self.agent_status.insert(
                id.to_owned(),
                match terminal::open_agent_guide(id) {
                    Ok(()) => "已打开官方安装说明".into(),
                    Err(error) => format!("无法打开安装说明 · {error}"),
                },
            );
            cx.notify();
            return;
        }
        self.update_all_agents(vec![id], cx)
    }
    fn rescan_agents(&mut self, cx: &mut Context<Self>) {
        if self.agent_scan_busy {
            self.agent_recheck = true
        } else {
            self.refresh_agents(cx)
        }
    }
    fn cancel_agent(&mut self, id: &str) {
        if let Some(t) = self.agent_busy.get(id) {
            t.store(true, Ordering::Release);
        }
        if let Some(t) = self.agent_checks.remove(id) {
            t.store(true, Ordering::Release);
        }
        self.agent_status.remove(id);
    }
    fn update_all_agents(&mut self, ids: Vec<&'static str>, cx: &mut Context<Self>) {
        let mut pending = Vec::new();
        for id in ids {
            if self.agent_busy.contains_key(id)
                || self.agent_checks.contains_key(id)
                || !terminal::supports_automatic_install(id)
            {
                continue;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            self.agent_busy.insert(id, cancel.clone());
            self.agent_status
                .insert(id.to_owned(), "等待安装或升级…".into());
            pending.push((id, cancel));
        }
        if pending.is_empty() {
            return;
        }
        cx.spawn(async move |app, cx| {
            let mut changed = false;
            for (id, cancel) in pending {
                let token = cancel.clone();
                let result = cx
                    .background_spawn(async move { terminal::install_agent(id, &token) })
                    .await;
                if app
                    .update(cx, |a, cx| {
                        a.agent_busy.remove(id);
                        if !cancel.load(Ordering::Acquire) {
                            match result {
                                Ok(path) => {
                                    store::set_string(
                                        &format!("nullwave.agent.path.{id}"),
                                        &path.to_string_lossy(),
                                    );
                                    a.agent_status.remove(id);
                                    changed = true;
                                }
                                Err(e) => {
                                    a.agent_status.insert(id.into(), e.to_string());
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            if changed {
                let _ = app.update(cx, |a, cx| a.rescan_agents(cx));
            }
        })
        .detach();
    }
    fn change_channel(&mut self, project: Option<PathBuf>, task: Option<String>) {
        if (self.room_project.as_ref(), self.room_task_id.as_ref())
            == (project.as_ref(), task.as_ref())
        {
            return;
        }
        let project_changed = self.room_project.as_ref() != project.as_ref();
        if let (Some(root), Some(id)) = (self.room_project.take(), self.room_task_id.take()) {
            let draft = RoomDraft {
                message: std::mem::take(&mut self.room_message),
                reply: self.room_reply_to_id.take(),
                mentions: std::mem::take(&mut self.room_mentions),
            };
            if !draft.message.is_empty() || draft.reply.is_some() || !draft.mentions.is_empty() {
                self.room_drafts.insert((root, id), draft);
            }
        }
        if project_changed {
            self.collaboration.clear();
            self.room = Default::default();
            self.room_task_revision.cancel();
            self.room_loading_more_tasks = false;
        }
        self.room_refresh.cancel();
        self.room_message_revision.cancel();
        self.room_prepend_height = None;
        self.room_has_more_messages = false;
        self.room_loading_more_messages = false;
        self.collaboration_snapshot = None;
        self.room.inbox = Default::default();
        self.room.timeline_page = 0;
        self.room.relation_page = 0;
        self.room.member_page = 0;
        self.room.artifact_page = 0;
        self.room.memory_pending_page = 0;
        self.room.memory_active_page = 0;
        self.room.package_page = 0;
        self.room.open_artifact = None;
        self.room.docs.clear();
        self.room.page_docs.clear();
        self.room.pages.clear();
        self.room.page_loading.clear();
        self.room.pending.clear();
        self.room.opening = None;
        self.room.error = None;
        self.room.loading = false;
        if project_changed {
            self.room_form = false;
        }
        if task.is_some() {
            self.room_section = RoomSection::Discussion;
        }
        self.room_project = project;
        self.room_task_id = task;
        let draft = self
            .room_project
            .clone()
            .zip(self.room_task_id.clone())
            .and_then(|key| self.room_drafts.remove(&key))
            .unwrap_or_default();
        self.room_message = draft.message;
        self.room_reply_to_id = draft.reply;
        self.room_mentions = draft.mentions;
        self.room_mention_picker_open = false;
        self.room_mention_query.clear();
        self.room_agent_menu = false;
        self.room_invite_form = false;
        self.room_artifact_details.clear();
        self.room_review_comment.clear();
        self.room_scroll = Default::default();
        self.focus(Field::None);
    }
    fn refresh_room(&mut self, cx: &mut Context<Self>) {
        let project = self.project().map(|p| p.root.clone());
        if self.room_project != project {
            self.change_channel(project, None);
            self.room_section = RoomSection::Tasks;
        }
        let Some(dir) = self.data.clone() else { return };
        let Some(root) = self.project().map(|p| p.root.clone()) else {
            return;
        };
        let selected_task = self.room_task_id.clone();
        // A refresh must not invalidate a send or an outstanding history page.
        self.room.loading = true;
        self.room.error = None;
        let token = self.room_refresh.next();
        let cancelled = token.clone();
        let expected_task = selected_task.clone();
        let expected = root.clone();
        let task = cx.background_spawn(async move {
            if cancelled.load(Ordering::Acquire) {
                anyhow::bail!("已取消");
            }
            store::collaboration_snapshot(&dir, &root, selected_task.as_deref()).map(|snapshot| {
                let docs = room::preview(&snapshot.messages, &cancelled);
                let rows: Vec<_> = snapshot.tasks.iter().map(store::task_row).collect();
                let inbox = room::Inbox::new(&snapshot, &rows);
                (snapshot, docs, rows, inbox)
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ =
                this.update(cx, |app, cx| {
                    if app.panel == Some(Panel::Room)
                        && app.room_refresh.accepts(&token)
                        && app.room_task_id == expected_task
                        && app
                            .project()
                            .is_some_and(|project| project.root == expected)
                    {
                        app.room.loading = false;
                        match result {
                            Ok((mut snapshot, docs, mut rows, inbox)) => {
                                let selected = app
                                    .room_task_id
                                    .clone()
                                    .or_else(|| rows.first().map(|r| r.id.clone()));
                                let section = app.room_section;
                                app.change_channel(Some(expected), selected);
                                app.room_section = section;
                                if app.room.paged {
                                    let ids = rows
                                        .iter()
                                        .map(|r| r.id.clone())
                                        .collect::<std::collections::HashSet<_>>();
                                    rows.extend(
                                        app.collaboration
                                            .drain(..)
                                            .filter(|row| !ids.contains(&row.id)),
                                    );
                                } else {
                                    app.room.cursor = snapshot.task_cursor.take();
                                }
                                app.collaboration = rows;
                                if app.room.task_cursor.as_ref().is_none_or(|id| {
                                    !app.collaboration.iter().any(|row| &row.id == id)
                                }) {
                                    app.room.task_cursor = app.room_task_id.clone().or_else(|| {
                                        app.collaboration.first().map(|row| row.id.clone())
                                    });
                                }
                                app.room.docs.extend(docs);
                                let follow = app.collaboration_snapshot.is_none()
                                    || near_bottom(&app.room_scroll);
                                let previous = app
                                    .collaboration_snapshot
                                    .take()
                                    .map(|s| s.messages)
                                    .unwrap_or_default();
                                app.room_has_more_messages = merge_messages(
                                    &mut snapshot.messages,
                                    previous,
                                    app.room_has_more_messages,
                                );
                                let keep = snapshot
                                    .messages
                                    .iter()
                                    .filter_map(|m| m["id"].as_str())
                                    .collect::<std::collections::HashSet<_>>();
                                app.room.docs.retain(|id, _| keep.contains(id.as_str()));
                                app.room
                                    .page_docs
                                    .retain(|(id, _), _| keep.contains(id.as_str()));
                                app.room.pages.retain(|id, _| keep.contains(id.as_str()));
                                app.room
                                    .page_loading
                                    .retain(|(id, _)| keep.contains(id.as_str()));
                                app.room.inbox = inbox;
                                app.collaboration_snapshot = Some(snapshot);
                                if let Some(id) = app.room.open_artifact.take()
                                    && app.room_section == RoomSection::Artifacts
                                    && let Some(i) =
                                        app.collaboration_snapshot.as_ref().and_then(|s| {
                                            s.artifacts.iter().position(|v| v["id"] == id)
                                        })
                                {
                                    app.room_load_artifact(i, cx);
                                }
                                app.room_finish_open(cx);
                                if follow
                                    && !app.room_loading_more_messages
                                    && app.room_prepend_height.is_none()
                                {
                                    app.room_scroll.scroll_to_bottom();
                                }
                            }
                            Err(error) => {
                                app.room.opening = None;
                                app.room.error = Some(format!("读取协作工作区失败 · {error}"));
                            }
                        }
                        cx.notify();
                    }
                });
        })
        .detach();
    }

    fn room_navigate(&mut self, section: RoomSection, cx: &mut Context<Self>) {
        self.room.opening = None;
        self.focus(Field::None);
        self.room.quick_open_candidates = None;
        self.room_section = section;
        self.room_agent_menu = false;
        self.room_mention_picker_open = false;
        cx.notify();
    }
    pub(super) fn room_open_project(&mut self, instance: Uuid, cx: &mut Context<Self>) {
        let Some(index) = self
            .projects
            .iter()
            .position(|project| project.instance == instance)
        else {
            return;
        };
        self.select(index, cx);
        self.panel = Some(Panel::Room);
        self.room_section = RoomSection::Tasks;
        self.focus(Field::None);
        self.refresh_room(cx);
        cx.notify();
    }
    fn room_new(&mut self) {
        if self.project().is_none() {
            self.notice = "请先打开项目再创建协作任务".into();
            return;
        }
        self.room_form = true;
        self.room_title.clear();
        self.room_objective.clear();
        self.room_success.clear();
        self.room_formal = true;
        self.room_required_artifacts = 1 << 2;
        self.room_risk = "normal".into();
        self.room_workspace_mode = "shared_write".into();
        self.room_worktree_enabled = false;
        self.room_auto_complete_allowed = store::flag("nullwave.collaboration.autoComplete", false);
        self.selection = 0..0;
        self.focus(Field::RoomTitle);
    }

    fn room_load_more_tasks(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.room.cursor.clone() else {
            return;
        };
        if self.room_loading_more_tasks {
            return;
        }
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存协作数据".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let expected_root = root.clone();
        let expected_cursor = cursor.clone();
        let token = self.room_task_revision.next();
        self.room_loading_more_tasks = true;
        let task =
            cx.background_spawn(async move { store::collaboration_tasks(&dir, &root, &cursor) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room)
                    || !app.room_task_revision.accepts(&token)
                    || !app
                        .project()
                        .is_some_and(|project| project.root == expected_root)
                {
                    return;
                }
                app.room_loading_more_tasks = false;
                match result {
                    Ok((rows, next)) => {
                        if app.room.cursor.as_ref() != Some(&expected_cursor) {
                            cx.notify();
                            return;
                        }
                        app.room.paged = true;
                        app.room.cursor = next;
                        let known = app
                            .collaboration
                            .iter()
                            .map(|task| task.id.clone())
                            .collect::<std::collections::HashSet<_>>();
                        app.collaboration.extend(
                            rows.into_iter()
                                .filter(|task| !known.contains(task.id.as_str())),
                        );
                    }
                    Err(error) => app.notice = format!("加载更多任务失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_start_task(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(task_id) = self.collaboration.get(index).map(|task| task.id.clone()) else {
            return;
        };
        self.room_start_task_id(task_id, None, cx);
    }

    fn room_queue_agent_reply(
        &mut self,
        task_id: String,
        agent_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.collaboration.iter().any(|task| {
            task.id == task_id && !matches!(task.status.as_str(), "planning" | "collaborating")
        }) {
            self.notice = "该任务当前状态不接收新的 Agent 运行，消息已保留在频道".into();
            cx.notify();
            return;
        }
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let active = self
            .projects
            .iter()
            .find(|project| project.root == root)
            .is_some_and(|project| {
                project.slots.iter().any(|slot| {
                    slot.collaboration_run.as_ref().is_some_and(|run| {
                        collaboration_run_matches(run, &task_id, agent_id.as_deref())
                    })
                })
            })
            || self
                .room_starting_agent_tasks
                .iter()
                .any(|(project, task, starting_agent)| {
                    project == &root
                        && task == &task_id
                        && agent_id
                            .as_ref()
                            .is_none_or(|agent_id| starting_agent.as_ref() == Some(agent_id))
                });
        if active {
            self.room_pending_agent_tasks
                .insert((root, task_id, agent_id));
            self.notice = "消息已加入频道，当前 Agent 运行结束后会继续处理".into();
            cx.notify();
            return;
        }
        if let Some(index) = self
            .collaboration
            .iter()
            .position(|task| task.id == task_id)
        {
            if let Some(agent_id) = agent_id {
                self.room_start_task_id(task_id, Some(agent_id), cx);
            } else {
                self.room_start_task(index, cx);
            }
        }
    }

    fn room_queue_agent_replies(
        &mut self,
        task_id: String,
        agent_ids: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.collaboration.iter().any(|task| {
            task.id == task_id && !matches!(task.status.as_str(), "planning" | "collaborating")
        }) {
            self.notice = "该任务当前状态不接收新的 Agent 运行，消息已保留在频道".into();
            cx.notify();
            return;
        }
        if agent_ids.is_empty() {
            self.room_queue_agent_reply(task_id, None, cx);
        } else {
            for agent_id in agent_ids {
                self.room_queue_agent_reply(task_id.clone(), Some(agent_id), cx);
            }
        }
    }

    fn room_start_next_pending(&mut self, root: &PathBuf, task_id: &str, cx: &mut Context<Self>) {
        if !self.project().is_some_and(|project| &project.root == root) {
            return;
        }
        let mut pending = self
            .room_pending_agent_tasks
            .iter()
            .filter(|(project, task, _)| project == root && task == task_id)
            .cloned()
            .collect::<Vec<_>>();
        pending.sort_by_key(|(_, _, agent_id)| agent_id.clone());
        for pending in pending {
            self.room_pending_agent_tasks.remove(&pending);
            let (_, task_id, agent_id) = pending;
            self.room_queue_agent_reply(task_id.clone(), agent_id, cx);
        }
    }

    fn room_start_agent(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(task_id) = self.room_task_id.clone() else {
            self.notice = "请先选择任务频道".into();
            self.room_agent_menu = false;
            return;
        };
        let Some(agent_id) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.agents.get(index))
            .and_then(|agent| agent["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.room_agent_menu = false;
        self.room_start_task_id(task_id, Some(agent_id), cx);
    }

    fn room_start_task_id(
        &mut self,
        task_id: String,
        agent_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存协作任务".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            self.notice = "请先打开项目再启动 Agent".into();
            return;
        };
        let already_running = self
            .projects
            .iter()
            .find(|project| project.root == root)
            .is_some_and(|project| {
                project.slots.iter().any(|slot| {
                    slot.collaboration_run.as_ref().is_some_and(|run| {
                        collaboration_run_matches(run, &task_id, agent_id.as_deref())
                    })
                })
            })
            || self
                .room_starting_agent_tasks
                .iter()
                .any(|(project, task, starting_agent)| {
                    project == &root
                        && task == &task_id
                        && agent_id
                            .as_ref()
                            .is_none_or(|agent_id| starting_agent.as_ref() == Some(agent_id))
                });
        if already_running {
            self.notice = "该 Agent 已有运行任务".into();
            return;
        }
        let reservation = (root.clone(), task_id.clone(), agent_id.clone());
        self.room_starting_agent_tasks.insert(reservation.clone());
        let run_task_id = task_id.clone();
        let expected_root = root.clone();
        let task = cx.background_spawn(async move {
            store::collaboration_start_run(&dir, &root, &task_id, agent_id.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(project_index) = app
                    .projects
                    .iter()
                    .position(|project| project.root == expected_root)
                else {
                    app.room_starting_agent_tasks.remove(&reservation);
                    if let Ok(run) = result {
                        app.finish_collaboration_run(
                            expected_root.clone(),
                            CollaborationRunLink {
                                run_id: run.run_id,
                                task_id: run.task_id,
                                agent_id: run.agent_id,
                                workspace_mode: run.workspace_mode,
                                file_write_mode: run.file_write_mode,
                                finished: false,
                            },
                            "failed",
                            json!({"error": "项目已关闭，无法打开 Agent 会话"}),
                            cx,
                        );
                    }
                    return;
                };
                let run = match result {
                    Ok(run) => {
                        app.room_starting_agent_tasks.remove(&reservation);
                        run
                    }
                    Err(error) => {
                        app.room_starting_agent_tasks.remove(&reservation);
                        app.notice = format!("启动 Agent 失败 · {error}");
                        app.room_start_next_pending(&expected_root, &run_task_id, cx);
                        cx.notify();
                        return;
                    }
                };
                let execution_root = run
                    .worktree_path
                    .clone()
                    .unwrap_or_else(|| expected_root.clone());
                let mut prompt = format!(
                    "你是 Nullwave 任务协作室中的 {} Agent。角色能力说明如下。\n{}\n\n任务「{}」\n目标：{}\n任务类型：{}\n成功条件：{}\n必需产物：{}\n工作区模式：{}\n项目路径：{}\n\n最近频道讨论：\n{}\n\n请先查看项目现状，再按任务目标完成工作。遵守项目中的 AGENTS.md 规则和当前会话权限，不执行与任务无关的操作。完成后给出具体改动、验证结果和未完成事项。",
                    run.agent_role,
                    run.agent_capability,
                    run.task_title,
                    run.objective,
                    run.task_kind,
                    if run.success_conditions.is_empty() {
                        "未指定".to_owned()
                    } else {
                        run.success_conditions.join("、")
                    },
                    if run.required_artifacts.is_empty() {
                        "无".to_owned()
                    } else {
                        run.required_artifacts.join("、")
                    },
                    run.workspace_mode,
                    execution_root.display(),
                    run.recent_messages
                        .iter()
                        .map(|message| {
                            format!(
                                "{}：{}",
                                message["senderId"].as_str().unwrap_or("Agent"),
                                message["content"].as_str().unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
                prompt.truncate(prompt.floor_char_boundary(60_000));
                prompt.push_str(&format!("\n\n当前任务 ID {}，Agent ID {}，运行 ID {}。通过 codex_tui 查看协作快照、发消息并提交所需产物。执行有副作用的操作前用 request_collaboration_action 核对策略，只能在获准后执行。",run.task_id,run.agent_id,run.run_id));
                let run_link = CollaborationRunLink {
                    run_id: run.run_id,
                    task_id: run.task_id,
                    agent_id: run.agent_id,
                    workspace_mode: run.workspace_mode.clone(),
                    file_write_mode: run.file_write_mode.clone(),
                    finished: false,
                };
                let title = format!("{} · {}", run.agent_name, run.task_title);
                let mut slot = Slot::new(Kind::Chat(Chat {
                    agent: schedule::Agent::Codex,
                    title,
                    ..Default::default()
                }));
                slot.execution_root = Some(execution_root);
                slot.collaboration_run = Some(run_link.clone());
                let slot_id = slot.id;
                app.projects[project_index].slots.push(slot);
                app.projects[project_index].selected = Some(slot_id);
                if app.current == Some(project_index) {
                    app.activate(slot_id, cx);
                }
                if let Err(error) = app.request_slot(
                    slot_id,
                    Some(Request::Scheduled(prompt, run.model.clone(), None)),
                    cx,
                ) {
                    app.notice = format!("Agent 会话启动失败 · {error}");
                    app.finish_collaboration_run(
                        expected_root.clone(),
                        run_link,
                        "failed",
                        json!({"error": error.to_string()}),
                        cx,
                    );
                } else {
                    if app.current == Some(project_index) {
                        app.notice = format!("已启动 {}", run.agent_name);
                        if app.panel == Some(Panel::Room) {
                            app.refresh_room(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_collaboration_run(
        &mut self,
        project: PathBuf,
        run: CollaborationRunLink,
        status: &'static str,
        output: Value,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.data.clone() else { return };
        let task_id = run.task_id.clone();
        let run_id = run.run_id.clone();
        let thread_id = self
            .projects
            .iter()
            .find(|candidate| candidate.root == project)
            .and_then(|candidate| {
                candidate.slots.iter().find_map(|slot| {
                    (slot
                        .collaboration_run
                        .as_ref()
                        .is_some_and(|current| current.run_id == run_id))
                    .then(|| match &slot.kind {
                        Kind::Chat(chat) => chat.id.clone(),
                        Kind::Cli(..) => None,
                    })
                    .flatten()
                })
            });
        let completed_project = project.clone();
        let completed_task_id = task_id.clone();
        let task = cx.background_spawn(async move {
            store::collaboration_finish_run(
                &dir,
                &project,
                &run.run_id,
                &task_id,
                status,
                &run.agent_id,
                thread_id.as_deref(),
                output,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Err(error) = result {
                    app.notice = format!("更新 Agent 运行状态失败 · {error}");
                } else if app.panel == Some(Panel::Room)
                    && app
                        .project()
                        .is_some_and(|project| project.root == completed_project)
                {
                    app.refresh_room(cx);
                }
                app.room_start_next_pending(&completed_project, &completed_task_id, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn room_create(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存协作任务".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            self.notice = "请先打开项目再创建协作任务".into();
            return;
        };
        let title = self.room_title.trim().to_owned();
        let objective = self.room_objective.trim().to_owned();
        if title.is_empty() || objective.is_empty() {
            self.notice = "请填写任务标题和目标".into();
            return;
        }
        let success_conditions = self
            .room_success
            .split([',', '，', '\n'])
            .map(str::trim)
            .filter(|condition| !condition.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let artifact_ids = [
            "requirement",
            "architecture",
            "code_change",
            "test_report",
            "security_report",
            "research",
            "release",
            "retrospective",
            "generic",
        ];
        let required_artifacts = artifact_ids
            .into_iter()
            .enumerate()
            .filter(|(index, _)| self.room_required_artifacts & (1 << index) != 0)
            .map(|(_, id)| id.to_owned())
            .collect::<Vec<_>>();
        if self.room_formal && (success_conditions.is_empty() || required_artifacts.is_empty()) {
            self.notice = "正式任务需要成功条件和至少一项必需产物".into();
            return;
        }
        let kind = if self.room_formal {
            "formal"
        } else {
            "exploration"
        };
        let risk = self.room_risk.clone();
        let workspace_mode = self.room_workspace_mode.clone();
        let worktree_enabled = self.room_worktree_enabled;
        let auto_complete_allowed = self.room_auto_complete_allowed;
        let token = self.panel_revision.next();
        let task = cx.background_spawn(async move {
            store::collaboration_create(
                &dir,
                &root,
                &title,
                &objective,
                kind,
                &success_conditions,
                &required_artifacts,
                &risk,
                auto_complete_allowed,
                &workspace_mode,
                worktree_enabled,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room) || !app.panel_revision.accepts(&token) {
                    return;
                }
                match result {
                    Ok(task_id) => {
                        app.room_form = false;
                        app.room_title.clear();
                        app.room_objective.clear();
                        app.change_channel(app.room_project.clone(), Some(task_id));
                        app.room_section = RoomSection::Discussion;
                        app.focus(Field::None);
                        app.refresh_room(cx);
                    }
                    Err(error) => app.notice = format!("创建协作任务失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_invite(&mut self, cx: &mut Context<Self>) {
        if self.data.is_none() {
            self.notice = "当前隔离运行不保存 Agent".into();
            return;
        }
        if self.project().is_none() {
            self.notice = "请先打开项目再邀请 Agent".into();
            return;
        }
        self.room_invite_form = true;
        self.room_agent_role = "开发".into();
        self.room_agent_name = "新 Agent".into();
        self.room_agent_capability.clear();
        self.room_agent_model.clear();
        self.room_model_picker_open = false;
        self.room_model_error = None;
        self.room_agent_template_id = None;
        self.room_agent_edit_id = None;
        self.room_agent_has_profile = false;
        self.room_template_editing = false;
        self.focus(Field::RoomAgentRole);
        self.selection = usize::MAX..usize::MAX;
        cx.notify();
    }

    fn room_choose_agent_template(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(template) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.templates.get(index))
        else {
            return;
        };
        self.room_agent_role = template["role"].as_str().unwrap_or("开发").to_owned();
        self.room_agent_name = template["name"].as_str().unwrap_or("新 Agent").to_owned();
        self.room_agent_capability = template["capability"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.room_agent_model = template["model"].as_str().unwrap_or_default().to_owned();
        self.room_agent_template_id = template["id"].as_str().map(str::to_owned);
        self.focus(Field::RoomAgentName);
        self.selection = usize::MAX..usize::MAX;
        cx.notify();
    }

    fn room_load_models(&mut self, cx: &mut Context<Self>) {
        if self.room_model_loading {
            return;
        }
        let Some(project) = self.project() else {
            self.room_model_error = Some("请先打开项目和一个会话".into());
            cx.notify();
            return;
        };
        let Some(owner) = project.selected else {
            self.room_model_error = Some("请先打开一个会话以读取可用模型".into());
            cx.notify();
            return;
        };
        let Some(chat) = project.chat() else {
            self.room_model_error = Some("当前会话不支持 app-server 模型列表".into());
            cx.notify();
            return;
        };
        let provider = chat.model_provider.clone();
        let mut params = json!({"limit":100});
        if let Some(provider) = provider {
            params["modelProvider"] = json!(provider);
        }
        let token = Uuid::new_v4().to_string();
        self.room_model_request = Some((owner, token.clone()));
        self.room_model_loading = true;
        self.room_model_error = None;
        self.room_model_options.clear();
        if let Err(error) = self.request_slot(
            owner,
            Some(Request::ComposerRpc {
                token,
                method: "model/list".into(),
                params,
            }),
            cx,
        ) {
            self.room_model_request = None;
            self.room_model_loading = false;
            self.room_model_error = Some(error.to_string());
        }
        cx.notify();
    }

    fn room_edit_agent_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(snapshot) = self.collaboration_snapshot.as_ref() else {
            return;
        };
        let Some(agent) = snapshot.agents.get(index) else {
            return;
        };
        let Some(agent_id) = agent["id"].as_str().map(str::to_owned) else {
            return;
        };
        let profile = snapshot
            .task_agent_profiles
            .iter()
            .find(|profile| profile["agentId"].as_str() == Some(agent_id.as_str()));
        self.room_agent_edit_id = Some(agent_id);
        self.room_agent_role = profile
            .and_then(|value| value["role"].as_str())
            .or_else(|| agent["role"].as_str())
            .unwrap_or("开发")
            .to_owned();
        self.room_agent_name = profile
            .and_then(|value| value["name"].as_str())
            .or_else(|| agent["name"].as_str())
            .unwrap_or("Agent")
            .to_owned();
        self.room_agent_capability = profile
            .and_then(|value| value["capability"].as_str())
            .or_else(|| agent["capability"].as_str())
            .unwrap_or_default()
            .to_owned();
        self.room_agent_model = profile
            .and_then(|value| value["model"].as_str())
            .unwrap_or_default()
            .to_owned();
        self.room_agent_template_id = profile
            .and_then(|value| value["templateId"].as_str())
            .map(str::to_owned);
        self.room_agent_has_profile = profile.is_some();
        self.room_template_editing = false;
        self.room_model_picker_open = false;
        self.room_invite_form = true;
        self.focus(Field::RoomAgentRole);
        self.selection = usize::MAX..usize::MAX;
        cx.notify();
    }

    fn room_agent_submit(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存 Agent".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            self.notice = "请先打开项目再邀请 Agent".into();
            return;
        };
        let role = self.room_agent_role.trim().to_owned();
        let name = self.room_agent_name.trim().to_owned();
        let capability = self.room_agent_capability.trim().to_owned();
        let model = self.room_agent_model.trim().to_owned();
        let model = (!model.is_empty()).then_some(model);
        if role.is_empty() || name.is_empty() {
            self.notice = "请填写角色和 Agent 名称".into();
            return;
        }
        let edit_id = self.room_agent_edit_id.clone();
        let template_id = self.room_agent_template_id.clone();
        let task_id = self.room_task_id.clone();
        let display_name = name.clone();
        let token = self.panel_revision.next();
        let task = cx.background_spawn(async move {
            if let Some(agent_id) = edit_id {
                let task_id = task_id.ok_or_else(|| anyhow::anyhow!("请先选择协作任务"))?;
                store::collaboration_save_task_agent_profile(
                    &dir,
                    &root,
                    &task_id,
                    &agent_id,
                    &role,
                    &name,
                    &capability,
                    model.as_deref(),
                    template_id.as_deref(),
                )?;
                Ok(agent_id)
            } else {
                store::collaboration_invite(
                    &dir,
                    &root,
                    task_id.as_deref(),
                    &role,
                    &name,
                    &capability,
                    model.as_deref(),
                    template_id.as_deref(),
                )
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room) || !app.panel_revision.accepts(&token) {
                    return;
                }
                match result {
                    Ok(_) => {
                        app.notice = if app.room_agent_edit_id.is_some() {
                            format!("已更新 {} 的当前频道角色", display_name)
                        } else {
                            format!("已邀请 {}", display_name)
                        };
                        app.room_invite_form = false;
                        app.room_agent_edit_id = None;
                        app.room_agent_template_id = None;
                        app.room_agent_has_profile = false;
                        app.room_template_editing = false;
                        app.room_agent_model.clear();
                        app.room_model_picker_open = false;
                        app.focus(Field::None);
                        app.refresh_room(cx);
                    }
                    Err(error) => app.notice = format!("邀请 Agent 失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_reset_agent_profile(&mut self, cx: &mut Context<Self>) {
        let Some(agent_id) = self.room_agent_edit_id.clone() else {
            return;
        };
        let Some(task_id) = self.room_task_id.clone() else {
            return;
        };
        let Some(dir) = self.data.clone() else {
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let token = self.panel_revision.next();
        let task = cx.background_spawn(async move {
            store::collaboration_reset_task_agent_profile(&dir, &root, &task_id, &agent_id)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room) || !app.panel_revision.accepts(&token) {
                    return;
                }
                match result {
                    Ok(()) => {
                        app.room_invite_form = false;
                        app.room_agent_edit_id = None;
                        app.room_agent_has_profile = false;
                        app.room_agent_template_id = None;
                        app.room_agent_model.clear();
                        app.focus(Field::None);
                        app.refresh_room(cx);
                    }
                    Err(error) => app.notice = format!("恢复全局角色失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_save_agent_template(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存 Agent 模板".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let role = self.room_agent_role.trim().to_owned();
        let name = self.room_agent_name.trim().to_owned();
        let capability = self.room_agent_capability.trim().to_owned();
        let model = self.room_agent_model.trim().to_owned();
        let model = (!model.is_empty()).then_some(model);
        let template_id = self
            .room_template_editing
            .then(|| self.room_agent_template_id.clone())
            .flatten();
        let editing_template = self.room_template_editing;
        if role.is_empty() || name.is_empty() {
            self.notice = "请填写角色和 Agent 名称后保存模板".into();
            return;
        }
        let token = self.panel_revision.next();
        let task = cx.background_spawn(async move {
            store::collaboration_save_agent_template(
                &dir,
                &root,
                template_id.as_deref(),
                &role,
                &name,
                &capability,
                model.as_deref(),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room) || !app.panel_revision.accepts(&token) {
                    return;
                }
                match result {
                    Ok(id) => {
                        app.room_agent_template_id = Some(id);
                        app.room_template_editing = false;
                        if editing_template {
                            app.room_invite_form = false;
                            app.room_agent_model.clear();
                            app.room_model_picker_open = false;
                            app.focus(Field::None);
                        }
                        app.notice = if editing_template {
                            "Agent 模板已更新".into()
                        } else {
                            "Agent 模板已保存".into()
                        };
                        app.refresh_room(cx);
                    }
                    Err(error) => app.notice = format!("保存 Agent 模板失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_approval_by_id(&mut self, id: &str, approved: bool, cx: &mut Context<Self>) {
        let Some(dir) = self.data.clone() else { return };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let pending_key = format!("approval:{id}");
        if !self.room.pending.insert(pending_key.clone()) {
            self.notice = "审批正在处理中".into();
            return;
        }
        // Resolve by the stable approval identity at execution time. The
        // inbox can be refreshed or reordered while a click is pending.
        let Some(current) = self.collaboration_snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .approvals
                .iter()
                .find(|approval| approval["id"].as_str() == Some(id))
        }) else {
            self.room.pending.remove(&pending_key);
            self.notice = "审批事项已被其他客户端处理".into();
            return;
        };
        if current["status"]
            .as_str()
            .is_some_and(|status| status != "pending")
        {
            self.room.pending.remove(&pending_key);
            self.notice = "审批事项已不再等待处理".into();
            return;
        }
        let status = if approved { "approved" } else { "rejected" };
        let token = self.panel_revision.next();
        let id = id.to_owned();
        let task = cx.background_spawn(async move {
            store::collaboration_resolve_approval(&dir, &root, &id, status, None)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.room.pending.remove(&pending_key);
                if app.panel != Some(Panel::Room) || !app.panel_revision.accepts(&token) {
                    return;
                }
                match result {
                    Ok(()) => {
                        app.notice = if approved {
                            "审批已批准".into()
                        } else {
                            "审批已拒绝".into()
                        };
                        app.refresh_room(cx);
                    }
                    Err(error) => app.notice = format!("处理审批失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_transition_by_id(
        &mut self,
        task_id: &str,
        transition: RoomTransition,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .collaboration
            .iter()
            .position(|task| task.id == task_id)
        else {
            self.notice = "任务已从当前项目移除".into();
            return;
        };
        if self.data.is_none() || self.project().is_none() {
            self.notice = "当前项目无法执行任务操作".into();
            return;
        }
        let pending_key = format!("task:{task_id}");
        if !self.room.pending.insert(pending_key) {
            self.notice = "任务操作正在处理中".into();
            return;
        }
        self.room_transition(index, transition, cx);
    }

    fn room_transition(
        &mut self,
        index: usize,
        transition: RoomTransition,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.data.clone() else { return };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let Some(task_row) = self.collaboration.get(index).cloned() else {
            return;
        };
        let status = match transition {
            RoomTransition::Pause => "paused",
            RoomTransition::Resume => "collaborating",
            RoomTransition::Cancel => "cancelled",
        };
        if matches!(transition, RoomTransition::Pause | RoomTransition::Cancel) {
            let active = self
                .projects
                .iter()
                .flat_map(|project| project.slots.iter())
                .filter(|slot| {
                    slot.collaboration_run
                        .as_ref()
                        .is_some_and(|run| run.task_id == task_row.id && !run.finished)
                        && matches!(&slot.kind, Kind::Chat(chat) if chat.busy)
                })
                .map(|slot| slot.id)
                .collect::<Vec<_>>();
            for id in active {
                let _ = self.request_slot(id, Some(Request::Stop), cx);
            }
        }
        let token = self.panel_revision.next();
        let task_id = task_row.id.clone();
        let task = cx.background_spawn(async move {
            store::collaboration_transition(&dir, &root, &task_row.id, status, task_row.revision)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.room.pending.remove(&format!("task:{task_id}"));
                if app.panel != Some(Panel::Room) || !app.panel_revision.accepts(&token) {
                    return;
                }
                if let Err(error) = result {
                    app.notice = format!("更新协作任务失败 · {error}");
                } else {
                    app.notice = match transition {
                        RoomTransition::Pause => "任务已暂停".into(),
                        RoomTransition::Resume => "任务已恢复，正在启动 Agent".into(),
                        RoomTransition::Cancel => "任务已取消".into(),
                    };
                    app.refresh_room(cx);
                    if transition == RoomTransition::Resume
                        && let Some(index) =
                            app.collaboration.iter().position(|task| task.id == task_id)
                    {
                        app.room_start_task(index, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_operation(
        &mut self,
        description: &'static str,
        success: &'static str,
        operation: impl FnOnce(PathBuf, PathBuf) -> Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存协作数据".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            self.notice = "请先打开项目".into();
            return;
        };
        let expected = root.clone();
        let token = self.panel_revision.next();
        let task = cx.background_spawn(async move { operation(dir, root) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room)
                    || !app.panel_revision.accepts(&token)
                    || !app
                        .project()
                        .is_some_and(|project| project.root == expected)
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        app.notice = success.into();
                        app.refresh_room(cx);
                    }
                    Err(error) => app.notice = format!("{description} · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_send(&mut self, cx: &mut Context<Self>) {
        let Some(task_id) = self.room_task_id.clone() else {
            self.notice = "请先选择任务频道".into();
            return;
        };
        let content = self.room_message.clone();
        if content.trim().is_empty() {
            self.notice = "请输入讨论内容".into();
            return;
        }
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存协作数据".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let expected = root.clone();
        let queued_task_id = task_id.clone();
        let reply_to_id = self.room_reply_to_id.clone();
        let selected_agent_ids = self.room_mentions.iter().cloned().collect::<Vec<_>>();
        let mentioned_agent_ids = self
            .collaboration_snapshot
            .as_ref()
            .map(|snapshot| {
                collaboration_recipients(&content, &selected_agent_ids, &snapshot.agents)
            })
            .unwrap_or_default();
        let token = self.panel_revision.next();
        let sent = content.clone();
        let stored_agent_ids = mentioned_agent_ids.clone();
        let task = cx.background_spawn(async move {
            store::collaboration_send_message(
                &dir,
                &root,
                &task_id,
                &content,
                reply_to_id.as_deref(),
                &stored_agent_ids,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room)
                    || !app.panel_revision.accepts(&token)
                    || !app
                        .project()
                        .is_some_and(|project| project.root == expected)
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        if app.room_message == sent {
                            app.room_message.clear();
                            app.room_reply_to_id = None;
                            app.room_mentions.clear();
                            app.room_mention_picker_open = false;
                            app.room_mention_query.clear();
                        }
                        app.refresh_room(cx);
                        app.room_queue_agent_replies(
                            queued_task_id.clone(),
                            mentioned_agent_ids.clone(),
                            cx,
                        );
                    }
                    Err(error) => app.notice = format!("发送讨论失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_load_earlier_messages(&mut self, cx: &mut Context<Self>) {
        if self.room_loading_more_messages || !self.room_has_more_messages {
            return;
        }
        let Some(task_id) = self.room_task_id.clone() else {
            return;
        };
        let Some((before_created_at, before_id)) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.messages.last())
            .and_then(|message| {
                Some((
                    message["createdAt"].as_str()?.to_owned(),
                    message["id"].as_str()?.to_owned(),
                ))
            })
        else {
            return;
        };
        let Some(dir) = self.data.clone() else {
            self.notice = "当前隔离运行不保存协作数据".into();
            return;
        };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let expected_root = root.clone();
        let expected_task = task_id.clone();
        let cursor = before_id.clone();
        let token = self.room_message_revision.next();
        let cancelled = token.clone();
        self.room_loading_more_messages = true;
        let task = cx.background_spawn(async move {
            store::collaboration_messages_before(
                &dir,
                &root,
                &task_id,
                &before_created_at,
                &before_id,
            )
            .map(|messages| {
                let docs = room::preview(&messages, &cancelled);
                (messages, docs)
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room)
                    || !app.room_message_revision.accepts(&token)
                    || app.room_task_id.as_deref() != Some(expected_task.as_str())
                    || !app
                        .project()
                        .is_some_and(|project| project.root == expected_root)
                {
                    return;
                }
                app.room_loading_more_messages = false;
                match result {
                    Ok((messages, docs)) => {
                        if let Some(snapshot) = app.collaboration_snapshot.as_mut()
                            && snapshot.messages.last().is_some_and(|m| m["id"] == cursor)
                        {
                            app.room_has_more_messages = messages.len() == 50;
                            app.room_prepend_height = Some(app.room_scroll.max_offset().y);
                            app.room.docs.extend(docs);
                            snapshot.messages.extend(messages);
                        }
                    }
                    Err(error) => {
                        app.notice = format!("加载更早的消息失败 · {error}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_reply(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(message_id) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.messages.get(index))
            .and_then(|message| message["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.room_reply_to_id = Some(message_id);
        self.room_mention_picker_open = false;
        self.room_mention_query.clear();
        self.focus(Field::RoomMessage);
        cx.notify();
    }

    fn room_open_session(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(message) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.messages.get(index))
        else {
            return;
        };
        let Some(thread_id) = message["sessionThreadId"].as_str().map(str::to_owned) else {
            self.notice = "这条消息还没有关联工作会话".into();
            return;
        };
        let sender_id = message["senderId"].as_str().unwrap_or("Agent").to_owned();
        self.room_open_thread(sender_id, thread_id, cx);
    }
    fn room_open_thread(&mut self, sender_id: String, thread_id: String, cx: &mut Context<Self>) {
        let agent_name = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .agents
                    .iter()
                    .find(|agent| agent["id"].as_str() == Some(sender_id.as_str()))
            })
            .and_then(|agent| agent["name"].as_str())
            .unwrap_or(&sender_id)
            .to_owned();
        let Some(project_index) = self.current else {
            return;
        };
        let project_root = self.projects[project_index].root.clone();
        let task_id = self.room_task_id.clone();
        let task_title = task_id
            .as_deref()
            .and_then(|task_id| {
                self.collaboration_snapshot
                    .as_ref()?
                    .tasks
                    .iter()
                    .find(|task| task.id == task_id)
                    .map(|task| task.title.clone())
            })
            .unwrap_or_else(|| "协作任务".into());
        let existing = self.projects[project_index].slots.iter().find_map(|slot| {
            matches!(&slot.kind, Kind::Chat(chat) if chat.id.as_deref() == Some(thread_id.as_str()))
                .then_some(slot.id)
        });
        let slot_id = if let Some(id) = existing {
            id
        } else {
            let mut slot = Slot::new(Kind::Chat(Chat::resume(&History {
                id: thread_id,
                title: format!("{agent_name} · 工作会话"),
                ..Default::default()
            })));
            slot.execution_root = self
                .collaboration_snapshot
                .as_ref()
                .and_then(|s| {
                    s.tasks
                        .iter()
                        .find(|t| t.id == self.room_task_id.as_deref().unwrap_or_default())
                })
                .and_then(|t| t.worktree_path.as_ref())
                .map(PathBuf::from);
            let id = slot.id;
            self.projects[project_index].slots.push(slot);
            id
        };
        if let Some(task_id) = task_id {
            self.room_breadcrumb = Some(RoomBreadcrumb {
                project_root,
                task_id,
                task_title,
                agent_name,
                slot_id,
            });
        }
        self.panel = None;
        self.room_refresh.cancel();
        self.panel_revision.cancel();
        self.room_task_revision.cancel();
        self.room_message_revision.cancel();
        self.room_loading_more_tasks = false;
        self.room_loading_more_messages = false;
        self.activate(slot_id, cx);
    }

    fn room_breadcrumb_back(&mut self, cx: &mut Context<Self>) {
        let Some(breadcrumb) = self.room_breadcrumb.clone() else {
            return;
        };
        let Some(project_index) = self
            .projects
            .iter()
            .position(|project| project.root == breadcrumb.project_root)
        else {
            self.room_breadcrumb = None;
            self.notice = "关联项目已从工作区移除".into();
            cx.notify();
            return;
        };
        self.select_project(project_index, false, cx);
        self.projects[project_index].files = false;
        self.room_section = RoomSection::Discussion;
        self.change_channel(Some(breadcrumb.project_root), Some(breadcrumb.task_id));
        self.panel_revision.cancel();
        self.room_refresh.cancel();
        self.panel = Some(Panel::Room);
        self.refresh_room(cx);
        cx.notify();
    }

    fn room_mention(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(agent) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.agents.get(index))
        else {
            return;
        };
        let Some(agent_id) = agent["id"].as_str().map(str::to_owned) else {
            return;
        };
        let name = agent["name"].as_str().unwrap_or("Agent");
        if let Some(start) = self.room_message.rfind('@')
            && self.room_message[start..]
                .chars()
                .all(|character| !character.is_whitespace())
        {
            self.room_message.truncate(start);
        }
        if !self.room_message.is_empty() && !self.room_message.ends_with(char::is_whitespace) {
            self.room_message.push(' ');
        }
        self.room_message.push('@');
        self.room_message.push_str(name);
        self.room_message.push(' ');
        self.room_mentions.insert(agent_id);
        self.room_mention_picker_open = false;
        self.room_mention_query.clear();
        self.focus(Field::RoomMessage);
        cx.notify();
    }

    fn room_load_artifact(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(value) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.artifacts.get(index))
        else {
            return;
        };
        let Some(id) = value["id"].as_str().map(str::to_owned) else {
            return;
        };
        if self.room_artifact_details.contains_key(&id) {
            self.room_artifact_details.remove(&id);
            cx.notify();
            return;
        }
        let Some(dir) = self.data.clone() else { return };
        let Some(root) = self.project().map(|project| project.root.clone()) else {
            return;
        };
        let expected = root.clone();
        let artifact_id = id.clone();
        let expected_task = self.room_task_id.clone();
        let token = self.panel_revision.next();
        let task = cx.background_spawn(async move {
            store::collaboration_artifact_detail(&dir, &root, &artifact_id)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Room)
                    || !app.panel_revision.accepts(&token)
                    || !app
                        .project()
                        .is_some_and(|project| project.root == expected)
                {
                    return;
                }
                match result {
                    Ok(detail) if app.room_task_id == expected_task => {
                        app.room_artifact_details.insert(id, detail);
                    }
                    Ok(_) => return,
                    Err(error) => app.notice = format!("读取产物失败 · {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn room_review_artifact(&mut self, index: usize, result: &'static str, cx: &mut Context<Self>) {
        let Some(value) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.artifacts.get(index))
        else {
            return;
        };
        let (Some(id), Some(version)) = (
            value["id"].as_str().map(str::to_owned),
            value["latestVersion"].as_i64(),
        ) else {
            return;
        };
        let comment = self.room_review_comment.trim().to_owned();
        let operation_comment = comment.clone();
        self.room_operation(
            "评审产物失败",
            "产物评审已提交",
            move |dir, root| {
                store::collaboration_review_artifact(
                    &dir,
                    &root,
                    &id,
                    version,
                    result,
                    &operation_comment,
                )
            },
            cx,
        );
        self.room_review_comment.clear();
    }

    fn room_resolve_memory(&mut self, index: usize, status: &'static str, cx: &mut Context<Self>) {
        let Some(id) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.memories.get(index))
            .and_then(|value| value["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.room_operation(
            "处理项目记忆失败",
            "项目记忆已更新",
            move |dir, root| store::collaboration_resolve_memory(&dir, &root, &id, status),
            cx,
        );
    }

    fn room_revoke_memory(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(id) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.long_term_memories.get(index))
            .and_then(|value| value["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.room_operation(
            "撤销项目记忆失败",
            "项目记忆已撤销",
            move |dir, root| store::collaboration_revoke_memory(&dir, &root, &id),
            cx,
        );
    }

    fn room_plugin_enabled(&mut self, index: usize, enabled: bool, cx: &mut Context<Self>) {
        let Some(id) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.plugins.get(index))
            .and_then(|value| value["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.room_operation(
            "更新能力包状态失败",
            "能力包状态已更新",
            move |dir, root| store::collaboration_set_plugin_enabled(&dir, &root, &id, enabled),
            cx,
        );
    }

    fn room_plugin_task_enabled(&mut self, index: usize, enabled: bool, cx: &mut Context<Self>) {
        let Some(task_id) = self.room_task_id.clone() else {
            self.notice = "请先选择任务频道".into();
            return;
        };
        let Some(plugin_value) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.plugins.get(index))
        else {
            return;
        };
        let Some(id) = plugin_value["id"].as_str().map(str::to_owned) else {
            return;
        };
        let capabilities = plugin_value["taskCapabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.room_operation(
            "设置任务能力范围失败",
            "任务能力范围已更新",
            move |dir, root| {
                store::collaboration_configure_task_plugin(
                    &dir,
                    &root,
                    &task_id,
                    &id,
                    enabled,
                    capabilities,
                )
            },
            cx,
        );
    }

    fn room_plugin_capability(
        &mut self,
        plugin_index: usize,
        capability_index: usize,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(task_id) = self.room_task_id.clone() else {
            self.notice = "请先选择任务频道".into();
            return;
        };
        let Some(plugin_value) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.plugins.get(plugin_index))
        else {
            return;
        };
        let (Some(id), Some(capability)) = (
            plugin_value["id"].as_str().map(str::to_owned),
            plugin_value["manifest"]["capabilities"]
                .as_array()
                .and_then(|items| items.get(capability_index))
                .and_then(Value::as_str)
                .map(str::to_owned),
        ) else {
            return;
        };
        let mut capabilities = plugin_value["taskCapabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if enabled && !capabilities.contains(&capability) {
            capabilities.push(capability);
        } else if !enabled {
            capabilities.retain(|value| value != &capability);
        }
        let task_enabled = plugin_value["taskEnabled"].as_bool().unwrap_or(false);
        self.room_operation(
            "更新任务能力失败",
            "任务能力已更新",
            move |dir, root| {
                store::collaboration_configure_task_plugin(
                    &dir,
                    &root,
                    &task_id,
                    &id,
                    task_enabled,
                    capabilities,
                )
            },
            cx,
        );
    }

    fn room_plugin_rollback(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(id) = self
            .collaboration_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.plugins.get(index))
            .and_then(|value| value["id"].as_str())
            .map(str::to_owned)
        else {
            return;
        };
        self.room_operation(
            "回滚能力包失败",
            "能力包已回滚",
            move |dir, root| store::collaboration_rollback_plugin(&dir, &root, &id),
            cx,
        );
    }

    fn archive_current(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.current else {
            self.notice = "当前没有打开项目".into();
            return;
        };
        if self.projects[index].browser.dirty()
            || self.projects[index]
                .slots
                .iter()
                .any(|s| matches!(&s.kind,Kind::Chat(c) if c.busy))
        {
            self.notice = "请先保存文件或停止正在运行的会话".into();
            return;
        }
        let saved = self.projects[index].snapshot();
        self.archives.retain(|item| item.path != saved.path);
        self.archives.push(saved);
        self.projects.remove(index);
        self.current = if self.projects.is_empty() {
            None
        } else {
            Some(index.min(self.projects.len() - 1))
        };
        self.language_server.deactivate_project();
        self.panel = Some(Panel::Archive);
        self.panel_revision.cancel();
        self.focus(Field::None);
        if let Some(next) = self.current {
            self.branch(next, cx);
            self.discover_history(next, cx);
        }
        self.notice = "项目已归档".into();
        cx.notify();
    }

    fn archive_contexts(&self) -> impl Iterator<Item = &SavedProject> {
        let mut seen = std::collections::HashSet::new();
        self.archives
            .iter()
            .chain(self.projects.iter().map(|p| &p.retained))
            .filter(move |p| seen.insert(p.path.as_path()))
    }

    fn archived_threads(&self) -> Vec<ArchivedThreadRef> {
        self.archive_contexts().flat_map(archive_threads).collect()
    }

    fn archived_terminals(&self) -> Vec<ArchivedTerminalRef> {
        self.archive_contexts()
            .flat_map(|project| {
                project
                    .metadata
                    .get("archivedTerminals")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|value| serde_json::from_value::<store::Tab>(value.clone()).ok())
                    .map(move |tab| ArchivedTerminalRef {
                        project: project.path.clone(),
                        tab,
                    })
            })
            .collect()
    }

    fn metadata_ids(metadata: &mut store::Metadata, key: &str, id: &str, remove: bool) {
        let mut ids = metadata
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if remove {
            ids.retain(|value| value.as_str() != Some(id));
        } else if !ids.iter().any(|value| value.as_str() == Some(id)) {
            ids.push(Value::String(id.to_owned()));
        }
        metadata.insert(key.to_owned(), Value::Array(ids));
    }

    fn metadata_history(metadata: &mut store::Metadata, row: Option<History>, remove: bool) {
        let mut rows = metadata
            .get("archivedSessionEntries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(row) = row {
            if remove {
                rows.retain(|value| value["id"].as_str() != Some(row.id.as_str()));
            } else if !rows
                .iter()
                .any(|value| value["id"].as_str() == Some(row.id.as_str()))
            {
                if let Ok(value) = serde_json::to_value(row) {
                    rows.push(value);
                }
            }
        }
        metadata.insert("archivedSessionEntries".into(), Value::Array(rows));
    }

    fn metadata_terminal(metadata: &mut store::Metadata, tab: Option<store::Tab>, remove: bool) {
        let mut tabs = metadata
            .get("archivedTerminals")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(tab) = tab {
            if remove {
                tabs.retain(|value| value["id"].as_str() != Some(tab.id.as_str()));
            } else if let Ok(value) = serde_json::to_value(tab)
                && !tabs.iter().any(|old| old["id"] == value["id"])
            {
                tabs.push(value);
            }
        }
        metadata.insert("archivedTerminals".into(), Value::Array(tabs));
    }

    fn archive_slot(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(project) = self.project_mut() else {
            return;
        };
        let selected = project.selected == Some(id);
        if let Err(error) = project.archive_entry(id) {
            self.notice = error.to_string();
            return;
        }
        if selected
            && !project.files
            && let Some(next) = project.selected
        {
            self.activate(next, cx);
        } else {
            self.focus(Field::None);
        }
        self.notice = "会话已归档".into();
        cx.notify();
    }

    fn archive_history(
        &mut self,
        project_index: usize,
        history_index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.projects.get_mut(project_index) else {
            return;
        };
        let Some(row) = project.history.get(history_index).cloned() else {
            return;
        };
        Self::metadata_ids(
            &mut project.retained.metadata,
            "archivedThreads",
            &row.id,
            false,
        );
        Self::metadata_history(&mut project.retained.metadata, Some(row.clone()), false);
        project.history.remove(history_index);
        if let Some(rows) = project.retained.history_index.as_mut() {
            rows.retain(|item| item.id != row.id);
        }
        self.notice = "会话已归档".into();
        cx.notify();
    }

    fn restore_archived_project(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(saved) = self.archives.get(index).cloned() else {
            return;
        };
        self.open(saved.path, None, false, cx);
    }

    fn restore_archived_thread(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.archived_threads().get(index).cloned() else {
            return;
        };
        if let Some(current) = self
            .projects
            .iter()
            .position(|project| project.root == item.project)
        {
            self.restore_thread_in_project(current, item.row, cx);
        } else {
            self.open_with_restore(
                item.project.clone(),
                None,
                false,
                Some(PendingArchiveRestore::Thread(item)),
                cx,
            );
        }
    }

    fn restore_archived_terminal(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.archived_terminals().get(index).cloned() else {
            return;
        };
        if let Some(current) = self
            .projects
            .iter()
            .position(|project| project.root == item.project)
        {
            self.restore_terminal_in_project(current, item.tab, cx);
        } else {
            self.open_with_restore(
                item.project.clone(),
                None,
                false,
                Some(PendingArchiveRestore::Terminal(item)),
                cx,
            );
        }
    }

    fn restore_thread_in_project(
        &mut self,
        project_index: usize,
        row: History,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.projects.get_mut(project_index) else {
            return;
        };
        let id = project.restore_entry(row);
        self.select(project_index, cx);
        self.activate(id, cx);
        self.notice = "会话已还原".into();
    }

    fn restore_terminal_in_project(
        &mut self,
        project_index: usize,
        tab: store::Tab,
        cx: &mut Context<Self>,
    ) {
        let tool = TOOLS.iter().position(|item| item.0 == tab.tool);
        let Some(tool) = tool else {
            self.notice = format!("未安装 {}，无法还原终端", tab.tool);
            return;
        };
        let id = Uuid::parse_str(&tab.id).unwrap_or_else(|_| Uuid::new_v4());
        if let Some(project) = self.projects.get_mut(project_index) {
            Self::metadata_terminal(&mut project.retained.metadata, Some(tab.clone()), true);
            if project.slot(id).is_none() {
                project.slots.push(Slot {
                    id,
                    kind: Kind::Cli(tool, None),
                    terminal_spec: Some(tab),
                    execution_root: None,
                    collaboration_run: None,
                    pending_args: None,
                });
            }
        }
        self.current = Some(project_index);
        self.activate(id, cx);
        self.notice = "终端已还原".into();
    }

    fn confirm_archive_delete(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.archive_delete.take() else {
            return;
        };
        match target {
            ArchiveDeleteTarget::Project(path) => {
                self.archives.retain(|project| project.path != path);
                self.notice = "归档项目已永久删除，项目文件仍保留在磁盘".into();
            }
            ArchiveDeleteTarget::Thread(item) => {
                self.remove_archived_thread(&item.project, &item.row.id);
                self.notice = "归档会话已永久删除".into();
            }
            ArchiveDeleteTarget::Terminal(item) => {
                self.remove_archived_terminal(&item.project, &item.tab.id);
                self.notice = "归档终端已永久删除".into();
            }
        }
        cx.notify();
    }

    fn remove_archived_thread(&mut self, path: &PathBuf, id: &str) {
        let saved = if let Some(project) = self
            .projects
            .iter_mut()
            .find(|project| &project.root == path)
        {
            project.history.retain(|row| row.id != id);
            &mut project.retained
        } else if let Some(saved) = self.archives.iter_mut().find(|saved| &saved.path == path) {
            saved
        } else {
            return;
        };
        Self::metadata_ids(&mut saved.metadata, "archivedThreads", id, true);
        Self::metadata_ids(&mut saved.metadata, "dismissedThreads", id, false);
        if let Some(rows) = saved
            .metadata
            .get_mut("assignedThreads")
            .and_then(Value::as_array_mut)
        {
            rows.retain(|r| r["id"] != id);
        }
        Self::metadata_history(
            &mut saved.metadata,
            Some(History {
                id: id.into(),
                ..Default::default()
            }),
            true,
        );
        saved.threads.retain(|thread| thread != id);
        saved
            .gpui_chats
            .retain(|chat| chat.thread.as_deref() != Some(id));
        if saved.selected_thread.as_deref() == Some(id) {
            saved.selected_thread = None;
        }
        if let Some(rows) = saved.history_index.as_mut() {
            rows.retain(|row| row.id != id);
        }
        for order in [&mut saved.tab_order, &mut saved.sidebar_order]
            .into_iter()
            .flatten()
        {
            order.retain(|key| key != id);
        }
    }

    fn remove_archived_terminal(&mut self, path: &PathBuf, id: &str) {
        let remove = |metadata: &mut store::Metadata| {
            let mut tabs = metadata
                .get("archivedTerminals")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            tabs.retain(|value| value["id"].as_str() != Some(id));
            metadata.insert("archivedTerminals".into(), Value::Array(tabs));
        };
        if let Some(project) = self
            .projects
            .iter_mut()
            .find(|project| &project.root == path)
        {
            remove(&mut project.retained.metadata);
        } else if let Some(saved) = self.archives.iter_mut().find(|saved| &saved.path == path) {
            remove(&mut saved.metadata);
        }
    }
}
impl NullwaveApp {
    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let q = p.browser.query.trim().to_owned();
        self.list(
            if q.is_empty() && !p.browser.quick_open {
                Source::Root
            } else if p.browser.contents {
                Source::Content(q)
            } else {
                Source::Search(q)
            },
            cx,
        )
    }
    fn list(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let root = p.root.clone();
        let b = &mut p.browser;
        let switch = (b.source == Source::Changes) != (source == Source::Changes);
        if switch && b.dirty() {
            self.notice = "请先保存或退出编辑".into();
            cx.notify();
            return;
        }
        if switch {
            b.editor = None;
            b.document = None;
            b.blame = None;
            b.line = None;
            b.close_lens();
            b.blaming.cancel();
            b.find = Default::default();
            b.reading.cancel();
            b.formatting.cancel();
        }
        if b.source != source {
            b.cursor = None;
            b.entries = Arc::default();
            b.tree_scroll = Default::default();
        }
        if source == Source::Changes {
            b.quick_open = false;
            b.query.clear();
        }
        b.source = source.clone();
        b.loading = true;
        b.loaded = false;
        b.problem.clear();
        let token = b.listing.next();
        let check = token.clone();
        let mut tree = (source == Source::Root).then(|| b.tree.clone());
        let delay = matches!(source, Source::Search(_) | Source::Content(_));
        let executor = cx.background_executor().clone();
        let task = cx.background_spawn(async move {
            if delay {
                executor.timer(Duration::from_millis(140)).await;
            }
            let cancel = || check.load(Ordering::Acquire);
            ensure!(!cancel(), "已取消");
            let rows = match &mut tree {
                Some(tree) => tree.rows(&root, &cancel)?,
                None => files::list(&root, &source, &cancel)?,
            };
            anyhow::Ok((rows, tree))
        });
        cx.spawn(async move |app, cx| {
            let result = task.await;
            let _ = app.update(cx, |app, cx| {
                let Some(p) = app.project_mut() else { return };
                let b = &mut p.browser;
                if !p.files || !b.listing.accepts(&token) {
                    return;
                }
                b.loading = false;
                b.loaded = true;
                match result {
                    Ok((rows, tree)) => {
                        if let Some(tree) = tree {
                            b.tree = tree;
                        }
                        let focus = b
                            .reveal
                            .take()
                            .and_then(|path| rows.iter().position(|row| row.path == path));
                        b.cursor = focus
                            .or_else(|| b.cursor.filter(|i| *i < rows.len()))
                            .or_else(|| (b.quick_open && !rows.is_empty()).then_some(0));
                        if let Some(index) = focus {
                            b.tree_scroll
                                .scroll_to_item(index, gpui::ScrollStrategy::Center);
                        }
                        b.entries = Arc::new(rows);
                        if b.source == Source::Changes && !b.editing() {
                            let current = b
                                .document
                                .as_ref()
                                .and_then(|doc| b.entries.iter().find(|e| e.path == doc.path));
                            if let Some(first) = current.or_else(|| b.entries.first()) {
                                let path = first.path.clone();
                                app.preview(path, None, None, None, cx);
                            } else {
                                b.document = None;
                                b.reading.cancel();
                            }
                        }
                    }
                    Err(e) => b.problem = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn preview(
        &mut self,
        path: PathBuf,
        line: Option<usize>,
        column: Option<usize>,
        query: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.load_preview(path, line, column, query, false, cx);
    }

    fn load_preview(
        &mut self,
        path: PathBuf,
        line: Option<usize>,
        column: Option<usize>,
        query: Option<String>,
        library: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.current else { return };
        let p = &mut self.projects[i];
        let root = p.root.clone();
        let b = &mut p.browser;
        if b.dirty() {
            self.notice = "请先保存或放弃当前编辑".into();
            cx.notify();
            return;
        }
        self.notice.clear();
        b.formatting.cancel();
        b.copying.cancel();
        b.copied = false;
        b.reference_peek = None;
        b.find = Default::default();
        if let Some(query) = query.filter(|query| !query.is_empty()) {
            b.find.visible = true;
            b.find.query = query;
            b.find.requested_line = line;
        }
        b.markdown_source = line.is_some();
        b.navigation.cancel();
        b.reset_caret();
        b.column = column.filter(|column| *column > 0);
        b.editor = None;
        b.document = None;
        b.blame = None;
        b.close_lens();
        b.blaming.cancel();
        let diff = b.source == Source::Changes;
        let token = b.reading.next();
        let check = token.clone();
        let task = cx.background_spawn(async move {
            ensure!(!check.load(Ordering::Acquire), "已取消");
            let cancelled = || check.load(Ordering::Acquire);
            let document = if library {
                files::library_preview(&path, &cancelled)?
            } else {
                files::preview_cancellable(&root, &path, diff, &cancelled)?
            };
            ensure!(!check.load(Ordering::Acquire), "已取消");
            anyhow::Ok(document)
        });
        cx.spawn(async move |app, cx| {
            let result = task.await;
            let _ = app.update(cx, |app, cx| {
                if app.current != Some(i) {
                    return;
                }
                let p = &mut app.projects[i];
                if !p.files || !p.browser.reading.accepts(&token) {
                    return;
                }
                match result {
                    Ok(d) => {
                        p.browser.scroll = Default::default();
                        let wrapped = gpui::ListState::new(
                            d.starts.len(),
                            gpui::ListAlignment::Top,
                            px(100.),
                        );
                        p.browser.wrapped = Some(wrapped.clone());
                        p.browser.line = line.filter(|n| *n > 0 && *n <= d.starts.len());
                        if let Some(n) = p.browser.line {
                            p.browser.reveal_caret();
                            wrapped.scroll_to(gpui::ListOffset {
                                item_ix: n - 1,
                                offset_in_item: px(0.),
                            });
                            p.browser
                                .scroll
                                .scroll_to_item(n - 1, gpui::ScrollStrategy::Center)
                        }
                        p.browser.reading_view = d.reading_state();
                        p.browser.document = Some(Arc::new(d));
                        if !p.browser.find.query.is_empty() {
                            app.find_matches(cx);
                        }
                        app.load_blame(cx);
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.current else { return };
        let p = &mut self.projects[i];
        let b = &mut p.browser;
        let (Some(d), Some(editor)) = (b.document.clone(), b.editor.as_ref()) else {
            return;
        };
        if !p.files || !editor.editable() || b.saving || d.diff || d.is_library() {
            return;
        }
        let instance = p.instance;
        b.formatting.cancel();
        let root = p.root.clone();
        let text = editor.value();
        b.saving = true;
        let task = cx.background_spawn(async move {
            files::save(&root, &d.path, &d.text, &text)?;
            anyhow::Ok(Document::from_saved(d.path.clone(), text))
        });
        cx.spawn_in(window, async move |app, cx| {
            let result = task.await;
            let _ = app.update_in(cx, |app, window, cx| {
                let Some(i) = app.projects.iter().position(|p| p.instance == instance) else {
                    return;
                };
                let b = &mut app.projects[i].browser;
                b.saving = false;
                let mut pending = b.pending_action.take();
                let mut refresh_changes = false;
                match result {
                    Ok(d) => {
                        b.problem.clear();
                        let saved = b
                            .editor
                            .as_ref()
                            .is_some_and(|e| e.value() == d.text.as_ref());
                        b.wrapped = Some(gpui::ListState::new(
                            d.starts.len(),
                            gpui::ListAlignment::Top,
                            px(100.),
                        ));
                        b.tree.invalidate();
                        b.blaming.cancel();
                        b.blame_popup = None;
                        b.blame = None;
                        b.find = Default::default();
                        b.reading_view = d.reading_state();
                        b.document = Some(Arc::new(d));
                        if saved {
                            b.finish_edit();
                        }
                        if app.current == Some(i) {
                            app.notice = "已保存".into();
                            refresh_changes = b.source == Source::Changes;
                        }
                        if app.current != Some(i) || b.dirty() {
                            pending = None;
                        }
                    }
                    Err(e) => {
                        pending = None;
                        b.problem = e.to_string();
                        if app.current == Some(i) {
                            app.notice = e.to_string()
                        }
                    }
                }
                if refresh_changes {
                    app.list(Source::Changes, cx);
                } else if app.current == Some(i) && pending.is_none() {
                    app.load_blame(cx);
                }
                if let Some(action) = pending {
                    app.perform_pending(action, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn terminal_mut(&mut self, id: Uuid) -> Option<&mut Terminal> {
        if let Kind::Cli(_, Some(t)) = &mut self.project_mut()?.slot_mut(id)?.kind {
            Some(t)
        } else {
            None
        }
    }
    fn launch(&mut self, tool: usize, split: bool, cx: &mut Context<Self>) {
        if self.tools[tool].is_none() {
            self.notice = format!("未找到 {}", TOOLS[tool].1);
            return;
        }
        let Some(p) = self.project_mut() else { return };
        let slot = Slot::new(Kind::Cli(tool, None));
        let id = slot.id;
        p.slots.push(slot);
        if split {
            p.split = Some(id);
            p.split_open = true;
        }
        self.activate(id, cx);
    }
    fn activate(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(i) = self.current else { return };
        if self.projects[i].slot(id).is_none() {
            return;
        }
        if self.projects[i].selected != Some(id) && self.field == Field::Composer {
            self.focus(Field::None);
        }
        let p = &mut self.projects[i];
        if self
            .room_breadcrumb
            .as_ref()
            .is_some_and(|breadcrumb| breadcrumb.slot_id != id)
        {
            self.room_breadcrumb = None;
        }
        self.panel = None;
        self.panel_revision.cancel();
        self.notice.clear();
        if p.split != Some(id) {
            if p.selected != Some(id) {
                p.inspector.cancel();
            }
            p.selected = Some(id);
            p.files = false;
            p.browser.cancel();
        } else {
            p.split_open = true;
        }
        match &p.slot(id).unwrap().kind {
            Kind::Cli(..) => {
                if let Err(e) = self.prepare_terminal(i, id, cx) {
                    self.notice = e.to_string()
                }
                self.focus(Field::Terminal(id));
            }
            Kind::Chat(c) => {
                let resume = c.id.is_some();
                self.focus(Field::Composer);
                if resume {
                    self.chat_request(None, cx)
                }
            }
        }
        self.sync_inspector(cx);
        cx.notify();
    }
    fn prepare_terminal(&mut self, index: usize, id: Uuid, cx: &mut Context<Self>) -> Result<()> {
        let p = &mut self.projects[index];
        let root = p
            .slot(id)
            .and_then(|s| s.execution_root.clone())
            .unwrap_or_else(|| p.root.clone());
        let slot = p
            .slot_mut(id)
            .ok_or_else(|| anyhow::anyhow!("会话已关闭"))?;
        let Kind::Cli(tool, terminal) = &mut slot.kind else {
            anyhow::bail!("请选择终端会话")
        };
        if terminal.is_some() {
            return Ok(());
        }
        let exe = self.tools[*tool]
            .clone()
            .ok_or_else(|| anyhow::anyhow!("未找到 {}", TOOLS[*tool].1))?;
        let (term, events) = Terminal::start_command(
            root,
            exe,
            *tool,
            slot.pending_args.clone().unwrap_or_default(),
        )?;
        slot.pending_args = None;
        let launch = term.launch;
        *terminal = Some(Box::new(term));
        cx.spawn(async move |app, cx| {
            while let Ok(first) = events.recv().await {
                if !app
                    .update(cx, |app, cx| {
                        let Some(i) = app.projects.iter().position(|p| p.slot(id).is_some()) else {
                            return false;
                        };
                        let Some(Kind::Cli(_, Some(t))) =
                            app.projects[i].slot_mut(id).map(|s| &mut s.kind)
                        else {
                            return false;
                        };
                        if t.launch != launch {
                            return false;
                        }
                        let prior = (t.activity(), t.run_version());
                        t.receive(first);
                        for _ in 0..7 {
                            let Ok(msg) = events.try_recv() else { break };
                            t.receive(msg);
                        }
                        if prior != (t.activity(), t.run_version())
                            || app.current == Some(i)
                            || app.panel == Some(Panel::Overview)
                        {
                            cx.notify()
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
        })
        .detach();
        Ok(())
    }
    fn send(&mut self, cx: &mut Context<Self>) {
        self.submit_composer(false, cx);
    }
    fn chat_request(&mut self, request: Option<Request>, cx: &mut Context<Self>) {
        let Some(id) = self.project().and_then(|p| p.selected) else {
            return;
        };
        if let Err(e) = self.request_slot(id, request, cx) {
            self.notice = e.to_string()
        }
        cx.notify();
    }
    fn request_slot(
        &mut self,
        id: Uuid,
        request: Option<Request>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let project = self
            .projects
            .iter_mut()
            .find(|p| p.slot(id).is_some())
            .ok_or_else(|| anyhow::anyhow!("项目已关闭"))?;
        let project_root = project.root.clone();
        let owner = project.instance;
        let slot = project.slot_mut(id).unwrap();
        let root = slot
            .execution_root
            .clone()
            .unwrap_or_else(|| project_root.clone());
        let collaboration_policy = slot
            .collaboration_run
            .as_ref()
            .map(|run| -> Result<_> {
                Ok(chat::CollaborationPolicy {
                    data: self
                        .data
                        .clone()
                        .ok_or_else(|| anyhow::anyhow!("缺少协作数据目录"))?,
                    project: project_root,
                    task_id: run.task_id.clone(),
                    agent_id: run.agent_id.clone(),
                    run_id: run.run_id.clone(),
                    workspace_mode: run.workspace_mode.clone(),
                    file_write_mode: run.file_write_mode.clone(),
                })
            })
            .transpose()?;
        let Kind::Chat(chat) = &mut slot.kind else {
            anyhow::bail!("请选择会话")
        };
        let agent = chat.agent;
        if request.is_some() && !chat.writable() {
            anyhow::bail!("会话只读，请先重试写入连接")
        }
        let exe = self.tools[usize::from(agent == schedule::Agent::Claude)]
            .clone()
            .ok_or_else(|| anyhow::anyhow!("未找到 {} CLI", agent.title()))?;
        if let Some(events) = chat.connect(root, exe, collaboration_policy)? {
            cx.spawn(async move |app, cx| {
                while let Ok(event) = events.recv().await {
                    if !app
                        .update(cx, |app, cx| {
                            for item in std::iter::once(event)
                                .chain(std::iter::from_fn(|| events.try_recv().ok()).take(15))
                            {
                                let Some(index) = app.projects.iter().position(|project| {
                                    project.instance == owner && project.slot(id).is_some()
                                }) else {
                                    return false;
                                };
                                let project_root = app.projects[index].root.clone();
                                let finish_status = match &item {
                                    chat::Event::Done => Some("completed"),
                                    chat::Event::Cancelled => Some("cancelled"),
                                    chat::Event::Error(_) | chat::Event::Closed => Some("failed"),
                                    _ => None,
                                };
                                let refresh_picker = matches!(
                                    item,
                                    chat::Event::Skills(_) | chat::Event::ComposerRpc(..)
                                );
                                let composer_token = match &item {
                                    chat::Event::ComposerRpc(token, _) => Some(token.clone()),
                                    _ => None,
                                };
                                let room_changed = matches!(item, chat::Event::RoomChanged);
                                let source_changed = matches!(
                                    &item,
                                    chat::Event::Started(_)
                                        | chat::Event::Sources(_)
                                        | chat::Event::Snapshot(_)
                                        | chat::Event::Ready(_)
                                ) || matches!(&item, chat::Event::Text(role,_) if role=="你");
                                let before = app.projects[index].slot(id).unwrap().activity();
                                let mut completion = None;
                                let mut schedule_update = None;
                                let repaint = app.current == Some(index);
                                let finished = matches!(item, chat::Event::Closed);
                                let locked = matches!(item, chat::Event::ReadOnly(_));
                                {
                                    let slot = app.projects[index].slot_mut(id).unwrap();
                                    let Kind::Chat(chat) = &mut slot.kind else {
                                        return false;
                                    };
                                    let run = slot.collaboration_run.clone();
                                    app.wechat.observe(id, &item, chat);
                                    let update = app.schedule.observe(id, &item, chat);
                                    chat.handle(item);
                                    if let (Some(status), Some(run)) = (finish_status, run) {
                                        if !run.finished {
                                            if let Some(link) = &mut slot.collaboration_run {
                                                link.finished = true;
                                            }
                                            let latest = chat
                                                .messages
                                                .iter()
                                                .rev()
                                                .find(|(role, _)| role == "Codex")
                                                .map(|(_, value)| value.clone())
                                                .unwrap_or_default();
                                            completion =
                                                Some((run, status, json!({"text": latest})));
                                        }
                                    }
                                    if let Some(cmd) = update {
                                        schedule_update = Some(cmd);
                                    }
                                }
                                if locked
                                    && app.active_owner() == Some((owner, id))
                                    && app.field == Field::Composer
                                {
                                    app.focus(Field::None);
                                }
                                if let Some(cmd) = schedule_update {
                                    app.schedule_command(cmd);
                                }
                                if refresh_picker && app.picker.owner == Some(id) {
                                    if let Some(token) = composer_token {
                                        app.resolve_composer_response(id, token, cx);
                                    } else {
                                        app.refresh_picker();
                                    }
                                }
                                if source_changed
                                    && repaint
                                    && app.projects[index].selected == Some(id)
                                    && (app.panel == Some(Panel::Summary)
                                        || app.projects[index].inspector.sources_open)
                                {
                                    app.refresh_sources(cx);
                                }
                                if room_changed && repaint && app.panel == Some(Panel::Room) {
                                    app.refresh_room(cx);
                                }
                                if let Some((run, status, output)) = completion {
                                    app.finish_collaboration_run(
                                        project_root,
                                        run,
                                        status,
                                        output,
                                        cx,
                                    );
                                }
                                if repaint
                                    || app.panel == Some(Panel::Overview)
                                    || before != app.projects[index].slot(id).unwrap().activity()
                                {
                                    cx.notify()
                                }
                                if finished {
                                    app.finish_switch(id, cx);
                                    return false;
                                }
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
        }
        if let Some(r) = request {
            chat.request(r)?;
        }
        Ok(())
    }
}

pub(crate) fn run() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let initial = args
        .windows(2)
        .find(|v| v[0] == "--project")
        .map(|v| PathBuf::from(&v[1]));
    let isolated = args.iter().any(|a| a == "--isolated");
    gpui_platform::application().run(move |cx: &mut App| {
        cx.set_app_identity("local.nullwave.desktop", "Nullwave");
        cx.bind_keys([
            KeyBinding::new("cmd-s", Save, None),
            KeyBinding::new("cmd-f", FindInFile, None),
            KeyBinding::new("cmd-g", FindNext, None),
            KeyBinding::new("cmd-shift-g", FindPrevious, None),
            KeyBinding::new("cmd-o", ToggleFiles, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("cmd-p", OpenByName, None),
            KeyBinding::new("cmd-shift-f", SearchContent, None),
            KeyBinding::new("f12", GoToDefinition, None),
            KeyBinding::new("shift-f12", FindReferences, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1340.), px(824.)), cx);
        let task = cx.open_window(
            WindowOptions {
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Nullwave".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.), px(15.))),
                }),
                app_owns_titlebar_drag: true,
                use_display_p3: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(800.), px(510.))),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| NullwaveApp::new(window, cx, initial, isolated)),
        );
        cx.spawn(async move |cx| match task.await {
            Ok(handle) => {
                let _ = handle.update(cx, |_, window, cx| {
                    cx.activate(true);
                    window.activate_window()
                });
            }
            Err(e) => {
                eprintln!("无法打开工作台 {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_stale_requests() {
        let mut a = Revision::default();
        let first = a.next();
        let second = a.next();
        assert!(!a.accepts(&first));
        assert!(first.load(Ordering::Acquire));
        assert!(a.accepts(&second));
        a.cancel();
        assert!(!a.accepts(&second))
    }
    #[test]
    fn session_order_survives_restore_without_starting_processes() {
        let mut p = Project::new("/tmp".into());
        let term = Slot::new(Kind::Cli(2, None));
        p.selected = Some(term.id);
        p.slots.push(term);
        p.slots.push(Slot::new(Kind::Chat(Chat::resume(&History {
            id: "abc".into(),
            title: "历史".into(),
            ..Default::default()
        }))));
        let restored = Project::restore(p.snapshot());
        assert_eq!(restored.selected, p.selected);
        assert_eq!(restored.slots[1].label(), "历史");
        assert!(matches!(restored.slots[0].kind, Kind::Cli(2, None)));
    }
    #[test]
    fn collaboration_mentions_resolve_all_selected_and_typed_agents() {
        let agents = vec![
            json!({"id": "agent-a", "name": "Atlas"}),
            json!({"id": "agent-b", "name": "Builder"}),
        ];
        let selected = vec!["agent-b".into(), "missing-agent".into(), "agent-b".into()];
        assert_eq!(
            collaboration_recipients("Please ask @Atlas and @Builder", &selected, &agents),
            vec!["agent-a", "agent-b"]
        );
        assert!(collaboration_recipients("@BuilderPlus should not match", &[], &agents).is_empty());
    }
    #[test]
    fn collaboration_run_matching_allows_distinct_agents_and_deduplicates_same_agent() {
        let run = CollaborationRunLink {
            run_id: "run-a".into(),
            task_id: "task-a".into(),
            agent_id: "agent-a".into(),
            workspace_mode: "shared_write".into(),
            file_write_mode: "approval".into(),
            finished: false,
        };
        assert!(collaboration_run_matches(&run, "task-a", Some("agent-a")));
        assert!(!collaboration_run_matches(&run, "task-a", Some("agent-b")));
        assert!(collaboration_run_matches(&run, "task-a", None));
        assert!(!collaboration_run_matches(&run, "task-b", None));
        let mut finished = run;
        finished.finished = true;
        assert!(!collaboration_run_matches(
            &finished,
            "task-a",
            Some("agent-a")
        ));
    }
}
