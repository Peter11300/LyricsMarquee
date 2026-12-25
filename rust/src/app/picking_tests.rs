//! Choosing other lyrics, and that they are there again the next time.

use super::order_tests::*;
use super::*;
use crate::lrc_file::Problem;
use crate::types::{Line, Word};
use crate::user_file::tests::TempDir;
use serde_json::json;

/// Says which recording lyrics were chosen for.
pub fn mark_of(track: &Track) -> String {
    format!("{} / {:?}", track.raw_title, track.duration)
}

fn record(name: &str, singer: &str) -> Value {
    json!({ "trackName": name, "artistName": singer, "duration": 200.0, "instrumental": false, "syncedLyrics": format!("[00:01.00]{name}\n[00:05.00]{singer}") })
}

/// Opens the window, looks for a version of the song it is about, or of "P" when there is none, and uses it. Returns
/// what is to be done after that.
pub fn choose(app: &mut App, now: f64) -> Vec<Effect> {
    app.act(Action::OpenSearch, now);
    let wanted = app.picking_for().map_or_else(|| record("P", ""), |song| record(&song.title, &mark_of(song)));
    let mut effects = app.take_effects();
    assert!(app.search_versions("歌", "", now));
    let id = app.take_effects().into_iter().find_map(|effect| if let Effect::Start(Job::Versions { id, .. }) = effect { Some(id) } else { None }).expect("a search");
    app.handle(Event::Versions { id, result: Ok(vec![record("other", "x"), wanted.clone()]) }, now);
    let row = app.versions().iter().position(|version| **version == wanted).expect("it was found") + 1;
    app.use_version(row, now);
    effects.extend(app.take_effects());
    effects
}

fn search(b: &mut Bench, result: Result<Vec<Value>, Error>) {
    assert!(b.app.search_versions("歌", "歌手", b.now));
    let id = b.app.take_effects().into_iter().find_map(|effect| if let Effect::Start(Job::Versions { id, .. }) = effect { Some(id) } else { None }).unwrap();
    b.handle(Event::Versions { id, result });
}
fn import(b: &mut Bench, result: Result<Value, Problem>) {
    b.app.import_lyrics("a.lrc".into());
    let id = b.app.take_effects().into_iter().find_map(|effect| if let Effect::Start(Job::Import { id, .. }) = effect { Some(id) } else { None }).unwrap();
    b.handle(Event::Imported { id, result });
}
fn use_version(b: &mut Bench, row: usize) {
    b.app.use_version(row, b.now);
    b.collect();
    settle(b);
}
/// The player tells that it is at this second now.
fn plays_at(b: &Bench, track: Track, sec: f64) -> Track {
    Track { elapsed_time: Some(sec), captured_at: b.now, ..track }
}
fn goes_to(b: &mut Bench, track: Track, sec: f64) {
    let track = plays_at(b, track, sec);
    b.play(Some(track));
    settle(b);
}
/// It begins to play now. Until then a while has passed.
fn starts(b: &mut Bench, track: Track) {
    b.now += 10_000.0;
    goes_to(b, track, 0.0);
}
/// The same recording 120 seconds longer.
fn long() -> Track {
    Track { duration: Some(320.0), ..mv() }
}
fn other_song() -> Track {
    video("歌手 - Z", "Z", Some(150.0))
}
/// Looks for a version called `name`, uses it and closes the window.
fn choose_named(b: &mut Bench, name: &str) {
    b.act(Action::OpenSearch);
    search(b, Ok(vec![record("A", name)]));
    let row = b.app.picking_rows().iter().position(|row| row.text.contains(name)).unwrap();
    use_version(b, row);
    b.app.close_picking();
}
fn keys(b: &Bench) -> Vec<&str> {
    b.app.picks.keys().map(|key| key.rsplit("::").next().unwrap()).collect()
}
/// All lookups are through.
fn settle(b: &mut Bench) {
    while !b.lookups.is_empty() {
        b.found();
    }
}
fn singer(b: &Bench) -> &str {
    b.app.lyrics().map_or("nothing", |l| l.artist_name.as_str())
}
fn used(b: &Bench) -> Vec<usize> {
    b.app.picking_rows().iter().enumerate().filter(|(_, row)| row.is_used).map(|(i, _)| i).collect()
}
fn says(b: &Bench, key: &str) -> bool {
    b.app.picking_message().1 == b.app.t(key)
}

#[test]
fn what_the_user_chose_is_shown_at_once_and_every_time_this_recording_plays() {
    let dir = TempDir::new();
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.play(Some(mv()));
    b.found();
    b.choose();
    b.found();
    assert_eq!((singer(&b), b.app.lyrics().unwrap().is_picked), (mark_of(&mv()).as_str(), true));
    assert!(says(&b, "pickUsed") && used(&b).len() == 1 && used(&b) != [0]);
    assert!(b.app.manual.is_none(), "it follows the song that is playing");
    // Like lyrics that were found: matched to the video, and with words
    assert_eq!(b.syncs.iter().filter(|s| !s.1.is_cancelled()).count(), 1);
    b.answer_words();
    b.syncs.retain(|s| !s.1.is_cancelled());
    b.answer_sync();
    assert!(b.app.sync_status() == SyncStatus::Active);

    // Another recording of the song, and another song
    for other in [live(), video("歌手 - A (Official MV)", "A", Some(230.0)), video("歌手 - B", "B", Some(200.0))] {
        b.play(Some(other));
        b.found();
        assert!(!b.app.lyrics().unwrap().is_picked);
    }
    b.play(Some(video("(2) 歌手 - A (Official MV) - YouTube", "A", Some(201.0))));
    b.found();
    assert_eq!(singer(&b), mark_of(&mv()));

    // The program was started again
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.play(Some(mv()));
    b.found();
    assert_eq!(singer(&b), mark_of(&mv()));
    b.act(Action::ClearManual);
    b.found();
    assert!(!b.app.lyrics().unwrap().is_picked, "back to automatic");
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.play(Some(mv()));
    b.found();
    assert!(!b.app.lyrics().unwrap().is_picked, "for good");
}

#[test]
fn nothing_takes_the_place_of_what_the_user_chose() {
    let dir = TempDir::new();
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.play(Some(mv()));
    b.choose();
    settle(&mut b);
    let notices = b.notices;
    b.act(Action::Refetch);
    assert_eq!((b.lookups.len(), b.picked.len(), b.notices), (1, 1, notices + 1), "and the user hears why nothing changes");
    b.found();
    b.act(Action::Set(Change::Traditional(false)));
    b.found();
    b.act(Action::Set(Change::AutoMvSync(false)));
    b.act(Action::Set(Change::AutoMvSync(true)));
    b.act(Action::ToggleVisible);
    b.act(Action::ToggleVisible);
    b.found();
    b.wait(300_000.0);
    assert_eq!(singer(&b), mark_of(&mv()));
    b.act(Action::OpenSearch);
    b.act(Action::AdjustOffset(-1.5));
    search(&mut b, Ok(vec![record("A", "w")]));
    use_version(&mut b, 2);
    assert_eq!((b.app.manual_offset(), b.app.picking_message().1.contains("(-1.5s)") || b.app.picking_message().1.contains("（-1.5s）")), (-1.5, true));

    // Text without times: words found under the name of the song may belong to another one, and nothing would show it
    b.app.act(Action::OpenSearch, b.now);
    b.words.clear();
    search(&mut b, Ok(vec![json!({ "trackName": "A", "artistName": "x", "plainLyrics": "a\nb" })]));
    let row = b.app.picking_rows().iter().position(|row| row.text == "A — x").unwrap();
    use_version(&mut b, row);
    assert_eq!((b.app.status(), b.words.len()), (LyricsStatus::Plain, 0));
}

#[test]
fn a_song_that_was_skipped_is_shown_once_lyrics_are_chosen_for_it() {
    let mut b = Bench::new();
    let long = || video("Some Podcast", "Some Podcast", Some(3600.0));
    b.play(Some(long()));
    assert_eq!(b.app.skipped, Some(Skipped::NonMusic));
    b.act(Action::ToggleVisible);
    b.choose();
    b.found();
    assert!(b.app.is_shown() && b.app.lyrics().is_some(), "the bar comes back for it");
    b.play(Some(mv()));
    b.play(Some(long()));
    settle(&mut b);
    assert!(b.app.is_shown() && singer(&b) == mark_of(&long()));
    b.act(Action::ClearManual);
    assert_eq!(b.app.skipped, Some(Skipped::NonMusic));
}

#[test]
fn lyrics_are_chosen_for_the_song_the_window_was_about() {
    let b_song = || video("歌手 - B", "B", Some(200.0));
    let dir = TempDir::new();
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.play(Some(mv()));
    b.found();
    b.act(Action::OpenSearch);
    // Nothing done yet: the window goes on with the next song
    b.play(Some(b_song()));
    b.found();
    assert!(b.app.picking_song().contains('B'));
    b.play(Some(mv()));
    b.found();
    search(&mut b, Ok(vec![record("A", "chosen")]));
    b.play(Some(b_song()));
    b.found();
    assert!(b.app.picking_song().contains('A') && b.app.picking_rows().len() == 2, "the user is in the middle of it");
    use_version(&mut b, 1);
    assert_eq!((b.app.lyrics().unwrap().track_name.as_str(), b.app.picking_message().1.as_str()), ("B", b.app.tr("pickLater", &[("title", "A")]).as_str()));
    // Done with it: the next song may come, but not before that could be read
    b.poll();
    assert!(b.app.picking_song().contains('A'));
    b.play(Some(video("歌手 - C", "C", Some(200.0))));
    assert!(b.app.picking_song().contains('C') && b.app.picking_rows().len() == 1);
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!(singer(&b), "chosen");

    // The user types something: no other song in the meantime
    b.app.follow_song(false);
    b.app.handle(Event::Track(Some(b_song())), b.now);
    b.app.follow_song(false);
    assert!(b.app.picking_song().contains('A'));
    b.act(Action::OpenSearch);
    assert!(b.app.picking_song().contains('B'), "asked for again");
    // A question that is open, such as for the file
    assert!(!b.app.hold_song(true));
    b.play(Some(mv()));
    assert!(b.app.picking_song().contains('B'));
    b.app.hold_song(false);
    b.poll();
    assert!(b.app.picking_song().contains('A'));
}

#[test]
fn the_length_may_come_after_the_choice() {
    let mut b = Bench::new();
    b.play(Some(without_length(mv())));
    b.choose();
    settle(&mut b);
    b.play(Some(mv()));
    settle(&mut b);
    assert!(b.app.lyrics().unwrap().is_picked);
    assert_eq!(b.app.picks.keys().filter(|key| key.ends_with("::200.0s")).count(), 1);
    // Another recording with the same name, chosen for nothing
    starts(&mut b, long());
    assert!(!b.app.lyrics().unwrap().is_picked);
    // Its length comes a moment later, and first that of the song before
    b.play(Some(video("歌手 - B", "B", Some(100.0))));
    b.play(Some(Track { duration: Some(100.0), ..mv() }));
    settle(&mut b);
    assert!(!b.app.lyrics().unwrap().is_picked);
    b.play(Some(mv()));
    b.found();
    assert!(b.app.lyrics().unwrap().is_picked);
    // Left out now and then
    b.play(Some(without_length(mv())));
    b.poll();
    assert!(b.app.lyrics().unwrap().is_picked && b.lookups.is_empty());

    // The window was open when the wrong length came
    let mut b = Bench::new();
    b.play(Some(Track { duration: Some(100.0), ..mv() }));
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![record("A", "chosen")]));
    b.play(Some(mv()));
    use_version(&mut b, 1);
    b.lookups.clear();
    assert_eq!((singer(&b), b.app.picks.keys().next().unwrap().ends_with("::200.0s")), ("chosen", true));
}

#[test]
fn a_file_is_used_at_once_and_stays_in_the_list() {
    let dir = TempDir::new();
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    b.play(Some(mv()));
    b.act(Action::OpenSearch);
    let file = || json!({ "fileName": "我的.lrc", "trackName": "", "artistName": "", "duration": null, "syncedLyrics": "[00:01.00]檔案\n[00:05.00]x" });
    import(&mut b, Ok(file()));
    b.lookups.retain(|l| !l.1.is_cancelled());
    b.found();
    assert_eq!(b.app.lyrics().unwrap().synced_lines[0].text, "檔案");
    assert!(says(&b, "pickUsed"));
    let rows = b.app.picking_rows();
    assert_eq!((rows[1].text.as_str(), rows[1].is_used, rows[0].is_used), ("我的.lrc", true, false));
    assert!(rows[1].details.starts_with(&b.app.t("versionFile")));
    // Looked for others, and back to the file
    search(&mut b, Ok(vec![record("A", "x"), record("A", "y")]));
    use_version(&mut b, 3);
    assert_eq!((singer(&b), used(&b)), ("y", vec![3]));
    search(&mut b, Ok(vec![record("A", "z")]));
    let texts: Vec<String> = b.app.picking_rows().into_iter().map(|row| row.text).collect();
    assert_eq!(texts[1..], ["A — y", "我的.lrc", "A — z"], "what is used now, what was used, what was found");
    use_version(&mut b, 2);
    assert_eq!((b.app.lyrics().unwrap().synced_lines[0].text.as_str(), used(&b).len()), ("檔案", 1));
    use_version(&mut b, 0);
    assert_eq!((used(&b), b.app.lyrics().unwrap().is_picked), (vec![0], false));
    assert!(says(&b, "pickAutomatic") && b.app.picking_rows().iter().any(|row| row.text == "我的.lrc"));

    for (problem, key) in [(Problem::Unreadable, "importUnreadable"), (Problem::TooLarge, "importTooLarge"), (Problem::NoLyrics, "importNoLyrics")] {
        import(&mut b, Err(problem));
        assert!(says(&b, key) && b.app.picking_message().2);
        assert_eq!(used(&b), [0], "nothing else has changed");
    }
    // Another one was asked for meanwhile
    b.app.import_lyrics("first.lrc".into());
    let first = b.app.take_effects().into_iter().find_map(|effect| if let Effect::Start(Job::Import { id, .. }) = effect { Some(id) } else { None }).unwrap();
    b.app.import_lyrics("second.lrc".into());
    b.handle(Event::Imported { id: first, result: Ok(file()) });
    assert_eq!(used(&b), [0]);
    // Closed before the file was read
    b.app.import_lyrics("a.lrc".into());
    b.app.close_picking();
    for id in 0..200 {
        b.handle(Event::Imported { id, result: Ok(file()) });
    }
    assert!(b.app.picks.is_empty());
}

#[test]
fn the_window_says_how_the_search_ended() {
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.act(Action::OpenSearch);
    assert_eq!((b.app.picking_rows().len(), used(&b)), (1, vec![0]));
    assert!(!b.app.search_versions(" ", "x", b.now) && says(&b, "searchNeedTitle") && !b.app.is_searching_versions());
    assert!(b.app.search_versions("A", "", b.now) && says(&b, "searchSearching") && b.app.is_searching_versions());
    let job = b.app.take_effects().into_iter().find_map(|effect| if let Effect::Start(Job::Versions { id, cancel, track }) = effect { Some((id, cancel, track)) } else { None }).unwrap();
    assert_eq!((job.2.duration, job.2.is_manual), (Some(200.0), true), "the version of this length goes first");
    // Asked again before the answer came: the old one must not count, neither before nor after the new one
    assert!(b.app.search_versions("B", "", b.now) && job.1.is_cancelled());
    b.handle(Event::Versions { id: job.0, result: Ok(vec![]) });
    assert!(b.app.is_searching_versions() && says(&b, "searchSearching"));
    search(&mut b, Ok(vec![record("A", "new")]));
    b.handle(Event::Versions { id: job.0, result: Ok(vec![]) });
    assert_eq!((b.app.picking_message().1.clone(), b.app.picking_rows().len()), (b.app.tr("searchFound", &[("n", "1")]), 2));
    let number = b.app.picking_message().0;
    search(&mut b, Ok(vec![record("A", "new")]));
    assert_ne!(b.app.picking_message().0, number, "said again");
    search(&mut b, Ok(vec![]));
    assert!(says(&b, "searchNotFound") && b.app.picking_message().2 && b.app.picking_rows().len() == 1);
    search(&mut b, Err(Error::Unavailable));
    assert!(says(&b, "searchError") && !b.app.is_searching_versions());
    b.app.use_version(7, b.now);
    assert!(b.app.picks.is_empty(), "there is no such entry");
    // The window is closed while it looks
    b.app.search_versions("A", "", b.now);
    let cancel = b.app.take_effects().into_iter().find_map(|effect| if let Effect::Start(Job::Versions { cancel, .. }) = effect { Some(cancel) } else { None }).unwrap();
    b.app.close_picking();
    assert!(cancel.is_cancelled());
    b.act(Action::OpenSearch);
    assert!(!b.app.is_searching_versions() && b.app.picking_message().1.is_empty());
}

#[test]
fn a_version_is_described_by_what_tells_it_from_others() {
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![
        json!({ "trackName": "晴天", "artistName": "周杰倫", "albumName": "葉惠美", "duration": 269.4, "syncedLyrics": "[00:01.00]x" }),
        json!({ "trackName": "晴天", "artistName": "", "albumName": null, "duration": null, "plainLyrics": "x" }),
        json!({ "trackName": "晴天", "artistName": "周杰倫", "duration": 61, "instrumental": true, "plainLyrics": "" }),
    ]));
    let t = |key: &str| b.app.t(key);
    let rows: Vec<(String, String)> = b.app.picking_rows().into_iter().skip(1).map(|row| (row.text, row.details)).collect();
    assert_eq!(rows, [
        ("晴天 — 周杰倫".to_string(), format!("4:29 · {} · 葉惠美", t("versionTimed"))),
        ("晴天".into(), t("versionPlain")),
        ("晴天 — 周杰倫".into(), format!("1:01 · {}", t("statusInstrumental"))),
    ]);
}

#[test]
fn without_a_song_lyrics_are_only_shown_until_the_next_one() {
    let mut b = Bench::new();
    b.choose();
    b.found();
    assert!(b.app.manual.is_some() && b.app.picks.is_empty() && says(&b, "pickPreview") && b.app.is_shown());
    assert!(used(&b) != [0] && b.app.picking_song() == b.app.t("pickForNone"));
    b.act(Action::Set(Change::Traditional(false)));
    b.found();
    assert_eq!(b.app.lyrics().unwrap().track_name, "P", "made again");
    // A song starts: now there is something to remember them for
    b.play(Some(mv()));
    b.found();
    assert_eq!(b.app.lyrics().unwrap().track_name, "A");
    assert!(b.app.picking_song().contains('A'));

    // The player is one the user does not want to hear about
    let mut b = Bench::new();
    b.play(Some(mv()));
    b.act(Action::ToggleSource("Chrome".into()));
    b.choose();
    b.found();
    b.poll();
    assert!(b.app.manual.is_some() && b.app.picks.is_empty() && b.app.is_shown());
    use_version(&mut b, 0);
    assert!(b.app.manual.is_none() && !b.app.is_shown());
}

#[test]
fn the_menu_shows_that_lyrics_were_chosen_and_the_way_back() {
    let mut b = Bench::new();
    let has_entry = |b: &Bench| format!("{:?}", b.app.menu()).contains("ClearManual");
    let is_marked = |b: &Bench| format!("{:?}", b.app.menu()[1]).contains(&b.app.t("statusPicked"));
    b.play(Some(mv()));
    b.found();
    assert!(!has_entry(&b) && !is_marked(&b));
    b.choose();
    b.found();
    assert!(has_entry(&b) && is_marked(&b));
    b.play(Some(video("歌手 - B", "B", Some(200.0))));
    b.found();
    assert!(!has_entry(&b) && !is_marked(&b));
    b.play(Some(mv()));
    b.found();
    b.act(Action::ClearManual);
    b.found();
    assert!(!has_entry(&b) && used(&b) == [0], "also in the window");
    // Nothing that was chosen is to be seen
    b.choose();
    settle(&mut b);
    assert!(has_entry(&b));
    b.act(Action::ToggleSource("Chrome".into()));
    assert!(!has_entry(&b) && !is_marked(&b));
    b.act(Action::ToggleSource("Chrome".into()));
    settle(&mut b);
    assert!(has_entry(&b));
    b.play(None);
    assert!(!has_entry(&b));
}

#[test]
fn the_fields_begin_with_the_song_and_leave_alone_what_was_typed() {
    let names = |title: &str| [title.to_string(), "歌手".to_string()];
    let mut b = Bench::new();
    let mut fields = Fields::default();
    b.play(Some(mv()));
    b.act(Action::OpenSearch);
    assert_eq!(fields.refill(&b.app, &Default::default()), Some(names("A")));
    assert_eq!(fields.refill(&b.app, &names("A")), None);
    // The lyrics that were found know the names better
    b.answer(|track| Ok(Some(Lyrics { reading: Some(crate::types::Reading { artist: "歌手".into(), title: "甲".into() }), ..lyrics_for(track) })));
    assert_eq!(fields.refill(&b.app, &names("A")), Some(names("甲")));
    assert!(fields.are_untouched(&names("甲")) && !fields.are_untouched(&names("甲 live")));
    fields.touch();
    assert!(!fields.are_untouched(&names("甲")), "Bopomofo that is no letter yet");
    // Asked for a file, and thought better of it: the player is looked at meanwhile
    assert_eq!(fields.refill(&b.app, &names("甲 live")), None);
    let was_begun = b.app.hold_song(true);
    assert_eq!(fields.refill(&b.app, &names("甲 live")), None);
    b.app.hold_song(was_begun);
    assert_eq!(fields.refill(&b.app, &names("甲 live")), None);
    assert!(!fields.are_untouched(&names("甲 live")));
    // Typed, looked for, chosen: it stays, for one more try
    assert_eq!(fields.refill(&b.app, &names("甲 live")), None);
    search(&mut b, Ok(vec![record("A", "x")]));
    assert_eq!(fields.refill(&b.app, &names("甲 live")), None);
    use_version(&mut b, 1);
    for _ in 0..3 {
        assert_eq!(fields.refill(&b.app, &names("甲 live")), None);
        assert!(fields.are_untouched(&names("甲 live")), "but the next song may take its place");
    }
    b.play(Some(video("歌手 - B", "B", Some(200.0))));
    assert_eq!(fields.refill(&b.app, &names("甲 live")), Some(names("B")));
    // Looked for with the names as they were: they stay, though the lyrics come only now and know better
    let mut b = Bench::new();
    let mut fields = Fields::default();
    b.play(Some(mv()));
    b.act(Action::OpenSearch);
    fields.refill(&b.app, &Default::default());
    search(&mut b, Ok(vec![record("A", "x")]));
    b.answer(|track| Ok(Some(Lyrics { reading: Some(crate::types::Reading { artist: "歌手".into(), title: "甲".into() }), ..lyrics_for(track) })));
    assert_eq!((b.app.shown_track().unwrap().title.as_str(), fields.refill(&b.app, &names("A"))), ("甲", None));
    // Nothing is playing
    let mut b = Bench::new();
    b.act(Action::OpenSearch);
    assert_eq!(Fields::default().refill(&b.app, &Default::default()), None);
}

/// What was chosen under one length must neither get lost nor be used for another version, however the lengths come.
#[test]
fn a_missing_or_wrong_length_loses_no_choice() {
    // Wrong first: an advertisement, or that of the song before
    let mut b = Bench::new();
    starts(&mut b, Track { duration: Some(30.0), ..mv() });
    choose_named(&mut b, "chosen");
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((singer(&b), keys(&b)), ("chosen", vec!["200.0s"]));

    // Missing as long as it played. The next time missing, then wrong, then right
    let mut b = Bench::new();
    starts(&mut b, without_length(mv()));
    choose_named(&mut b, "chosen");
    starts(&mut b, other_song());
    starts(&mut b, without_length(mv()));
    assert_eq!(singer(&b), "chosen");
    b.play(Some(Track { duration: Some(150.0), ..mv() }));
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((singer(&b), keys(&b)), ("chosen", vec!["200.0s"]));

    // An older choice does not take the place of a newer one
    let mut b = Bench::new();
    starts(&mut b, without_length(mv()));
    choose_named(&mut b, "old");
    starts(&mut b, other_song());
    starts(&mut b, mv());
    choose_named(&mut b, "new");
    starts(&mut b, other_song());
    starts(&mut b, without_length(mv()));
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((singer(&b), keys(&b)), ("new", vec!["200.0s"]));

    // Nor that of another version
    let mut b = Bench::new();
    starts(&mut b, long());
    choose_named(&mut b, "live");
    starts(&mut b, other_song());
    starts(&mut b, without_length(mv()));
    assert!(!b.app.lyrics().unwrap().is_picked, "this may be the other version");
    choose_named(&mut b, "studio");
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((singer(&b), keys(&b)), ("studio", vec!["320.0s", "200.0s"]));
    starts(&mut b, long());
    assert_eq!(singer(&b), "live");
    // One right after the other, and the length comes later
    starts(&mut b, without_length(mv()));
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((singer(&b), keys(&b)), ("studio", vec!["320.0s", "200.0s"]));

    // Back to automatic while the length is left out: only what is shown
    b.play(Some(without_length(mv())));
    b.act(Action::ClearManual);
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((b.app.lyrics().unwrap().is_picked, keys(&b)), (false, vec!["320.0s"]));
    // Chosen in such a moment
    b.act(Action::OpenSearch);
    b.play(Some(without_length(mv())));
    search(&mut b, Ok(vec![record("A", "at once")]));
    use_version(&mut b, 1);
    assert_eq!((singer(&b), keys(&b)), ("at once", vec!["320.0s", "200.0s"]));
    assert_eq!(b.app.current.as_ref().unwrap().duration, None, "what the player tells stays what it is");
    b.app.close_picking();
    b.act(Action::ClearManual);
    settle(&mut b);
    b.act(Action::OpenSearch);
    choose_named(&mut b, "studio");
    b.act(Action::Refetch);
    settle(&mut b);
    assert_eq!(singer(&b), "studio");
    b.play(Some(mv()));
    settle(&mut b);
    assert_eq!((singer(&b), keys(&b)), ("studio", vec!["320.0s", "200.0s"]));
    b.play(Some(without_length(mv())));
    b.act(Action::Refetch);
    settle(&mut b);
    assert_eq!(singer(&b), "studio");
}

#[test]
fn a_live_stream_whose_length_grows_keeps_what_was_chosen() {
    let mut b = Bench::new();
    let at = |length: f64| Track { duration: Some(length), ..mv() };
    starts(&mut b, at(300.0));
    choose_named(&mut b, "chosen");
    let mut saved = b.app.picks.clone();
    let mut changes = 0;
    for second in 1..=60 {
        b.play(Some(at(300.0 + second as f64)));
        settle(&mut b);
        assert_eq!(singer(&b), "chosen", "after {second} s");
        changes += (b.app.picks != saved) as usize;
        saved.clone_from(&b.app.picks);
    }
    assert!(changes <= 2, "written {changes} times");
}

#[test]
fn the_next_version_with_the_same_name_is_not_the_one_the_user_chooses_for() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![record("A", "chosen")]));
    b.wait(100_000.0);
    starts(&mut b, without_length(long()));
    b.play(Some(long()));
    settle(&mut b);
    assert!(b.app.picking_song().ends_with("3:20"), "{}", b.app.picking_song());
    use_version(&mut b, 1);
    assert_eq!((keys(&b), b.app.lyrics().unwrap().is_picked), (vec!["200.0s"], false));
    // Nothing begun: it goes on with the version that is playing, also when the window is asked for again
    starts(&mut b, mv());
    b.app.close_picking();
    b.act(Action::OpenSearch);
    starts(&mut b, without_length(long()));
    assert!(b.app.picking_song().ends_with("3:20"), "it may be the same one once more");
    b.play(Some(long()));
    assert!(b.app.picking_song().ends_with("5:20"));
    search(&mut b, Ok(vec![]));
    starts(&mut b, mv());
    assert!(b.app.picking_song().ends_with("5:20"));
    b.act(Action::OpenSearch);
    assert!(b.app.picking_song().ends_with("3:20"));
}

#[test]
fn what_was_imported_before_the_song_started_can_be_chosen_for_it() {
    let mut b = Bench::new();
    b.act(Action::OpenSearch);
    import(&mut b, Ok(json!({ "fileName": "我的.lrc", "trackName": "", "artistName": "歌手", "duration": null, "syncedLyrics": "[00:01.00]檔案\n[00:05.00]x" })));
    settle(&mut b);
    assert!(says(&b, "pickPreview"));
    starts(&mut b, mv());
    let rows = b.app.picking_rows();
    assert_eq!((rows[1].text.as_str(), rows[0].is_used), ("我的.lrc", true));
    assert!(b.app.picking_song().contains('A') && b.app.picking_message().1.is_empty());
    use_version(&mut b, 1);
    assert_eq!(keys(&b), ["200.0s"]);
    // The file names only the singer: the song keeps its title
    let shown = b.app.shown_track().unwrap();
    assert_eq!((shown.title.as_str(), shown.artist.as_str()), ("A", "歌手"));
}

#[test]
fn a_second_click_at_the_same_place_hits_the_same_entry() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    b.act(Action::OpenSearch);
    import(&mut b, Ok(json!({ "fileName": "我的.lrc", "syncedLyrics": "[00:01.00]檔案\n[00:05.00]x" })));
    search(&mut b, Ok(vec![record("A", "y")]));
    use_version(&mut b, 2);
    search(&mut b, Ok(vec![record("A", "z")]));
    let texts = |b: &Bench| b.app.picking_rows().into_iter().map(|row| row.text).collect::<Vec<_>>();
    let before = texts(&b);
    for row in [2, 2, 3, 3, 1, 0, 2] {
        use_version(&mut b, row);
        assert_eq!((texts(&b), used(&b)), (before.clone(), vec![row]));
    }
}

#[test]
fn there_is_a_way_back_to_what_was_chosen_some_time_ago() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    choose_named(&mut b, "old");
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![record("A", "x"), record("A", "y")]));
    use_version(&mut b, 2);
    assert_eq!(singer(&b), "x");
    use_version(&mut b, 1);
    assert_eq!((singer(&b), b.app.picking_rows().len()), ("old", 4));
}

#[test]
fn a_choice_that_cannot_be_seen_now_changes_nothing_on_the_screen() {
    let begin = || {
        let dir = TempDir::new();
        let mut b = Bench::with(Storage::new(dir.0.clone()));
        starts(&mut b, mv());
        b.act(Action::OpenSearch);
        search(&mut b, Ok(vec![record("A", "chosen")]));
        (dir, b)
    };
    let later = |b: &Bench| b.app.picking_message().1 == b.app.tr("pickLater", &[("title", "A")]);
    // The user has just said that this player does not count
    let (_dir, mut b) = begin();
    b.act(Action::ToggleSource("Chrome".into()));
    use_version(&mut b, 1);
    assert!(later(&b) && !b.app.is_shown());
    // The bar was hidden, and another song is playing
    let (_dir, mut b) = begin();
    b.act(Action::ToggleVisible);
    starts(&mut b, other_song());
    use_version(&mut b, 1);
    assert!(later(&b) && !b.app.settings.is_visible);
}

#[cfg(windows)] // only there a file can be locked for others
#[test]
fn nobody_is_told_that_a_choice_is_remembered_when_it_is_not() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new();
    let path = dir.0.join(PICKED_LYRICS);
    std::fs::write(&path, "{}").unwrap();
    let locked = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    let mut b = Bench::with(Storage::new(dir.0.clone()));
    drop(locked);
    starts(&mut b, mv());
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![record("A", "chosen")]));
    use_version(&mut b, 1);
    assert_eq!((singer(&b), says(&b, "pickNotSaved")), ("chosen", true));
    use_version(&mut b, 1);
    assert!(says(&b, "pickNotSaved"), "a second click changes nothing about that");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "{}", "and what is in the file stays");
}

#[test]
fn words_colour_what_was_chosen_and_change_none_of_it() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    b.act(Action::OpenSearch);
    import(&mut b, Ok(json!({ "fileName": "a.lrc", "syncedLyrics": "[00:01.00]第一句測試歌詞\n[00:05.00]第二句改正過的字\n[00:09.00]第三句測試 / my own translation\n[00:13.00]It's me" })));
    settle(&mut b);
    let line = |time: f64, text: &str| Line { time, end: Some(time + 1.0), text: text.into(), words: Some(vec![Word { time, end: time + 1.0, text: text.into() }]) };
    let answer = |b: &mut Bench, lines: Vec<Line>| {
        let (id, ..) = b.words.pop().unwrap();
        b.handle(Event::Words { id, result: Ok(Some(WordLyrics { lines, credit: None, source: "amll".into() })) });
    };
    let before = b.app.lyrics().unwrap().clone();
    answer(&mut b, vec![line(1.3, "第一句測試歌詞"), line(5.3, "第二句測試歌詞"), line(9.3, "第三句測試"), line(13.3, "It’s me")]);
    let shown = b.app.lyrics().unwrap();
    let texts: Vec<&str> = shown.synced_lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["第一句測試歌詞", "第二句改正過的字", "第三句測試 / my own translation", "It’s me"]);
    assert_eq!(shown.synced_lines.iter().map(|l| l.words.is_some()).collect::<Vec<_>>(), [true, false, false, true]);
    // Also for the analysis of the video, which is remembered by these times
    assert!(shown.synced_lines.iter().zip(&before.synced_lines).all(|(a, b)| a.time == b.time));
    assert!(shown.is_picked && shown.has_word_timing);

    // Words of other lines change nothing. A source that wants to be named is
    for (first, count) in [("別的歌", 4), ("第一句測試歌詞", 5)] {
        b.act(Action::Refetch);
        settle(&mut b);
        let (id, ..) = b.words.pop().unwrap();
        let credit = crate::types::Credit { text: "Lyrics from Unison".into(), url: String::new(), submitter_url: String::new() };
        b.handle(Event::Words { id, result: Ok(Some(WordLyrics { lines: vec![line(1.0, first), Line { time: 20.0, text: credit.text.clone(), ..Line::default() }], credit: Some(credit), source: "unison".into() })) });
        assert_eq!((b.app.lyrics().unwrap().synced_lines.len(), b.app.lyrics().unwrap().has_word_timing), (count, count == 5));
    }
}

/// The last choice for each recording is what counts, whatever else happens.
#[test]
fn random_orders_against_a_model_of_what_the_user_wants() {
    use std::collections::HashMap;
    let tracks = [mv(), long(), live(), video("歌手 - B", "B", Some(200.0)), other_song()];
    let key = |t: &Track| (t.raw_title.clone(), t.duration.unwrap() as i64);
    let mut next = crate::testing::random(7);
    let mut checked = 0;
    for round in 0..2000 {
        let dir = (round % 50 == 0).then(TempDir::new);
        let mut b = dir.as_ref().map_or_else(Bench::new, |d| Bench::with(Storage::new(d.0.clone())));
        let mut wanted: HashMap<(String, i64), String> = HashMap::new();
        let mut log = vec![];
        for step in 0..14 {
            let what = next(16.99) as usize;
            log.push(what);
            b.now += 3000.0 + next(20_000.0);
            let play = |b: &mut Bench, track: &Track, is_late: bool| {
                let track = plays_at(b, track.clone(), 0.0);
                if is_late {
                    b.play(Some(without_length(track.clone())));
                }
                b.play(Some(track));
            };
            match what {
                0..=4 => play(&mut b, &tracks[what], next(1.0) < 0.3),
                5 | 6 => {
                    b.act(Action::OpenSearch);
                    let name = format!("{round}/{step}");
                    search(&mut b, Ok(vec![record("A", "x"), record("A", &name)]));
                    if what == 6 {
                        b.now += 3000.0;
                        play(&mut b, &tracks[next(4.99) as usize], next(1.0) < 0.3);
                    }
                    let song = b.app.picking_for().cloned();
                    let row = b.app.picking_rows().iter().position(|row| row.text.contains(&name)).unwrap();
                    b.app.use_version(row, b.now);
                    b.collect();
                    wanted.extend(song.map(|song| (key(&song), name)));
                }
                7 => {
                    if let Some(now) = b.app.current.as_ref().filter(|_| b.app.manual.is_none()) {
                        wanted.remove(&key(now));
                    }
                    b.act(Action::ClearManual);
                }
                8 => {
                    if let Some(song) = b.app.picking_for() {
                        wanted.remove(&key(song));
                    }
                    b.app.use_version(0, b.now);
                    b.collect();
                }
                9 => b.act(Action::Refetch),
                10 => b.act(Action::ToggleVisible),
                11 => b.app.close_picking(),
                12 => b.act(Action::Set(Change::Traditional(!b.app.settings.convert_traditional))),
                _ => {
                    let Some(track) = b.playing.clone() else { continue };
                    match what {
                        // Somewhere else in the song, pause / go on, the length left out for a moment
                        13 => b.play(Some(plays_at(&b, track, next(190.0)))),
                        14 => {
                            let position = crate::timeline::player_position(&track, b.now).unwrap();
                            b.play(Some(Track { is_playing: !track.is_playing, ..plays_at(&b, track, position) }));
                        }
                        15 => {
                            b.play(Some(without_length(track.clone())));
                            b.play(Some(track));
                        }
                        _ => b.poll(),
                    }
                }
            }
            if next(1.0) < 0.6 {
                settle(&mut b);
            }
            if b.lookups.is_empty() && b.app.manual.is_none() && b.app.settings.is_visible {
                if let (Some(now), Some(lyrics)) = (&b.app.current, b.app.lyrics()) {
                    let expected = wanted.get(&key(now));
                    checked += 1;
                    assert_eq!((lyrics.is_picked, lyrics.is_picked.then_some(&lyrics.artist_name)), (expected.is_some(), expected), "{log:?} round {round}");
                }
            }
        }
        if let Some(dir) = dir {
            let again = App::new(Storage::new(dir.0.clone()), "zh-TW", 0.0);
            assert_eq!(again.picks.len(), wanted.len(), "after a restart: {log:?}");
        }
    }
    assert!(checked > 5000, "{checked}");
}

/// Some players never tell the length. Going back, playing it again or a pause with an old position is no other song.
#[test]
fn a_song_without_a_length_can_be_chosen_for_at_any_time() {
    let song = || without_length(mv());
    let changes: [fn(&mut Bench, Track); 3] = [
        |b, track| goes_to(b, track, 30.0),
        |b, track| goes_to(b, track, 0.0),
        |b, track| {
            let old = Track { is_playing: false, elapsed_time: Some(0.0), captured_at: b.now - 60_000.0, ..track };
            b.play(Some(old));
        },
    ];
    for change in changes {
        let dir = TempDir::new();
        let mut b = Bench::with(Storage::new(dir.0.clone()));
        starts(&mut b, song());
        b.act(Action::OpenSearch);
        b.now += 60_000.0;
        change(&mut b, song());
        search(&mut b, Ok(vec![record("A", "chosen")]));
        use_version(&mut b, 1);
        assert_eq!((singer(&b), says(&b, "pickUsed"), used(&b)), ("chosen", true, vec![1]));
        change(&mut b, song());
        settle(&mut b);
        assert_eq!(singer(&b), "chosen");
    }
}

#[test]
fn a_choice_without_a_length_goes_only_with_the_length_of_the_same_play() {
    let begin = || {
        let mut b = Bench::new();
        starts(&mut b, without_length(mv()));
        choose_named(&mut b, "chosen");
        b.now += 200_000.0;
        b
    };
    let mut b = begin();
    starts(&mut b, long());
    assert_eq!((b.app.lyrics().unwrap().is_picked, keys(&b)), (false, vec!["0.0s"]), "another version, which begins anew");
    // The next video, whose title comes last
    let mut b = begin();
    goes_to(&mut b, Track { duration: Some(150.0), ..mv() }, 0.0);
    goes_to(&mut b, other_song(), 0.1);
    starts(&mut b, without_length(mv()));
    assert_eq!((singer(&b), keys(&b)), ("chosen", vec!["0.0s"]));
    // A later choice for a known length counts instead of it, also "automatic"
    starts(&mut b, other_song());
    starts(&mut b, mv());
    choose_named(&mut b, "new");
    b.act(Action::ClearManual);
    starts(&mut b, other_song());
    starts(&mut b, without_length(mv()));
    assert!(!b.app.lyrics().unwrap().is_picked);
    goes_to(&mut b, mv(), 0.3);
    assert!(!b.app.lyrics().unwrap().is_picked && b.app.picks.is_empty());
}

#[test]
fn the_next_version_is_not_shown_what_was_chosen_for_the_last_one() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    choose_named(&mut b, "studio");
    b.now += 200_000.0;
    starts(&mut b, without_length(long()));
    assert!(!b.app.lyrics().unwrap().is_picked);
    b.act(Action::ClearManual);
    assert_eq!(keys(&b), ["200.0s"]);
}

#[test]
fn a_live_stream_keeps_what_was_chosen_when_it_is_looked_up_again() {
    for action in [Action::Refetch, Action::Set(Change::Traditional(false))] {
        let mut b = Bench::new();
        let grown = |length: f64| Track { duration: Some(length), ..mv() };
        goes_to(&mut b, grown(300.0), 290.0);
        choose_named(&mut b, "chosen");
        for second in 1..=30 {
            b.now += 1000.0;
            goes_to(&mut b, grown(300.0 + second as f64), 290.0 + second as f64);
        }
        b.act(action);
        settle(&mut b);
        assert_eq!(singer(&b), "chosen");
    }
}

#[test]
fn going_back_in_the_next_song_leaves_the_window_as_it_is() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![record("A", "x"), record("A", "y")]));
    starts(&mut b, other_song());
    use_version(&mut b, 1);
    b.now += 60_000.0;
    goes_to(&mut b, other_song(), 60.0);
    goes_to(&mut b, other_song(), 20.0);
    assert_eq!((b.app.picking_rows().len(), b.app.picking_message().1.is_empty()), (3, false));
}

#[test]
fn automatic_also_ends_a_preview() {
    let mut b = Bench::new();
    starts(&mut b, mv());
    b.act(Action::ToggleSource("Chrome".into()));
    b.act(Action::OpenSearch);
    search(&mut b, Ok(vec![record("P", "preview")]));
    use_version(&mut b, 1);
    b.act(Action::ToggleSource("Chrome".into())); // the player counts again
    b.poll();
    settle(&mut b);
    assert!(b.app.manual.is_some());
    use_version(&mut b, 0);
    assert!(b.app.manual.is_none() && b.app.lyrics().unwrap().track_name == "A");
}
