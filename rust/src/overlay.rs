//! The lyrics bar: what is on it at a given moment, drawn into memory. No window, no clock.

use crate::app::{App, LyricsStatus, NOTICE_MS, SYSTEM_SOURCE};
use crate::appearance::Rgb;
use crate::geometry::Rect;
use crate::paint::{mix_colors, paint, scaled_area, Area, Canvas, Mask, Paint, Stage};
use crate::settings::{DisplayMode, Lines, Settings, Speed, VisualStyle};
use crate::text::{Fit, Font, Shaped, Shaper};
use crate::timeline::{find_active_line, map_mv_to_song, sung_position};
use crate::types::{Line, Lyrics, SyncMap, Track, Word};
use std::collections::HashMap;
use std::rc::Rc;

const COLOUR_STEP_MS: f64 = 33.0; // smooth enough for a colour edge, at a fraction of the cost of every frame
const CHECK_MS: f64 = 50.0; // everything that does not move only changes when the next line starts
const RESTING_MS: f64 = 500.0;
const EQ_STEP_MS: f64 = 125.0;
const POP_MS: f64 = 280.0;
const GLIDE_MS: f64 = 420.0;
const NOTICE_FADE_MS: f64 = 150.0;
const DRAG_GREEN: Rgb = Rgb(0x6e, 0xe7, 0xb7);
const PILL: f64 = 999.0;
const GAP: &str = "     ✦     ";

/// Fast at first, then slowly into place; the curve all movements of the bar use.
fn ease(t: f64) -> f64 {
    let bezier = |a: f64, b: f64, s: f64| 3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s;
    let t = t.clamp(0.0, 1.0);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let s = (low + high) / 2.0;
        if bezier(0.22, 0.36, s) < t { low = s } else { high = s }
    }
    bezier(1.0, 1.0, (low + high) / 2.0)
}

/// 0..=1. When the clock was set back in between, the movement is over.
fn progress(since: f64, now: f64, duration: f64) -> f64 {
    if now < since { 1.0 } else { ((now - since) / duration).min(1.0) }
}

/// Where the player is now, in seconds; it only reports now and then.
fn player_position(track: &Track, now: f64) -> Option<f64> {
    let reported = track.elapsed_time?;
    if !track.is_playing || track.playback_rate == 0.0 {
        return Some(reported.max(0.0));
    }
    let position = reported + ((now - track.captured_at) / 1000.0).max(0.0) * track.playback_rate;
    let end = track.duration.filter(|d| *d > 0.0).unwrap_or(f64::INFINITY);
    Some(position.min(end).max(0.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Compact,
    Ticker,
    /// A list following the song
    List,
    /// A list without times, moving slowly
    PlainList,
    /// Some lines of information in the middle
    Status,
}

/// The state of the program as far as it can be seen on the bar.
#[derive(Clone, Default, PartialEq)]
struct View {
    settings: Option<Settings>,
    track: Option<Track>,
    status: LyricsStatus,
    lyrics: Option<Rc<Lyrics>>,
    lyrics_revision: u64,
    sync_map: Option<SyncMap>,
    offset: f64,
    is_unlocked: bool,
    can_resize: bool,
    lang: &'static str,
    /// Second line of the badge
    sub: String,
    title: String,
    /// What the bar says when there are no lyrics to show, and below
    message: (String, String),
    interlude: String,
    hint: String,
    lock: String,
}

impl View {
    fn of(app: &App, previous: &Self) -> Self {
        let track = app.shown_track();
        let status = app.status();
        let revision = app.lyrics_revision();
        // Lyrics are only copied when there are others
        let lyrics = if revision == previous.lyrics_revision { previous.lyrics.clone() } else { app.lyrics().cloned().map(Rc::new) };
        let (title, sub) = match &track {
            None => (app.t("waitingShort"), app.t("waitingSub")),
            Some(track) => {
                let title = if track.title.is_empty() { app.t("unknownSong") } else { track.title.clone() };
                // Say why the lyrics are not following the music instead of leaving the user guessing
                let sub = if status == LyricsStatus::Plain {
                    app.t(if app.lyrics().is_some_and(|l| l.from_description) { "noteDescriptionLyrics" } else { "notePlainLyrics" })
                } else if status == LyricsStatus::Synced && !track.has_accurate_timestamp {
                    app.t("noteNoTimeline")
                } else {
                    let source = if track.source == SYSTEM_SOURCE { app.t("sourceSystem") } else { track.source.clone() };
                    [track.artist.clone(), source].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
                };
                (title, if sub.is_empty() { app.t("playingLabel") } else { sub })
            }
        };
        let message = match &track {
            None if matches!(app.settings.visible_lines, Lines::Count(1 | 2)) => (app.t("waitingOverlay"), String::new()),
            None => (app.t("waitingMultiOverlay"), String::new()),
            Some(track) => match status {
                LyricsStatus::Searching => (app.tr("searchingLyricsFor", &[("title", &track.title)]), track.artist.clone()),
                LyricsStatus::Instrumental => (app.t("instrumentalPlaying"), name_of(track)),
                LyricsStatus::NotFound => (format!("♪ {}", name_of(track)), app.t("notFoundHint")),
                _ => (format!("♪ {}", name_of(track)), String::new()),
            },
        };
        Self {
            settings: Some(app.settings.clone()),
            track, status, lyrics, lyrics_revision: revision, sub, title, message,
            sync_map: app.sync_map().cloned(),
            offset: app.manual_offset(),
            is_unlocked: app.is_unlocked(),
            can_resize: app.can_resize(),
            lang: app.lang(),
            interlude: app.t("mvInterlude"),
            hint: app.t("dragHint"),
            lock: app.t("lockBtn"),
        }
    }

    fn settings(&self) -> &Settings {
        self.settings.as_ref().expect("set by the first update")
    }

    fn lines(&self) -> &[Line] {
        self.lyrics.as_ref().map_or(&[], |l| &l.synced_lines)
    }

    fn is_playing(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.is_playing)
    }

    fn mode(&self) -> Mode {
        let is_multi = !matches!(self.settings().visible_lines, Lines::Count(1 | 2));
        let has_time = self.track.as_ref().is_some_and(|t| t.has_accurate_timestamp);
        let is_timed = self.status == LyricsStatus::Synced && !self.lines().is_empty();
        let has_lyrics = self.track.is_some() && (is_timed || self.status == LyricsStatus::Plain);
        if !has_lyrics {
            return if is_multi { Mode::Status } else { Mode::Compact };
        }
        if self.settings().display_mode == DisplayMode::Ticker || (!is_multi && !(is_timed && has_time)) {
            Mode::Ticker // without times one line cannot follow the song
        } else if !is_multi {
            Mode::Compact
        } else if is_timed && has_time {
            Mode::List
        } else {
            Mode::PlainList
        }
    }

    /// Every line there is, without the times.
    fn all_lines(&self) -> Vec<String> {
        let Some(lyrics) = &self.lyrics else { return vec![] };
        let lines: Vec<String> = if lyrics.has_synced() { lyrics.synced_lines.iter().map(|l| l.text.clone()).collect() } else { lyrics.plain_lines.clone() };
        lines.into_iter().filter(|l| !l.trim().is_empty()).collect()
    }

    /// (second of the song, whether the video shows something else right now)
    fn song_position(&self, now: f64) -> (Option<f64>, bool) {
        let Some(position) = self.track.as_ref().and_then(|t| player_position(t, now)) else { return (None, false) };
        let mapped = map_mv_to_song(position, self.sync_map.as_ref());
        (Some((mapped.song_sec + self.offset).max(0.0)), mapped.in_offtopic)
    }
}

fn name_of(track: &Track) -> String {
    if track.artist.is_empty() { track.title.clone() } else { format!("{} — {}", track.title, track.artist) }
}

/// Text ready to be drawn, with what is behind it.
struct Sprite {
    text: Shaped,
    shadows: Vec<(Mask, Paint)>,
}

impl Sprite {
    fn draw(&self, canvas: &mut Canvas, x: f64, y: f64, fill: Paint, stage: &Stage) {
        self.draw_shadow(canvas, x, y, 1.0, fill.alpha.min(1.0), stage);
        canvas.mask(&self.text.letters, x, y, fill, stage);
    }
    fn middle(&self) -> (f64, f64) {
        (self.text.width / 2.0, self.text.height / 2.0)
    }
    fn draw_shadow(&self, canvas: &mut Canvas, x: f64, y: f64, scale: f64, strength: f64, stage: &Stage) {
        for (mask, color) in &self.shadows {
            canvas.mask_scaled(mask, x, y, scale, self.middle(), color.faded(strength), stage);
        }
    }
}

/// One shadow: blur radius, distance below the letters, strength.
type Shadow = (f64, f64, f64);

/// Colours and sizes that follow from the settings.
struct Theme {
    scale: f64,
    active: Paint,
    text: Paint,
    accent: Paint,
    outline: Rgb,
    is_bare: bool,
    size: f64,
    weight: u16,
    family: String,
}

impl Theme {
    fn of(s: &Settings, scale: f64) -> Self {
        let look = &s.appearance;
        Self {
            scale,
            active: paint(look.active, 1.0),
            text: paint(look.text, 1.0),
            accent: paint(look.accent, 1.0),
            outline: look.outline(),
            is_bare: s.visual_style == VisualStyle::TransparentText,
            size: s.font_size * scale,
            weight: look.weight,
            family: look.font_family.clone(),
        }
    }

    fn font(&self, size: f64, weight: u16, spacing: f64, line_height: f64) -> Font {
        Font { family: self.family.clone(), size, weight, spacing, line_height }
    }

    /// Words of the current line that are still to be sung.
    fn dim(&self) -> Paint {
        // Without a background it is opaque: the outline would shine through and make the words hard to read on a video
        if self.is_bare { paint(mix_colors(self.outline, self.text.color, 0.72), 1.0) } else { self.text.faded(0.58) }
    }

    fn sprite(&self, text: Shaped, normal: &[(Shadow, Paint)], bare: &[Shadow], edge: f64) -> Sprite {
        let px = |v: f64| (v * self.scale).round() as i32;
        let shadows = if self.is_bare && !bare.is_empty() {
            // All in one colour, so they make one mask
            let blurred: Vec<Mask> = bare.iter().map(|(blur, ..)| text.letters.blurred(blur * self.scale)).collect();
            let room = blurred.iter().map(|m| -m.left + text.letters.left).max().unwrap_or(0) + px(3.0);
            let mut all = Mask { data: vec![0; text.letters.data.len()], ..text.letters.clone() }.padded(room as usize);
            for (mask, (_, dy, strength)) in blurred.iter().zip(bare) {
                all.add(mask, 0, px(*dy), *strength);
            }
            if edge > 0.0 {
                let d = px(1.0).max(1);
                [(d, d), (-d, -d), (d, -d), (-d, d)].into_iter().for_each(|(dx, dy)| all.add(&text.letters, dx, dy, edge));
            }
            vec![(all, paint(self.outline, 1.0))]
        } else if self.is_bare {
            vec![]
        } else {
            normal.iter().map(|((blur, dy, strength), color)| {
                let mut mask = text.letters.blurred(blur * self.scale);
                mask.top += px(*dy);
                (mask, color.faded(*strength))
            }).collect()
        };
        Sprite { text, shadows }
    }

    /// The line of the narrow bar and the running text.
    fn main_line(&self, text: Shaped) -> Sprite {
        self.sprite(text, &[((10.0, 2.0, 0.55), paint(self.outline, 1.0))], &[(2.0, 0.0, 0.98), (6.0, 2.0, 0.95), (14.0, 0.0, 0.82)], 0.85)
    }
    fn next_line(&self, text: Shaped) -> Sprite {
        self.sprite(text, &[], &[(4.0, 1.0, 0.95), (8.0, 0.0, 0.85)], 0.0)
    }
    fn active_item(&self, text: Shaped) -> Sprite {
        self.sprite(text, &[((18.0, 2.0, 0.32), self.accent), ((10.0, 2.0, 0.62), paint(self.outline, 1.0))], &[(2.0, 0.0, 0.98), (8.0, 2.0, 0.96), (18.0, 0.0, 0.85)], 0.88)
    }
    fn other_item(&self, text: Shaped) -> Sprite {
        self.sprite(text, &[], &[(6.0, 1.0, 0.95), (12.0, 0.0, 0.85)], 0.0)
    }
}

/// Look of a line in the list, by how far it is from the one being sung.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    color: Paint,
    scale: f64,
    /// 1 = the line being sung
    glow: f64,
}

impl Look {
    fn towards(self, to: Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self { color: self.color.towards(to.color, t), scale: mix(self.scale, to.scale), glow: mix(self.glow, to.glow) }
    }
}

struct Item {
    text: String,
    /// Upper end and height in the list
    top: f64,
    height: f64,
    from: Look,
    to: Look,
    weight: u16,
}

#[derive(Default)]
struct List {
    items: Vec<Item>,
    height: f64,
    width: f64,
    /// `None` = not placed yet; `Some(None)` = before the first line
    active: Option<Option<usize>>,
    glide_from: f64,
    glide_to: f64,
    since: f64,
    plain_scroll: f64,
    sprites: HashMap<(usize, u16), Sprite>,
}

#[derive(Default)]
struct Compact {
    /// What is shown, so that it is only made again when it changes
    key: Option<CompactKey>,
    text: String,
    line: Option<Sprite>,
    next: Option<Sprite>,
    is_muted: bool,
    words: Option<usize>,
    overflow: f64,
    scroll: f64,
    pause: f64,
    since: f64,
    /// What was shown before everything had to be made again. The same line goes on where it was.
    before: Option<(CompactKey, String)>,
}

#[derive(Clone, Debug, PartialEq)]
enum CompactKey {
    Message,
    Intro,
    Interlude(Option<usize>),
    Line(usize),
}

#[derive(Default)]
struct Ticker {
    /// Text, start and width of each piece
    pieces: Vec<(String, f64, f64)>,
    width: f64,
    offset: f64,
    sprites: HashMap<usize, Sprite>,
}

/// Everything that decides what a frame looks like once the content stands. Equal = no need to draw again.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pose {
    eq: [i32; 3],
    x: i32,
    y: i32,
    sung: i32,
    turn: i32,
    notice: i32,
    is_playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// Something is moving: with the next picture of the screen
    Frame,
    After(f64),
}

/// Parts of the bar that react to the mouse while it is unlocked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Bar,
    Lock,
    Left,
    Right,
}

/// The current line before any of its words is sung, with everything behind it. Once the list stands still, only this part
/// of the picture and the three bars of the badge change; the rest of a whole screen is not drawn again.
struct Unsung {
    area: Area,
    pixels: Vec<u32>,
}

#[derive(Default)]
pub struct Overlay {
    width: usize,
    height: usize,
    scale: f64,
    /// The user wants no animations (a setting of Windows)
    pub is_calm: bool,
    view: View,
    is_stale: bool,
    base: Vec<u32>,
    stage: Rect,
    eq_at: Option<(f64, f64)>,
    lock_button: Rect,
    drag_sprites: Option<(Sprite, Sprite)>,
    compact: Compact,
    list: List,
    ticker: Ticker,
    notice: Option<(String, f64, Option<Sprite>)>,
    pose: Option<Pose>,
    /// Belongs to the picture of `pose`.
    unsung: Option<Unsung>,
    last_frame: f64,
    is_colouring: bool,
    is_moving: bool,
}

impl Overlay {
    pub fn resize(&mut self, width: usize, height: usize, scale: f64) {
        if (width, height, scale) != (self.width, self.height, self.scale) {
            (self.width, self.height, self.scale) = (width, height, scale);
            self.is_stale = true;
        }
    }

    /// The next frame draws into an empty picture.
    pub fn forget_picture(&mut self) {
        self.pose = None;
    }

    /// Something went wrong in the middle of a picture: the next one is made from the beginning.
    pub fn start_over(&mut self) {
        self.is_stale = true;
        self.pose = None;
    }

    pub fn notice(&mut self, text: String, now: f64) {
        self.notice = Some((text, now, None));
    }

    /// The program did something: look at everything that is shown.
    pub fn update(&mut self, app: &App) {
        let view = View::of(app, &self.view);
        let old = &self.view;
        // The position moves on all the time and needs nothing to be made again
        let is_same = {
            // A pause changes the three bars of the badge, and they look at it themselves
            let still = |v: &View| View { track: v.track.clone().map(|t| Track { elapsed_time: None, captured_at: 0.0, duration: None, is_playing: false, playback_rate: 0.0, ..t }), offset: 0.0, sync_map: None, ..v.clone() };
            still(&view) == still(old)
        };
        if !is_same {
            let is_same_song = old.settings.is_some() && old.track.as_ref().map(name_of) == view.track.as_ref().map(name_of) && old.status == view.status;
            let is_same_list = is_same_song && old.lyrics_revision == view.lyrics_revision && old.mode() == view.mode();
            let compact = std::mem::take(&mut self.compact);
            if is_same_song {
                // Twice in a row without a frame between them: `before` is still there
                let before = compact.key.map(|key| (key, compact.text)).or(compact.before);
                self.compact = Compact { before, scroll: compact.scroll, pause: compact.pause, since: compact.since, ..Compact::default() };
            }
            self.list = List { plain_scroll: if is_same_list { self.list.plain_scroll } else { 0.0 }, ..List::default() };
            self.ticker = Ticker { offset: if is_same_list { self.ticker.offset } else { 0.0 }, ..Ticker::default() };
            self.is_stale = true;
        }
        self.view = view;
    }

    pub fn zone(&self, x: f64, y: f64) -> Zone {
        let edge = 18.0 * self.scale;
        if self.lock_button.contains(x, y) {
            Zone::Lock
        } else if self.view.can_resize && x < edge {
            Zone::Left
        } else if self.view.can_resize && x >= self.width as f64 - edge {
            Zone::Right
        } else {
            Zone::Bar
        }
    }

    pub fn next(&self) -> Next {
        if self.is_moving {
            Next::Frame
        } else if self.is_colouring {
            Next::After(COLOUR_STEP_MS)
        } else if self.view.is_playing() || self.notice.is_some() {
            Next::After(CHECK_MS)
        } else {
            Next::After(RESTING_MS)
        }
    }

    /// Draws into `pixels`, where the last picture still is, and returns the parts that are new; none when all of it is
    /// still right.
    pub fn frame(&mut self, pixels: &mut [u32], now: f64, shaper: &mut dyn Shaper) -> Vec<Area> {
        if self.view.settings.is_none() || pixels.len() != self.width * self.height || pixels.is_empty() {
            return vec![];
        }
        let dt = ((now - self.last_frame) / 1000.0).clamp(0.0, 0.05);
        self.last_frame = now;
        (self.is_moving, self.is_colouring) = (false, false);
        let theme = Theme::of(self.view.settings(), self.scale);
        if std::mem::take(&mut self.is_stale) {
            self.draw_base(&theme, shaper);
            self.pose = None;
        }
        let mode = self.view.mode();
        let mut pose = Pose { eq: self.eq_heights(now), is_playing: self.view.is_playing(), ..Pose::default() };
        match mode {
            Mode::Compact => self.pose_compact(&mut pose, &theme, dt, now, shaper),
            Mode::Ticker => self.pose_ticker(&mut pose, &theme, dt, shaper),
            Mode::List | Mode::PlainList | Mode::Status => self.pose_list(&mut pose, mode, &theme, dt, now, shaper),
        }
        self.pose_notice(&mut pose, &theme, now, shaper);
        let last = self.pose.replace(pose.clone());
        if last.as_ref() == Some(&pose) {
            return vec![];
        }
        let mut canvas = Canvas { width: self.width, height: self.height, pixels };
        if let Some(changed) = last.and_then(|last| self.draw_changes(&mut canvas, &theme, &last, &pose, now)) {
            return changed;
        }

        canvas.pixels.copy_from_slice(&self.base);
        self.draw_eq(&mut canvas, &theme, &pose);
        self.unsung = None;
        match mode {
            Mode::Compact => self.draw_compact(&mut canvas, &theme, now),
            Mode::Ticker => self.draw_ticker(&mut canvas, &theme),
            _ => {
                self.draw_list(&mut canvas, mode, &theme, now);
                if let Some(area) = self.sung_area(now).filter(|_| self.turn(now) >= 1.0) {
                    self.unsung = Some(Unsung { area, pixels: area.rows(self.width).flat_map(|row| canvas.pixels[row].iter().copied()).collect() });
                }
                self.draw_sung_words(&mut canvas, &theme, now);
            }
        }
        self.draw_handles(&mut canvas, &theme);
        self.draw_notice(&mut canvas, &pose);
        vec![Area { x0: 0, y0: 0, x1: self.width, y1: self.height }]
    }

    /// The bars of the badge and the words of the current line, when nothing else is different. `None`: more is.
    fn draw_changes(&self, canvas: &mut Canvas, theme: &Theme, last: &Pose, pose: &Pose, now: f64) -> Option<Vec<Area>> {
        let is_covered = self.view.is_unlocked || pose.notice != 0; // by something that is drawn on top
        if is_covered || *last != (Pose { eq: last.eq, is_playing: last.is_playing, sung: last.sung, ..pose.clone() }) {
            return None;
        }
        let words = if last.sung == pose.sung { None } else { Some(self.unsung.as_ref()?) };
        let bars = self.eq_area().filter(|_| (last.eq, last.is_playing) != (pose.eq, pose.is_playing)); // they are paler in a pause
        if let Some(area) = bars {
            area.rows(self.width).for_each(|row| canvas.pixels[row.clone()].copy_from_slice(&self.base[row]));
            self.draw_eq(canvas, theme, pose);
        }
        if let Some(Unsung { area, pixels }) = words {
            let width = (area.x1 - area.x0).max(1);
            area.rows(self.width).zip(pixels.chunks_exact(width)).for_each(|(row, before)| canvas.pixels[row].copy_from_slice(before));
            self.draw_sung_words(canvas, theme, now);
        }
        Some(bars.into_iter().chain(words.map(|w| w.area)).collect())
    }

    fn px(&self, v: f64) -> f64 {
        v * self.scale
    }

    // ---- What stands still: background, badge, border ----

    fn draw_base(&mut self, theme: &Theme, shaper: &mut dyn Shaper) {
        let mut base = std::mem::take(&mut self.base);
        base.clear();
        base.resize(self.width * self.height, 0);
        let mut canvas = Canvas { width: self.width, height: self.height, pixels: &mut base };
        let stage = canvas.whole();
        let whole = Rect { x: 0.0, y: 0.0, width: self.width as f64, height: self.height as f64 };
        let s = self.view.settings().clone();
        let is_multi = !matches!(self.view.mode(), Mode::Compact | Mode::Ticker);
        let is_full = is_multi && s.visible_lines == Lines::Fullscreen;
        let is_wide = s.visual_style == VisualStyle::FullWidthBar;
        let inset = if is_full || is_wide { (0.0, 0.0) } else { (self.px(10.0).round(), self.px(6.0).round()) };
        let bar = Rect { x: inset.0, y: inset.1, width: whole.width - 2.0 * inset.0, height: whole.height - 2.0 * inset.1 };
        let line = self.px(1.0).round().max(1.0);
        if self.view.is_unlocked {
            // Windows lets the mouse through where nothing at all is drawn
            canvas.round_rect(whole, 0.0, paint(Rgb(0, 0, 0), 0.012), &stage);
        }
        let back = paint(s.appearance.background, s.opacity);
        let radius = if is_full || s.visual_style != VisualStyle::FrostedPill { 0.0 } else { self.px(s.appearance.radius) };
        match s.visual_style {
            VisualStyle::FrostedPill => {
                if !is_full {
                    canvas.box_shadow(bar, radius, self.px(28.0), self.px(10.0), paint(Rgb(0, 0, 0), 0.35), &stage);
                }
                canvas.round_rect(bar, radius, back, &stage);
                canvas.frame(bar, radius, line, theme.text.faded(0.15), &stage);
            }
            VisualStyle::FullWidthBar => {
                canvas.round_rect(bar, 0.0, back, &stage);
                canvas.round_rect(Rect { height: line, ..bar }, 0.0, theme.text.faded(0.13), &stage);
                canvas.round_rect(Rect { y: bar.bottom() - line, height: line, ..bar }, 0.0, theme.text.faded(0.09), &stage);
            }
            VisualStyle::TransparentText => {}
        }
        let (pad_x, pad_top, pad_bottom, gap) = match (is_full, is_multi) {
            (true, _) => (56.0, 28.0, 36.0, 18.0),
            (_, true) => (26.0, 14.0, 18.0, 10.0),
            _ if is_wide => (26.0, 6.0, 6.0, 14.0),
            _ => (20.0, 8.0, 8.0, 14.0),
        };
        let inner = Rect { x: bar.x + self.px(pad_x), y: bar.y + self.px(pad_top), width: bar.width - 2.0 * self.px(pad_x), height: bar.height - self.px(pad_top + pad_bottom) };
        self.stage = inner;
        self.eq_at = None;
        if s.show_track_badge {
            let badge = self.draw_badge(&mut canvas, theme, inner, is_multi, shaper);
            let gap = self.px(gap);
            self.stage = if is_multi {
                Rect { y: badge.bottom() + gap, height: (inner.bottom() - badge.bottom() - gap).max(0.0), ..inner }
            } else {
                Rect { x: badge.right() + gap, width: (inner.right() - badge.right() - gap).max(0.0), ..inner }
            };
        }
        self.lock_button = Rect::default();
        if self.view.is_unlocked {
            canvas.dashed_frame(bar, radius, self.px(1.5), self.px(5.0), paint(DRAG_GREEN, 0.85), &stage);
            let small = |weight| Font { family: String::new(), size: self.px(11.0), weight, spacing: 0.02, line_height: 1.4 };
            let plain = |text| Sprite { text, shadows: vec![] };
            self.drag_sprites = Some((plain(shaper.shape(&self.view.hint, &small(500), Fit::Line, &[])), plain(shaper.shape(&self.view.lock, &small(600), Fit::Line, &[]))));
        }
        self.base = base;
    }

    /// Returns its place.
    fn draw_badge(&mut self, canvas: &mut Canvas, theme: &Theme, inner: Rect, is_multi: bool, shaper: &mut dyn Shaper) -> Rect {
        let px = |v: f64| v * self.scale;
        let title_font = theme.font(px(12.0), 600, 0.0, 1.35);
        let sub_font = theme.font(px(10.5), 400, 0.0, 1.35);
        let (title_w, title_h) = shaper.size(&self.view.title, &title_font, Fit::Line);
        let (sub_w, sub_h) = shaper.size(&self.view.sub, &sub_font, Fit::Line);
        let (eq_w, eq_h) = (px(14.0), px(15.0));
        let (left, right, pad_y, most) = if is_multi { (14.0, 14.0, 5.0, px(680.0).min(inner.width * 0.88)) } else { (10.0, 12.0, 6.0, px(215.0).min(inner.width)) };
        let beside = px(left) + eq_w + px(10.0) + px(right);
        let room = (most - beside).max(px(20.0));
        let (title_w, sub_w, text_w, text_h) = if is_multi {
            let gap = px(8.0);
            let (t, s) = if title_w + gap + sub_w <= room {
                (title_w, sub_w)
            } else {
                let s = sub_w.min((room - title_w - gap).max(room * 0.35));
                (room - gap - s, s)
            };
            (t.ceil(), s.ceil(), (t + gap + s).ceil(), title_h)
        } else {
            let w = title_w.max(sub_w).min(room).ceil();
            (w, w, w, title_h + px(1.0) + sub_h)
        };
        let size = (beside + text_w, text_h.max(eq_h) + 2.0 * px(pad_y));
        let badge = if is_multi {
            Rect { x: (inner.x + (inner.width - size.0) / 2.0).round(), y: inner.y.round(), width: size.0.round(), height: size.1.round() }
        } else {
            Rect { x: inner.x.round(), y: (inner.y + (inner.height - size.1) / 2.0).round(), width: size.0.round(), height: size.1.round() }
        };
        let stage = canvas.whole();
        let radius = if is_multi { PILL * self.scale } else { px(12.0) };
        let (back, border) = if theme.is_bare { (paint(theme.outline, 0.5), 0.15) } else { (theme.text.faded(0.08), 0.10) };
        canvas.round_rect(badge, radius, back, &stage);
        canvas.frame(badge, radius, px(1.0).round().max(1.0), theme.text.faded(border), &stage);
        self.eq_at = Some((badge.x + px(left), badge.y + (badge.height + eq_h) / 2.0));

        let x = badge.x + px(left) + eq_w + px(10.0);
        let y = badge.y + (badge.height - text_h) / 2.0;
        let sub_at = if is_multi { (x + title_w + px(8.0), y + (title_h - sub_h) * 0.8) } else { (x, y + title_h + px(1.0)) };
        let title = shaper.shape(&self.view.title, &title_font, Fit::Ellipsis(title_w + 0.5), &[]);
        let sub = shaper.shape(&self.view.sub, &sub_font, Fit::Ellipsis(sub_w + 0.5), &[]);
        canvas.mask(&title.letters, x, y, theme.text, &stage);
        canvas.mask(&sub.letters, sub_at.0, sub_at.1, theme.text.faded(0.72), &stage);
        badge
    }

    fn eq_heights(&self, now: f64) -> [i32; 3] {
        let is_moving = self.view.is_playing() && self.eq_at.is_some() && !self.is_calm;
        let step = (now / EQ_STEP_MS).floor() * EQ_STEP_MS;
        [0.0, 1.3, 2.6].map(|shift| if is_moving { 30 + (70.0 * (step / 300.0 + shift).sin().abs()) as i32 } else { 30 })
    }

    /// Where the three bars are at most.
    fn eq_area(&self) -> Option<Area> {
        let (x, bottom) = self.eq_at?;
        Some(Area::around(Rect { x, y: bottom - self.px(15.0), width: self.px(14.0), height: self.px(15.0) }, self.width, self.height))
    }

    fn draw_eq(&self, canvas: &mut Canvas, theme: &Theme, pose: &Pose) {
        let Some((x, bottom)) = self.eq_at else { return };
        let stage = canvas.whole();
        let color = theme.accent.faded(if self.view.is_playing() { 1.0 } else { 0.45 });
        for (i, height) in pose.eq.iter().enumerate() {
            let height = self.px(15.0) * *height as f64 / 100.0;
            canvas.round_rect(Rect { x: x + self.px(5.5) * i as f64, y: bottom - height, width: self.px(3.0), height }, self.px(1.5), color, &stage);
        }
    }

    /// Only while the bar can be moved.
    fn draw_handles(&mut self, canvas: &mut Canvas, theme: &Theme) {
        if !self.view.is_unlocked {
            return;
        }
        let stage = canvas.whole();
        let px = |v: f64| v * self.scale;
        let (w, h) = (self.width as f64, self.height as f64);
        if self.view.can_resize {
            let height = px(44.0).min((h - px(16.0)) * 0.7);
            for x in [px(9.0), w - px(9.0)] {
                let grip = Rect { x: x - px(2.5), y: (h - height) / 2.0, width: px(5.0), height };
                let around = Rect { x: grip.x - px(1.5), y: grip.y - px(1.5), width: grip.width + px(3.0), height: grip.height + px(3.0) };
                canvas.round_rect(around, px(4.0), paint(Rgb(5, 46, 22), 0.75), &stage);
                canvas.round_rect(grip, px(2.5), theme.accent, &stage);
            }
        }
        let Some((hint, lock)) = &self.drag_sprites else { return };
        let button = (lock.text.width + px(16.0), lock.text.height + px(4.0));
        let size = (px(10.0) + hint.text.width + px(8.0) + button.0 + px(8.0), button.1 + px(6.0));
        let banner = Rect { x: (w - px(26.0) - size.0).max(0.0), y: px(2.0), width: size.0, height: size.1 };
        canvas.round_rect(banner, PILL, paint(Rgb(16, 20, 28), 0.92), &stage);
        canvas.frame(banner, PILL, px(1.0), paint(DRAG_GREEN, 0.45), &stage);
        hint.draw(canvas, banner.x + px(10.0), banner.y + (banner.height - hint.text.height) / 2.0, paint(Rgb(0xe2, 0xe8, 0xf0), 1.0), &stage);
        let button = Rect { x: banner.right() - px(8.0) - button.0, y: banner.y + px(3.0), width: button.0, height: button.1 };
        canvas.round_rect(button, PILL, paint(DRAG_GREEN, 1.0), &stage);
        lock.draw(canvas, button.x + px(8.0), button.y + px(2.0), paint(Rgb(5, 46, 22), 1.0), &stage);
        self.lock_button = button;
    }

    // ---- Short messages ----

    fn pose_notice(&mut self, pose: &mut Pose, theme: &Theme, now: f64, shaper: &mut dyn Shaper) {
        let Some((text, since, sprite)) = &mut self.notice else { return };
        let age = now - *since;
        if !(0.0..NOTICE_MS + NOTICE_FADE_MS).contains(&age) {
            self.notice = None;
            return;
        }
        if sprite.is_none() {
            let font = Font { family: String::new(), size: 14.0 * theme.scale, weight: 600, spacing: 0.0, line_height: 1.4 };
            *sprite = Some(Sprite { text: shaper.shape(text, &font, Fit::Line, &[]), shadows: vec![] });
        }
        let visible = (age / NOTICE_FADE_MS).min((NOTICE_MS + NOTICE_FADE_MS - age) / NOTICE_FADE_MS).min(1.0);
        self.is_moving |= visible < 1.0;
        pose.notice = (visible * 100.0).ceil() as i32;
    }

    fn draw_notice(&self, canvas: &mut Canvas, pose: &Pose) {
        let Some((_, _, Some(sprite))) = &self.notice else { return };
        let visible = pose.notice as f64 / 100.0;
        let (w, h) = (sprite.text.width + self.px(32.0), sprite.text.height + self.px(12.0));
        let rect = Rect { x: (self.width as f64 - w) / 2.0, y: (self.height as f64 - h) / 2.0, width: w, height: h };
        let stage = canvas.whole();
        canvas.round_rect(rect, PILL, paint(Rgb(16, 20, 28), 0.96 * visible), &stage);
        sprite.draw(canvas, rect.x + self.px(16.0), rect.y + self.px(6.0), paint(Rgb(0xf1, 0xf5, 0xf9), visible), &stage);
    }

    // ---- One line, perhaps with the next one below ----

    fn clip_width(&self) -> f64 {
        self.stage.width - 2.0 * self.px(14.0)
    }

    fn pose_compact(&mut self, pose: &mut Pose, theme: &Theme, dt: f64, now: f64, shaper: &mut dyn Shaper) {
        let is_timed = self.view.status == LyricsStatus::Synced && !self.view.lines().is_empty() && self.view.track.is_some();
        let (elapsed, is_interlude) = if is_timed { self.view.song_position(now) } else { (None, false) };
        let index = find_active_line(self.view.lines(), elapsed);
        let key = match index {
            _ if !is_timed => CompactKey::Message,
            _ if is_interlude => CompactKey::Interlude(index),
            None => CompactKey::Intro,
            Some(i) => CompactKey::Line(i),
        };
        if self.compact.key.as_ref() != Some(&key) {
            self.make_compact(key, theme, now, shaper);
            self.pose = None;
        }

        let clip = self.clip_width();
        let calm = self.is_calm;
        let speed = self.speed();
        let is_playing = self.view.is_playing();
        let c = &mut self.compact;
        let mut sung = None;
        if let (Some(i), Some(line)) = (c.words, &c.line) {
            let words = self.view.lyrics.as_ref().and_then(|l| l.synced_lines.get(i)?.words.as_deref()).unwrap_or(&[]);
            if let (Some(elapsed), Some(last)) = (elapsed, words.last()) {
                sung = Some(sung_width(&line.text.parts, sung_position(words, elapsed)));
                self.is_colouring |= is_playing && elapsed < last.end;
            }
        }
        if c.overflow > 0.0 {
            match sung {
                // The line follows the singer instead of running at a fixed speed
                Some(sung) => c.scroll = (sung - clip * 0.45).clamp(0.0, c.overflow),
                None if !is_playing => {}
                None if c.pause > 0.0 => {
                    c.pause -= dt;
                    self.is_moving = true;
                }
                None => {
                    c.scroll = (c.scroll + speed * 0.72 * dt).min(c.overflow);
                    self.is_moving |= c.scroll < c.overflow;
                }
            }
        }
        let pop = if calm { 1.0 } else { progress(c.since, now, POP_MS) };
        self.is_moving |= pop < 1.0;
        pose.turn = (pop * 1000.0) as i32;
        pose.x = (c.scroll * 8.0) as i32;
        pose.sung = sung.map_or(-1, |s| (s * 4.0) as i32);
    }

    fn make_compact(&mut self, key: CompactKey, theme: &Theme, now: f64, shaper: &mut dyn Shaper) {
        let view = &self.view;
        let lines = view.lines();
        let with_next = view.settings().show_next_line && view.settings().visible_lines != Lines::Count(1);
        let upcoming = |after: usize| lines.iter().skip(after).find(|l| !l.text.is_empty()).map_or(String::new(), |l| l.text.clone());
        let mut words = None;
        let (text, next, is_muted) = match key {
            CompactKey::Message => (view.message.0.clone(), view.message.1.clone(), true),
            CompactKey::Interlude(i) => (view.interlude.clone(), if with_next { upcoming(i.map_or(0, |i| i + 1)) } else { String::new() }, true),
            CompactKey::Intro => (format!("♪ {}", view.track.as_ref().map_or(String::new(), name_of)), if with_next { upcoming(0) } else { String::new() }, false),
            CompactKey::Line(i) => {
                let line = &lines[i];
                if view.settings().word_by_word && usable_words(line) {
                    words = Some(i);
                }
                let text = if line.text.is_empty() { "♪  ·  ·  ·  ♪".to_string() } else { line.text.clone() };
                (text, if with_next { upcoming(i + 1) } else { String::new() }, line.text.is_empty())
            }
        };
        let clip = self.clip_width();
        let parts = words.map_or(vec![], |i| word_lengths(&lines[i]));
        let font = theme.font(theme.size, if is_muted { 500 } else { theme.weight }, 0.02, 1.28);
        let line = theme.main_line(shaper.shape(&text, &font, Fit::Line, &parts));
        let small = theme.font((theme.size * 0.58).max(self.px(12.0)), 400, 0.02, 1.25);
        let next = (!next.is_empty()).then(|| theme.next_line(shaper.shape(&next, &small, Fit::Ellipsis(clip.max(1.0)), &[])));
        let overflow = line.text.width - clip + self.px(16.0);
        let overflow = if overflow > self.px(4.0) { overflow } else { 0.0 };
        let old = &self.compact;
        let goes_on = old.before.as_ref().is_some_and(|(k, t)| *k == key && *t == text);
        let (scroll, pause, since) = if goes_on { (old.scroll.min(overflow), old.pause, old.since) } else { (0.0, 0.65, now) };
        self.compact = Compact {
            key: Some(key),
            text, overflow, scroll, pause, since,
            line: Some(line),
            next, is_muted, words,
            before: None,
        };
    }

    fn draw_compact(&self, canvas: &mut Canvas, theme: &Theme, now: f64) {
        let c = &self.compact;
        let Some(line) = &c.line else { return };
        let stage = Stage::new(self.stage).fading_sides(0.035);
        let pop = if self.is_calm { 1.0 } else { ease(progress(c.since, now, POP_MS)) };
        let gap = self.px(3.0);
        let height = line.text.height + c.next.as_ref().map_or(0.0, |n| gap + n.text.height);
        let y = self.stage.y + (self.stage.height - height) / 2.0;
        let left = self.stage.x + self.px(14.0);
        let x = if c.overflow > 0.0 { left - c.scroll } else { left + (self.clip_width() - line.text.width) / 2.0 };
        let line_y = y + (1.0 - pop) * self.px(7.0);
        let visible = 0.15 + 0.85 * pop;
        let color = match c.words {
            Some(_) => theme.dim(),
            None if c.is_muted => theme.text.faded(0.7),
            None => theme.active,
        };
        line.draw_shadow(canvas, x, line_y, 1.0, visible, &stage);
        canvas.mask(&line.text.letters, x, line_y, color.faded(visible), &stage);
        if let Some(i) = c.words {
            let words = self.view.lines().get(i).and_then(|l| l.words.as_deref()).unwrap_or(&[]);
            let sung = sung_width(&line.text.parts, sung_position(words, self.view.song_position(now).0.unwrap_or(0.0)));
            let part = Rect { x: x - self.px(20.0), y: self.stage.y, width: self.px(20.0) + sung, height: self.stage.height };
            canvas.mask(&line.text.letters, x, line_y, theme.active.faded(visible), &stage.within(part));
        }
        if let Some(next) = &c.next {
            let x = left + (self.clip_width() - next.text.width) / 2.0;
            next.draw(canvas, x, y + line.text.height + gap, theme.text.faded(if theme.is_bare { 0.86 } else { 0.6 }), &stage);
        }
    }

    fn speed(&self) -> f64 {
        self.px(match self.view.settings().marquee_speed {
            Speed::Slow => 46.0,
            Speed::Medium => 78.0,
            Speed::Fast => 122.0,
        })
    }

    // ---- All lyrics running by ----

    fn pose_ticker(&mut self, pose: &mut Pose, theme: &Theme, dt: f64, shaper: &mut dyn Shaper) {
        let font = theme.font(theme.size, theme.weight, 0.025, 1.4);
        if self.ticker.pieces.is_empty() {
            let mut texts = vec![format!("♪ {}", self.view.track.as_ref().map_or(String::new(), name_of))];
            texts.extend(self.view.all_lines());
            let last = texts.len() - 1;
            let mut x = 0.0;
            for (i, text) in texts.into_iter().enumerate() {
                let text = if i < last { text + GAP } else { text };
                let width = shaper.size(&text, &font, Fit::Line).0;
                self.ticker.pieces.push((text, x, width));
                x += width;
            }
            self.ticker.width = x + self.px(72.0);
            self.ticker.offset %= self.ticker.width;
        }
        if self.view.is_playing() {
            self.ticker.offset = (self.ticker.offset + self.speed() * dt) % self.ticker.width;
            self.is_moving = true;
        }
        let visible = self.visible_pieces();
        self.ticker.sprites.retain(|i, _| visible.iter().any(|(v, _)| v == i));
        for (i, _) in visible {
            if !self.ticker.sprites.contains_key(&i) {
                let sprite = theme.main_line(shaper.shape(&self.ticker.pieces[i].0, &font, Fit::Line, &[]));
                self.ticker.sprites.insert(i, sprite);
            }
        }
        pose.x = (self.ticker.offset * 8.0) as i32;
    }

    /// Which pieces are on the stage, and where they start.
    fn visible_pieces(&self) -> Vec<(usize, f64)> {
        let t = &self.ticker;
        let room = self.px(30.0); // for the shadows
        let mut out = Vec::new();
        let mut start = -t.offset;
        while start < self.stage.width + room {
            out.extend(t.pieces.iter().enumerate().filter(|(_, (_, x, w))| start + x + w > -room && start + x < self.stage.width + room).map(|(i, (_, x, _))| (i, start + x)));
            start += t.width;
        }
        out
    }

    fn draw_ticker(&self, canvas: &mut Canvas, theme: &Theme) {
        let stage = Stage::new(self.stage).fading_sides(0.035);
        for (i, x) in self.visible_pieces() {
            if let Some(sprite) = self.ticker.sprites.get(&i) {
                sprite.draw(canvas, self.stage.x + x, self.stage.y + (self.stage.height - sprite.text.height) / 2.0, theme.active, &stage);
            }
        }
    }

    // ---- Several lines ----

    fn look(&self, theme: &Theme, index: usize, active: Option<usize>) -> (Look, u16) {
        // Before the first line, the first one is the next one
        let distance = active.map_or(index + 1, |a| a.abs_diff(index));
        let is_past = active.is_some_and(|a| index < a);
        let (color, scale, weight) = match distance {
            0 => {
                let has_words = self.view.settings().word_by_word && self.view.lines().get(index).is_some_and(usable_words);
                (if has_words { theme.dim() } else { theme.active }, 1.09, (theme.weight + 100).min(900))
            }
            1 => (theme.text.faded(0.86), 0.98, 500),
            2 => (theme.text.faded(0.60), 0.95, 400),
            _ => (theme.text.faded(0.38), 0.93, 400),
        };
        (Look { color: color.faded(if is_past { 0.72 } else { 1.0 }), scale, glow: if distance == 0 { 1.0 } else { 0.0 } }, weight)
    }

    fn list_font(&self, theme: &Theme, weight: u16) -> Font {
        theme.font(theme.size, weight, 0.02, if self.view.settings().visible_lines == Lines::Fullscreen { 1.48 } else { 1.42 })
    }

    fn make_list(&mut self, mode: Mode, theme: &Theme, shaper: &mut dyn Shaper) {
        let texts = match mode {
            Mode::Status => [&self.view.message.0, &self.view.message.1].into_iter().filter(|t| !t.is_empty()).cloned().collect(),
            Mode::List => self.view.lines().iter().map(|l| if l.text.is_empty() { "·  ·  ·".into() } else { l.text.clone() }).collect(),
            _ => self.view.all_lines(),
        };
        let content = self.stage.width - 2.0 * self.px(18.0);
        let is_full = self.view.settings().visible_lines == Lines::Fullscreen;
        let width = if is_full { self.px(1220.0).min(content * 0.88) } else { self.px(920.0).min(content * 0.94) }.max(1.0).floor();
        // Measured with the boldest letters, so nothing moves when a line gets its turn
        let bold = self.list_font(theme, (theme.weight + 100).min(900));
        let gap = theme.size * 0.56;
        let mut top = 0.0;
        let still = Look { color: theme.text.faded(if mode == Mode::Status { 0.74 } else { 0.95 }), scale: 1.0, glow: 0.0 };
        let items = texts.into_iter().map(|text| {
            let height = shaper.size(&text, &bold, Fit::Centered(width)).1;
            let item = Item { text, top, height, from: still, to: still, weight: 500 };
            top += height + gap;
            item
        }).collect();
        self.list = List { items, width, height: (top - gap).max(0.0), plain_scroll: self.list.plain_scroll, ..List::default() };
    }

    fn pose_list(&mut self, pose: &mut Pose, mode: Mode, theme: &Theme, dt: f64, now: f64, shaper: &mut dyn Shaper) {
        if self.list.items.is_empty() {
            self.make_list(mode, theme, shaper);
        }
        match mode {
            Mode::List => self.follow_song(pose, theme, now),
            Mode::PlainList => self.scroll_plain(dt, now),
            _ => self.list.glide_to = ((self.stage.height - self.list.height) / 2.0).max(0.0),
        }
        let turn = if self.is_calm { 1.0 } else { progress(self.list.since, now, GLIDE_MS) };
        self.is_moving |= mode == Mode::List && turn < 1.0;
        pose.turn = (turn * 1000.0) as i32;
        let y = self.list_y(now);
        // Lines of their normal size stand on whole pixels: in between there is nothing new to draw
        pose.y = if mode == Mode::List { (y * 8.0) as i32 } else { y.round() as i32 };

        let room = self.px(24.0);
        let visible: Vec<usize> = self.visible_items(y, room);
        self.list.sprites.retain(|(i, weight), _| visible.contains(i) && self.list.items[*i].weight == *weight);
        for i in visible {
            let item = &self.list.items[i];
            let key = (i, item.weight);
            if self.list.sprites.contains_key(&key) {
                continue;
            }
            let is_active = self.list.active == Some(Some(i));
            let parts = if is_active { self.view.lines().get(i).filter(|l| usable_words(l)).map_or(vec![], word_lengths) } else { vec![] };
            let text = shaper.shape(&item.text, &self.list_font(theme, item.weight), Fit::Centered(self.list.width), &parts);
            let sprite = match mode {
                Mode::Status => theme.other_item(text),
                _ if is_active || (mode == Mode::PlainList && theme.is_bare) => theme.active_item(text),
                _ => theme.other_item(text),
            };
            self.list.sprites.insert(key, sprite);
        }
    }

    fn follow_song(&mut self, pose: &mut Pose, theme: &Theme, now: f64) {
        let (elapsed, _) = self.view.song_position(now);
        let index = find_active_line(self.view.lines(), elapsed);
        if self.list.active != Some(index) {
            let is_first = self.list.active.is_none();
            let y = self.list_y(now);
            let turn = self.turn(now);
            let looks: Vec<(Look, u16)> = (0..self.list.items.len()).map(|i| self.look(theme, i, index)).collect();
            let list = &mut self.list;
            for (item, (look, weight)) in list.items.iter_mut().zip(looks) {
                item.from = if is_first { look } else { item.from.towards(item.to, turn) };
                item.to = look;
                item.weight = weight;
            }
            let focus = &list.items[index.unwrap_or(0).min(list.items.len() - 1)];
            list.glide_to = (self.stage.height / 2.0 - focus.top - focus.height / 2.0).round();
            list.glide_from = if is_first { list.glide_to } else { y };
            list.since = if is_first { now - GLIDE_MS } else { now };
            // The words of a line are only marked when it is made as the active one, with another weight or not
            let old = std::mem::replace(&mut list.active, Some(index)).flatten();
            list.sprites.retain(|(i, _), _| Some(*i) != old && Some(*i) != index);
            self.pose = None;
        }
        let words = index.and_then(|i| self.view.lines().get(i)).filter(|l| self.view.settings().word_by_word && usable_words(l)).and_then(|l| l.words.as_deref());
        if let (Some(words), Some(elapsed)) = (words, elapsed) {
            pose.sung = (sung_position(words, elapsed) * 40.0) as i32;
            self.is_colouring |= self.view.is_playing() && words.last().is_some_and(|w| elapsed < w.end);
        }
    }

    fn scroll_plain(&mut self, dt: f64, now: f64) {
        let most = (self.list.height - self.stage.height + self.px(36.0)).max(0.0);
        let track = self.view.track.as_ref();
        let duration = track.and_then(|t| t.duration).filter(|d| *d > 10.0);
        if most > 0.0 && self.view.is_playing() {
            match (self.view.song_position(now).0, duration) {
                (Some(elapsed), Some(duration)) if track.is_some_and(|t| t.has_accurate_timestamp) => self.list.plain_scroll = (elapsed / duration).clamp(0.0, 1.0) * most,
                _ => {
                    self.list.plain_scroll += self.speed() * 0.28 * dt;
                    if self.list.plain_scroll > most + self.px(40.0) {
                        self.list.plain_scroll = 0.0;
                    }
                }
            }
            self.is_colouring = true; // so slowly that this is often enough
        }
        self.list.glide_to = self.px(18.0) - self.list.plain_scroll.min(most);
    }

    fn turn(&self, now: f64) -> f64 {
        if self.is_calm { 1.0 } else { ease(progress(self.list.since, now, GLIDE_MS)) }
    }

    /// Where the list begins, from the top of the stage.
    fn list_y(&self, now: f64) -> f64 {
        let list = &self.list;
        if self.view.mode() == Mode::List { list.glide_from + (list.glide_to - list.glide_from) * self.turn(now) } else { list.glide_to }
    }

    fn visible_items(&self, y: f64, room: f64) -> Vec<usize> {
        self.list.items.iter().enumerate().filter(|(_, item)| y + item.top + item.height > -room && y + item.top < self.stage.height + room).map(|(i, _)| i).collect()
    }

    fn list_stage(&self) -> Stage {
        Stage::new(self.stage).fading_ends(0.13)
    }

    /// A line of the list, where it is and how it looks at the moment.
    fn placed(&self, index: usize, mode: Mode, now: f64) -> Option<(&Sprite, f64, f64, Look)> {
        let item = self.list.items.get(index)?;
        let sprite = self.list.sprites.get(&(index, item.weight))?;
        let look = if mode == Mode::List { item.from.towards(item.to, self.turn(now)) } else { item.to };
        let x = self.stage.x + (self.stage.width - sprite.text.width) / 2.0;
        let y = self.stage.y + self.list_y(now) + item.top + (item.height - sprite.text.height) / 2.0;
        Some((sprite, x, y, look))
    }

    fn draw_list(&self, canvas: &mut Canvas, mode: Mode, theme: &Theme, now: f64) {
        let stage = self.list_stage();
        for i in self.visible_items(self.list_y(now), self.px(24.0)) {
            let Some((sprite, x, y, look)) = self.placed(i, mode, now) else { continue };
            let shadow = if theme.is_bare { look.color.alpha.max(look.glow) } else { look.glow };
            sprite.draw_shadow(canvas, x, y, look.scale, shadow, &stage);
            canvas.mask_scaled(&sprite.text.letters, x, y, look.scale, sprite.middle(), look.color, &stage);
        }
    }

    /// The current line, when its words are coloured one by one.
    fn sung_line(&self, now: f64) -> Option<(&[Word], &Sprite, f64, f64, Look)> {
        let index = self.list.active.flatten().filter(|_| self.view.mode() == Mode::List && self.view.settings().word_by_word)?;
        let (sprite, x, y, look) = self.placed(index, Mode::List, now).filter(|(sprite, ..)| !sprite.text.parts.is_empty())?;
        Some((self.view.lines().get(index)?.words.as_deref()?, sprite, x, y, look))
    }

    fn sung_area(&self, now: f64) -> Option<Area> {
        let (_, sprite, x, y, look) = self.sung_line(now)?;
        let r = scaled_area(&sprite.text.letters, x, y, look.scale, sprite.middle());
        // Letters in their normal size may stand between two pixels. Nothing is drawn beyond the stage, where the badge is
        let (left, top) = ((r.x - 1.0).max(self.stage.x), (r.y - 1.0).max(self.stage.y));
        let (right, bottom) = ((r.right() + 1.0).min(self.stage.right()), (r.bottom() + 1.0).min(self.stage.bottom()));
        Some(Area::around(Rect { x: left, y: top, width: (right - left).max(0.0), height: (bottom - top).max(0.0) }, self.width, self.height))
    }

    /// The words that were sung again on top, in the full colour, the current one up to where the singer is.
    fn draw_sung_words(&self, canvas: &mut Canvas, theme: &Theme, now: f64) {
        let Some((words, sprite, x, y, look)) = self.sung_line(now) else { return };
        let stage = self.list_stage();
        let position = sung_position(words, self.view.song_position(now).0.unwrap_or(0.0));
        let (cx, cy) = sprite.middle();
        for (i, boxes) in sprite.text.parts.iter().enumerate() {
            let mut left = boxes.iter().map(|b| b.width).sum::<f64>() * (position - i as f64).clamp(0.0, 1.0);
            for b in boxes {
                let width = b.width.min(left);
                left -= width;
                if width > 0.0 {
                    let at = |v: f64, c: f64, origin: f64| origin + c + (v - c) * look.scale;
                    let part = Rect { x: at(b.x, cx, x), y: at(b.y, cy, y), width: width * look.scale, height: b.height * look.scale };
                    canvas.mask_scaled(&sprite.text.letters, x, y, look.scale, (cx, cy), theme.active, &stage.within(part));
                }
            }
        }
    }
}

fn usable_words(line: &Line) -> bool {
    line.words.as_ref().is_some_and(|words| !words.is_empty() && words.iter().map(|w| w.text.as_str()).collect::<String>() == line.text)
}

fn word_lengths(line: &Line) -> Vec<usize> {
    line.words.iter().flatten().map(|w| w.text.encode_utf16().count()).collect()
}

/// Width of a single line up to `position` words.
fn sung_width(parts: &[Vec<Rect>], position: f64) -> f64 {
    let end = |boxes: &[Rect]| boxes.iter().map(Rect::right).fold(0.0, f64::max);
    let mut sung = 0.0;
    for (i, boxes) in parts.iter().enumerate() {
        let share = (position - i as f64).clamp(0.0, 1.0);
        if share > 0.0 {
            let start = boxes.first().map_or(sung, |b| b.x);
            sung = start + (end(boxes) - start) * share;
        }
    }
    sung
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
