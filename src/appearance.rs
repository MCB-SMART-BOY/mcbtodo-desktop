//! Keep native input fields, overlays and hand-drawn content on the same palette.
//! GPUI updates and paints all windows on the application thread.
use gpui_kit::{
    App, Window,
    component::{Theme, ThemeMode},
};
use std::cell::Cell;

mod preferences;
pub(crate) use preferences::{
    Preferences, layers, preferences, preferences_error, save_preferences,
};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum, PartialEq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

thread_local! {
    static OVERRIDE: Cell<Option<Appearance>> = const { Cell::new(None) };
    static CURRENT: Cell<&'static Colors> = const { Cell::new(&LIGHT) };
}

impl Appearance {
    /// Load once for all GPUI windows. A command-line override is not saved
    /// when changing unrelated preferences.
    pub fn initialize(paths: &mcbtodo_client::model::WorkspacePaths, appearance: Option<Self>) {
        preferences::load(paths);
        OVERRIDE.set(appearance);
    }

    pub(crate) fn reload(window: &mut Window, cx: &mut App) {
        let previous = Self::preference();
        preferences::reload();
        if Self::preference() != previous {
            sync(window, cx);
        }
    }

    pub(crate) fn preference() -> Self {
        OVERRIDE.get().unwrap_or_else(|| preferences().appearance)
    }

    pub(crate) fn choose(self, window: &mut Window, cx: &mut App) -> Result<(), String> {
        save_preferences(Preferences {
            appearance: self,
            ..preferences()
        })?;
        OVERRIDE.set(None);
        sync(window, cx);
        Ok(())
    }

    pub(crate) fn cycle(window: &mut Window, cx: &mut App) -> &'static str {
        let choice = if std::ptr::eq(colors(), &DARK) {
            Self::Light
        } else {
            Self::Dark
        };
        match choice.choose(window, cx) {
            Ok(()) => choice.name(),
            Err(_) => "未保存，请检查桌面设置",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::System => "跟随系统",
            Self::Light => "浅色",
            Self::Dark => "深色",
        }
    }
}

fn sync(window: &mut Window, cx: &mut App) {
    let mode = match Appearance::preference() {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
        Appearance::System => window.appearance().into(),
    };
    CURRENT.set(if mode == ThemeMode::Dark {
        &DARK
    } else {
        &LIGHT
    });
    Theme::change(mode, Some(window), cx);
    // Mirror the custom-drawn shell in component inputs, menus and focus rings.
    // Theme::update also refreshes its token and Base-layer projections.
    Theme::update(cx, |theme| {
        let c = colors();
        let t = &mut theme.colors;
        let color = |hex| gpui_kit::rgb(hex).into();
        t.background = color(c.panel);
        t.foreground = color(c.text);
        t.primary = color(c.ink);
        t.primary_foreground = color(c.inverse);
        t.primary_hover = color(c.ink_hover);
        t.primary_active = color(c.ink_hover);
        t.accent = color(c.select);
        t.accent_foreground = color(c.text);
        t.caret = color(c.accent);
        t.ring = color(c.focus);
        t.selection = gpui_kit::rgba((c.accent << 8) | 0x36).into();
        t.border = color(c.border);
        t.input = color(c.edge);
        t.popover = color(c.panel);
        t.popover_foreground = color(c.text);
        t.muted = color(c.soft);
        t.muted_foreground = color(c.muted);
        t.list = color(c.panel);
        t.list_hover = color(c.hover);
        t.list_active = color(c.select);
        t.list_active_border = color(c.focus);
        t.secondary = color(c.soft);
        t.secondary_hover = color(c.hover);
        t.secondary_active = color(c.select);
        t.secondary_foreground = color(c.subtle);
        t.danger = color(c.red);
        theme.font_family = "Noto Sans CJK SC".into();
    });
}

pub(crate) fn observe(window: &mut Window, cx: &mut App) {
    sync(window, cx);
    window.observe_window_appearance(sync).detach();
}

pub(crate) fn colors() -> &'static Colors {
    CURRENT.get()
}

pub(crate) struct Colors {
    pub bg: u32,
    /// The input surface is explicitly painted. GPUI's input token is the border.
    pub field: u32,
    pub focus: u32,
    pub selected_tint: u32,
    pub positive: u32,
    pub shadow: u32,
    pub shadow_strength: u32,
    pub panel: u32,
    pub card: u32,
    pub border: u32,
    pub text: u32,
    pub hover: u32,
    /// Prototype `--soft`: the faintest raised surface (event cards, tabs).
    pub soft: u32,
    pub amber: u32,
    /// Progress and informational messages. Never used for primary actions.
    pub info: u32,
    /// Navigation, links and keyboard focus.
    pub accent: u32,
    pub muted: u32,
    pub red: u32,
    pub select: u32,
    pub rule: u32,
    pub violet: u32,
    pub jade: u32,
    pub scrim: u32,
    pub info_fill: u32,
    pub purple_fill: u32,
    /// Neutral event surface, kept separate from success and selection.
    pub event_fill: u32,
    pub amber_fill: u32,
    pub disabled: u32,
    pub edge: u32,
    pub subtle: u32,
    pub ink: u32,
    pub ink_hover: u32,
    pub inverse: u32,
    pub grid_minor: u32,
    pub event_rule: u32,
    pub event_edge: u32,
    pub error_fill: u32,
}

pub(crate) static LIGHT: Colors = Colors {
    bg: 0xf7f7f8,
    field: 0xf6f6f7,
    focus: 0x5559c6,
    selected_tint: 0xefeff7,
    positive: 0x236752,
    shadow: 0x171821,
    shadow_strength: 1,
    panel: 0xffffff,
    card: 0xffffff,
    border: 0xe7e7ea,
    text: 0x1e1f24,
    hover: 0xededf0,
    soft: 0xf6f6f7,
    amber: 0x854d10,
    info: 0x385c85,
    accent: 0x5054b7,
    muted: 0x616168,
    red: 0xa73146,
    select: 0xe9e9ed,
    rule: 0xededf0,
    violet: 0x6a4da0,
    jade: 0x21605d,
    scrim: 0x17234725,
    info_fill: 0xebf3fc,
    purple_fill: 0xf3effb,
    event_fill: 0xf3f3f7,
    amber_fill: 0xfff5e7,
    disabled: 0x858fa1,
    edge: 0x81818a,
    subtle: 0x404047,
    ink: 0x585ac8,
    ink_hover: 0x4346aa,
    inverse: 0xffffff,
    grid_minor: 0xf5f5f6,
    event_rule: 0xe9e9ef,
    event_edge: 0x797b9a,
    error_fill: 0xfff0f2,
};

pub(crate) static DARK: Colors = Colors {
    bg: 0x18191c,
    field: 0x25262a,
    focus: 0xb4b6ff,
    selected_tint: 0x313141,
    positive: 0x8ad5b6,
    shadow: 0x000000,
    shadow_strength: 2,
    panel: 0x1d1e21,
    card: 0x232428,
    border: 0x333439,
    text: 0xeeeff1,
    hover: 0x292a2f,
    soft: 0x25262b,
    amber: 0xffca86,
    info: 0xa2caff,
    accent: 0xb9baff,
    muted: 0xababb4,
    red: 0xffa4b4,
    select: 0x323339,
    rule: 0x2f3035,
    violet: 0xcdb9ff,
    jade: 0x86d6cb,
    scrim: 0x05091925,
    info_fill: 0x222e40,
    purple_fill: 0x302941,
    event_fill: 0x2a2b32,
    amber_fill: 0x362c21,
    disabled: 0x8995a9,
    edge: 0x888994,
    subtle: 0xd4d4db,
    ink: 0xb4b6ff,
    ink_hover: 0xc4c6ff,
    inverse: 0x17171d,
    grid_minor: 0x292a2e,
    event_rule: 0x36373f,
    event_edge: 0x989ab1,
    error_fill: 0x3b2531,
};

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn luminance(hex: u32) -> f64 {
        let channel = |shift: u32| {
            let v = f64::from((hex >> shift) & 255) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    #[test]
    fn semantic_ink_survives_active_and_tinted_surfaces() {
        let check = |a, b, threshold| {
            let (x, y) = (luminance(a), luminance(b));
            assert!(
                (x.max(y) + 0.05) / (x.min(y) + 0.05) >= threshold,
                "{a:06x} on {b:06x} needs {threshold}:1"
            );
        };
        for c in [&LIGHT, &DARK] {
            for surface in [
                c.bg,
                c.panel,
                c.soft,
                c.selected_tint,
                c.field,
                c.hover,
                c.select,
                c.event_fill,
                c.info_fill,
                c.amber_fill,
                c.error_fill,
            ] {
                for text in [
                    c.text, c.subtle, c.muted, c.accent, c.info, c.amber, c.red, c.positive,
                ] {
                    check(text, surface, 4.5);
                }
                for marker in [c.edge, c.event_edge, c.ink, c.focus] {
                    check(marker, surface, 3.);
                }
            }
            for action in [c.focus, c.ink, c.ink_hover] {
                check(c.inverse, action, 4.5);
            }
        }
    }

    #[test]
    fn readable_body_labels_and_primary_actions() {
        for c in [&LIGHT, &DARK] {
            for foreground in [
                c.text, c.subtle, c.muted, c.accent, c.red, c.jade, c.amber, c.positive, c.violet,
                c.info,
            ] {
                for surface in [c.bg, c.panel, c.card] {
                    let (a, b) = (luminance(foreground), luminance(surface));
                    assert!(
                        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                        "{foreground:x} on {surface:x}"
                    );
                }
            }
        }
    }
}
