use super::*;
use gpui::FontWeight;

#[derive(Clone)]
pub(super) struct Typography {
    pub family: String,
    pub height: f32,
    pub weight: f32,
    pub tracking: f32,
    pub advanced: bool,
    pub picking: bool,
    pub query: String,
    pub families: Vec<String>,
}
impl Default for Typography {
    fn default() -> Self {
        Self {
            family: String::new(),
            height: 1.2,
            weight: 0.5,
            tracking: 0.,
            advanced: false,
            picking: false,
            query: String::new(),
            families: vec![],
        }
    }
}
impl Typography {
    pub fn load() -> Self {
        Self {
            family: store::string("oneFontFamily").unwrap_or_default(),
            height: store::number("oneLineHeight", 1.2).clamp(1., 2.),
            weight: store::number("oneFontWeight", 0.5).clamp(0., 1.),
            tracking: store::number("oneFontTracking", 0.).clamp(-0.5, 2.),
            ..Default::default()
        }
    }
    pub fn family(&self) -> gpui::SharedString {
        if self.family.is_empty() {
            MONO.into()
        } else {
            self.family.clone().into()
        }
    }
    pub fn font_weight(&self) -> FontWeight {
        if self.family.is_empty() {
            if self.weight < 0.34 {
                FontWeight::LIGHT
            } else if self.weight > 0.68 {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            }
        } else {
            FontWeight(100. + self.weight * 700.)
        }
    }
    pub fn line(&self, size: f32) -> f32 {
        (size * 1.2 * self.height).ceil()
    }
}
impl NullwaveApp {
    pub(super) fn close_preferences(&mut self, cx: &mut Context<Self>) {
        self.appearance.preview = None;
        self.settings_window = None;
        self.commit_collaboration_budget(cx);
        cx.notify();
        self.typography.picking = false;
        self.agent_menu = None;
        self.wechat_guide = false;
        self.wechat.popup = wechat::Popup::None;
        if matches!(
            self.field,
            Field::FontSearch
                | Field::CollaborationBudget(_)
                | Field::WeChatMessage
                | Field::WeChatCode
        ) {
            self.focus(Field::None);
        }
    }
    pub(super) fn reset_typography(&mut self) {
        self.font_size = 18.;
        self.typography = Typography {
            advanced: true,
            ..Default::default()
        };
        store::set_string("oneFontFamily", "");
        for (key, v) in [
            ("oneFontSize", 18.),
            ("oneLineHeight", 1.2),
            ("oneFontWeight", 0.5),
            ("oneFontTracking", 0.),
        ] {
            store::set_number(key, v);
        }
    }
}
