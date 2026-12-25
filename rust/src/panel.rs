//! The content of the settings window: what is where, what it looks like and what it does. No window here.

use crate::app::{Action, App, AskedBy, Change, CheckFeedback, UpdateProgress};
use crate::appearance::{Appearance, Rgb, MAX_RADIUS, PRESETS, WEIGHTS};
use crate::geometry::Rect;
use crate::i18n::LANGUAGES;
use crate::paint::{paint, Canvas, Paint, Stage};
use crate::settings::{Lines, Position, Settings, VisualStyle};
use crate::shortcuts::{Command, Held, Keys, Refused, ESCAPE, TAB};
use crate::text::{Fit, Font, Shaped, Shaper};
use crate::update::CURRENT_VERSION;
use std::collections::HashMap;
use std::rc::Rc;

pub const WIDTH: f64 = 560.0;
const HOME: &str = "https://github.com/Peter11300/LyricsMarquee";
const ISSUES: &str = "https://github.com/Peter11300/LyricsMarquee/issues/new/choose";
const FONT_SIZES: [f64; 5] = [17.0, 21.0, 26.0, 32.0, 40.0];
const MARGIN: f64 = 20.0;

pub const BACK: Rgb = Rgb(0x0f, 0x14, 0x1e);
const WHITE: Rgb = Rgb(255, 255, 255);
const BLACK: Rgb = Rgb(0, 0, 0);
pub const ACCENT: Rgb = Rgb(0x6e, 0xe7, 0xb7);
const TEXT: Paint = paint(Rgb(0xf1, 0xf5, 0xf9), 1.0);
const SOFT: Paint = paint(Rgb(0xcb, 0xd5, 0xe1), 1.0);
const MUTED: Paint = paint(Rgb(0x94, 0xa3, 0xb8), 1.0);
const GREEN: Paint = paint(ACCENT, 1.0);
const ON_GREEN: Paint = paint(Rgb(0x05, 0x2e, 0x16), 1.0);
const WARNING: Paint = paint(Rgb(0xfd, 0xba, 0x74), 1.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    AutoLaunch,
    SmartHide,
    Fullscreen,
    MvSync,
    WordByWord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Opacity,
    Radius,
}

/// What a part of the window does. Always the same for the same part, so the keyboard focus can stay on it.
#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Act(Action),
    Toggle(Toggle),
    More,
    Custom,
    Preset(usize),
    Weight(u16),
    ResetLook,
    Slide(Slider),
    PickColor(usize),
    PickFont,
    /// Waits for new keys for this shortcut, or stops waiting.
    Record(Command),
    NoShortcut(Command),
    DefaultShortcut(Command),
    Close,
}

/// What the window has to do itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Act(Action),
    PickColor(usize),
    PickFont,
    /// Give them to [`Panel::choose_keys`], which has to know whether they are free.
    Keys(Command, Keys),
    Close,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Text,
    Heading,
    Button,
    /// Opens and closes a part of the window
    Section(bool),
    Radio(bool),
    Check(bool),
    Slider,
    /// A text that is read aloud as soon as it is there
    Status,
}

/// Where the mouse is, seen from a part of the window.
#[derive(Clone, Copy, PartialEq)]
enum Mouse {
    Away,
    Over,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Pill(bool),
    Primary,
    Normal,
    Ghost,
    Link,
    Summary(bool),
}

#[derive(Clone, Debug, PartialEq)]
enum Look {
    /// Only there to be pressed or read aloud
    Nothing,
    Box { fill: Paint, border: Option<Paint>, radius: f64 },
    Text { text: String, font: Font, fit: Fit, color: Paint, strong: Vec<usize>, outline: Option<Rgb> },
    Button { style: Style, text: String, font: Font, swatch: Option<[Rgb; 2]> },
    Check(bool),
    Slider(f64),
    Color(Rgb),
    Scenery,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// In pixels from the upper left corner of the content
    pub rect: Rect,
    look: Look,
    pub msg: Option<Msg>,
    pub is_enabled: bool,
    pub role: Role,
    /// For screen readers; "" = decoration
    pub name: String,
}

impl Element {
    /// Of a slider, 0..=1
    pub fn value(&self) -> Option<f64> {
        if let Look::Slider(value) = self.look { Some(value) } else { None }
    }
}

/// Which shortcut it is about, and how many were refused so far
pub type News = (Command, u32);

#[derive(Default)]
pub struct Panel {
    pub scale: f64,
    pub elements: Vec<Element>,
    pub height: f64,
    pub is_first_run: bool,
    pub is_more_open: bool,
    is_custom_open: bool,
    /// Changed here, not in the settings yet
    pub draft: Option<(Appearance, f64)>,
    pub focus: Option<Msg>,
    /// The focus was moved by the keyboard, so it has to be seen.
    pub shows_focus: bool,
    pub hover: Option<Msg>,
    /// The mouse button went down on it and is still held.
    pub pressed: Option<Msg>,
    /// The next keys that are pressed become the shortcut for this one.
    pub recording: Option<Command>,
    /// Of the keys chosen last
    refused: Option<(Command, Refused)>,
    refusals: u32,
    /// What was down when the keyboard was looked at last
    seen: Option<Result<Keys, Refused>>,
    /// There is nothing to say of the key that is down now, until it is let go.
    is_seen_enough: bool,
    /// The keys just chosen are still down, and would act at once if they were listened for already.
    pub are_keys_down: bool,
    letters: HashMap<String, Rc<Shaped>>,
}

struct Builder<'a> {
    app: &'a App,
    panel: &'a Panel,
    shaper: &'a mut dyn Shaper,
    out: Vec<Element>,
    y: f64,
}

fn font(size: f64, weight: u16) -> Font {
    Font { family: String::new(), size, weight, spacing: 0.0, line_height: 1.4 }
}

/// Splits "<strong>a</strong>b" into the plain text and the lengths of the parts, which are strong and not in turn.
fn strong_parts(html: &str) -> (String, Vec<usize>) {
    let parts: Vec<&str> = html.split("<strong>").flat_map(|s| match s.split_once("</strong>") { Some((a, b)) => vec![a, b], None => vec!["", s] }).collect();
    (parts.concat(), parts.iter().map(|p| p.encode_utf16().count()).collect())
}

impl Builder<'_> {
    fn k(&self, v: f64) -> f64 {
        (v * self.panel.scale).round()
    }
    fn t(&self, key: &str) -> String {
        self.app.t(key)
    }
    fn scaled(&self, font: Font) -> Font {
        Font { size: font.size * self.panel.scale, ..font }
    }

    fn push(&mut self, rect: Rect, look: Look) -> &mut Element {
        self.out.push(Element { rect, look, msg: None, is_enabled: true, role: Role::Text, name: String::new() });
        self.out.last_mut().expect("just added")
    }

    /// Returns its size.
    fn text(&mut self, x: f64, y: f64, text: impl Into<String>, font: Font, fit: Fit, color: Paint) -> (f64, f64) {
        let text = text.into();
        let font = self.scaled(font);
        let (width, height) = self.shaper.size(&text, &font, fit);
        let (width, height) = (width.ceil(), height.ceil());
        let name = text.clone();
        self.push(Rect { x, y, width, height }, Look::Text { text, font, fit, color, strong: vec![], outline: None }).name = name;
        (width, height)
    }

    fn button(&mut self, x: f64, y: f64, width: Option<f64>, style: Style, text: String, msg: Msg, role: Role) -> Rect {
        let (size, weight, pad_x, pad_y) = match style {
            Style::Pill(on) => (12.0, if on { 700 } else { 400 }, 11.0, 5.0),
            Style::Primary | Style::Normal => (12.5, 600, 13.0, 7.0),
            Style::Ghost => (11.5, 400, 9.0, 4.0),
            Style::Link => (11.5, 400, 4.0, 3.0),
            Style::Summary(_) => (12.5, 400, 4.0, 8.0),
        };
        let font = self.scaled(font(size, weight));
        // Always as wide as with bold letters, so the row does not move when another one is chosen
        let bold = Font { weight: weight.max(if matches!(style, Style::Pill(_)) { 700 } else { 400 }), ..font.clone() };
        let (w, h) = self.shaper.size(&text, &bold, Fit::Line);
        let arrow = if matches!(style, Style::Summary(_)) { self.k(14.0) } else { 0.0 };
        let rect = Rect { x, y, width: width.unwrap_or(w.ceil() + arrow + 2.0 * self.k(pad_x)), height: h.ceil() + 2.0 * self.k(pad_y) };
        let name = text.clone();
        let e = self.push(rect, Look::Button { style, text, font, swatch: None });
        (e.msg, e.role, e.name) = (Some(msg), role, name);
        rect
    }

    /// Buttons side by side, in as many rows as it takes. Returns the lower end.
    fn pills(&mut self, x: f64, y: f64, width: f64, items: Vec<(String, bool, Msg)>) -> f64 {
        let gap = self.k(6.0);
        let (mut at, mut top, mut bottom) = (x, y, y);
        for (text, is_on, msg) in items {
            let role = Role::Radio(is_on);
            let mut rect = self.button(at, top, None, Style::Pill(is_on), text, msg, role);
            if rect.right() > x + width && at > x {
                (at, top) = (x, bottom + gap);
                (rect.x, rect.y) = (at, top);
                self.out.last_mut().expect("the button").rect = rect;
            }
            at = rect.right() + gap;
            bottom = bottom.max(rect.bottom());
        }
        bottom
    }

    /// A box with a title; `content` gets x, y and width and returns its lower end.
    fn card_at(&mut self, x: f64, y: f64, width: f64, title: String, content: impl FnOnce(&mut Self, f64, f64, f64) -> f64) -> f64 {
        let index = self.out.len();
        let look = Look::Box { fill: paint(Rgb(0x17, 0x1f, 0x2e), 1.0), border: Some(paint(WHITE, 0.08)), radius: 12.0 };
        self.push(Rect { x, y, width, height: 0.0 }, look);
        let (px, py) = (self.k(14.0), self.k(12.0));
        let inner = width - 2.0 * px;
        let (_, h) = self.text(x + px, y + py, title, font(12.0, 600), Fit::Ellipsis(inner), MUTED);
        self.out.last_mut().expect("the title").role = Role::Heading;
        let bottom = content(self, x + px, y + py + h + self.k(8.0), inner) + py;
        self.out[index].rect.height = bottom - y;
        bottom
    }

    fn card(&mut self, title: &str, content: impl FnOnce(&mut Self, f64, f64, f64) -> f64) {
        let (x, width) = self.column();
        let title = self.t(title);
        self.y = self.card_at(x, self.y, width, title, content) + self.k(10.0);
    }

    fn column(&self) -> (f64, f64) {
        (self.k(MARGIN), self.k(WIDTH) - 2.0 * self.k(MARGIN))
    }

    // ---- The parts from top to bottom ----

    fn header(&mut self) {
        let (x, width) = self.column();
        let y = self.y;
        let size = self.k(34.0);
        self.push(Rect { x, y, width: size, height: size }, Look::Box { fill: paint(Rgb(0x16, 0x20, 0x32), 1.0), border: Some(paint(ACCENT, 0.35)), radius: 10.0 });
        let (w, h) = self.shaper.size("♫", &self.scaled(font(18.0, 400)), Fit::Line);
        self.text(x + ((size - w) / 2.0).round(), y + ((size - h) / 2.0).round(), "♫", font(18.0, 400), Fit::Line, GREEN);
        self.out.last_mut().expect("the note").name.clear();

        // What is playing, on the right
        let label = match self.app.shown_track() {
            Some(t) if t.artist.is_empty() => format!("♪ {}", t.title),
            Some(t) => format!("♪ {} — {}", t.title, t.artist),
            None => self.t("waitingShort"),
        };
        let pad = self.k(10.0);
        let most = self.k(220.0);
        let small = font(11.5, 400);
        let (w, h) = self.shaper.size(&label, &self.scaled(small.clone()), Fit::Ellipsis(most));
        let pill = Rect { x: x + width - w.ceil() - 2.0 * pad, y: y + self.k(4.0), width: w.ceil() + 2.0 * pad, height: h.ceil() + 2.0 * self.k(5.0) };
        self.push(pill, Look::Box { fill: paint(ACCENT, 0.14), border: Some(paint(ACCENT, 0.25)), radius: 999.0 });
        self.text(pill.x + pad, pill.y + self.k(5.0), label, small, Fit::Ellipsis(w.ceil()), GREEN);

        let left = x + size + pad;
        let (w, h) = self.text(left, y - self.k(3.0), "LyricsMarquee", font(17.0, 700), Fit::Line, TEXT);
        self.out.last_mut().expect("the name").role = Role::Heading;
        self.text(left + w + self.k(6.0), y + self.k(3.0), format!("v{CURRENT_VERSION}"), font(11.0, 500), Fit::Line, MUTED);
        let tagline = self.t("appTagline");
        let (_, h2) = self.text(left, y - self.k(3.0) + h, tagline, font(11.5, 400), Fit::Wrapped(pill.x - left - pad), MUTED);
        self.y = (y + size).max(y - self.k(3.0) + h + h2) + self.k(14.0);
    }

    fn update_banner(&mut self) {
        let Some(info) = self.app.update_info() else { return };
        let (version, can_install) = (info.latest_version.clone(), info.installer.is_some());
        let (sub, button, is_enabled) = match self.app.update_progress() {
            Some(UpdateProgress::Downloading(pct)) => {
                let text = self.app.tr("btnDownloadingPct", &[("pct", &pct.to_string())]);
                (text.clone(), text, false)
            }
            Some(UpdateProgress::Installing) => (self.t("btnInstalling"), self.t("btnInstalling"), false),
            Some(UpdateProgress::Failed(err)) => (err.clone(), self.t("btnRetryUpdate"), true),
            None if can_install => (self.t("updateBannerSub"), self.t("btnUpdateNow"), true),
            None => (self.t("updateBannerPage"), self.t("btnDownloadRelease"), true),
        };
        let title = self.app.tr("updateBannerTitle", &[("version", &version)]);
        let (x, width) = self.column();
        let index = self.out.len();
        self.push(Rect::default(), Look::Box { fill: paint(Rgb(0x1c, 0x4a, 0x5c), 0.75), border: Some(paint(ACCENT, 0.45)), radius: 12.0 });
        self.side_by_side(index, x, width, (title, GREEN), sub, SOFT, Some((button, is_enabled, Msg::Act(Action::InstallUpdate))), None);
        self.y += self.k(12.0);
    }

    /// Two lines of text with something on the right; the box `index` is put around them.
    #[allow(clippy::too_many_arguments)]
    fn side_by_side(&mut self, index: usize, x: f64, width: f64, title: (String, Paint), sub: String, sub_color: Paint, button: Option<(String, bool, Msg)>, badge: Option<String>) {
        let (px, py) = (self.k(14.0), self.k(10.0));
        let y = self.y;
        let mut right = x + width - px;
        let first = self.out.len();
        if let Some((text, is_enabled, msg)) = button {
            let rect = self.button(0.0, 0.0, None, Style::Primary, text, msg, Role::Button);
            right -= rect.width;
            let e = self.out.last_mut().expect("the button");
            (e.rect.x, e.is_enabled) = (right, is_enabled);
        } else if let Some(text) = badge {
            let (w, h) = self.shaper.size(&text, &self.scaled(font(11.5, 600)), Fit::Line);
            let rect = Rect { x: right - w.ceil() - 2.0 * self.k(10.0), y: 0.0, width: w.ceil() + 2.0 * self.k(10.0), height: h.ceil() + 2.0 * self.k(4.0) };
            self.push(rect, Look::Box { fill: paint(ACCENT, 0.16), border: None, radius: 999.0 });
            self.text(rect.x + self.k(10.0), self.k(4.0), text, font(11.5, 600), Fit::Line, GREEN);
            right = rect.x;
        }
        let last = self.out.len();
        let room = Fit::Wrapped(right - self.k(10.0) - x - px);
        let (_, h) = self.text(x + px, y + py, title.0, font(12.5, 600), room, title.1);
        let (_, h2) = self.text(x + px, y + py + h + self.k(2.0), sub, font(11.0, 400), room, sub_color);
        let height = h + self.k(2.0) + h2 + 2.0 * py;
        let tallest = self.out[first..last].iter().map(|e| e.rect.height).fold(0.0, f64::max);
        for e in &mut self.out[first..last] {
            e.rect.y += (y + (height - tallest) / 2.0).round();
        }
        self.out[index].rect = Rect { x, y, width, height };
        self.y += height;
    }

    fn guide(&mut self) {
        let (x, width) = self.column();
        let (px, py) = (self.k(14.0), self.k(10.0));
        let index = self.out.len();
        self.push(Rect::default(), Look::Box { fill: paint(Rgb(0x60, 0xdd, 0xce), 0.10), border: Some(paint(ACCENT, 0.22)), radius: 12.0 });
        let shortcut = match self.app.shortcut(Command::Visible) {
            none if none.is_empty() => none,
            keys => self.app.tr("guideShortcut", &[("shortcut", &keys)]),
        };
        let (text, strong) = strong_parts(&self.app.tr(if cfg!(target_os = "macos") { "guideMac" } else { "guideWin" }, &[("shortcut", &shortcut)]));
        let wide = Font { line_height: 1.55, ..font(12.0, 400) };
        let (_, h) = self.text(x + px, self.y + py, text, wide.clone(), Fit::Wrapped(width - 2.0 * px), paint(Rgb(0xdb, 0xea, 0xfe), 1.0));
        if let Look::Text { strong: s, .. } = &mut self.out.last_mut().expect("the text").look {
            *s = strong;
        }
        let mut height = h;
        for text in self.app.taken_shortcuts() {
            height += self.k(6.0);
            height += self.text(x + px, self.y + py + height, text, wide.clone(), Fit::Wrapped(width - 2.0 * px), WARNING).1;
        }
        self.out[index].rect = Rect { x, y: self.y, width, height: height + 2.0 * py };
        self.y += height + 2.0 * py + self.k(12.0);
    }

    fn engine(&mut self) {
        let app = self.app;
        let (title, sub, button, badge) = if app.engine.is_installing {
            let title = match app.engine.progress {
                None => app.t("engineInstallingTitle"),
                Some(percent) => app.tr("engineDownloading", &[("pct", &percent.to_string())]),
            };
            (title, app.t("engineInstallingSub"), None, None)
        } else if app.engine.is_ready.is_none() {
            ("…".to_string(), String::new(), None, None)
        } else if app.engine.is_ready == Some(true) && app.engine.is_in_trouble {
            let (sub, button, action) = if crate::mv_sync::CAN_INSTALL_ENGINE {
                ("engineTroubleDescWin", "btnUpdateEngineWin", Action::InstallEngine)
            } else {
                ("engineTroubleDescMac", if app.has_copied() { "btnCopied" } else { "btnCopyBrew" }, Action::CopyBrewCommand)
            };
            let sub = if app.engine.message.is_empty() { app.t(sub) } else { app.engine.message.clone() };
            (app.t("engineTroubleTitle"), sub, Some((app.t(button), true, Msg::Act(action))), None)
        } else if app.engine.is_ready == Some(true) {
            (app.t("engineReadyTitle"), app.t("engineReadyDesc"), None, Some(app.t("engineReadyBadge")))
        } else if !crate::mv_sync::CAN_INSTALL_ENGINE {
            (app.t("engineMissingTitle"), app.t("engineMissingDescMac"), Some((app.t(if app.has_copied() { "btnCopied" } else { "btnCopyBrew" }), true, Msg::Act(Action::CopyBrewCommand))), None)
        } else {
            let has_failed = !app.engine.message.is_empty();
            let sub = if has_failed { app.engine.message.clone() } else { app.t("engineMissingDescWin") };
            let button = app.t(if has_failed { "btnReinstallEngine" } else { "btnInstallEngine" });
            (app.t("engineMissingTitle"), sub, Some((button, true, Msg::Act(Action::InstallEngine))), None)
        };
        self.card("secEngine", |b, x, y, width| {
            let (start, pad) = (b.y, b.k(14.0));
            let index = b.out.len();
            b.push(Rect::default(), Look::Nothing);
            b.y = y - b.k(10.0);
            b.side_by_side(index, x - pad, width + 2.0 * pad, (title, SOFT), sub, MUTED, button, badge);
            let bottom = b.y - b.k(10.0);
            b.y = start;
            bottom
        });
    }

    fn done_button(&mut self) {
        let (x, width) = self.column();
        let text = self.t(if self.panel.is_first_run { "btnStart" } else { "btnMinimizeTray" });
        self.y = self.button(x, self.y, Some(width), Style::Primary, text, Msg::Close, Role::Button).bottom() + self.k(6.0);
    }

    fn summary(&mut self, x: f64, y: f64, key: &str, is_open: bool, msg: Msg) -> f64 {
        let text = self.t(key);
        self.button(x, y, None, Style::Summary(is_open), text, msg, Role::Section(is_open)).bottom()
    }

    fn choices(&mut self, s: &Settings) {
        let set = |change| Msg::Act(Action::Set(change));
        self.card("secLines", |b, x, y, width| {
            let mut items: Vec<_> = Lines::COUNTS.iter().map(|n| (b.t(&format!("pill{n}")), s.visible_lines == Lines::Count(*n), set(Change::Lines(Lines::Count(*n))))).collect();
            items.push((b.t("pillFullscreen"), s.visible_lines == Lines::Fullscreen, set(Change::Lines(Lines::Fullscreen))));
            b.pills(x, y, width, items)
        });

        let (x, width) = self.column();
        let half = ((width - self.k(10.0)) / 2.0).floor();
        let top = self.y;
        let first = self.out.len();
        let title = self.t("secStyle");
        let left = self.card_at(x, top, half, title, |b, x, y, width| {
            let styles = [(VisualStyle::FrostedPill, "pillFrosted"), (VisualStyle::FullWidthBar, "pillFullWidth"), (VisualStyle::TransparentText, "pillTransparent")];
            let items = styles.map(|(style, key)| (b.t(key), s.visual_style == style, set(Change::Style(style))));
            b.pills(x, y, width, items.into())
        });
        let second = self.out.len();
        let title = self.t("secPos");
        let right = self.card_at(x + width - half, top, half, title, |b, x, y, width| {
            let places = [(Position::Bottom, "pillBottom"), (Position::Center, "pillCenter"), (Position::Top, "pillTop")];
            let mut items: Vec<_> = places.map(|(place, key)| (b.t(key), s.position == place, set(Change::Position(place)))).into();
            let is_unlocked = b.app.is_unlocked();
            items.push((b.t(if is_unlocked { "pillLockDrag" } else { "pillDrag" }), is_unlocked, Msg::Act(Action::ToggleDrag)));
            let bottom = b.pills(x, y, width, items);
            b.out.last_mut().expect("the button").role = Role::Check(is_unlocked);
            bottom
        });
        self.y = left.max(right);
        for card in [first, second] {
            self.out[card].rect.height = self.y - top;
        }
        self.y += self.k(10.0);
    }

    fn appearance(&mut self, s: &Settings) {
        let (look, opacity) = self.panel.draft.clone().unwrap_or_else(|| (s.appearance.clone(), s.opacity));
        let is_bare = s.visual_style == VisualStyle::TransparentText;
        self.card("secAppearance", |b, x, y, width| {
            let mut y = b.sample(x, y, width, &look, opacity, is_bare) + b.k(10.0);
            let first = b.out.len();
            let presets = PRESETS.iter().enumerate().map(|(i, (key, colors))| (b.t(key), look.colors() == *colors, Msg::Preset(i))).collect();
            b.pills_with_swatches(first, x, y, width, presets);
            y = b.out.last().expect("a preset").rect.bottom();
            let note = if is_bare { Some("apNoBackground") } else { look.is_low_contrast().then_some("apLowContrast") };
            if let Some(key) = note {
                let text = b.t(key);
                y += b.k(8.0);
                y += b.text(x, y, text, Font { line_height: 1.5, ..font(11.5, 400) }, Fit::Wrapped(width), WARNING).1;
            }
            y = b.summary(x, y + b.k(4.0), "apCustom", b.panel.is_custom_open, Msg::Custom);
            if b.panel.is_custom_open {
                y = b.custom_look(x, y, width, &look, opacity, is_bare);
            }
            y
        });
    }

    fn pills_with_swatches(&mut self, first: usize, x: f64, y: f64, width: f64, items: Vec<(String, bool, Msg)>) {
        let (gap, room) = (self.k(6.0), self.k(33.0));
        let colors: Vec<[Rgb; 2]> = PRESETS.iter().map(|(_, c)| [c[3], c[0]]).collect();
        self.pills(x, y, f64::INFINITY, items);
        let (mut at, mut top) = (x, y);
        for (e, colors) in self.out[first..].iter_mut().zip(colors) {
            e.rect.width += room;
            if at + e.rect.width > x + width && at > x {
                (at, top) = (x, top + e.rect.height + gap);
            }
            (e.rect.x, e.rect.y) = (at, top);
            at = e.rect.right() + gap;
            if let Look::Button { swatch, .. } = &mut e.look {
                *swatch = Some(colors);
            }
        }
    }

    /// A small lyrics bar in front of something bright. Returns the lower end.
    fn sample(&mut self, x: f64, y: f64, width: f64, look: &Appearance, opacity: f64, is_bare: bool) -> f64 {
        let index = self.out.len();
        self.push(Rect::default(), Look::Scenery);
        self.push(Rect::default(), Look::Box { fill: paint(look.background, if is_bare { 0.0 } else { opacity }), border: None, radius: look.radius.min(26.0) });
        let (stage, pad) = (self.k(12.0), self.k(10.0));
        let mut top = y + stage + pad;
        let small = Font { family: look.font_family.clone(), line_height: 1.6, ..font(13.0, 400) };
        let large = Font { size: 18.0, weight: look.weight, ..small.clone() };
        let rows = [
            (self.t("apSamplePrev"), &small, paint(look.text, 0.86)),
            (format!("♪ {}", self.t("apSampleNow")), &large, paint(look.active, 1.0)),
            (self.t("apSampleNext"), &small, paint(look.text, 0.86)),
        ];
        for (text, font, color) in rows {
            let (w, h) = self.text(0.0, top, text, font.clone(), Fit::Ellipsis(width - 4.0 * stage), color);
            let e = self.out.last_mut().expect("the text");
            e.rect.x = (x + (width - w) / 2.0).round();
            e.name.clear();
            if let Look::Text { outline, .. } = &mut e.look {
                *outline = is_bare.then(|| look.outline());
            }
            top += h;
        }
        let bar = Rect { x: x + stage, y: y + stage, width: width - 2.0 * stage, height: top + pad - y - stage };
        self.out[index].rect = Rect { x, y, width, height: bar.height + 2.0 * stage };
        self.out[index + 1].rect = bar;
        y + bar.height + 2.0 * stage
    }

    fn custom_look(&mut self, x: f64, y: f64, width: f64, look: &Appearance, opacity: f64, is_bare: bool) -> f64 {
        let row = self.k(38.0);
        let half = ((width - self.k(18.0)) / 2.0).floor();
        let place = |i: usize| (if i % 2 == 0 { x } else { x + width - half }, y + (i / 2) as f64 * row);
        let label = |b: &mut Self, x: f64, y: f64, key: &str, room: f64| {
            let text = b.t(key);
            let height = b.shaper.size(&text, &b.scaled(font(12.5, 400)), Fit::Line).1;
            b.text(x, y + ((b.k(28.0) - height) / 2.0).round(), text, font(12.5, 400), Fit::Ellipsis(room), TEXT);
            b.out.last_mut().expect("the label").name.clear(); // said by the control itself
        };
        for (i, (key, color)) in ["apActive", "apText", "apAccent", "apBg"].into_iter().zip(look.colors()).enumerate() {
            let (left, top) = place(i);
            let size = (self.k(44.0), self.k(26.0));
            label(self, left, top, key, half - size.0 - self.k(10.0));
            let name = format!("{} {}", self.t(key), color.hex());
            let e = self.push(Rect { x: left + half - size.0, y: top + self.panel.scale.round(), width: size.0, height: size.1 }, Look::Color(color));
            (e.msg, e.role, e.name, e.is_enabled) = (Some(Msg::PickColor(i)), Role::Button, name, !(is_bare && i == 3));
        }
        let sliders = [("apOpacity", Slider::Opacity, opacity), ("apRadius", Slider::Radius, look.radius / MAX_RADIUS)];
        for (i, (key, slider, value)) in sliders.into_iter().enumerate() {
            let (left, top) = place(4 + i);
            let w = self.k(100.0); // leaves room for "Background strength"
            label(self, left, top, key, half - w - self.k(10.0));
            let name = self.t(key);
            let e = self.push(Rect { x: left + half - w, y: top, width: w, height: 0.0 }, Look::Slider(value));
            (e.msg, e.role, e.name, e.is_enabled) = (Some(Msg::Slide(slider)), Role::Slider, name, !is_bare);
            let height = self.k(28.0);
            self.out.last_mut().expect("the slider").rect.height = height;
        }
        let mut y = y + 3.0 * row;
        label(self, x, y, "apWeight", half);
        let first = self.out.len();
        let items = WEIGHTS.map(|w| (self.t(&format!("apWeight{w}")), look.weight == w, Msg::Weight(w)));
        self.pills(x, y, width, items.into());
        let shift = x + width - self.out.last().expect("a weight").rect.right();
        self.out[first..].iter_mut().for_each(|e| e.rect.x += shift);
        y += row;
        label(self, x, y, "apFont", half);
        let text = if look.font_family.is_empty() { self.t("apFontSystem") } else { look.font_family.clone() };
        let shown = self.shorten(&format!("{text}  ▾"), self.k(230.0));
        let rect = self.button(x, y, None, Style::Normal, shown, Msg::PickFont, Role::Button);
        let name = format!("{}: {text}", self.t("apFont"));
        let e = self.out.last_mut().expect("the button");
        (e.rect.x, e.name) = (x + width - rect.width, name);
        y += row;
        let text = self.t("apReset");
        let rect = self.button(x, y, None, Style::Ghost, text, Msg::ResetLook, Role::Button);
        self.out.last_mut().expect("the button").rect.x = x + width - rect.width;
        y + rect.height
    }

    fn shorten(&mut self, text: &str, width: f64) -> String {
        let font = self.scaled(font(12.5, 600));
        let mut chars: Vec<char> = text.chars().collect();
        while chars.len() > 8 && self.shaper.size(&chars.iter().collect::<String>(), &font, Fit::Line).0 > width {
            chars.remove(chars.len() - 4);
        }
        chars.into_iter().collect()
    }

    fn toggles(&mut self, s: &Settings) {
        let rows = [
            (Toggle::AutoLaunch, "toggleAutoLaunch", self.app.auto_launch),
            (Toggle::SmartHide, "toggleSmartHide", s.smart_hide()),
            (Toggle::Fullscreen, "toggleFullscreenHide", s.hide_when_fullscreen),
            (Toggle::MvSync, "toggleMvSync", s.auto_mv_sync),
            (Toggle::WordByWord, "toggleWordByWord", s.word_by_word),
        ];
        self.card("secToggles", |b, x, mut y, width| {
            let last = rows.len() - 1;
            for (i, (toggle, key, is_on)) in rows.into_iter().enumerate() {
                let top = y;
                let pad = b.k(9.0);
                let row = b.out.len();
                b.push(Rect::default(), Look::Nothing);
                if i > 0 {
                    let line = b.panel.scale.round().max(1.0);
                    b.push(Rect { x, y, width, height: line }, Look::Box { fill: paint(WHITE, 0.06), border: None, radius: 0.0 });
                    y += pad;
                }
                let title = b.t(&format!("{key}Title"));
                let room = width - b.k(17.0 + 14.0);
                let box_y = y + b.k(1.0);
                y += b.text(x, y, title.clone(), font(13.0, 600), Fit::Wrapped(room), TEXT).1;
                let mut name = title;
                for (when, end, back, color, text_color) in [("whenOn", "On", paint(ACCENT, 0.14), GREEN, SOFT), ("whenOff", "Off", paint(MUTED.color, 0.16), MUTED, MUTED)] {
                    y += b.k(4.0);
                    let (when, text) = (b.t(when), b.t(&format!("{key}{end}")));
                    name += &format!("\n{when}: {text}");
                    let tag_font = font(10.5, 700);
                    let widest = ["whenOn", "whenOff"].map(|k| { let t = b.t(k); b.shaper.size(&t, &b.scaled(tag_font.clone()), Fit::Line).0 }).into_iter().fold(0.0, f64::max).ceil() + 2.0 * b.k(5.0);
                    let (w, h) = b.shaper.size(&when, &b.scaled(tag_font.clone()), Fit::Line);
                    b.push(Rect { x, y: y + b.k(1.0), width: widest, height: h.ceil() }, Look::Box { fill: back, border: None, radius: 4.0 });
                    b.text(x + ((widest - w) / 2.0).round(), y + b.k(1.0), when, tag_font, Fit::Line, color);
                    let left = widest + b.k(7.0);
                    y += b.text(x + left, y, text, Font { line_height: 1.45, ..font(11.5, 400) }, Fit::Wrapped(room - left), text_color).1;
                }
                let size = b.k(17.0);
                b.push(Rect { x: x + width - size, y: box_y, width: size, height: size }, Look::Check(is_on));
                y += if i < last { pad } else { 0.0 };
                b.out[row + 1..].iter_mut().for_each(|e| e.name.clear()); // all of it is said together
                let e = &mut b.out[row];
                (e.rect, e.msg, e.role, e.name) = (Rect { x, y: top, width, height: y - top }, Some(Msg::Toggle(toggle)), Role::Check(is_on), name);
            }
            y
        });
    }

    fn shortcuts(&mut self) {
        self.card("secShortcuts", |b, x, mut y, width| {
            let text = b.t("shortcutIntro");
            y += b.text(x, y, text, font(11.5, 400), Fit::Wrapped(width), MUTED).1;
            for command in Command::ALL {
                y = b.shortcut(command, x, y + b.k(9.0), width);
            }
            y
        });
    }

    /// What it is for, its keys, and what became of the last attempt to choose others. Returns the lower end.
    fn shortcut(&mut self, command: Command, x: f64, y: f64, width: f64) -> f64 {
        let app = self.app;
        let name = app.command_name(command);
        let keys = app.settings.shortcuts.get(command);
        let label = keys.map_or_else(|| self.t("shortcutNone"), Keys::label);
        let is_recording = self.panel.recording == Some(command);

        let (left, gap) = (x + self.k(136.0), self.k(6.0));
        let (style, text) = if is_recording { (Style::Primary, self.t("shortcutPress")) } else { (Style::Normal, label.clone()) };
        let said = format!("{name}: {label}") + &if is_recording { format!(". {text}") } else { String::new() };
        let mut rect = self.button(left, y, None, style, text, Msg::Record(command), Role::Button);
        rect.width = rect.width.max(self.k(150.0));
        let e = self.out.last_mut().expect("the button");
        (e.rect, e.name) = (rect, said);

        let mut at = rect.right() + gap;
        let others = [("shortcutClear", Msg::NoShortcut(command), keys.is_some()), ("shortcutDefault", Msg::DefaultShortcut(command), keys != command.default_keys())];
        for (key, msg, _) in others.into_iter().filter(|(.., is_useful)| *is_useful && !is_recording) {
            let text = self.t(key);
            let said = format!("{name}: {text}");
            let small = self.button(at, y, None, Style::Ghost, text, msg, Role::Button);
            let e = self.out.last_mut().expect("the button");
            (e.rect.y, e.name) = (y + ((rect.height - small.height) / 2.0).round(), said);
            at = small.right() + gap;
        }

        let room = Fit::Wrapped(left - x - gap);
        let height = self.shaper.size(&name, &self.scaled(font(12.5, 400)), room).1;
        self.text(x, y + ((rect.height - height) / 2.0).round().max(0.0), name, font(12.5, 400), room, TEXT);
        self.out.last_mut().expect("the label").name.clear(); // said by the buttons
        let bottom = rect.bottom().max(y + height);

        let hint = self.t("shortcutHint");
        let (text, color) = match self.panel.refused.filter(|(c, _)| *c == command) {
            Some((_, why)) => (match why {
                Refused::Unusable => app.tr("shortcutUnusable", &[("hint", &hint)]),
                Refused::Reserved(keys) => app.tr("shortcutReserved", &[("shortcut", &keys.label())]),
                Refused::UsedBy(keys, other) => app.tr("shortcutUsedBy", &[("shortcut", &keys.label()), ("command", &app.command_name(other))]),
                Refused::Taken(keys) => app.tr("shortcutTakenNow", &[("shortcut", &keys.label())]),
            }, WARNING),
            None if is_recording => (hint, SOFT),
            None => return bottom,
        };
        let top = bottom + self.k(5.0);
        let (_, height) = self.text(x, top, text, Font { line_height: 1.5, ..font(11.5, 400) }, Fit::Wrapped(width), color);
        let is_every_second = self.panel.refusals % 2 == 1;
        let e = self.out.last_mut().expect("the text");
        e.role = Role::Status;
        if is_every_second {
            e.name.push('\u{200b}'); // not heard, but the same words once more are something new to a screen reader
        }
        top + height
    }

    fn footer(&mut self) {
        let (x, width) = self.column();
        let y = self.y + self.k(2.0);
        let text = self.t("btnManualSearch");
        let first = self.button(x, y, None, Style::Normal, text, Msg::Act(Action::OpenSearch), Role::Button);
        let text = self.t(if self.app.settings.is_visible { "btnHideLyrics" } else { "btnShowLyrics" });
        let mut last = self.button(first.right() + self.k(6.0), y, None, Style::Normal, text, Msg::Act(Action::ToggleVisible), Role::Button);
        let (text, is_enabled) = match (self.app.check_feedback(), self.app.update_info()) {
            (Some(CheckFeedback::Checking), _) => (self.t("btnChecking"), false),
            (Some(CheckFeedback::UpToDate), _) => (self.t("btnUpToDate"), true),
            (Some(CheckFeedback::Failed), _) => (self.t("btnCheckFailed"), true),
            (None, Some(info)) => (self.app.tr("btnHasUpdate", &[("version", &info.latest_version)]), true),
            (None, None) => (self.t("btnCheckUpdate"), true),
        };
        let rect = self.button(0.0, y, None, Style::Ghost, text, Msg::Act(Action::CheckUpdates(AskedBy::SettingsWindow)), Role::Button);
        let left = x + width - rect.width;
        let below = if left < last.right() + self.k(6.0) { last.height + self.k(6.0) } else { ((last.height - rect.height) / 2.0).round() };
        let e = self.out.last_mut().expect("the button");
        (e.rect.x, e.rect.y, e.is_enabled) = (left, y + below, is_enabled);
        last.height = last.height.max(below + rect.height);

        let mut y = last.bottom() + self.k(10.0);
        let line = self.panel.scale.round().max(1.0);
        self.push(Rect { x, y, width, height: line }, Look::Box { fill: paint(WHITE, 0.06), border: None, radius: 0.0 });
        y += self.k(6.0);
        let link = |url: &str| Msg::Act(Action::OpenUrl(url.into()));
        let text = self.t("linkStarGitHub");
        let star = self.button(x, y, None, Style::Link, text, link(HOME), Role::Button);
        let text = self.t("linkReportIssue");
        let rect = self.button(0.0, y, None, Style::Link, text, link(ISSUES), Role::Button);
        self.out.last_mut().expect("the button").rect.x = x + width - rect.width;
        self.y = star.bottom();
    }
}

impl Panel {
    pub fn new(is_first_run: bool, scale: f64) -> Self {
        Self { scale, is_first_run, is_more_open: !is_first_run, ..Self::default() }
    }

    /// Looks at the program again; true when something is different.
    pub fn update(&mut self, app: &App, shaper: &mut dyn Shaper) -> bool {
        let mut b = Builder { app, panel: self, shaper, out: Vec::with_capacity(160), y: 0.0 };
        b.y = b.k(18.0);
        b.header();
        b.update_banner();
        b.guide();
        b.engine();
        b.done_button();
        let (x, _) = b.column();
        b.y = b.summary(x, b.y, "moreSettings", self.is_more_open, Msg::More) + b.k(4.0);
        if self.is_more_open {
            let s = &app.settings;
            b.choices(s);
            b.appearance(s);
            b.card("secFont", |b, x, y, width| {
                let items = FONT_SIZES.map(|size| (b.t(&format!("pillFont{size}")), s.font_size == size, Msg::Act(Action::Set(Change::FontSize(size)))));
                b.pills(x, y, width, items.into())
            });
            b.toggles(s);
            b.shortcuts();
            b.card("secLanguage", |b, x, y, width| {
                let set = |id| Msg::Act(Action::Set(Change::Language(id)));
                let mut items = vec![(b.t("langAuto"), s.language == "auto", set("auto"))];
                items.extend(LANGUAGES.map(|(id, name)| (name.to_string(), s.language == id, set(id))));
                b.pills(x, y, width, items)
            });
            b.footer();
        }
        let height = b.y + b.k(14.0);
        let elements = b.out;
        let is_other = elements != self.elements || height != self.height;
        (self.elements, self.height) = (elements, height);
        is_other
    }

    pub fn at(&self, x: f64, y: f64) -> Option<&Element> {
        self.elements.iter().rev().find(|e| e.msg.is_some() && e.is_enabled && e.rect.contains(x, y))
    }

    /// Where something is told that must be seen, whatever part of the window is in sight. With what tells it from the
    /// news before.
    pub fn news(&self) -> Option<(News, Rect)> {
        let command = self.recording.or(self.refused.map(|(command, _)| command))?;
        self.elements.iter().find(|e| e.role == Role::Status).map(|e| ((command, self.refusals), e.rect))
    }

    pub fn find(&self, msg: &Msg) -> Option<&Element> {
        self.elements.iter().find(|e| e.msg.as_ref() == Some(msg))
    }

    /// The next (1) or previous (-1) part that can be used.
    pub fn move_focus(&mut self, by: isize) {
        let all: Vec<&Msg> = self.elements.iter().filter(|e| e.is_enabled).filter_map(|e| e.msg.as_ref()).collect();
        let at = self.focus.as_ref().and_then(|f| all.iter().position(|m| *m == f));
        let next = match at {
            Some(at) => (at as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by > 0 => 0,
            None => all.len() - 1,
        };
        self.focus = Some(all[next].clone());
        self.shows_focus = true;
    }

    fn change_look(&mut self, app: &App, change: impl FnOnce(&mut Appearance, &mut f64)) {
        let (mut look, mut opacity) = self.draft.take().unwrap_or_else(|| (app.settings.appearance.clone(), app.settings.opacity));
        change(&mut look, &mut opacity);
        self.draft = Some((look, opacity));
    }

    /// What is to be written into the settings.
    pub fn take_draft(&mut self) -> Option<Action> {
        self.draft.take().map(|(look, opacity)| Action::Set(Change::Look(look, opacity)))
    }

    pub fn set_color(&mut self, app: &App, index: usize, color: Rgb) {
        self.change_look(app, |look, _| {
            let mut colors = look.colors();
            colors[index] = color;
            *look = look.with_colors(colors);
        });
    }
    pub fn set_font(&mut self, app: &App, family: String) {
        self.change_look(app, |look, _| look.font_family = family);
    }
    /// 0..=1
    pub fn slide(&mut self, app: &App, slider: Slider, value: f64) {
        let value = value.clamp(0.0, 1.0);
        self.change_look(app, |look, opacity| match slider {
            Slider::Opacity => *opacity = (value * 100.0).round() / 100.0,
            Slider::Radius => look.radius = (value * MAX_RADIUS).round(),
        });
    }
    /// With the arrow keys; `by` is -1 or 1.
    pub fn step(&mut self, app: &App, slider: Slider, by: f64) {
        let (look, opacity) = self.draft.clone().unwrap_or_else(|| (app.settings.appearance.clone(), app.settings.opacity));
        match slider {
            Slider::Opacity => self.slide(app, slider, opacity + by * 0.05),
            Slider::Radius => self.slide(app, slider, (look.radius + by) / MAX_RADIUS),
        }
    }

    /// Whether all keys are for this window: they are chosen here, or still down from that. The shortcuts must not
    /// work meanwhile, and work again as soon as the user has gone somewhere else.
    pub fn takes_all_keys(&mut self, has_focus: bool) -> bool {
        if !has_focus || self.recording.is_some_and(|c| self.focus != Some(Msg::Record(c))) {
            // What another program or the system did with the keys is news to whoever comes back from there
            let is_news = !has_focus && matches!(self.refused, Some((_, Refused::Taken(_) | Refused::Reserved(_))));
            if self.recording.take().is_some() && !is_news {
                self.refused = None;
            }
            self.are_keys_down = false;
        }
        self.recording.is_some() || self.are_keys_down
    }

    /// Of keys that are the shortcut of another program or of the system this window is told nothing: they get them
    /// instead. So while keys are waited for, the keyboard itself is looked at now and then. `down` is what
    /// [`Keys::down`] finds. True when there is something to tell; keys are only chosen in [`Self::key_down`].
    pub fn see_keys(&mut self, down: Option<Result<Keys, Refused>>, is_leaving: bool, check: impl FnOnce(Keys) -> Option<Refused>) -> bool {
        let is_new = std::mem::replace(&mut self.seen, down) != down;
        let (Some(command), Some(keys)) = (self.recording, down) else {
            self.is_seen_enough = false;
            return false;
        };
        // The window may be about to be told of new ones; next time it has been
        if self.is_seen_enough || is_new && !is_leaving {
            return false;
        }
        let why = match keys {
            Ok(keys) => check(keys),
            Err(Refused::Unusable) => return false, // nobody else wants them, and more may be held down in a moment
            Err(why) => Some(why),
        };
        self.is_seen_enough = true;
        if let Some(why) = why {
            self.refuse(command, why);
        }
        why.is_some()
    }

    fn refuse(&mut self, command: Command, why: Refused) {
        self.refused = Some((command, why));
        self.refusals += 1;
    }

    /// Whether [`Self::key_down`] wants to know about this key. Everything else does what it always does, also Tab: it
    /// goes on to the next part.
    pub fn wants_key(&self, code: u16, held: Held, is_repeat: bool) -> bool {
        match self.recording {
            Some(_) => code != TAB || held.control || held.alt || held.command,
            None => self.are_keys_down && is_repeat,
        }
    }

    /// Not for Ctrl, Shift and their like, which are only held down for the key that comes after them.
    pub fn key_down(&mut self, app: &App, code: u16, held: Held, is_repeat: bool, check: impl FnOnce(Keys) -> Option<Refused>) -> Option<Action> {
        let command = self.recording.filter(|_| !is_repeat)?; // the key that began this may still be down as well
        if code == ESCAPE && held == Held::default() {
            (self.recording, self.refused) = (None, None);
            return None;
        }
        self.is_seen_enough = true;
        let action = self.choose_keys(app, command, Keys::pressed(code, held), check);
        self.are_keys_down = action.is_some();
        action
    }

    /// Changes nothing when they cannot be had: then the reason is shown, and what is waited for is still waited for.
    /// `check` knows what only the system can tell.
    pub fn choose_keys(&mut self, app: &App, command: Command, keys: Result<Keys, Refused>, check: impl FnOnce(Keys) -> Option<Refused>) -> Option<Action> {
        let refused = match keys {
            Err(why) => Some(why),
            Ok(keys) => match app.settings.shortcuts.user_of(keys) {
                Some(other) if other != command => Some(Refused::UsedBy(keys, other)),
                _ => check(keys),
            },
        };
        if let Some(why) = refused {
            self.refuse(command, why);
            return None;
        }
        (self.recording, self.refused) = (None, None);
        Some(Action::Set(Change::Shortcut(command, keys.ok())))
    }

    pub fn press(&mut self, msg: &Msg, app: &App) -> Request {
        let s = &app.settings;
        let was_recording = self.recording.take();
        (self.refused, self.is_seen_enough) = (None, true); // what is down now has pressed this
        match msg {
            Msg::Act(action) => return Request::Act(action.clone()),
            Msg::Toggle(toggle) => {
                return Request::Act(match toggle {
                    Toggle::AutoLaunch => Action::AutoLaunch(!app.auto_launch),
                    Toggle::SmartHide => Action::SmartHide(!s.smart_hide()),
                    Toggle::Fullscreen => Action::Set(Change::HideFullscreen(!s.hide_when_fullscreen)),
                    Toggle::MvSync => Action::Set(Change::AutoMvSync(!s.auto_mv_sync)),
                    Toggle::WordByWord => Action::Set(Change::WordByWord(!s.word_by_word)),
                })
            }
            Msg::More => self.is_more_open = !self.is_more_open,
            Msg::Custom => self.is_custom_open = !self.is_custom_open,
            Msg::Preset(i) => self.change_look(app, |look, _| *look = look.with_colors(PRESETS[*i].1)),
            Msg::Weight(weight) => self.change_look(app, |look, _| look.weight = *weight),
            Msg::ResetLook => self.change_look(app, |look, opacity| (*look, *opacity) = (Appearance::default(), Settings::new("en").opacity)),
            Msg::PickColor(i) => return Request::PickColor(*i),
            Msg::PickFont => return Request::PickFont,
            Msg::Record(command) => {
                self.recording = (was_recording != Some(*command)).then_some(*command);
                self.focus = Some(msg.clone());
            }
            // The button goes away with this, but not the focus
            Msg::NoShortcut(command) => {
                self.focus = Some(Msg::Record(*command));
                return Request::Act(Action::Set(Change::Shortcut(*command, None)));
            }
            Msg::DefaultShortcut(command) => {
                self.focus = Some(Msg::Record(*command));
                return command.default_keys().map_or(Request::Nothing, |keys| Request::Keys(*command, keys));
            }
            Msg::Close => return Request::Close,
            Msg::Slide(_) => {}
        }
        Request::Nothing
    }

    // ---- Drawing ----

    fn shaped(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize], shaper: &mut dyn Shaper) -> Rc<Shaped> {
        if self.letters.len() > 400 {
            self.letters.clear(); // titles of songs and numbers come and go
        }
        self.letters.entry(format!("{text}\0{font:?}{fit:?}")).or_insert_with(|| Rc::new(shaper.shape(text, font, fit, parts))).clone()
    }

    /// The part of the content that starts at `scroll`.
    pub fn draw(&mut self, canvas: &mut Canvas, scroll: f64, shaper: &mut dyn Shaper) {
        let stage = canvas.whole();
        canvas.round_rect(Rect { x: 0.0, y: 0.0, width: canvas.width as f64, height: canvas.height as f64 }, 0.0, paint(BACK, 1.0), &stage);
        let elements = std::mem::take(&mut self.elements);
        for e in &elements {
            let rect = Rect { y: e.rect.y - scroll, ..e.rect };
            if rect.bottom() >= -40.0 && rect.y <= canvas.height as f64 + 40.0 {
                self.draw_element(canvas, e, rect, &stage, shaper);
            }
        }
        self.elements = elements;
    }

    fn draw_element(&mut self, canvas: &mut Canvas, e: &Element, rect: Rect, stage: &Stage, shaper: &mut dyn Shaper) {
        let k = self.scale;
        let line = k.round().max(1.0);
        let is_over = self.hover == e.msg;
        let mouse = if !e.is_enabled || e.msg.is_none() {
            Mouse::Away
        } else if self.pressed == e.msg && (is_over || e.role == Role::Slider) {
            Mouse::Down // a slider follows the mouse wherever it goes, anything else is let go of
        } else if is_over {
            Mouse::Over
        } else {
            Mouse::Away
        };
        let strength = if e.is_enabled { 1.0 } else { 0.45 };
        match &e.look {
            Look::Nothing => {
                if mouse == Mouse::Down {
                    let around = Rect { x: rect.x - 6.0 * k, y: rect.y, width: rect.width + 12.0 * k, height: rect.height };
                    canvas.round_rect(around, 6.0 * k, paint(WHITE, 0.08), stage);
                }
            }
            Look::Box { fill, border, radius } => {
                canvas.round_rect(rect, radius * k, *fill, stage);
                if let Some(border) = border {
                    canvas.frame(rect, radius * k, line, *border, stage);
                }
            }
            Look::Text { text, font, fit, color, strong, outline } => {
                let shaped = self.shaped(text, font, *fit, strong, shaper);
                if let Some(outline) = outline {
                    canvas.mask(&shaped.letters.blurred(3.0 * k), rect.x, rect.y, paint(*outline, 0.9), stage);
                    canvas.mask(&shaped.letters.blurred(4.0 * k), rect.x, rect.y + line, paint(*outline, 0.9), stage);
                }
                canvas.mask(&shaped.letters, rect.x, rect.y, *color, stage);
                for b in shaped.parts.iter().step_by(2).flatten() {
                    let part = Rect { x: rect.x + b.x, y: rect.y + b.y, ..*b };
                    canvas.mask(&shaped.letters, rect.x, rect.y, GREEN, &stage.within(part));
                }
            }
            Look::Button { style, text, font, swatch } => self.draw_button(canvas, rect, *style, (text, font), *swatch, mouse, strength, stage, shaper),
            Look::Check(is_on) => {
                if *is_on {
                    canvas.round_rect(rect, 4.0 * k, GREEN, stage);
                    let mark = self.shaped("✓", &Font { size: 13.0 * k, weight: 700, ..font(0.0, 700) }, Fit::Line, &[], shaper);
                    canvas.mask(&mark.letters, rect.x + (rect.width - mark.width) / 2.0, rect.y + (rect.height - mark.height) / 2.0, ON_GREEN, stage);
                } else {
                    canvas.round_rect(rect, 4.0 * k, paint(WHITE, 0.06), stage);
                    canvas.frame(rect, 4.0 * k, line, MUTED, stage);
                }
            }
            Look::Slider(value) => {
                let radius = 7.0 * k;
                let middle = rect.y + rect.height / 2.0;
                let track = Rect { x: rect.x, y: middle - 2.0 * k, width: rect.width, height: 4.0 * k };
                let x = rect.x + radius + (rect.width - 2.0 * radius) * value;
                canvas.round_rect(track, 2.0 * k, paint(WHITE, 0.22 * strength), stage);
                canvas.round_rect(Rect { width: x - rect.x, ..track }, 2.0 * k, GREEN.faded(strength), stage);
                let knob = match mouse {
                    Mouse::Down => GREEN.towards(paint(WHITE, 1.0), 0.5),
                    _ if e.is_enabled => GREEN,
                    _ => MUTED,
                };
                canvas.round_rect(Rect { x: x - radius, y: middle - radius, width: 2.0 * radius, height: 2.0 * radius }, radius, knob, stage);
            }
            Look::Color(color) => {
                canvas.round_rect(rect, 7.0 * k, paint(*color, strength), stage);
                if mouse == Mouse::Down {
                    canvas.round_rect(rect, 7.0 * k, paint(BLACK, 0.25), stage); // seen on bright colours, the frame on dark ones
                }
                let frame = match mouse { Mouse::Away => 0.3, Mouse::Over => 0.6, Mouse::Down => 1.0 };
                canvas.frame(rect, 7.0 * k, line, paint(WHITE, frame), stage);
            }
            Look::Scenery => canvas.gradient(rect, 10.0 * k, [Rgb(0x5b, 0x7f, 0xa6), Rgb(0xb9, 0x8a, 0x6b), Rgb(0xe3, 0xd3, 0xb6)], stage),
        }
        if self.shows_focus && e.msg.is_some() && self.focus == e.msg {
            let gap = 3.0 * k;
            let around = Rect { x: rect.x - gap, y: rect.y - gap, width: rect.width + 2.0 * gap, height: rect.height + 2.0 * gap };
            canvas.frame(around, 10.0 * k, 2.0 * k, GREEN, stage);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(&mut self, canvas: &mut Canvas, rect: Rect, style: Style, (text, font): (&str, &Font), swatch: Option<[Rgb; 2]>, mouse: Mouse, strength: f64, stage: &Stage, shaper: &mut dyn Shaper) {
        let k = self.scale;
        let is_hovered = mouse != Mouse::Away;
        let lit = |normal: f64, hovered: f64| paint(WHITE, if is_hovered { hovered } else { normal });
        let clear = paint(WHITE, 0.0);
        let (fill, border, color, radius) = match style {
            Style::Pill(true) => (GREEN, GREEN, ON_GREEN, 8.0),
            Style::Pill(false) => (lit(0.04, 0.10), paint(WHITE, 0.10), if is_hovered { TEXT } else { SOFT }, 8.0),
            Style::Primary => (if is_hovered { GREEN.towards(paint(WHITE, 1.0), 0.15) } else { GREEN }, clear, ON_GREEN, 9.0),
            Style::Normal => (lit(0.06, 0.12), paint(WHITE, 0.14), TEXT, 9.0),
            Style::Ghost => (clear, lit(0.12, 0.25), if is_hovered { TEXT } else { MUTED }, 7.0),
            Style::Link => (clear, clear, if is_hovered { GREEN } else { MUTED }, 6.0),
            Style::Summary(_) => (clear, clear, if is_hovered { TEXT } else { MUTED }, 6.0),
        };
        let fill = match (mouse, style) {
            (Mouse::Down, Style::Pill(true) | Style::Primary) => GREEN.towards(paint(BLACK, 1.0), 0.2),
            (Mouse::Down, _) => paint(WHITE, 0.2),
            _ => fill,
        };
        canvas.round_rect(rect, radius * k, fill.faded(strength), stage);
        canvas.frame(rect, radius * k, k.round().max(1.0), border.faded(strength), stage);
        let mut left = rect.x;
        if let Some([back, letter]) = swatch {
            let patch = Rect { x: rect.x + 11.0 * k, y: rect.y + (rect.height - 16.0 * k) / 2.0, width: 26.0 * k, height: 16.0 * k };
            canvas.round_rect(patch, 5.0 * k, paint(back, 1.0), stage);
            canvas.frame(patch, 5.0 * k, k.round().max(1.0), paint(WHITE, 0.35), stage);
            let a = self.shaped("A", &Font { size: 10.0 * k, weight: 800, ..font.clone() }, Fit::Line, &[], shaper);
            canvas.mask(&a.letters, patch.x + (patch.width - a.width) / 2.0, patch.y + (patch.height - a.height) / 2.0, paint(letter, 1.0), stage);
            left += 33.0 * k;
        }
        if let Style::Summary(is_open) = style {
            let arrow = self.shaped(if is_open { "▾" } else { "▸" }, font, Fit::Line, &[], shaper);
            canvas.mask(&arrow.letters, rect.x + 2.0 * k, rect.y + (rect.height - arrow.height) / 2.0, color, stage);
            left += 14.0 * k;
        }
        let shaped = self.shaped(text, font, Fit::Line, &[], shaper);
        canvas.mask(&shaped.letters, (left + (rect.right() - left - shaped.width) / 2.0).round(), rect.y + (rect.height - shaped.height) / 2.0, color.faded(strength), stage);
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
