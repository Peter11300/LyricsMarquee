//! Choosing other lyrics, and that they are there again the next time.

use super::order_tests::*;
use super::*;
use crate::lrc_file::Problem;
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
    let mut b = Bench::new();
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
    let mut b = Bench::new();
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
    b.play(Some(Track { duration: Some(320.0), ..mv() }));
    b.found();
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
    let mut b = Bench::new();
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
    // Asked again before the answer came: the old one must not count
    search(&mut b, Ok(vec![record("A", "new")]));
    b.handle(Event::Versions { id: job.0, result: Ok(vec![]) });
    assert!(job.1.is_cancelled());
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
    b.app.close_picking();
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
    // Nothing is playing
    let mut b = Bench::new();
    b.act(Action::OpenSearch);
    assert_eq!(Fields::default().refill(&b.app, &Default::default()), None);
}
