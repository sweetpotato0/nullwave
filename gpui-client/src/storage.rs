use crate::appearance::Prefs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub prefs: Prefs,
    pub projects: Vec<PathBuf>,
    pub selected: Option<PathBuf>,
    pub tabs: Vec<ProjectTabs>,
}

#[derive(Serialize, Deserialize)]
pub struct ProjectTabs {
    pub path: PathBuf,
    pub active: Option<usize>,
    pub entries: Vec<SavedTab>,
}
#[derive(Serialize, Deserialize)]
pub struct SavedTab {
    pub kind: crate::station::Kind,
    pub title: String,
    pub thread: Option<String>,
}

impl Layout {
    fn path() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("NULLWAVE_DATA_DIR") {
            return Some(PathBuf::from(dir).join("gpui-workspace.json"));
        }
        Some(
            PathBuf::from(std::env::var_os("HOME")?)
                .join("Library/Application Support/Nullwave/gpui-workspace.json"),
        )
    }

    pub fn load() -> Self {
        if let Some(mut saved) = Self::path()
            .and_then(|p| fs::read(p).ok())
            .and_then(|d| serde_json::from_slice::<Self>(&d).ok())
        {
            saved.prefs.normalize();
            return saved;
        }
        // The previous Mac client stores its project shelf as JSON data inside CFPreferences.
        let mut state = Self::default();
        if std::env::var_os("NULLWAVE_DATA_DIR").is_some() {
            return state;
        }
        if let Some(home) = std::env::var_os("HOME") {
            let preferences =
                PathBuf::from(&home).join("Library/Preferences/local.nullwave.desktop.plist");
            let legacy_preferences =
                PathBuf::from(home).join("Library/Preferences/local.codexworkbench.desktop.plist");
            let prefs = plist::Value::from_file(preferences)
                .ok()
                .and_then(|value| value.into_dictionary())
                .unwrap_or_default();
            let legacy = plist::Value::from_file(legacy_preferences)
                .ok()
                .and_then(|value| value.into_dictionary());
            let value = |key| {
                prefs
                    .get(key)
                    .or_else(|| legacy.as_ref().and_then(|items| items.get(key)))
            };
            if let Some(saved) = prefs
                .get("oneWorkspace.v1")
                .and_then(plist::Value::as_data)
                .and_then(|data| serde_json::from_slice::<serde_json::Value>(data).ok())
            {
                if let Some(rows) = saved["projects"].as_array() {
                    state.projects = rows
                        .iter()
                        .filter_map(|p| p["path"].as_str())
                        .map(PathBuf::from)
                        .filter(|p| p.is_dir())
                        .collect();
                }
                state.selected = saved["selectedProject"].as_str().map(PathBuf::from);
            }
            let read = |key| value(key).and_then(plist::Value::as_string);
            if let Some(theme) = read("oneTheme") {
                state.prefs.theme = theme.to_owned();
            }
            if let Some(scene) =
                read("oneBackdrop").filter(|s| crate::appearance::SCENES.contains(s))
            {
                state.prefs.scene = scene.to_owned();
            }
            state.prefs.still = value("oneStill")
                .and_then(plist::Value::as_boolean)
                .unwrap_or(false);

            let read_number = |key: &str| {
                value(key).and_then(|value| {
                    value
                        .as_real()
                        .or_else(|| value.as_signed_integer().map(|integer| integer as f64))
                })
            };
            if let Some(font) = read("oneFontFamily") {
                state.prefs.font = font.to_owned();
            }
            if let Some(size) = read_number("oneFontSize") {
                state.prefs.font_size = size as f32;
            }
            if let Some(height) = read_number("oneLineHeight") {
                state.prefs.line_height = height as f32;
            }
            if let Some(weight) = read_number("oneFontWeight") {
                state.prefs.font_weight = weight as f32;
            }
            if let Some(tracking) = read_number("oneFontTracking") {
                state.prefs.tracking = tracking as f32;
            }
            if let Some(word_wrap) =
                value("nullwave.fileWordWrap").and_then(plist::Value::as_boolean)
            {
                state.prefs.word_wrap = word_wrap;
            }
            if let Some(tab_size) =
                value("nullwave.editorTabSize").and_then(plist::Value::as_signed_integer)
            {
                state.prefs.tab_size = tab_size.max(0) as usize;
            }
            if let Some(restore) = value("oneRestore").and_then(plist::Value::as_boolean) {
                state.prefs.restore_workspace = restore;
            }
        }
        state.prefs.normalize();
        state
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, path)
    }
}

pub fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
