use super::menu::{Item, Mark};
use super::*;
use crate::types::{Line, Reading, Word};

fn track(title: &str, duration: Option<f64>) -> Track {
    Track {
        title: title.into(), artist: "歌手".into(), raw_title: format!("歌手 - {title} (Official MV)"), raw_artist: "歌手".into(), source: "Chrome".into(), is_playing: true,
        duration, elapsed_time: Some(1.0), playback_rate: 1.0, has_accurate_timestamp: duration.is_some(), ..Track::default()
    }
}
fn song(title: &str) -> Option<Track> {
    Some(track(title, Some(200.0)))
}
fn lyrics_for(track: &Track) -> Lyrics {
    Lyrics { track_name: track.title.clone(), duration: Some(200.0), synced_lines: vec![Line { time: 1.0, text: track.title.clone(), ..Line::default() }], ..Lyrics::default() }
}
fn plain() -> Lyrics {
    Lyrics { track_name: "A".into(), plain_lines: vec!["x".into()], ..Lyrics::default() }
}
fn words() -> WordLyrics {
    let word = Word { time: 1.0, end: 2.0, text: "字".into() };
    WordLyrics { lines: vec![Line { time: 1.0, end: Some(2.0), text: "字".into(), words: Some(vec![word]) }], credit: None, source: "amll".into() }
}

/// The app with somebody who collects the work it hands out.
struct Bench {
    app: App,
    now: f64,
    lookups: Vec<(u64, Cancel, Track)>,
    words: Vec<(u64, Cancel, Option<Lyrics>)>,
    syncs: Vec<(u64, Cancel, Track, bool)>,
    /// Everything that is not a lookup.
    seen: Vec<Effect>,
}

impl Bench {
    fn new() -> Self {
        Self::with(Storage::nowhere())
    }
    fn with(storage: Storage) -> Self {
        Self { app: App::new(storage, "zh-TW", 0.0), now: 0.0, lookups: vec![], words: vec![], syncs: vec![], seen: vec![] }
    }
    fn collect(&mut self) {
        for effect in self.app.take_effects() {
            match effect {
                Effect::Start(Job::Lyrics { id, cancel, track, .. }) => self.lookups.push((id, cancel, track)),
                Effect::Start(Job::Words { id, cancel, base, .. }) => self.words.push((id, cancel, base)),
                Effect::Start(Job::Sync { id, cancel, track, bypass_cache, .. }) => self.syncs.push((id, cancel, track, bypass_cache)),
                other => self.seen.push(other),
            }
        }
    }
    fn act(&mut self, action: Action) {
        self.app.act(action, self.now);
        self.collect();
    }
    fn handle(&mut self, event: Event) {
        self.app.handle(event, self.now);
        self.collect();
    }
    fn play(&mut self, track: Option<Track>) {
        self.handle(Event::Track(track));
    }
    fn search(&mut self, title: &str) {
        assert!(self.app.search_by_hand(title, "歌手", self.now));
        self.collect();
    }
    /// The oldest lookup gets its answer.
    fn answer(&mut self, result: impl FnOnce(&Track) -> Result<Option<Lyrics>, Error>) {
        if !self.lookups.is_empty() {
            let (id, _, track) = self.lookups.remove(0);
            self.handle(Event::Lyrics { id, result: result(&track) });
        }
    }
    fn found(&mut self) {
        self.answer(|track| Ok(Some(lyrics_for(track))));
    }
    /// Time passes, as if somebody only looked at the deadlines.
    fn wait(&mut self, ms: f64) {
        let end = self.now + ms;
        while let Some(at) = self.app.next_deadline().filter(|at| *at <= end) {
            self.now = at;
            self.app.tick(at);
            self.collect();
            assert!(self.app.next_deadline().is_none_or(|next| next > at), "the same deadline again: it would never sleep");
        }
        self.now = end;
    }
    fn running(&self) -> usize {
        self.lookups.iter().filter(|(_, cancel, _)| !cancel.is_cancelled()).count()
    }
    fn lines(&self) -> &[Line] {
        self.app.lyrics().map_or(&[], |l| &l.synced_lines)
    }
}

const EVENTS: [(&str, fn(&mut Bench)); 9] = [
    ("song A", |b| b.play(song("A"))),
    ("song A without length", |b| b.play(Some(track("A", None)))),
    ("song B", |b| b.play(song("B"))),
    ("nothing playing", |b| b.play(None)),
    ("hide / show", |b| b.act(Action::ToggleVisible)),
    ("manual search", |b| b.search("M")),
    ("cancel manual search", |b| b.act(Action::ClearManual)),
    ("oldest lookup answers", |b| b.found()),
    ("oldest lookup fails", |b| b.answer(|_| Err(Error::Failed("HTTP 500".into())))),
];

fn check_always(b: &Bench) -> Result<(), String> {
    let app = &b.app;
    let ensure = |ok: bool, what: &str| if ok { Ok(()) } else { Err(format!("{what} (status {:?})", app.status)) };
    match app.track() {
        None => {
            ensure(app.status == LyricsStatus::Idle && app.lyrics.is_none(), "lyrics although nothing is playing")?;
            ensure(!app.shown, "bar shown although nothing is playing")?;
        }
        Some(track) => ensure(app.lyrics.as_ref().is_none_or(|l| l.track_name == track.title), "lyrics belong to another song")?,
    }
    ensure((app.status == LyricsStatus::Searching) == (b.running() == 1) && b.running() <= 1, "status does not match the running lookups")?;
    ensure(app.settings.is_visible || !app.shown, "bar shown although hidden by the user")
}

/// In every order of 4 events, status, lyrics and visibility match what is playing.
#[test]
fn every_order_of_events() {
    for code in 0..9usize.pow(4) {
        let order: Vec<usize> = (0..4).map(|i| code / 9usize.pow(i) % 9).collect();
        let mut b = Bench::new();
        let run = |b: &mut Bench| -> Result<(), String> {
            for i in &order {
                EVENTS[*i].1(b);
                check_always(b)?;
            }
            // Let everything finish: the song that is playing must end up with its lyrics
            while !b.lookups.is_empty() {
                b.found();
                check_always(b)?;
            }
            let app = &b.app;
            let Some(track) = app.track().filter(|_| app.settings.is_visible && !order.contains(&8)) else { return Ok(()) };
            if app.status != LyricsStatus::Synced || !app.shown {
                return Err(format!("a song is playing but in the end {:?}, shown: {}", app.status, app.shown));
            }
            let last = b.syncs.iter().rfind(|(_, cancel, ..)| !cancel.is_cancelled());
            if app.manual.is_none() && track.duration.is_some() && last.is_none_or(|(_, _, t, _)| t.title != track.title || t.duration.is_none()) {
                return Err("the video is not matched to the song".into());
            }
            Ok(())
        };
        if let Err(problem) = run(&mut b) {
            panic!("{}: {problem}", order.iter().map(|i| EVENTS[*i].0).collect::<Vec<_>>().join(" → "));
        }
    }
}

#[test]
fn a_lookup_that_could_not_reach_the_sources_is_repeated_while_the_song_is_playing() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.answer(|_| Err(Error::Unavailable));
    assert_eq!(b.app.status, LyricsStatus::NotFound);
    b.wait(60_000.0);
    assert_eq!(b.lookups.len(), 1, "should ask again");
    b.found();
    assert_eq!(b.app.status, LyricsStatus::Synced);

    // Really no lyrics: do not ask again. Another song: the old retry is dropped.
    b.play(song("B"));
    b.answer(|_| Ok(None));
    b.wait(600_000.0);
    assert_eq!(b.lookups.len(), 0);
    b.play(song("A"));
    b.answer(|_| Err(Error::Unavailable));
    b.play(None);
    b.wait(600_000.0);
    assert_eq!(b.lookups.len(), 0);
}

#[test]
fn not_found_is_shown_for_four_seconds_and_not_again_for_every_retry() {
    let mut b = Bench::new();
    b.play(song("A"));
    assert!(!b.app.shown, "a new video never flashes the bar");
    b.answer(|_| Err(Error::Unavailable));
    assert!(b.app.shown);
    b.wait(3900.0);
    assert!(b.app.shown);
    b.wait(200.0);
    assert!(!b.app.shown);
    let mut retries = 0;
    for _ in 0..10 {
        b.wait(100_000.0);
        retries += b.lookups.len();
        b.answer(|_| Err(Error::Unavailable));
        assert!(!b.app.shown);
    }
    assert_eq!(retries, 3);
}

#[test]
fn hides_a_moment_after_the_music_pauses() {
    let mut b = Bench::new();
    b.act(Action::Set(Change::HidePaused(true)));
    b.play(song("A"));
    b.found();
    let paused = || Some(Track { is_playing: false, ..track("A", Some(200.0)) });
    b.play(paused());
    b.wait(1000.0);
    assert!(b.app.shown);
    b.play(song("A")); // the next song started
    b.wait(1000.0);
    assert!(b.app.shown);
    b.play(paused());
    b.play(paused());
    b.wait(1300.0);
    assert!(!b.app.shown);
    b.play(song("A"));
    assert!(b.app.shown);
}

#[test]
fn stays_out_of_the_way_of_full_screen_programs_unless_being_placed() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.found();
    assert!(b.app.shown);
    b.handle(Event::Fullscreen(true));
    assert!(!b.app.shown);
    b.act(Action::ToggleDrag);
    assert!(b.app.shown);
    b.act(Action::ToggleDrag);
    assert!(!b.app.shown);
    b.act(Action::Set(Change::HideFullscreen(false)));
    assert!(b.app.shown);
}

#[test]
fn the_timing_of_a_song_that_was_just_adjusted_is_the_last_one_to_be_forgotten() {
    let mut b = Bench::new();
    let mut adjust = |title: &str| {
        b.app.current = song(title);
        b.act(Action::AdjustOffset(0.5));
        b.app.manual_offset()
    };
    adjust("最愛的歌");
    (0..499).for_each(|i| assert_eq!(adjust(&format!("s{i}")), 0.5));
    adjust("最愛的歌");
    adjust("新的歌");
    assert_eq!(adjust("最愛的歌"), 1.5);
    assert_eq!(b.app.offsets.len(), 500);
}

#[test]
fn adjusting_the_timing_says_what_happened() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.act(Action::AdjustOffset(0.5));
    b.act(Action::AdjustOffset(-1.0));
    b.act(Action::ResetOffset);
    let notices: Vec<String> = b.seen.iter().filter_map(|e| if let Effect::Notice(text) = e { Some(text.clone()) } else { None }).collect();
    assert_eq!(notices, [b.app.tr("offsetEarlier", &[("sec", "0.5")]), b.app.tr("offsetLater", &[("sec", "0.5")]), b.app.t("offsetZero")]);
    // Without a song it is the setting for all songs
    b.play(None);
    b.act(Action::AdjustOffset(1.0));
    assert_eq!((b.app.settings.lyric_offset_sec, b.app.manual_offset()), (1.0, 1.0));
}

#[test]
fn a_wrong_length_is_corrected_but_a_live_stream_does_not_restart_the_lookup_forever() {
    let mut b = Bench::new();
    let same = |t: &Track| Ok(Some(Lyrics { duration: t.duration, ..lyrics_for(t) }));
    b.play(Some(track("A", Some(30.0)))); // the length of the previous song
    b.answer(same);
    b.play(Some(track("A", Some(240.0))));
    assert_eq!(b.lookups.len(), 1, "looked up again with the right length");
    b.answer(same);
    let mut lookups = 0;
    for length in (260..2000).step_by(20) {
        b.play(Some(track("A", Some(length as f64))));
        lookups += b.lookups.len();
        b.answer(same);
    }
    assert!(lookups <= 2, "{lookups}");
}

#[test]
fn looking_a_song_up_by_hand_also_works_for_a_video_that_was_skipped() {
    let mut b = Bench::new();
    b.play(Some(track("A", Some(3000.0))));
    assert_eq!(b.app.skipped, Some(Skipped::NonMusic));
    b.act(Action::Refetch);
    b.play(Some(track("A", Some(3000.0))));
    assert_eq!(b.running(), 1, "the next poll must not cancel it");
    b.play(Some(track("B", Some(3000.0))));
    assert_eq!(b.app.skipped, Some(Skipped::NonMusic), "only for that video");
}

#[test]
fn a_source_can_be_switched_off_and_on() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.found();
    b.act(Action::ToggleSource("Chrome".into()));
    assert!(!b.app.shown && b.app.lyrics.is_none() && b.app.skipped == Some(Skipped::IgnoredSource));
    b.play(Some(Track { source: "Chrome (YouTube)".into(), ..track("B", Some(200.0)) }));
    assert_eq!(b.running(), 0);
    b.act(Action::ToggleSource("Chrome".into()));
    assert_eq!(b.running(), 1);
}

fn playing(b: &mut Bench, title: &str) {
    b.play(song(title));
    b.found();
}

#[test]
fn word_by_word_lyrics_replace_the_line_lyrics_once_but_not_in_the_ticker() {
    let mut ticker = Bench::new();
    ticker.act(Action::Set(Change::Mode(DisplayMode::Ticker)));
    playing(&mut ticker, "A");
    assert_eq!(ticker.words.len(), 0, "the ticker shows no single line to colour");

    let mut b = Bench::new();
    playing(&mut b, "A");
    assert_eq!(b.words.len(), 1);
    let revision = b.app.lyrics_revision();
    b.handle(Event::Words { id: b.words[0].0, result: Ok(Some(words())) });
    assert_eq!(b.lines(), words().lines);
    assert_ne!(b.app.lyrics_revision(), revision, "the bar has to notice");
    assert_eq!(b.app.lyrics().unwrap().track_name, "A", "everything else of the lyrics stays");
    b.act(Action::Set(Change::Lines(Lines::Count(1))));
    b.act(Action::Set(Change::WordByWord(false)));
    assert_eq!(b.words.len(), 1, "not looked up again");
}

#[test]
fn word_by_word_lyrics_of_the_previous_song_never_reach_the_next_one() {
    let mut b = Bench::new();
    playing(&mut b, "A");
    playing(&mut b, "B");
    assert!(b.words[0].1.is_cancelled());
    b.handle(Event::Words { id: b.words[0].0, result: Ok(Some(words())) });
    assert_eq!(b.lines()[0].text, "B");
}

#[test]
fn plain_lyrics_get_their_timing_from_the_words_and_stay_when_that_fails() {
    let mut b = Bench::new();
    b.act(Action::Set(Change::WordByWord(false)));
    b.play(song("A"));
    b.answer(|_| Ok(Some(plain())));
    assert_eq!((b.app.status, b.syncs.len()), (LyricsStatus::Plain, 0));
    assert!(b.words[0].2.is_none(), "nothing to fit the words to");
    b.handle(Event::Words { id: b.words[0].0, result: Ok(Some(words())) });
    assert_eq!((b.app.status, b.syncs.len()), (LyricsStatus::Synced, 1), "the video is still matched to the song");

    let mut b = Bench::new();
    b.play(song("A"));
    b.answer(|_| Ok(Some(plain())));
    b.handle(Event::Words { id: b.words[0].0, result: Err(Error::Failed("broken".into())) });
    assert_eq!((b.app.status, b.app.lyrics()), (LyricsStatus::Plain, Some(&plain())));
}

#[test]
fn words_are_looked_up_when_the_browser_reports_the_length_only_later() {
    let mut b = Bench::new();
    b.play(Some(track("A", None)));
    b.found();
    assert_eq!(b.words.len(), 0, "nothing to follow yet");
    b.play(song("A"));
    assert_eq!(b.words.len(), 1);
    b.play(song("A"));
    assert_eq!(b.words.len(), 1, "not with every poll");
}

#[test]
fn hiding_and_showing_the_bar_during_the_word_lookup_starts_it_again() {
    let mut b = Bench::new();
    playing(&mut b, "A");
    b.act(Action::ToggleVisible);
    assert!(b.words[0].1.is_cancelled());
    b.act(Action::ToggleVisible);
    assert_eq!(b.words.len(), 2);
}

#[test]
fn captions_of_the_video_are_neither_matched_nor_replaced() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.answer(|t| Ok(Some(Lyrics { from_youtube_cc: true, ..lyrics_for(t) })));
    assert_eq!((b.app.status, b.words.len(), b.syncs.len()), (LyricsStatus::Synced, 0, 0));
}

#[test]
fn lyrics_from_the_description_say_so_and_are_replaced_by_timed_ones() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.answer(|_| Ok(Some(Lyrics { plain_lines: vec!["甲".into()], from_description: true, ..Lyrics::default() })));
    assert_eq!((b.app.status, b.words.len()), (LyricsStatus::Plain, 1), "words bring the times that are missing");
    let label = |b: &Bench| b.app.menu().iter().any(|item| matches!(item, Item::Label(text) if text.contains(&b.app.t("statusDescription"))));
    assert!(label(&b));
    b.play(song("B"));
    b.answer(|_| Ok(Some(Lyrics { plain_lines: vec!["甲".into()], ..Lyrics::default() })));
    assert!(b.app.status == LyricsStatus::Plain && !label(&b));
}

#[test]
fn a_song_without_lyrics_is_looked_up_again_when_the_programs_arrive() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.answer(|_| Ok(None));
    b.act(Action::InstallEngine);
    b.handle(Event::EngineInstalled(Ok(true)));
    assert_eq!(b.app.status, LyricsStatus::Searching);
    // The lookup that is going on may have asked the video already
    let going_on = b.lookups.len();
    b.handle(Event::EngineInstalled(Ok(true)));
    assert_eq!(b.lookups.len(), going_on + 1);
    b.answer(|_| Ok(None));
    b.answer(|_| Ok(None));

    b.act(Action::Set(Change::AutoMvSync(false)));
    b.handle(Event::EngineInstalled(Ok(true)));
    assert_eq!(b.app.status, LyricsStatus::NotFound, "the video is not asked");
    b.act(Action::Set(Change::AutoMvSync(true)));
    assert_eq!(b.app.status, LyricsStatus::Searching, "now it is");
    b.answer(|_| Ok(None));
    b.act(Action::ToggleVisible);
    let before = b.lookups.len();
    b.handle(Event::EngineInstalled(Ok(true)));
    assert_eq!(b.lookups.len(), before, "nothing is looked up while the bar is hidden");
}

#[test]
fn words_are_looked_up_for_the_singer_that_was_found() {
    let mut b = Bench::new();
    let record = Track { raw_artist: "Release - Topic".into(), artist: "Release".into(), ..track("A", Some(200.0)) };
    b.play(Some(record));
    b.answer(|_| Ok(Some(Lyrics { plain_lines: vec!["甲".into()], reading: Some(Reading { artist: "陳粒".into(), title: "A".into() }), ..Lyrics::default() })));
    assert_eq!(b.app.words.as_ref().map(|(_, track)| track.artist.as_str()), Some("陳粒"));
}

#[test]
fn mv_sync_can_be_switched_off_and_is_repeated_when_its_programs_arrive() {
    let mut b = Bench::new();
    playing(&mut b, "A");
    let map = SyncMap { method: "youtube-cc".into(), ..SyncMap::default() };
    b.handle(Event::Sync { id: b.syncs[0].0, result: Ok(Some(map.clone())) });
    assert_eq!((b.app.sync_status(), b.app.sync_map()), (SyncStatus::Active, Some(&map)));
    b.act(Action::Set(Change::AutoMvSync(false)));
    assert_eq!((b.app.sync_status(), b.app.sync_map()), (SyncStatus::None, None));
    b.act(Action::Set(Change::AutoMvSync(true)));
    b.act(Action::InstallEngine);
    b.act(Action::InstallEngine);
    assert_eq!(b.seen.iter().filter(|e| matches!(e, Effect::Start(Job::EngineInstall { .. }))).count(), 1, "not twice at the same time");
    b.handle(Event::EngineInstalled(Ok(true)));
    assert_eq!(b.syncs.iter().map(|s| s.3).collect::<Vec<_>>(), [false, false, true], "what failed without the programs is not remembered");
    b.handle(Event::Sync { id: b.syncs[1].0, result: Ok(Some(map)) });
    assert_eq!(b.app.sync_status(), SyncStatus::Analyzing, "an old answer");
}

#[cfg(windows)]
#[test]
fn missing_programs_are_installed_by_themselves_three_times_at_most() {
    let dir = crate::user_file::tests::TempDir::new();
    let mut installs = 0;
    for _ in 0..5 {
        let mut b = Bench::with(Storage::new(dir.0.clone()));
        b.app.start();
        b.handle(Event::EngineReady(false));
        b.handle(Event::EngineInstalled(Err(EngineError { message: "offline".into(), is_unusable: true })));
        b.handle(Event::EngineReady(false)); // asked again by the settings window
        installs += b.seen.iter().filter(|e| matches!(e, Effect::Start(Job::EngineInstall { .. }))).count();
        assert!(!b.app.engine.is_installing);
    }
    assert_eq!(installs, 3);
}

#[test]
fn what_the_bar_says_does_not_change_with_every_retry() {
    let mut b = Bench::new();
    b.act(Action::SmartHide(false));
    b.play(song("A"));
    assert_eq!(b.app.status(), LyricsStatus::Searching);
    for _ in 0..3 {
        b.answer(|_| Err(Error::Unavailable));
        assert_eq!(b.app.status(), LyricsStatus::NotFound);
        b.now = b.app.next_deadline().filter(|_| b.app.lookup_failed()).unwrap().max(b.now + 200_000.0);
        b.app.tick(b.now);
        b.collect();
        assert_eq!((b.lookups.len(), b.app.status()), (1, LyricsStatus::NotFound), "it is looked up again");
    }
    b.act(Action::Refetch);
    assert_eq!(b.app.status(), LyricsStatus::Searching, "asked by the user");
}

#[cfg(windows)]
mod engine {
    use super::*;
    use crate::util::clock_ms;

    const MINUTE: f64 = 60_000.0;
    const DAY: f64 = 24.0 * 60.0 * MINUTE;

    /// Started with yt-dlp there, which was last compared with the newest one so many days ago.
    fn started(days_ago: f64) -> Bench {
        let mut b = Bench::new();
        b.app.settings.auto_check_updates = false;
        b.app.settings.engine_checked_at = clock_ms() - days_ago * DAY;
        b.app.start();
        b.handle(Event::EngineReady(true));
        b
    }
    /// The searches for a new one that begin within this time, with what they were told.
    fn within(b: &mut Bench, ms: f64) -> Vec<bool> {
        b.seen.clear();
        let end = b.now + ms;
        while let Some(at) = b.app.next_deadline().filter(|at| *at <= end) {
            b.now = at;
            b.app.tick(at);
            b.collect();
            assert!(b.app.next_deadline().is_none_or(|next| next > at), "the same deadline again: it would never sleep");
        }
        b.now = end;
        searches(b)
    }
    fn searches(b: &Bench) -> Vec<bool> {
        b.seen.iter().filter_map(|e| match e { Effect::Start(Job::EngineInstall { even_beside_others }) => Some(*even_beside_others), _ => None }).collect()
    }
    fn failed(is_unusable: bool) -> Event {
        Event::EngineInstalled(Err(EngineError { message: "offline".into(), is_unusable }))
    }
    fn trouble() -> Event {
        Event::EngineTrouble(Some("nothing".into()))
    }

    #[test]
    fn a_new_one_is_looked_for_every_week_and_nobody_notices() {
        let mut b = started(100.0);
        assert_eq!(within(&mut b, MINUTE), [false; 0], "the first song comes first");
        assert_eq!(within(&mut b, 2.0 * MINUTE), [false]);
        assert!(!b.app.engine.is_installing);
        assert_eq!(within(&mut b, 20.0 * DAY), [false; 0], "not a second time while the first is going on");
        b.play(song("A"));
        b.answer(|_| Ok(None));
        b.handle(Event::EngineInstalled(Ok(false)));
        assert!(b.lookups.is_empty() && b.app.settings.engine_checked_at > clock_ms() - MINUTE);
        assert_eq!(within(&mut b, 6.9 * DAY), [false; 0]);
        assert_eq!(within(&mut b, 0.2 * DAY), [false]);
        b.handle(Event::EngineInstalled(Ok(true)));
        assert_eq!(b.lookups.len(), 1, "the new one may find what the old one did not");

        let mut b = started(3.0);
        assert_eq!(within(&mut b, 3.9 * DAY), [false; 0], "it was looked for before the start");
        assert_eq!(within(&mut b, 0.2 * DAY), [false]);
        let mut b = started(-3.0);
        assert_eq!(within(&mut b, 3.0 * MINUTE), [false], "the clock was wrong");
    }

    #[test]
    fn lyrics_that_fit_the_video_stay_when_a_new_one_arrives() {
        let mut b = started(100.0);
        playing(&mut b, "A");
        let map = SyncMap { method: "youtube-cc".into(), ..SyncMap::default() };
        b.handle(Event::Sync { id: b.syncs[0].0, result: Ok(Some(map.clone())) });
        b.handle(Event::EngineInstalled(Ok(true)));
        assert_eq!((b.app.sync_map(), b.syncs.len()), (Some(&map), 1));
        b.handle(Event::EngineInstalled(Ok(false)));
        assert_eq!(b.app.sync_map(), Some(&map));
        b.handle(trouble());
        b.act(Action::InstallEngine);
        b.handle(Event::EngineInstalled(Ok(true)));
        assert_eq!((b.app.sync_map(), b.syncs.len()), (Some(&map), 1), "asked for by the user, but not for this song");
    }

    #[test]
    fn nobody_is_told_again_that_there_are_no_lyrics() {
        let mut b = started(100.0);
        b.play(song("A"));
        b.answer(|_| Ok(None));
        within(&mut b, MINUTE);
        assert!(!b.app.is_shown());
        b.handle(Event::EngineInstalled(Ok(true)));
        b.answer(|_| Ok(None));
        assert!(!b.app.is_shown() && b.app.status() == LyricsStatus::NotFound);
        b.act(Action::InstallEngine);
        b.handle(Event::EngineInstalled(Ok(true)));
        b.answer(|_| Ok(None));
        assert!(b.app.is_shown(), "whoever asked is told");
    }

    #[test]
    fn it_is_only_looked_for_while_it_is_needed() {
        let mut b = started(100.0);
        b.act(Action::Set(Change::AutoMvSync(false)));
        assert_eq!(within(&mut b, 20.0 * DAY), [false; 0]);
        b.handle(trouble());
        assert_eq!(within(&mut b, 20.0 * DAY), [false; 0]);
        b.act(Action::Set(Change::AutoMvSync(true)));
        assert_eq!(within(&mut b, 3.0 * MINUTE), [true]);
        b.handle(Event::EngineInstalled(Ok(true)));
        b.act(Action::Set(Change::AutoMvSync(false)));
        b.handle(failed(false));
        assert_eq!(within(&mut b, 20.0 * DAY), [false; 0]);
    }

    #[test]
    fn what_became_of_it_is_kept_and_written_down() {
        let dir = crate::user_file::tests::TempDir::new();
        let mut b = Bench::with(Storage::new(dir.0.clone()));
        b.app.start();
        b.handle(Event::EngineReady(true));
        b.handle(Event::EngineTrouble(Some("Sign in to confirm".into())));
        b.handle(failed(false));
        let log = std::fs::read_to_string(dir.0.join("app-error.log")).unwrap();
        assert!(log.contains("yt-dlp: Sign in to confirm") && log.contains("yt-dlp: offline"), "{log}");
        assert_eq!(Bench::with(Storage::new(dir.0.clone())).app.settings.engine_checked_at, 0.0);
        b.handle(Event::EngineInstalled(Ok(false)));
        assert!(Bench::with(Storage::new(dir.0.clone())).app.settings.engine_checked_at > clock_ms() - MINUTE);
    }

    #[test]
    fn it_is_looked_for_sooner_when_the_old_one_gets_nothing() {
        let mut b = started(2.0);
        b.handle(Event::EngineTrouble(None));
        assert_eq!(within(&mut b, DAY), [false; 0]);
        b.handle(trouble());
        assert!(b.app.engine.is_in_trouble);
        assert_eq!(within(&mut b, MINUTE), [false; 0]);
        b.handle(trouble()); // the next song: that does not put it off
        assert_eq!(within(&mut b, 1.5 * MINUTE), [true], "one of the user is not enough now");
        b.handle(Event::EngineInstalled(Ok(false)));
        assert!(b.app.engine.is_in_trouble && b.app.engine.message.is_empty());
        assert_eq!(within(&mut b, 0.9 * DAY), [false; 0], "it is the newest");
        assert_eq!(within(&mut b, 0.2 * DAY), [true], "a day later there may be one");
        b.handle(Event::EngineInstalled(Ok(true)));
        assert!(!b.app.engine.is_in_trouble);
        b.handle(trouble());
        b.handle(Event::EngineTrouble(None));
        assert_eq!(within(&mut b, 6.0 * DAY), [false; 0], "it works again");
    }

    #[test]
    fn a_search_that_fails_is_repeated_and_told_only_to_whoever_asked() {
        let mut b = started(100.0);
        within(&mut b, 3.0 * MINUTE);
        b.handle(failed(false));
        assert!(b.app.engine.message.is_empty() && b.app.engine.is_ready == Some(true));
        assert_eq!(within(&mut b, DAY / 4.0), [false], "GitHub may be back");
        b.handle(failed(true));
        assert_eq!((b.app.engine.is_ready, b.app.engine.message.as_str()), (Some(false), "offline"), "there is none that runs");
        assert_eq!(within(&mut b, 30.0 * DAY), [false; 0], "not again and again: something on this computer is against it");
        b.act(Action::InstallEngine);
        b.handle(failed(false));
        assert_eq!(b.app.engine.is_ready, Some(true), "GitHub is away, but there is one that runs");
        b.handle(failed(true));
        b.act(Action::InstallEngine);
        b.handle(Event::EngineInstalled(Ok(true)));
        assert!(b.app.engine.is_ready == Some(true) && b.app.engine.message.is_empty());
    }

    #[test]
    fn whoever_presses_the_button_hears_what_came_of_it() {
        let mut b = started(100.0);
        b.handle(trouble());
        within(&mut b, 3.0 * MINUTE);
        b.act(Action::InstallEngine);
        assert!(b.app.engine.is_installing);
        assert_eq!(searches(&b), [true], "it was looked for already");
        b.handle(Event::EngineInstalled(Ok(false)));
        assert!(!b.app.engine.is_installing && b.app.engine.message == b.app.t("engineIsLatest"));
        b.act(Action::InstallEngine);
        assert!(b.app.engine.message.is_empty());
        b.handle(failed(false));
        assert_eq!((b.app.engine.is_ready, b.app.engine.message.as_str()), (Some(true), "offline"));
        b.handle(Event::EngineTrouble(None));
        assert!(b.app.engine.message.is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn programs_of_homebrew_are_never_looked_for_or_replaced() {
    let mut b = Bench::new();
    b.app.settings.auto_check_updates = false;
    b.app.start();
    b.handle(Event::EngineReady(true));
    b.handle(Event::EngineTrouble(Some("nothing".into())));
    assert_eq!(b.app.next_deadline(), None);
}

#[cfg(target_os = "macos")]
#[test]
fn missing_programs_are_left_to_the_user_who_gets_the_command() {
    let mut b = Bench::new();
    b.app.start();
    b.handle(Event::EngineReady(false));
    assert!(!b.app.engine.is_installing && !b.seen.iter().any(|e| matches!(e, Effect::Start(Job::EngineInstall { .. }))));
    b.act(Action::CopyBrewCommand);
    assert!(b.seen.iter().any(|e| matches!(e, Effect::Copy(text) if text.starts_with("brew install"))));
}

#[test]
fn the_first_start_opens_the_settings_window_once_and_everything_is_kept() {
    let dir = crate::user_file::tests::TempDir::new();
    let start = || {
        let mut b = Bench::with(Storage::new(dir.0.clone()));
        b.app.start();
        b.collect();
        b
    };
    let opened = |b: &Bench| b.seen.iter().any(|e| matches!(e, Effect::OpenSettings { first_run: true }));
    let mut first = start();
    assert!(opened(&first) && first.app.settings.convert_traditional);
    first.play(song("A"));
    first.act(Action::AdjustOffset(1.5));
    first.act(Action::Set(Change::FontSize(32.0)));
    let mut second = start();
    second.play(song("A"));
    assert!(!opened(&second));
    assert_eq!((second.app.settings.font_size, second.app.manual_offset()), (32.0, 1.5));
}

fn entries(items: &[Item]) -> Vec<&Item> {
    items.iter().flat_map(|item| if let Item::Submenu { items, .. } = item { entries(items) } else { vec![item] }).collect()
}

fn shortcut(app: &App, wanted: Command) -> String {
    let menu = app.menu();
    let found = entries(&menu).into_iter().find_map(|item| match item {
        Item::Entry { shortcut, action, .. } if *action == wanted.action() => Some(shortcut.clone()),
        _ => None,
    });
    found.expect("in the menu")
}

#[test]
fn the_menu_shows_shortcuts_only_when_they_work() {
    let mut b = Bench::new();
    let label = |c: Command| c.default_keys().unwrap().label();
    for command in Command::ALL {
        assert_eq!(shortcut(&b.app, command), label(command));
    }
    b.app.shortcuts_ok[Command::Visible as usize] = false;
    assert_eq!((shortcut(&b.app, Command::PlayPause), shortcut(&b.app, Command::Visible)), (label(Command::PlayPause), String::new()));
    // The settings window names each one that does not
    assert!(matches!(&b.app.taken_shortcuts()[..], [text] if text.contains(&label(Command::Visible))));
    b.app.shortcuts_ok[Command::Next as usize] = false;
    assert_eq!(shortcut(&b.app, Command::Next), "");
    assert!(matches!(&b.app.taken_shortcuts()[..], [_, text] if text.contains(&label(Command::Next)) && text.contains("下一首")));
    // One the user does not want cannot be taken
    b.act(Action::Set(Change::Shortcut(Command::Next, None)));
    assert_eq!((b.app.taken_shortcuts().len(), shortcut(&b.app, Command::Next)), (1, String::new()));
    // The warning was about the old keys
    let keys = crate::shortcuts::tests::others(0);
    b.act(Action::Set(Change::Shortcut(Command::Visible, Some(keys))));
    assert_eq!((b.app.taken_shortcuts().len(), shortcut(&b.app, Command::Visible)), (0, keys.label()));
}

#[test]
fn another_shortcut_is_kept_and_shown() {
    let dir = crate::user_file::tests::TempDir::new();
    let keys = crate::shortcuts::tests::others(1);
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.act(Action::Set(Change::Shortcut(Command::Previous, Some(keys))));
    b.act(Action::Set(Change::Shortcut(Command::PlayPause, None)));
    b.act(Action::Set(Change::Shortcut(Command::Next, Some(keys)))); // has an owner
    let after = Bench::with(Storage::new(dir.0.clone()));
    for app in [&b.app, &after.app] {
        assert_eq!((shortcut(app, Command::Previous), shortcut(app, Command::PlayPause)), (keys.label(), String::new()));
        assert_eq!(shortcut(app, Command::Next), Command::Next.default_keys().unwrap().label());
    }
}

#[test]
fn a_button_is_pressed_in_the_player_and_only_a_failure_is_told() {
    let mut b = Bench::new();
    b.play(song("A"));
    for (button, failed) in [(Button::PlayPause, "playPauseFailed"), (Button::Previous, "skipFailed"), (Button::Next, "skipFailed")] {
        b.seen.clear();
        b.act(Action::Press(button));
        assert!(matches!(&b.seen[..], [Effect::Start(Job::Press(which))] if *which == button));
        b.handle(Event::Pressed(button, true));
        assert_eq!(b.seen.len(), 1);
        b.handle(Event::Pressed(button, false));
        assert!(matches!(&b.seen[1..], [Effect::Notice(text)] if *text == b.app.t(failed)));
    }
}

#[test]
fn every_entry_of_the_menu_does_what_it_says_and_shows_the_new_state() {
    let mut b = Bench::new();
    b.play(song("A"));
    b.app.settings.custom_bounds = Some((1.0, 2.0));
    let all: Vec<Item> = entries(&b.app.menu()).into_iter().cloned().collect();
    let mut changed = 0;
    for item in all {
        let Item::Entry { text, mark, action, .. } = item else { continue };
        if mark == Mark::None || matches!(action, Action::AutoLaunch(_)) {
            continue;
        }
        let is_language = matches!(action, Action::Set(Change::Language(_)));
        b.act(action.clone());
        // The same entry again: a radio one is on now, a checked one has turned round
        let now = entries(&b.app.menu()).into_iter().find_map(|i| match i {
            Item::Entry { text: t, mark, action: a, .. } if *t == text || (is_language && *a == action) => Some(mark.clone()),
            _ => None,
        });
        let expected = match mark {
            Mark::Check(on) => Mark::Check(!on),
            _ => Mark::Radio(true),
        };
        assert_eq!(now, Some(expected), "{text}");
        changed += 1;
        if is_language {
            b.act(Action::Set(Change::Language("auto")));
        }
    }
    assert!(changed > 40, "{changed}");
}

#[test]
fn the_labels_say_what_is_going_on() {
    let mut b = Bench::new();
    let labels = |b: &Bench| b.app.menu().iter().filter_map(|i| if let Item::Label(text) = i { Some(text.clone()) } else { None }).collect::<Vec<_>>();
    assert_eq!(labels(&b), [b.app.t("waitingTrack"), b.app.t("supportedSources")]);
    b.play(song(&"很長的歌名".repeat(10)));
    assert_eq!(labels(&b)[0].chars().count(), 2 + 34);
    assert!(labels(&b)[1].ends_with(&b.app.t("statusSearching")));
    b.found();
    assert!(labels(&b)[1].ends_with(&(b.app.t("statusSynced") + &b.app.t("mvSyncAnalyzing"))));
    b.act(Action::ToggleVisible);
    b.play(song("B"));
    assert!(labels(&b)[1].ends_with(&b.app.t("statusHiddenPaused")));
}

fn new_version() -> UpdateInfo {
    let installer = Installer { name: "Setup.exe".into(), url: "https://github.com/x".into(), size: 1, hash: String::new() };
    UpdateInfo { has_update: true, latest_version: "9.0.0".into(), release_url: "https://github.com/".into(), installer: Some(installer) }
}

impl Bench {
    fn checked(&mut self, by: AskedBy) {
        self.handle(Event::UpdateCheck { by, result: Ok(new_version()) });
    }
    fn questions(&self) -> Vec<u64> {
        self.seen.iter().filter_map(|e| if let Effect::AskUpdate { id, .. } = e { Some(*id) } else { None }).collect()
    }
    fn count(&self, wanted: impl Fn(&Effect) -> bool) -> usize {
        self.seen.iter().filter(|e| wanted(e)).count()
    }
}

#[test]
fn there_is_one_update_question_at_most_and_none_while_downloading() {
    let mut b = Bench::new();
    (0..8).for_each(|_| b.checked(AskedBy::Timer));
    assert_eq!(b.questions().len(), 1, "eight automatic checks, nobody answered");
    b.checked(AskedBy::Menu);
    assert_eq!((b.questions().len(), b.count(|e| matches!(e, Effect::CloseUpdateQuestion))), (2, 1));
    b.handle(Event::UpdateAnswer { id: b.questions()[0], choice: 2 });
    assert_eq!(b.app.settings.dismissed_update_version, "", "being replaced is not \"Later\"");
    b.handle(Event::UpdateAnswer { id: b.questions()[1], choice: 0 });
    assert_eq!(b.app.update_progress(), Some(&UpdateProgress::Downloading(0)));
    let opened = |b: &Bench| b.count(|e| matches!(e, Effect::OpenSettings { .. }));
    assert_eq!(opened(&b), 1);
    b.checked(AskedBy::Timer);
    assert_eq!((b.questions().len(), opened(&b)), (2, 1));
    b.checked(AskedBy::Menu);
    assert_eq!((b.questions().len(), opened(&b)), (2, 2), "asked by hand: shows how far it is");
    b.act(Action::InstallUpdate);
    assert_eq!(b.count(|e| matches!(e, Effect::Start(Job::Download(_)))), 1);
}

#[test]
fn later_asks_again_after_three_days() {
    let mut b = Bench::new();
    b.checked(AskedBy::Timer);
    b.handle(Event::UpdateAnswer { id: b.questions()[0], choice: 2 });
    b.app.settings.dismissed_update_at -= 2.9 * 24.0 * 3600e3;
    b.checked(AskedBy::Timer);
    assert_eq!(b.questions().len(), 1);
    b.app.settings.dismissed_update_at -= 0.2 * 24.0 * 3600e3;
    b.checked(AskedBy::Timer);
    assert_eq!(b.questions().len(), 2);
    // Answered while the clock was years ahead
    b.handle(Event::UpdateAnswer { id: b.questions()[1], choice: 2 });
    b.app.settings.dismissed_update_at += 1e11;
    b.checked(AskedBy::Timer);
    assert_eq!(b.questions().len(), 3);
}

#[test]
fn closes_for_the_installer_only_when_that_has_really_started() {
    let mut b = Bench::new();
    b.app.settings.auto_check_updates = false;
    b.app.start();
    b.checked(AskedBy::Timer);
    let quits = |b: &Bench| b.count(|e| matches!(e, Effect::Quit));
    b.act(Action::InstallUpdate);
    b.handle(Event::Downloaded(Ok("setup.exe".into())));
    b.handle(Event::InstallerStarted(Err("taken away by a virus scanner".into())));
    b.wait(5000.0);
    assert_eq!(quits(&b), 0);
    assert!(matches!(b.app.update_progress(), Some(UpdateProgress::Failed(_))), "the settings window can show it");
    b.act(Action::InstallUpdate); // can be tried again
    assert_eq!(b.app.update_progress(), Some(&UpdateProgress::Downloading(0)));
    b.handle(Event::Downloaded(Ok("setup.exe".into())));
    assert_eq!(b.count(|e| matches!(e, Effect::RunInstaller(_))), 2);
    b.handle(Event::InstallerStarted(Ok(())));
    b.wait(1000.0);
    assert_eq!(quits(&b), 1);
}

#[test]
fn a_download_that_failed_says_why_until_it_is_tried_again() {
    let mut b = Bench::new();
    b.checked(AskedBy::Timer);
    b.act(Action::InstallUpdate);
    b.handle(Event::Downloading(99));
    b.handle(Event::Downloaded(Err(Error::Failed("disk full".into()))));
    // The song goes on meanwhile
    playing(&mut b, "A");
    playing(&mut b, "B");
    b.checked(AskedBy::Timer);
    b.wait(60_000.0);
    assert!(matches!(b.app.update_progress(), Some(UpdateProgress::Failed(why)) if why.contains("disk full")), "{:?}", b.app.update_progress());
    b.act(Action::InstallUpdate);
    assert_eq!(b.app.update_progress(), Some(&UpdateProgress::Downloading(0)));
    assert_eq!(b.count(|e| matches!(e, Effect::Start(Job::Download(_)))), 2);
}

#[test]
fn looks_for_updates_by_itself_unless_switched_off() {
    let mut b = Bench::new();
    b.app.start();
    let checks = |b: &Bench| b.count(|e| matches!(e, Effect::Start(Job::UpdateCheck { .. })));
    b.wait(7000.0);
    assert_eq!(checks(&b), 1);
    b.wait(13.0 * 3600e3);
    assert_eq!(checks(&b), 3);
    b.act(Action::Set(Change::AutoUpdates(false)));
    b.wait(100.0 * 3600e3);
    assert_eq!(checks(&b), 3);
}

#[test]
fn the_check_button_tells_the_result_for_a_moment() {
    let mut b = Bench::new();
    b.act(Action::CheckUpdates(AskedBy::SettingsWindow));
    assert_eq!(b.app.check_feedback(), Some(CheckFeedback::Checking));
    b.handle(Event::UpdateCheck { by: AskedBy::SettingsWindow, result: Err(Error::Failed("offline".into())) });
    assert_eq!(b.app.check_feedback(), Some(CheckFeedback::Failed));
    b.wait(3100.0);
    assert_eq!(b.app.check_feedback(), None);
    assert_eq!(b.count(|e| matches!(e, Effect::Message { .. })), 0);
}

#[test]
fn only_a_dragged_bar_remembers_its_place() {
    let mut b = Bench::new();
    b.app.moved(5.0, 6.0);
    b.app.resized(Some(700.0), 5.0, 6.0);
    assert_eq!((b.app.settings.position, b.app.settings.custom_width), (Position::Bottom, None), "locked");
    b.act(Action::ToggleDrag);
    b.app.resized(Some(700.0), 5.0, 6.0);
    assert_eq!((b.app.settings.custom_width, b.app.settings.custom_bounds), (Some(700.0), None), "still centred");
    b.app.moved(5.0, 6.0);
    b.app.resized(Some(800.0), 1.0, 6.0);
    assert_eq!((b.app.settings.position, b.app.settings.custom_bounds), (Position::Custom, Some((1.0, 6.0))));
    b.app.resized(None, 9.0, 9.0);
    assert_eq!((b.app.settings.custom_width, b.app.settings.custom_bounds), (None, Some((1.0, 6.0))), "the automatic width keeps the place");
    b.act(Action::Set(Change::Style(VisualStyle::FullWidthBar)));
    assert!(!b.app.can_resize());
}

#[test]
fn lyrics_searched_by_hand_stay_until_the_next_song() {
    let mut b = Bench::new();
    playing(&mut b, "A");
    let syncs = b.syncs.len();
    b.search("M");
    b.found();
    b.play(song("A"));
    assert_eq!((b.lines()[0].text.as_str(), b.running()), ("M", 0), "the next poll of the same video changes nothing");
    assert_eq!(b.syncs.len(), syncs, "chosen by the user, so not matched to the video");
    b.play(song("B"));
    b.found();
    assert_eq!(b.lines()[0].text, "B");
}
