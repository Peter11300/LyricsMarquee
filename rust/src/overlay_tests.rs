use super::*;
use crate::app::{Action, Change, Event, Job};
use crate::app::Effect;
use crate::storage::Storage;
use crate::text::tests::Squares;

const WIDTH: usize = 800;

fn line(time: f64, text: &str) -> Line {
    Line { time, text: text.into(), ..Line::default() }
}

/// A line with every letter sung for as long as the others.
fn sung(time: f64, end: f64, text: &str) -> Line {
    let letters: Vec<char> = text.chars().collect();
    let step = (end - time) / letters.len() as f64;
    let words = letters.iter().enumerate().map(|(i, c)| Word { time: time + step * i as f64, end: time + step * (i + 1) as f64, text: c.to_string() }).collect();
    Line { end: Some(end), words: Some(words), ..line(time, text) }
}

struct Bench {
    app: App,
    bar: Overlay,
    pixels: Vec<u32>,
    now: f64,
}

impl Bench {
    /// A song of 100 seconds that is at its start.
    fn new(lines: Vec<Line>, settings: impl FnOnce(&mut Settings)) -> Self {
        Self::with(Lyrics { synced_lines: lines, ..Lyrics::default() }, true, settings)
    }
    fn with(lyrics: Lyrics, has_time: bool, settings: impl FnOnce(&mut Settings)) -> Self {
        let mut app = App::new(Storage::nowhere(), "zh-TW", 0.0);
        app.settings.visible_lines = Lines::Count(1);
        app.settings.auto_mv_sync = false;
        settings(&mut app.settings);
        let track = Track {
            title: "晴天".into(), artist: "周杰倫".into(), raw_title: "晴天".into(), raw_artist: "周杰倫".into(), source: "Spotify".into(), is_playing: true, playback_rate: 1.0,
            duration: Some(100.0), elapsed_time: Some(0.0), has_accurate_timestamp: has_time, ..Track::default()
        };
        let mut b = Self { app, bar: Overlay::default(), pixels: vec![], now: 0.0 };
        b.bar.resize(WIDTH, 200, 1.0);
        b.app.handle(Event::Track(Some(track)), 0.0);
        let id = b.app.take_effects().into_iter().find_map(|e| if let Effect::Start(Job::Lyrics { id, .. }) = e { Some(id) } else { None }).expect("a lookup");
        b.app.handle(Event::Lyrics { id, result: Ok(Some(lyrics)) }, 0.0);
        b.bar.update(&b.app);
        b
    }
    fn act(&mut self, action: Action) {
        self.app.act(action, self.now);
        self.bar.update(&self.app);
    }
    fn frame_with(&mut self, shaper: &mut dyn Shaper) -> bool {
        self.pixels.resize(self.bar.width * self.bar.height, 0);
        !self.bar.frame(&mut self.pixels, self.now, shaper).is_empty()
    }
    fn at(&mut self, seconds: f64) -> bool {
        self.now = seconds * 1000.0;
        self.frame_with(&mut Squares)
    }
    /// Like the window does it, until `seconds`; returns how often it looked and how often it drew.
    fn run(&mut self, seconds: f64) -> (usize, usize) {
        let (mut looked, mut drawn) = (0, 0);
        while self.now < seconds * 1000.0 {
            drawn += self.frame_with(&mut Squares) as usize;
            looked += 1;
            self.now += match self.bar.next() {
                Next::Frame => 1000.0 / 60.0,
                Next::After(ms) => ms,
            };
        }
        (looked, drawn)
    }
}

#[test]
fn a_still_line_costs_nothing() {
    let mut b = Bench::new(vec![line(1.0, "一二三"), line(50.0, "四")], |s| s.show_track_badge = false);
    b.run(3.0);
    let (looked, drawn) = b.run(13.0);
    assert!((150..=220).contains(&looked) && drawn == 0, "looked {looked} times, drew {drawn}");
    // The three moving bars are drawn eight times a second
    b.act(Action::Set(Change::TrackBadge(true)));
    b.run(14.0);
    let (_, drawn) = b.run(24.0);
    assert!((60..=81).contains(&drawn), "{drawn}");
    b.bar.is_calm = true;
    b.run(24.5);
    assert_eq!(b.run(33.0).1, 0);
}

#[test]
fn word_by_word_draws_only_while_a_word_is_sung() {
    let mut b = Bench::new(vec![sung(1.0, 5.0, "一二三四"), line(50.0, "五")], |s| { s.show_track_badge = false; s.word_by_word = true; });
    b.run(1.5);
    let (_, drawn) = b.run(4.5);
    assert!((60..=100).contains(&drawn), "{drawn}");
    b.run(6.0);
    assert_eq!(b.run(10.0).1, 0);
}

#[test]
fn a_long_line_waits_then_moves_and_stops_at_its_end() {
    let mut b = Bench::new(vec![line(0.0, &"字".repeat(60)), line(90.0, "x")], |s| s.word_by_word = false);
    b.run(0.5);
    assert_eq!(b.bar.compact.scroll, 0.0);
    b.run(3.0);
    let on_the_way = b.bar.compact.scroll;
    assert!(on_the_way > 50.0 && on_the_way < b.bar.compact.overflow, "{on_the_way}");
    b.run(60.0);
    assert_eq!(b.bar.compact.scroll, b.bar.compact.overflow);
    assert_eq!(b.bar.next(), Next::After(CHECK_MS));

    // Word by word the singer stays on the bar
    let mut b = Bench::new(vec![sung(0.0, 20.0, &"字".repeat(60)), line(90.0, "x")], |s| s.word_by_word = true);
    for t in [0.5, 5.0, 10.0, 15.0, 20.0] {
        b.at(t);
        let c = &b.bar.compact;
        let singer = c.line.as_ref().unwrap().text.width * t / 20.0 - c.scroll;
        assert!(singer >= 0.0 && singer <= b.bar.clip_width(), "{t}: {singer}");
    }
}

#[test]
fn the_list_keeps_the_current_line_in_the_middle_and_moves_smoothly() {
    let lines = (0..20).map(|i| line(2.0 + i as f64 * 3.0, &"字".repeat(1 + i * 7 % 50))).collect();
    let mut b = Bench::new(lines, |s| s.visible_lines = Lines::Count(5));
    b.at(1.0);
    let mut last = b.bar.list_y(b.now);
    while b.now < 70_000.0 {
        b.now += 1000.0 / 60.0;
        b.frame_with(&mut Squares);
        let y = b.bar.list_y(b.now);
        // 420 ms for one line with a fast start; a jump would be much more
        assert!((y - last).abs() <= 40.0, "{} -> {y} at {}", last, b.now);
        last = y;
    }
    for i in [0usize, 7, 19] {
        b.at(2.0 + i as f64 * 3.0 + 2.0);
        b.at(2.0 + i as f64 * 3.0 + 2.5);
        let item = &b.bar.list.items[i];
        let middle = b.bar.list_y(b.now) + item.top + item.height / 2.0;
        assert!((middle - b.bar.stage.height / 2.0).abs() <= 1.0, "{i}: {middle}");
        assert_eq!(item.to.scale, 1.09);
    }
}

#[test]
fn every_way_to_show_lyrics_is_chosen_as_before() {
    let lines = || vec![line(1.0, "a"), line(2.0, "b")];
    let synced = || Lyrics { synced_lines: lines(), ..Lyrics::default() };
    let plain = || Lyrics { plain_lines: vec!["a".into()], ..Lyrics::default() };
    let mode = |lyrics: Lyrics, has_time: bool, count: Lines, ticker: bool| {
        let b = Bench::with(lyrics, has_time, |s| {
            s.visible_lines = count;
            s.display_mode = if ticker { DisplayMode::Ticker } else { DisplayMode::Synced };
        });
        b.bar.view.mode()
    };
    let (one, five) = (Lines::Count(1), Lines::Count(5));
    assert_eq!(mode(synced(), true, one, false), Mode::Compact);
    assert_eq!(mode(synced(), true, Lines::Count(2), false), Mode::Compact);
    assert_eq!(mode(synced(), false, one, false), Mode::Ticker, "one line cannot follow a song without a position");
    assert_eq!(mode(synced(), true, five, false), Mode::List);
    assert_eq!(mode(synced(), false, five, false), Mode::PlainList);
    assert_eq!(mode(synced(), true, five, true), Mode::Ticker);
    assert_eq!(mode(plain(), true, one, false), Mode::Ticker);
    assert_eq!(mode(plain(), true, Lines::Fullscreen, false), Mode::PlainList);
    assert_eq!(mode(Lyrics { instrumental: true, ..Lyrics::default() }, true, five, false), Mode::Status);
    assert_eq!(mode(Lyrics { instrumental: true, ..Lyrics::default() }, true, one, true), Mode::Compact);
}

#[test]
fn the_mouse_finds_the_lock_and_the_handles_only_while_unlocked() {
    let mut b = Bench::new(vec![line(1.0, "a")], |_| {});
    b.at(1.5);
    assert_eq!(b.bar.zone(5.0, 100.0), Zone::Bar);
    b.act(Action::ToggleDrag);
    b.at(1.6);
    assert_eq!((b.bar.zone(5.0, 100.0), b.bar.zone(795.0, 100.0), b.bar.zone(400.0, 100.0)), (Zone::Left, Zone::Right, Zone::Bar));
    assert_eq!((b.bar.zone(17.0, 100.0), b.bar.zone(19.0, 100.0), b.bar.zone(781.0, 100.0)), (Zone::Left, Zone::Bar, Zone::Bar));
    let lock = b.bar.lock_button;
    assert_eq!(b.bar.zone(lock.x + lock.width / 2.0, lock.y + lock.height / 2.0), Zone::Lock);
    assert!(b.pixels.iter().all(|p| p >> 24 > 0), "a pixel without anything lets the mouse through");
    b.act(Action::ToggleDrag);
    b.at(1.7);
    assert_eq!(b.bar.zone(lock.x + lock.width / 2.0, lock.y + lock.height / 2.0), Zone::Bar);
}

#[test]
fn a_notice_goes_away_by_itself() {
    let mut b = Bench::new(vec![line(1.0, "a")], |s| s.show_track_badge = false);
    b.run(2.0);
    let before = b.pixels.clone();
    b.bar.notice("字幕提前".into(), b.now);
    b.run(3.0);
    assert_ne!(b.pixels, before);
    b.run(4.5);
    assert!(b.pixels == before && b.bar.notice.is_none());
}

#[test]
fn odd_input_does_not_bring_it_down() {
    let odd = vec![line(0.0, ""), line(0.0, ""), line(1.0, &"很長".repeat(4000)), line(1.0, "\n\t"), sung(2.0, 2.0, "同時"), line(1e9, "x")];
    for count in [Lines::Count(1), Lines::Count(2), Lines::Count(5), Lines::Fullscreen] {
        for ticker in [false, true] {
            let mut b = Bench::new(odd.clone(), |s| {
                s.visible_lines = count;
                s.display_mode = if ticker { DisplayMode::Ticker } else { DisplayMode::Synced };
            });
            for (w, h) in [(800, 200), (1, 1), (30, 5), (360, 62)] {
                b.bar.resize(w, h, 1.0);
                for t in [0.0, 1.5, 2.5, 99.0, 0.5] {
                    b.at(t);
                }
            }
        }
    }
}

#[test]
fn the_position_goes_on_between_reports_but_not_while_paused_or_past_the_end() {
    let track = |is_playing| Track { is_playing, playback_rate: 2.0, elapsed_time: Some(10.0), captured_at: 1000.0, duration: Some(30.0), ..Track::default() };
    assert_eq!(player_position(&track(true), 4000.0), Some(16.0));
    assert_eq!(player_position(&track(false), 4000.0), Some(10.0));
    assert_eq!(player_position(&track(true), 60_000.0), Some(30.0));
    assert_eq!(player_position(&track(true), 0.0), Some(10.0), "the clock was set back");
}

#[test]
fn a_line_that_fits_does_not_move_and_less_motion_means_no_gliding() {
    let mut b = Bench::new(vec![line(0.0, "短"), line(90.0, "x")], |_| {});
    b.run(20.0);
    assert_eq!((b.bar.compact.overflow, b.bar.compact.scroll), (0.0, 0.0));

    let lines = (0..20).map(|i| line(2.0 + i as f64 * 3.0, "一行")).collect();
    let mut b = Bench::new(lines, |s| s.visible_lines = Lines::Count(5));
    b.bar.is_calm = true;
    b.at(4.9);
    b.at(5.0);
    let there = b.bar.list_y(b.now);
    assert_eq!(b.bar.next(), Next::After(CHECK_MS), "nothing to draw sixty times a second");
    b.at(7.0);
    assert_eq!(b.bar.list_y(b.now), there);
}

/// While a line is sung only that part is drawn. Whatever happens meanwhile, it looks as if everything had been: next to it
/// a second bar goes through the same and draws all of every picture.
#[test]
fn drawing_only_what_has_changed_gives_the_same_picture() {
    let mut letters = crate::testing::letters("zh-TW");
    let texts = ["故事的小黃花 從出生那年就飄著", "很長的一行 為你翹課的那一天 花落的那一天 教室的那一間 我怎麼看不見 消失的下雨天 我好想再淋一遍 沒想到失去的勇氣我還留著", "Re So So Si Do Si La", "吹著前奏望著天空 我想起花瓣試著掉落", "消失的下雨天"];
    let lines: Vec<Line> = (0..15).map(|i| sung(2.0 + i as f64 * 4.0, 5.5 + i as f64 * 4.0, texts[i % texts.len()])).collect();
    let mut next = crate::testing::random(20261223);
    for (round, (count, style, size)) in [
        (Lines::Count(5), VisualStyle::FrostedPill, (1000, 318)), (Lines::Count(3), VisualStyle::TransparentText, (625, 230)), (Lines::Count(3), VisualStyle::FrostedPill, (450, 182)),
        (Lines::Fullscreen, VisualStyle::FrostedPill, (1280, 720)), (Lines::Fullscreen, VisualStyle::TransparentText, (1280, 720)), (Lines::Count(1), VisualStyle::FrostedPill, (800, 62)), (Lines::Count(5), VisualStyle::FullWidthBar, (640, 200)),
    ].into_iter().enumerate() {
        let new = || {
            let mut b = Bench::new(lines.clone(), |s| { s.visible_lines = count; s.visual_style = style; });
            b.bar.resize(size.0, size.1, 1.25);
            b.bar.is_calm = round == 4;
            b
        };
        let (mut b, mut all) = (new(), new());
        let (mut drawn, mut partly, mut most, mut tall) = (0, 0, 0, 0);
        for step in 0..700 {
            let now = b.now + 33.0;
            let what = if step < 250 { 99 } else { next(120.0) as usize }; // at first nothing but the song
            for b in [&mut b, &mut all] {
                b.now = now;
                match what {
                    0 | 1 => { let is_playing = b.app.shown_track().unwrap().is_playing; set_playing(b, !is_playing) }
                    2 => b.act(Action::AdjustOffset(-1.5)),
                    3 => b.act(Action::AdjustOffset(2.5)),
                    4 => b.act(Action::ToggleDrag),
                    5 => b.bar.notice("提示".into(), now),
                    6 => b.bar.resize(size.0 - step % 7, size.1, 1.25),
                    7 => { let on = !b.app.settings.word_by_word; b.act(Action::Set(Change::WordByWord(on))) }
                    8 => { let on = !b.app.settings.show_track_badge; b.act(Action::Set(Change::TrackBadge(on))) }
                    _ => {}
                }
            }
            let whole = b.bar.width * b.bar.height;
            for b in [&mut b, &mut all] {
                if b.pixels.len() != whole {
                    b.pixels = vec![0; whole];
                    b.bar.forget_picture(); // as the window does with a new surface
                }
            }
            // A line that breaks into so many that its letters reach the bars of the badge, where they are cut off
            tall += b.bar.sung_line(now).zip(b.bar.eq_area()).is_some_and(|((_, sprite, x, y, look), bars)| {
                let letters = Area::around(scaled_area(&sprite.text.letters, x, y, look.scale, sprite.middle()), whole, whole);
                step < 250 && letters.x0 <= bars.x0 && letters.x1 >= bars.x1 && letters.y0 <= bars.y0 && letters.y1 >= bars.y1
            }) as usize;
            let before = b.pixels.clone();
            let changed = b.bar.frame(&mut b.pixels, now, &mut letters);
            all.bar.forget_picture();
            all.bar.frame(&mut all.pixels, now, &mut letters);
            assert!(b.pixels == all.pixels, "{count:?} {style:?} step {step} ({what}): {changed:?} is not all that is different");
            let size: usize = changed.iter().map(|area| (area.x1 - area.x0) * (area.y1 - area.y0)).sum();
            drawn += (size > 0 && step < 250) as usize;
            if size > 0 && size < whole {
                partly += (step < 250) as usize;
                most = most.max(size);
                let mut outside = b.pixels.clone();
                changed.iter().flat_map(|area| area.rows(b.bar.width)).for_each(|row| outside[row.clone()].copy_from_slice(&before[row]));
                assert!(outside == before, "{count:?} {style:?} step {step}: something changed that was not told");
            }
        }
        assert!(size != (450, 182) || tall > 20, "only {tall} pictures with a line that is too tall");
        if count == Lines::Fullscreen {
            assert!(partly * 10 > drawn * 7 && most * 6 < size.0 * size.1, "{style:?}: {partly} of {drawn} pictures partly, up to {most} pixels");
        }
    }
}

#[test]
fn the_bars_turn_pale_in_a_pause_also_when_they_do_not_move() {
    for is_calm in [false, true] {
        let mut b = Bench::new(vec![line(1.0, "一二三"), line(50.0, "四")], |s| s.visible_lines = Lines::Count(5));
        b.bar.is_calm = is_calm;
        b.run(3.0);
        let bars = b.bar.eq_area().unwrap();
        let strongest = |b: &Bench| bars.rows(b.bar.width).flat_map(|row| &b.pixels[row]).map(|p| p >> 8 & 255).max().unwrap();
        let playing = strongest(&b);
        set_playing(&mut b, false);
        b.run(3.2);
        let paused = strongest(&b);
        assert!(paused < playing * 3 / 4, "calm {is_calm}: {playing} -> {paused}");
        set_playing(&mut b, true);
        b.run(4.5); // in a pause it only looks every half second
        assert!(paused < strongest(&b) * 3 / 4, "calm {is_calm}: it goes on");
    }
}

/// Whichever piece of text it is that goes wrong.
#[test]
fn a_picture_that_broke_down_is_made_again_from_the_beginning() {
    struct Fragile(usize);
    impl Shaper for Fragile {
        fn size(&mut self, text: &str, font: &Font, fit: Fit) -> (f64, f64) {
            Squares.size(text, font, fit)
        }
        fn shape(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize]) -> Shaped {
            self.0 = self.0.wrapping_sub(1);
            assert!(self.0 != 0, "on purpose");
            Squares.shape(text, font, fit, parts)
        }
    }
    let new = || {
        let mut b = Bench::new((0..9).map(|i| sung(i as f64 * 4.0, i as f64 * 4.0 + 3.0, "一二三四")).collect(), |s| s.visible_lines = Lines::Count(5));
        b.now = 9000.0;
        b.pixels = vec![0; b.bar.width * b.bar.height];
        b
    };
    let mut whole = new();
    whole.frame_with(&mut Squares);
    let mut broken = 0;
    for at in 1..30 {
        let mut b = new();
        let mut fragile = Fragile(at);
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.frame_with(&mut fragile))).is_err() {
            broken += 1;
            b.bar.start_over();
            b.frame_with(&mut Squares);
        }
        assert!(b.pixels == whole.pixels, "text number {at}");
    }
    assert!((5..29).contains(&broken), "{broken}");
}

#[test]
fn lyrics_without_times_are_only_drawn_when_they_have_moved() {
    let plain = Lyrics { plain_lines: (0..60).map(|i| format!("{i}")).collect(), ..Lyrics::default() };
    let mut b = Bench::with(plain, true, |s| { s.visible_lines = Lines::Count(5); s.show_track_badge = false; });
    b.run(10.0);
    let from = b.bar.list_y(b.now);
    let (looked, drawn) = b.run(20.0);
    let moved = from - b.bar.list_y(b.now);
    assert!(moved > 20.0 && drawn as f64 <= moved + 2.0 && looked < 320, "moved {moved} pixels, drew {drawn} of {looked} times");
}

/// Not a check: how long a picture takes. `cargo test --release --lib cost -- --ignored --nocapture`
#[test]
#[ignore]
fn cost() {
    let mut letters = crate::testing::letters("zh-TW");
    let texts = ["故事的小黃花 從出生那年就飄著", "童年的盪鞦韆 隨記憶一直晃到現在", "Re So So Si Do Si La", "吹著前奏望著天空 我想起花瓣試著掉落", "消失的下雨天 我好想再淋一遍"];
    let lines: Vec<Line> = (0..20).map(|i| sung(2.0 + i as f64 * 4.0, 5.5 + i as f64 * 4.0, texts[i % texts.len()])).collect();
    for (name, count, style, (w, h)) in [
        ("whole screen", Lines::Fullscreen, VisualStyle::FrostedPill, (2560, 1440)), ("whole screen, no background", Lines::Fullscreen, VisualStyle::TransparentText, (2560, 1440)),
        ("five lines", Lines::Count(5), VisualStyle::FrostedPill, (1225, 318)),
    ] {
        let mut b = Bench::new(lines.clone(), |s| { s.visible_lines = count; s.visual_style = style; });
        b.bar.resize(w, h, 1.25);
        b.now = 40_000.0;
        // Like the window does it, for three lines
        let (mut gliding, mut singing) = (vec![], vec![]);
        while b.now < 54_000.0 {
            let start = std::time::Instant::now();
            let is_drawn = b.frame_with(&mut letters);
            if is_drawn {
                let took = start.elapsed().as_secs_f64() * 1000.0;
                if b.bar.is_moving { gliding.push(took) } else { singing.push(took) }
            }
            b.now += match b.bar.next() { Next::Frame => 12.0, Next::After(ms) => ms };
        }
        let median = |all: &mut Vec<f64>| { all.sort_by(f64::total_cmp); all[all.len() / 2] };
        let total = gliding.iter().chain(&singing).sum::<f64>() / 14_000.0 * 100.0;
        println!("{name}: gliding {} x {:.2} ms, singing {} x {:.2} ms, {total:.1}% of one core", gliding.len(), median(&mut gliding), singing.len(), median(&mut singing));
    }
}

/// Not a check: pictures to look at. `SHOTS=folder cargo test --lib shots -- --ignored`
#[test]
#[ignore]
fn shots() {
    let dir = std::env::var("SHOTS").expect("SHOTS is a folder");
    let mut letters = crate::testing::letters("zh-TW");
    let texts = ["故事的小黃花 從出生那年就飄著", "童年的盪鞦韆 隨記憶一直晃到現在", "Re So So Si Do Si La", "吹著前奏望著天空 我想起花瓣試著掉落", "為你翹課的那一天 花落的那一天", "教室的那一間 我怎麼看不見", "消失的下雨天 我好想再淋一遍"];
    let lines: Vec<Line> = texts.iter().enumerate().map(|(i, t)| sung(2.0 + i as f64 * 4.0, 5.5 + i as f64 * 4.0, t)).collect();
    let scene = |name: &str, height: usize, seconds: f64, lyrics: Lyrics, unlocked: bool, settings: &dyn Fn(&mut Settings), letters: &mut dyn crate::text::Shaper| {
        let scale = 1.25;
        let (w, h) = ((980.0 * scale) as usize, (height as f64 * scale) as usize);
        let mut b = Bench::with(lyrics, true, settings);
        b.bar.resize(w, h, scale);
        if unlocked {
            b.act(Action::ToggleDrag);
        }
        for t in [seconds - 0.5, seconds] {
            b.now = t * 1000.0;
            b.frame_with(letters);
        }
        // On something like a video
        let back: Vec<u32> = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            let v = ((x as f64 / 90.0).sin() * 60.0 + (y as f64 / 40.0).cos() * 40.0 + 130.0) as u32;
            let bar = b.pixels[i];
            let keep = 255 - (bar >> 24);
            let part = |s: u32, v: u32| ((bar >> s & 255) + v * keep / 255).min(255) << s;
            0xff000000 | part(16, v) | part(8, (v * 9 / 10).min(255)) | part(0, 255 - v / 2)
        }).collect();
        std::fs::write(format!("{dir}/{name}.png"), crate::paint::png(w, h, &back)).unwrap();
    };
    let synced = || Lyrics { synced_lines: lines.clone(), ..Lyrics::default() };
    scene("1-one", 62, 4.0, synced(), false, &|_| {}, &mut letters);
    scene("2-two", 82, 4.0, synced(), false, &|s| { s.visible_lines = Lines::Count(2); s.visual_style = VisualStyle::TransparentText; }, &mut letters);
    scene("3-five", 254, 16.0, synced(), false, &|s| s.visible_lines = Lines::Count(5), &mut letters);
    scene("4-bare", 254, 16.0, synced(), true, &|s| { s.visible_lines = Lines::Count(5); s.visual_style = VisualStyle::TransparentText; }, &mut letters);
    scene("5-ticker", 62, 4.0, synced(), false, &|s| { s.display_mode = DisplayMode::Ticker; s.visual_style = VisualStyle::FullWidthBar; }, &mut letters);
    scene("6-instrumental", 254, 4.0, Lyrics { instrumental: true, ..Lyrics::default() }, false, &|s| s.visible_lines = Lines::Count(5), &mut letters);
}

/// The player pauses or goes on, at the position it has now.
fn set_playing(b: &mut Bench, is_playing: bool) {
    let track = b.app.shown_track().unwrap();
    let elapsed_time = player_position(&track, b.now);
    b.app.handle(Event::Track(Some(Track { is_playing, playback_rate: if is_playing { 1.0 } else { 0.0 }, elapsed_time, captured_at: b.now, ..track })), b.now);
    b.bar.update(&b.app);
}

#[test]
fn a_pause_leaves_everything_where_it_is() {
    // Lyrics without times, with and without a position of the player
    for has_time in [true, false] {
        let plain = Lyrics { plain_lines: (0..60).map(|i| format!("{i}")).collect(), ..Lyrics::default() };
        let mut b = Bench::with(plain, has_time, |s| s.visible_lines = Lines::Count(5));
        b.run(50.0);
        let y = b.bar.list_y(b.now);
        assert!(y < -100.0, "{y}");
        set_playing(&mut b, false);
        b.run(55.0);
        assert!((b.bar.list_y(b.now) - y).abs() < 3.0, "{has_time}: {y} -> {}", b.bar.list_y(b.now));
        b.act(Action::Set(Change::FontSize(26.0)));
        b.run(56.0);
        assert!(b.bar.list_y(b.now) < -100.0, "{has_time}: back at the first line with another size");
        set_playing(&mut b, true);
        b.run(56.1);
        assert!(b.bar.list_y(b.now) < -100.0, "{has_time}");
    }

    // One long line on its way
    let mut b = Bench::new(vec![line(0.0, &"字".repeat(60)), line(90.0, "x")], |s| s.word_by_word = false);
    b.run(3.0);
    let scroll = b.bar.compact.scroll;
    assert!(scroll > 50.0);
    set_playing(&mut b, false);
    b.run(5.0);
    assert!((b.bar.compact.scroll - scroll).abs() < 5.0 && b.bar.compact.since < 1000.0, "{scroll} -> {}", b.bar.compact.scroll);
    // Something is set that makes the line anew
    b.act(Action::Set(Change::TrackBadge(false)));
    b.run(5.5);
    assert!((b.bar.compact.scroll - scroll).abs() < 5.0 && b.bar.compact.since < 1000.0, "it popped up again");
}
