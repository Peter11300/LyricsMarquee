//! What must hold whatever happens in whatever order, and the orders that once went wrong.

use super::picking_tests::{choose, mark_of};
use super::*;
use crate::lyrics_service::present_picked;
use crate::types::{Line, Word};
use std::collections::HashMap;

type Work = Vec<(u64, Cancel, Track)>;

pub fn video(raw_title: &str, title: &str, duration: Option<f64>) -> Track {
    Track {
        title: title.into(), artist: "歌手".into(), raw_title: raw_title.into(), raw_artist: "歌手".into(), source: "Chrome".into(), is_playing: true,
        duration, elapsed_time: Some(1.0), playback_rate: 1.0, has_accurate_timestamp: duration.is_some(), ..Track::default()
    }
}
pub fn mv() -> Track {
    video("歌手 - A (Official MV)", "A", Some(200.0))
}
/// The same song in another video, about as long.
pub fn live() -> Track {
    video("歌手 - A (Live MV)", "A", Some(208.0))
}
pub fn without_length(track: Track) -> Track {
    Track { duration: None, has_accurate_timestamp: false, ..track }
}
pub fn lyrics_for(track: &Track) -> Lyrics {
    Lyrics { track_name: track.title.clone(), duration: Some(200.0), synced_lines: vec![Line { time: 1.0, text: track.title.clone(), ..Line::default() }], ..Lyrics::default() }
}
/// The subtitles of this very video.
fn captions_for(track: &Track) -> Lyrics {
    Lyrics { from_youtube_cc: true, artist_name: track.raw_title.clone(), ..lyrics_for(track) }
}
pub fn plain_for(track: &Track) -> Lyrics {
    Lyrics { synced_lines: vec![], plain_lines: vec!["x".into()], ..lyrics_for(track) }
}
/// For what is shown, as the sources only give those that fit.
fn words(shown: Option<&Lyrics>) -> WordLyrics {
    let lines = shown.filter(|l| l.has_synced()).map_or_else(|| vec![Line { time: 1.0, text: "字".into(), ..Line::default() }], |l| l.synced_lines.clone());
    let with_words = |l: Line| Line { end: Some(l.time + 1.0), words: Some(vec![Word { time: l.time, end: l.time + 1.0, text: l.text.clone() }]), ..l };
    WordLyrics { lines: lines.into_iter().map(with_words).collect(), credit: None, source: "amll".into() }
}

/// The app with a player that is looked at now and then, and somebody who collects the work.
pub struct Bench {
    pub app: App,
    pub now: f64,
    pub playing: Option<Track>,
    poll_every: f64,
    pub lookups: Work,
    /// What the user chose, for the lookups that show just that.
    pub picked: HashMap<u64, Value>,
    pub words: Work,
    pub syncs: Work,
    pub notices: usize,
    /// The script the last lookup was asked for.
    is_traditional: bool,
}

impl Bench {
    pub fn new() -> Self {
        Self::with(Storage::nowhere())
    }
    pub fn with(storage: Storage) -> Self {
        let mut app = App::new(storage, "zh-TW", 1000.0);
        app.settings.auto_check_updates = false;
        Self { app, now: 1000.0, playing: None, poll_every: 900.0, lookups: vec![], picked: HashMap::new(), words: vec![], syncs: vec![], notices: 0, is_traditional: true }
    }
    pub fn collect(&mut self) {
        let effects = self.app.take_effects();
        self.take(effects);
        self.app.follow_song(true);
    }
    fn take(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Start(Job::Lyrics { id, cancel, track, convert, picked, .. }) => {
                    self.is_traditional = convert;
                    self.picked.extend(picked.map(|record| (id, record)));
                    self.lookups.push((id, cancel, track));
                }
                Effect::Start(Job::Words { id, cancel, track, .. }) => self.words.push((id, cancel, track)),
                Effect::Start(Job::Sync { id, cancel, track, .. }) => self.syncs.push((id, cancel, track)),
                Effect::Notice(_) => self.notices += 1,
                _ => {}
            }
        }
    }
    pub fn choose(&mut self) {
        let effects = choose(&mut self.app, self.now);
        self.take(effects);
        self.collect();
    }
    pub fn handle(&mut self, event: Event) {
        self.app.handle(event, self.now);
        self.collect();
    }
    pub fn act(&mut self, action: Action) {
        self.app.act(action, self.now);
        self.collect();
    }
    pub fn play(&mut self, track: Option<Track>) {
        self.playing.clone_from(&track);
        self.handle(Event::Track(track));
    }
    /// Between A and B. The player is looked at once more before it has the other song.
    fn skip(&mut self, button: Button) {
        self.act(Action::Press(button));
        self.handle(Event::Pressed(button, self.playing.is_some()));
        self.poll();
        if let Some(now) = &self.playing {
            let next = if now.title == "A" { video("歌手 - B MV", "B", Some(200.0)) } else { mv() };
            self.play(Some(next));
        }
    }
    pub fn poll(&mut self) {
        self.play(self.playing.clone());
    }
    pub fn answer(&mut self, result: impl FnOnce(&Track) -> Result<Option<Lyrics>, Error>) {
        if !self.lookups.is_empty() {
            let (id, _, track) = self.lookups.remove(0);
            // Whatever the sources say, what the user chose is there
            let picked = self.picked.remove(&id).map(|record| Ok(Some(present_picked(&record, &track, self.is_traditional))));
            self.handle(Event::Lyrics { id, result: picked.unwrap_or_else(|| result(&track)) });
        }
    }
    pub fn found(&mut self) {
        self.answer(|track| Ok(Some(lyrics_for(track))));
    }
    pub fn answer_words(&mut self) {
        if !self.words.is_empty() {
            let (id, ..) = self.words.remove(0);
            let words = words(self.app.lyrics());
            self.handle(Event::Words { id, result: Ok(Some(words)) });
        }
    }
    pub fn answer_sync(&mut self) {
        if !self.syncs.is_empty() {
            let (id, _, track) = self.syncs.remove(0);
            self.handle(Event::Sync { id, result: Ok(Some(SyncMap { video_id: track.raw_title, ..SyncMap::default() })) });
        }
    }
    pub fn wait(&mut self, ms: f64) {
        let end = self.now + ms;
        let mut poll_at = self.now + self.poll_every;
        loop {
            let deadline = self.app.next_deadline().unwrap_or(f64::INFINITY).max(self.now);
            let at = deadline.min(poll_at);
            if at > end {
                break;
            }
            self.now = at;
            if at == poll_at {
                self.poll();
                poll_at += self.poll_every;
            } else {
                self.app.tick(at);
                self.collect();
                assert!(self.app.next_deadline().is_none_or(|next| next > at), "the same deadline again: it would never sleep");
            }
        }
        self.now = end;
    }
    pub fn synced_to(&self) -> Option<&str> {
        self.app.sync_map().map(|map| map.video_id.as_str())
    }
}

fn turn(b: &mut Bench, change: impl FnOnce(&Settings) -> Change) {
    let change = change(&b.app.settings);
    b.act(Action::Set(change));
}

const EVENTS: [(&str, fn(&mut Bench)); 31] = [
    ("the player is looked at again", |b| b.poll()),
    ("A", |b| b.play(Some(mv()))),
    ("A without length", |b| b.play(Some(without_length(mv())))),
    ("A in another video", |b| b.play(Some(live()))),
    ("B", |b| b.play(Some(video("歌手 - B MV", "B", Some(200.0))))),
    ("nothing playing", |b| b.play(None)),
    ("pause / go on", |b| b.play(b.playing.clone().map(|t| Track { is_playing: !t.is_playing, ..t }))),
    ("hide / show", |b| b.act(Action::ToggleVisible)),
    ("choose a version", |b| b.choose()),
    ("back to automatic", |b| b.act(Action::ClearManual)),
    ("automatic in the list", |b| { b.app.use_version(0, b.now); b.collect() }),
    ("close the search window", |b| b.app.close_picking()),
    ("look up again", |b| b.act(Action::Refetch)),
    ("other script", |b| turn(b, |s| Change::Traditional(!s.convert_traditional))),
    ("ignore / allow the player", |b| b.act(Action::ToggleSource("Chrome".into()))),
    ("smart hide", |b| b.act(Action::SmartHide(!b.app.settings.smart_hide()))),
    ("MV sync on / off", |b| turn(b, |s| Change::AutoMvSync(!s.auto_mv_sync))),
    ("words on / off", |b| turn(b, |s| Change::WordByWord(!s.word_by_word))),
    ("lyrics found", |b| b.found()),
    ("plain lyrics found", |b| b.answer(|track| Ok(Some(plain_for(track))))),
    ("captions found", |b| b.answer(|track| Ok(Some(captions_for(track))))),
    ("no source answers", |b| b.answer(|_| Err(Error::Unavailable))),
    ("words found", |b| b.answer_words()),
    ("video analysed", |b| b.answer_sync()),
    ("two seconds", |b| b.wait(2000.0)),
    ("half a minute", |b| b.wait(30_000.0)),
    ("full screen on / off", |b| b.handle(Event::Fullscreen(!b.app.is_fullscreen))),
    ("hide when paused on / off", |b| turn(b, |s| Change::HidePaused(!s.hide_when_paused))),
    ("player cannot be controlled", |b| b.handle(Event::Pressed(Button::PlayPause, false))),
    ("next song", |b| b.skip(Button::Next)),
    ("the player has no such button", |b| b.handle(Event::Pressed(Button::Previous, false))),
];

fn at(name: &str) -> usize {
    EVENTS.iter().position(|(n, _)| *n == name).expect(name)
}

fn check_always(b: &Bench) -> Result<(), String> {
    let app = &b.app;
    let ensure = |ok: bool, what: &str| if ok { Ok(()) } else { Err(format!("{what} (status {:?}, {:?}, shown {})", app.status, app.sync_status, app.shown)) };
    let live = |work: &Work| work.iter().filter(|w| !w.1.is_cancelled()).map(|w| w.2.clone()).collect::<Vec<_>>();
    let (lookups, words, syncs) = (live(&b.lookups), live(&b.words), live(&b.syncs));
    match app.track() {
        None => ensure(app.status == LyricsStatus::Idle && app.lyrics.is_none(), "lyrics although nothing is playing")?,
        Some(track) => {
            ensure(app.lyrics.as_ref().is_none_or(|l| l.track_name == track.title), "lyrics belong to another song")?;
            ensure(lookups.iter().all(|l| l.title == track.title), "looking for another song")?;
        }
    }
    ensure((app.status == LyricsStatus::Searching) == (lookups.len() == 1) && lookups.len() <= 1, "status does not match the running lookups")?;
    ensure((app.sync_status == SyncStatus::Analyzing) == (syncs.len() == 1) && syncs.len() <= 1, "status does not match the running analysis")?;
    ensure((app.sync_status == SyncStatus::Active) == app.sync_map.is_some(), "synced without a map, or the other way round")?;
    ensure(app.sync_status == SyncStatus::None || (app.manual.is_none() && app.lyrics.is_some() && app.settings.auto_mv_sync), "synced without a reason")?;
    ensure(words.len() == app.words.is_some() as usize && (words.is_empty() || app.lyrics.is_some()), "looking for words without a reason")?;
    let raw_title = app.current.as_ref().map(|t| t.raw_title.as_str());
    ensure(b.synced_to().is_none_or(|video| Some(video) == raw_title), "synced to another video")?;
    ensure(syncs.iter().all(|t| Some(t.raw_title.as_str()) == raw_title), "analysing another video")?;
    let captions = app.lyrics.as_ref().filter(|l| l.from_youtube_cc && app.manual.is_none());
    ensure(captions.is_none_or(|l| Some(l.artist_name.as_str()) == raw_title), "captions of another video")?;
    if let (None, Some(lyrics), Some(track)) = (&app.manual, &app.lyrics, app.current.as_ref()) {
        ensure(lyrics.is_picked == app.picked_key.is_some(), "it is not known whether the user chose these")?;
        if track.duration.is_some() {
            ensure(lyrics.is_picked == picks::find(&app.picks, track).is_some(), "not what the user chose for this recording")?;
            // Chosen before the length was known: then only the video can be compared
            let mark = &lyrics.artist_name;
            ensure(!lyrics.is_picked || *mark == mark_of(track) || *mark == mark_of(&without_length(track.clone())), "chosen for another recording")?;
        }
    }
    ensure(app.lyrics.is_none() || b.is_traditional == app.settings.convert_traditional || !lookups.is_empty(), "lyrics in the other script")?;
    ensure(app.settings.is_visible || !app.shown, "bar shown although hidden by the user")?;
    ensure(app.retry_at.is_none() || app.status == LyricsStatus::NotFound, "asks again without a reason")?;
    let is_skipped = app.manual.is_none() && matches!(app.skipped, Some(Skipped::IgnoredSource | Skipped::NonMusic));
    ensure(!is_skipped || (app.lyrics.is_none() && lookups.is_empty()), "something is looked up for what was skipped")?;
    let is_for_a_moment = app.notice_until.is_some() || app.pause_hide_at.is_some();
    ensure(!app.shown || !(is_skipped || app.track().is_none()) || is_for_a_moment || !app.settings.hide_when_not_found, "bar shown for nothing")?;
    ensure(app.lyrics.is_some() == matches!(app.status, LyricsStatus::Synced | LyricsStatus::Plain | LyricsStatus::Instrumental), "status does not match the lyrics")
}

/// The sources are back and everything is answered: the song that is playing must end up with all it can have.
fn check_end(b: &mut Bench) -> Result<(), String> {
    b.poll_every = 50_000.0; // often enough here, and much faster
    for _ in 0..3 {
        while !(b.lookups.is_empty() && b.words.is_empty() && b.syncs.is_empty()) {
            b.found();
            b.answer_words();
            b.answer_sync();
            check_always(b)?;
        }
        b.wait(200_000.0);
        check_always(b)?;
    }
    let app = &b.app;
    let s = &app.settings;
    let Some(track) = app.track() else { return if app.shown && s.hide_when_not_found { Err("in the end the bar is shown for nothing".into()) } else { Ok(()) } };
    let is_manual = app.manual.is_some();
    if !s.is_visible || (!is_manual && app.is_source_ignored(&track.source)) || (app.status == LyricsStatus::Plain && (is_manual || track.duration.is_none())) {
        return Ok(());
    }
    if app.status != LyricsStatus::Synced {
        return Err(format!("a song is playing but in the end {:?} (skipped {:?})", app.status, app.skipped));
    }
    let is_wanted = !((s.hide_when_fullscreen && app.is_fullscreen) || (s.hide_when_paused && !track.is_playing));
    if app.shown != is_wanted {
        return Err(format!("in the end shown: {}", app.shown));
    }
    if !is_manual && track.duration.is_some() && !app.lyrics.as_ref().is_some_and(|l| l.from_youtube_cc) {
        if s.auto_mv_sync && app.sync_status != SyncStatus::Active {
            return Err("in the end not matched to the video".into());
        }
        if s.word_by_word && !app.lyrics.as_ref().is_some_and(|l| l.has_word_timing) {
            return Err("in the end without words".into());
        }
    }
    Ok(())
}

/// Every order of `depth` events after each of the beginnings.
fn explore(depth: u32, beginnings: &[&[&str]]) {
    let (kinds, threads) = (EVENTS.len(), 8);
    let run = |order: &[usize]| {
        let mut b = Bench::new();
        order.iter().try_for_each(|i| {
            EVENTS[*i].1(&mut b);
            check_always(&b)
        })?;
        check_end(&mut b)
    };
    let look = |first: usize| {
        for beginning in beginnings {
            for code in (first..kinds.pow(depth)).step_by(threads) {
                let order: Vec<usize> = beginning.iter().map(|name| at(name)).chain((0..depth).map(|i| code / kinds.pow(i) % kinds)).collect();
                if let Err(problem) = run(&order) {
                    return Some(format!("{}: {problem}", order.iter().map(|i| EVENTS[*i].0).collect::<Vec<_>>().join(" → ")));
                }
            }
        }
        None
    };
    let problems: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = (0..threads).map(|first| s.spawn(move || look(first))).collect();
        all.into_iter().filter_map(|t| t.join().expect("a check that broke down")).collect()
    });
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn whatever_happens_in_whatever_order_the_song_that_is_playing_gets_its_lyrics() {
    explore(3, &[&[], &["A", "lyrics found"], &["A", "no source answers"], &["A", "plain lyrics found"], &["A", "lyrics found", "words found", "video analysed"], &["choose a version"], &["A", "choose a version", "lyrics found"]]);
}

/// Some minutes: `cargo test --release --lib orders_of_four -- --ignored`
#[test]
#[ignore]
fn orders_of_four() {
    explore(4, &[&[], &["A"], &["A", "lyrics found"], &["A", "no source answers"]]);
}

#[test]
fn the_same_song_in_another_video_is_matched_to_that_video() {
    let audio = || video("歌手 - A (Official Audio)", "A", Some(200.0));
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.found();
    b.answer_sync();
    assert_eq!(b.synced_to(), Some("歌手 - A (Official MV)"));
    b.play(Some(audio()));
    assert_eq!((b.synced_to(), b.lookups.len()), (None, 0), "the lyrics fit, the timing of the last video does not");
    assert_eq!(b.app.status, LyricsStatus::Synced, "and they stay on the screen");
    assert_eq!(b.syncs.len(), 0, "a recording as long as the song needs no analysis");
    b.play(Some(live()));
    assert_eq!(b.syncs.iter().map(|s| s.2.raw_title.as_str()).collect::<Vec<_>>(), ["歌手 - A (Live MV)"]);
    b.answer_sync();
    // The number of unread notifications in front of it does not make it another one
    b.play(Some(video("(3) 歌手 - A (Live MV)", "A", Some(208.0))));
    b.wait(5000.0);
    assert_eq!((b.synced_to(), b.syncs.len()), (Some("歌手 - A (Live MV)"), 0));
    // The length of the next one comes later
    b.play(Some(without_length(mv())));
    assert_eq!((b.synced_to(), b.syncs.len()), (None, 0));
    b.play(Some(mv()));
    assert_eq!(b.syncs.len(), 1);
}

/// They are timed by that video alone.
#[test]
fn captions_are_not_kept_for_the_next_video_of_the_song() {
    for next in [live(), without_length(live())] {
        let mut b = Bench::new();
        b.play(Some(mv()));
        b.answer(|track| Ok(Some(captions_for(track))));
        b.play(Some(next));
        assert_eq!((b.lookups.len(), b.app.lyrics()), (1, None));
    }
}

#[test]
fn versions_of_one_song_in_a_row_all_get_the_lyrics_of_their_length() {
    let mut b = Bench::new();
    for length in [200.0, 320.0, 240.0, 280.0, 200.0, 320.0] {
        b.play(Some(video(&format!("歌手 - A ({length})"), "A", Some(length))));
        b.answer(|track| Ok(Some(Lyrics { duration: track.duration, ..lyrics_for(track) })));
        b.wait(10_000.0);
        assert_eq!(b.app.lyrics().and_then(|l| l.duration), Some(length));
    }
}

#[test]
fn hiding_and_showing_the_bar_does_not_end_the_wait_for_the_sources() {
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.answer(|_| Err(Error::Unavailable));
    b.wait(4500.0);
    assert!(!b.app.shown && b.app.lookup_failed());
    b.act(Action::ToggleVisible); // meant to show it, but it was only out of the way
    b.now += 400.0;
    b.act(Action::ToggleVisible);
    b.wait(1000.0);
    assert_eq!(b.lookups.len(), 1, "asked again");
}

#[test]
fn another_script_does_not_look_up_what_was_skipped() {
    let mut b = Bench::new();
    b.play(Some(video("Some Podcast", "Some Podcast", Some(3600.0))));
    assert_eq!(b.app.skipped, Some(Skipped::NonMusic));
    b.act(Action::Set(Change::Traditional(false)));
    b.wait(2000.0);
    assert_eq!((b.app.skipped, b.lookups.len(), b.app.shown), (Some(Skipped::NonMusic), 0, false));

    // What was chosen for it meanwhile is made again
    b.choose();
    b.found();
    b.act(Action::Set(Change::Traditional(true)));
    assert_eq!(b.lookups.len(), 1);
    b.found();
    b.act(Action::Set(Change::Traditional(false)));
    b.found();

    // Lyrics on the screen are made again
    b.play(Some(mv()));
    b.found();
    b.act(Action::Set(Change::Traditional(true)));
    assert_eq!(b.lookups.len(), 1);
}

#[test]
fn a_song_looked_up_again_by_hand_says_that_nothing_was_found() {
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.answer(|_| Err(Error::Unavailable));
    b.wait(21_000.0);
    b.answer(|_| Err(Error::Unavailable));
    b.wait(1000.0);
    assert!(!b.app.shown, "not with every automatic retry");
    b.act(Action::Refetch);
    b.answer(|_| Ok(None));
    assert!(b.app.shown);
}

#[test]
fn mv_sync_switched_on_while_the_length_is_missing_starts_with_the_length() {
    let mut b = Bench::new();
    b.act(Action::Set(Change::AutoMvSync(false)));
    b.play(Some(mv()));
    b.found();
    b.play(Some(without_length(mv())));
    b.act(Action::Set(Change::AutoMvSync(true)));
    assert_eq!(b.syncs.len(), 0);
    b.play(Some(mv()));
    assert_eq!(b.syncs.len(), 1);
    b.wait(5000.0);
    assert_eq!(b.syncs.len(), 1, "once");
}

#[test]
fn what_one_song_used_up_is_there_again_for_the_next() {
    let mut b = Bench::new();
    b.play(Some(mv()));
    for _ in 0..5 {
        b.answer(|_| Err(Error::Unavailable));
        b.wait(200_000.0);
    }
    assert!(!b.app.lookup_failed(), "given up");
    b.play(Some(video("歌手 - B", "B", Some(30.0)))); // the length of the song before
    b.answer(|_| Err(Error::Unavailable));
    assert!(b.app.lookup_failed() && b.app.shown);
    for length in [100.0, 200.0] {
        b.lookups.clear();
        b.play(Some(video("歌手 - B", "B", Some(length))));
        assert_eq!(b.lookups.len(), 1, "{length}");
    }
    b.play(Some(video("歌手 - C", "C", Some(30.0))));
    b.lookups.clear();
    b.play(Some(video("歌手 - C", "C", Some(200.0))));
    assert_eq!(b.lookups.len(), 1, "the length of the next song can be corrected as well");
}

#[test]
fn the_button_says_that_the_command_was_copied() {
    let mut b = Bench::new();
    b.act(Action::CopyBrewCommand);
    assert!(b.app.has_copied());
    b.wait(3500.0);
    assert!(!b.app.has_copied());
}

#[test]
fn a_song_that_was_skipped_to_is_looked_up_once() {
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.found();
    for title in ["B", "A", "B"] {
        b.skip(Button::Next);
        assert_eq!((b.lookups.len(), b.app.track().map(|t| t.title.as_str())), (1, Some(title)));
        b.wait(2000.0);
        assert_eq!(b.lookups.len(), 1, "not again when the player is looked at");
        b.found();
    }
    // Faster than any answer: only the last one is still looked for
    (0..3).for_each(|_| b.skip(Button::Next));
    assert_eq!(b.lookups.iter().filter(|l| !l.1.is_cancelled()).map(|l| l.2.title.as_str()).collect::<Vec<_>>(), ["A"]);
    assert_eq!((b.lookups.len(), b.notices), (3, 0));
}

#[test]
fn what_was_chosen_is_there_again_when_the_user_skips_back() {
    let mut b = Bench::new();
    let shown = |b: &Bench| b.app.lyrics().map(|l| (l.track_name.clone(), l.is_picked));
    let (chosen, found) = (Some(("A".to_string(), true)), Some(("B".to_string(), false)));
    b.play(Some(mv()));
    b.found();
    b.choose(); // the search window stays open
    b.found();
    for _ in 0..2 {
        b.skip(Button::Next);
        assert!(b.app.picking_song().contains('B') && b.app.picking_rows()[0].is_used, "the window goes on with the next song");
        b.found();
        assert_eq!(shown(&b), found);
        b.skip(Button::Previous);
        b.found();
        assert_eq!(shown(&b), chosen);
        assert!(b.app.picking_song().contains('A') && !b.app.picking_rows()[0].is_used);
    }
    // Most players begin the song again when it has played for a while
    b.wait(30_000.0);
    b.act(Action::Press(Button::Previous));
    b.handle(Event::Pressed(Button::Previous, true));
    b.play(Some(Track { elapsed_time: Some(0.0), captured_at: b.now, ..mv() }));
    assert_eq!((shown(&b), b.lookups.len()), (chosen.clone(), 0));
    // There is no such button
    b.handle(Event::Pressed(Button::Previous, false));
    assert_eq!((shown(&b), b.notices), (chosen, 1));
}

#[test]
fn a_player_that_cannot_be_controlled_is_told_about_even_when_the_bar_is_out_of_the_way() {
    let press = |b: &mut Bench| {
        b.act(Action::Press(Button::PlayPause));
        b.handle(Event::Pressed(Button::PlayPause, false));
    };
    let mut b = Bench::new();
    press(&mut b);
    assert!(b.app.shown && b.notices == 1, "nothing is playing");
    b.wait(3000.0);
    assert!(!b.app.shown);
    b.play(Some(mv()));
    b.answer(|_| Ok(None));
    b.wait(5000.0);
    assert!(!b.app.shown);
    press(&mut b);
    assert!(b.app.shown, "no lyrics");
    b.wait(3000.0);
    assert!(!b.app.shown);
    // Pressed again before that: as long as after the first time
    press(&mut b);
    b.wait(1500.0);
    press(&mut b);
    b.wait(1500.0);
    assert!(b.app.shown);
    b.wait(1500.0);
    assert!(!b.app.shown);
    // A lookup that starts meanwhile does not keep it there
    press(&mut b);
    b.play(Some(video("歌手 - B", "B", Some(200.0))));
    b.wait(3000.0);
    assert!(!b.app.shown && b.app.status == LyricsStatus::Searching);
    b.found();
    press(&mut b);
    b.wait(3000.0);
    assert!(b.app.shown, "it was there before");
    // Just before the bar goes away by itself
    b.play(Some(video("歌手 - C", "C", Some(200.0))));
    b.answer(|_| Ok(None));
    b.wait(3800.0);
    press(&mut b);
    b.wait(1700.0);
    assert!(b.app.shown, "long enough to read it");
    b.wait(1500.0);
    assert!(!b.app.shown);
    b.play(Some(video("歌手 - B", "B", Some(200.0))));
    b.found();
    b.act(Action::Set(Change::HidePaused(true)));
    b.play(b.playing.clone().map(|t| Track { is_playing: false, ..t }));
    b.wait(1000.0);
    press(&mut b);
    press(&mut b);
    b.wait(1700.0);
    assert!(b.app.shown);
    b.wait(1500.0);
    assert!(!b.app.shown);
    b.act(Action::Set(Change::HidePaused(false)));
    b.play(b.playing.clone().map(|t| Track { is_playing: true, ..t }));
    assert!(b.app.shown);
    // Never where the user does not want it
    b.handle(Event::Fullscreen(true));
    press(&mut b);
    assert!(!b.app.shown);
    b.handle(Event::Fullscreen(false));
    b.act(Action::ToggleVisible);
    press(&mut b);
    assert!(!b.app.shown);
    // It works: nothing to say
    let notices = b.notices;
    b.handle(Event::Pressed(Button::PlayPause, true));
    assert_eq!(b.notices, notices);
}
