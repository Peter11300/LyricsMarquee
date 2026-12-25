//! Another version of the lyrics, or a file of the user, for the song that is playing: what the search window shows and
//! does. What is chosen is remembered for that recording (`picks`).

use super::{identity, App, Effect, Job, Running};
use crate::lrc_file::Problem;
use crate::picks::{self, has_lyrics};
use crate::storage::PICKED_LYRICS;
use crate::track_parser::parse_track_metadata;
use crate::types::{Error, Track};
use crate::user_file::Object;
use serde_json::Value;
use std::path::PathBuf;

/// What the search window is about, as long as it is open.
#[derive(Default)]
pub(super) struct Picking {
    /// The recording the lyrics are chosen for. `None`: nothing is playing, so they are only shown.
    song: Option<Track>,
    /// Imported, or chosen before something else was: in front of what was found, or there would be no way back to them.
    own: Vec<Value>,
    found: Vec<Value>,
    search: Option<Running>,
    /// The number of the file that is read.
    import: Option<u64>,
    /// The user is choosing for this song: the next one must not take its place.
    is_begun: bool,
    /// What was playing when the user chose. The window stays as it is until the next song, or nobody could read what
    /// became of it.
    done_during: Option<Track>,
}

/// One entry of the list. The first is always "automatic".
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub text: String,
    pub details: String,
    pub is_used: bool,
}

fn text_of<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap_or("")
}

fn clock(sec: f64) -> String {
    let sec = sec.round() as u64;
    format!("{}:{:02}", sec / 60, sec % 60)
}

fn title_and_singer(title: &str, artist: &str) -> String {
    [title, artist].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ")
}

impl App {
    // ---- What the window shows ----

    /// Another number whenever something of it has changed.
    pub fn picking_revision(&self) -> u64 {
        self.picking_revision
    }
    pub fn is_searching_versions(&self) -> bool {
        self.picking.as_ref().is_some_and(|p| p.search.is_some())
    }
    /// What happened last, and whether it went wrong; with another number whenever it is to be said again.
    pub fn picking_message(&self) -> &(u64, String, bool) {
        &self.picking_message
    }
    /// Which song the lyrics are chosen for.
    pub fn picking_song(&self) -> String {
        match self.picking.as_ref().and_then(|p| p.song.as_ref()) {
            Some(song) => {
                let [title, artist] = self.picking_names();
                let length = song.duration.filter(|d| *d > 0.0).map_or(String::new(), |d| format!(" · {}", clock(d)));
                self.tr("pickFor", &[("song", &(title_and_singer(&title, &artist) + &length))])
            }
            None => self.t("pickForNone"),
        }
    }

    /// Title and singer to begin with.
    fn picking_names(&self) -> [String; 2] {
        let song = self.picking.as_ref().and_then(|p| p.song.as_ref());
        let is_shown = song.is_none_or(|song| self.manual.is_none() && self.current.as_ref().is_some_and(|now| picks::is_same_recording(song, now)));
        // The lyrics that were found may have corrected the names. An ignored player is no song to choose for
        let shown = if is_shown { self.shown_track().filter(|_| song.is_some() || self.manual.is_some()) } else { song.cloned() };
        shown.map_or_else(Default::default, |track| [track.title, track.artist])
    }

    pub(super) fn versions(&self) -> Vec<&Value> {
        let Some(p) = &self.picking else { return vec![] };
        let used = self.used_version().filter(|used| !p.own.contains(used) && !p.found.contains(used));
        used.into_iter().chain(&p.own).chain(p.found.iter().filter(|found| !p.own.contains(found))).collect()
    }

    /// What was chosen for the song the window is about.
    fn used_version(&self) -> Option<&Value> {
        match self.picking.as_ref()?.song.as_ref() {
            Some(song) => self.picks.get(&picks::find(&self.picks, song)?),
            None => self.preview.as_ref().filter(|_| self.manual.is_some()),
        }
    }

    pub fn picking_rows(&self) -> Vec<Row> {
        let used = self.used_version();
        let row = |record: &&Value| {
            let is_file = !text_of(record, "fileName").is_empty();
            let kind = if !text_of(record, "syncedLyrics").is_empty() {
                "versionTimed"
            } else if !text_of(record, "plainLyrics").is_empty() {
                "versionPlain"
            } else {
                "statusInstrumental"
            };
            let details = [
                if is_file { self.t("versionFile") } else { String::new() },
                record["duration"].as_f64().filter(|d| *d > 0.0).map_or(String::new(), clock),
                self.t(kind),
                text_of(record, "albumName").into(),
            ];
            Row {
                text: if is_file { text_of(record, "fileName").into() } else { title_and_singer(text_of(record, "trackName"), text_of(record, "artistName")) },
                details: details.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
                is_used: used == Some(*record),
            }
        };
        let automatic = Row { text: self.t("versionAuto"), details: self.t("versionAutoHint"), is_used: used.is_none() };
        std::iter::once(automatic).chain(self.versions().iter().map(row)).collect()
    }

    #[cfg(test)]
    pub(super) fn picking_for(&self) -> Option<&Track> {
        self.picking.as_ref()?.song.as_ref()
    }

    // ---- What the window does ----

    /// The recording that is playing, unless the user does not want to hear about its player.
    fn song_to_pick_for(&self) -> Option<Track> {
        self.current.clone().filter(|track| !self.is_source_ignored(&track.source))
    }

    fn pick_for(&mut self, song: Option<Track>) {
        self.close_picking();
        self.picking = Some(Picking { song, ..Picking::default() });
        self.picking_serial += 1;
        self.say_nothing();
    }

    /// The user asks for the window: it may be open, for a song that is over by now.
    pub(super) fn open_search(&mut self) {
        let song = self.song_to_pick_for();
        let is_other = match self.picking.as_ref().map(|p| p.song.as_ref()) {
            None => true,
            Some(before) => song.as_ref().is_some_and(|song| before.is_none_or(|before| !picks::is_same_song(before, song))),
        };
        if is_other {
            self.pick_for(song);
        }
        self.effects.push(Effect::OpenSearch);
    }

    /// While the window is open: the next song takes the place of the last one, as long as the user has not begun.
    pub fn follow_song(&mut self, is_untouched: bool) {
        let (Some(p), Some(song)) = (&mut self.picking, self.current.as_ref()) else { return };
        if let Some(before) = p.song.as_mut().filter(|before| picks::is_same_song(before, song)) {
            // The length often comes later, or first that of the song before. The window shows only the names, so it is
            // about what is playing under this name.
            if song.duration.is_some() && before.duration != song.duration {
                before.clone_from(song);
                self.picking_revision += 1;
            }
            return;
        }
        let Some(song) = self.song_to_pick_for() else { return };
        let is_busy = self.picking.as_ref().is_some_and(|p| p.is_begun || p.done_during.as_ref().is_some_and(|then| picks::is_same_song(then, &song)));
        if is_untouched && !is_busy {
            self.pick_for(Some(song));
        } else if let Some(p) = self.picking.as_mut().filter(|p| p.song.is_none()) {
            // Looked up while nothing was playing: now there is a song to remember it for
            p.song = Some(song);
            self.picking_revision += 1;
        }
    }

    /// While a question is open that belongs to this song. Returns how it was before.
    pub fn hold_song(&mut self, on: bool) -> bool {
        self.picking.as_mut().is_some_and(|p| std::mem::replace(&mut p.is_begun, on))
    }

    pub fn close_picking(&mut self) {
        if let Some(run) = self.picking.take().and_then(|p| p.search) {
            run.cancel.cancel();
        }
        self.picking_revision += 1;
    }

    fn say_nothing(&mut self) {
        self.picking_revision += 1;
        self.picking_message = (self.picking_revision, String::new(), false);
    }
    fn say(&mut self, text: String, is_error: bool) {
        self.picking_revision += 1;
        self.picking_message = (self.picking_revision, text, is_error);
    }

    /// False when no title was given.
    pub fn search_versions(&mut self, title: &str, artist: &str, now: f64) -> bool {
        self.now = now;
        let parsed = parse_track_metadata(title, artist, true);
        if parsed.title.is_empty() {
            self.say(self.t("searchNeedTitle"), true);
            return false;
        }
        let run = self.new_run(true);
        let (id, cancel) = (run.id, run.cancel.clone());
        let p = self.picking.get_or_insert_with(Picking::default);
        p.is_begun = true;
        p.found.clear();
        if let Some(before) = p.search.replace(run) {
            before.cancel.cancel();
        }
        let track = Track {
            is_manual: true,
            raw_title: title.into(),
            raw_artist: artist.into(),
            title: parsed.title,
            artist: parsed.artist,
            alternates: parsed.alternates,
            duration: p.song.as_ref().and_then(|song| song.duration), // the version of this length goes first
            ..Track::default()
        };
        self.say(self.t("searchSearching"), false);
        self.begin(Job::Versions { id, cancel, track });
        true
    }

    pub(super) fn on_versions(&mut self, id: u64, result: Result<Vec<Value>, Error>) {
        let Some(p) = self.picking.as_mut().filter(|p| p.search.as_ref().is_some_and(|run| run.id == id)) else { return };
        p.search = None;
        match result {
            Ok(found) if found.is_empty() => self.say(self.t("searchNotFound"), true),
            Ok(found) => {
                let count = found.len().to_string();
                p.found = found;
                self.say(self.tr("searchFound", &[("n", &count)]), false);
            }
            Err(_) => self.say(self.t("searchError"), true),
        }
    }

    pub fn import_lyrics(&mut self, file: PathBuf) {
        let id = self.new_run(true).id;
        let Some(p) = &mut self.picking else { return };
        p.is_begun = true;
        p.import = Some(id);
        self.begin(Job::Import { id, file });
    }

    pub(super) fn on_imported(&mut self, id: u64, result: Result<Value, Problem>) {
        let Some(p) = self.picking.as_mut().filter(|p| p.import == Some(id)) else { return };
        p.import = None;
        match result {
            Ok(record) => {
                p.own.retain(|own| *own != record);
                p.own.insert(0, record.clone());
                self.pick(Some(record));
            }
            Err(problem) => {
                let key = match problem {
                    Problem::Unreadable => "importUnreadable",
                    Problem::TooLarge => "importTooLarge",
                    Problem::NoLyrics => "importNoLyrics",
                };
                self.say(self.t(key), true);
            }
        }
    }

    /// The user chose this entry of `picking_rows`.
    pub fn use_version(&mut self, row: usize, now: f64) {
        self.now = now;
        let record = row.checked_sub(1).map(|i| self.versions().get(i).map(|record| (*record).clone()));
        match record {
            None => self.pick(None),
            Some(Some(record)) => self.pick(Some(record)),
            Some(None) => {} // the list is another one by now
        }
    }

    /// `None` = automatic.
    fn pick(&mut self, record: Option<Value>) {
        let before = self.used_version().cloned();
        let is_same = before == record && self.settings.is_visible;
        let Some(p) = &mut self.picking else { return };
        p.is_begun = false;
        p.done_during.clone_from(&self.current);
        p.own.extend(before.filter(|before| !p.own.contains(before) && !p.found.contains(before)));
        let song = p.song.clone();
        let is_playing = song.as_ref().is_some_and(|song| self.current.as_ref().is_some_and(|now| picks::is_same_recording(song, now)));
        let message = match (&song, &record) {
            (_, None) => self.t("pickAutomatic"),
            (None, Some(_)) => self.t("pickPreview"),
            // The user may have moved the lyrics that were wrong, and would find every version wrong by as much
            (Some(_), Some(_)) if is_playing && self.manual_offset() != 0.0 => self.tr("pickUsedShifted", &[("offset", &format!("{:+.1}s", self.manual_offset()))]),
            (Some(_), Some(_)) if is_playing => self.t("pickUsed"),
            (Some(song), Some(_)) => self.tr("pickLater", &[("title", &song.title)]),
        };
        if record.is_some() && !self.settings.is_visible {
            self.settings.is_visible = true;
            self.save_settings();
        }
        match (song, record) {
            _ if is_same => {}
            (Some(song), record) => {
                let picks = match record {
                    Some(record) => picks::with(&self.picks, &song, record),
                    None => picks::without(&self.picks, &song),
                };
                self.set_picks(picks);
                if is_playing {
                    self.look_again();
                }
            }
            (None, Some(record)) => self.show_preview(record),
            (None, None) => self.look_again(),
        }
        self.say(message, false);
    }

    pub(super) fn set_picks(&mut self, picks: Object) {
        self.picks = picks;
        self.storage.save(PICKED_LYRICS, self.picks.clone());
        self.picking_revision += 1;
    }

    /// Nothing is playing that these lyrics could follow or be remembered for.
    fn show_preview(&mut self, record: Value) {
        debug_assert!(has_lyrics(&record));
        let name = |key: &str| text_of(&record, key).to_string();
        let title = if name("trackName").is_empty() { name("fileName") } else { name("trackName") };
        let manual = Track {
            is_manual: true,
            raw_title: title.clone(),
            raw_artist: name("artistName"),
            title,
            artist: name("artistName"),
            elapsed_time: Some(0.0),
            is_playing: true,
            playback_rate: 1.0,
            source: self.t("manualSource"),
            captured_at: self.now,
            ..Track::default()
        };
        self.lookup_retries = 0;
        self.manual_locked_key = identity(self.current.as_ref());
        self.current_key = format!("manual::{}::{}", manual.artist, manual.title);
        self.manual = Some(manual.clone());
        self.preview = Some(record);
        self.load_lyrics(&manual, true);
    }

    /// Back to what is found by itself, for the song that is playing.
    pub(super) fn clear_manual(&mut self) {
        if let (None, Some(track)) = (&self.manual, &self.current) {
            let picks = picks::without(&self.picks, track);
            self.set_picks(picks);
        }
        self.picking_revision += 1;
        self.look_again();
    }

    fn look_again(&mut self) {
        self.manual = None;
        self.preview = None;
        self.current_key.clear();
        self.on_track(self.current.clone());
    }
}

/// The two fields of the window. They are filled in with the names of the song, as long as the user leaves them alone.
#[derive(Default)]
pub struct Fields {
    filled: [String; 2],
    /// The user typed something that cannot be seen in the fields yet.
    is_touched: bool,
    serial: u64,
    was_begun: bool,
    /// The user has chosen: what was typed stays until the next song.
    is_done: bool,
}

impl Fields {
    pub fn touch(&mut self) {
        self.is_touched = true;
    }

    pub fn are_untouched(&self, texts: &[String; 2]) -> bool {
        !self.is_touched && self.filled == *texts
    }

    /// What to write into them now, if anything.
    pub fn refill(&mut self, app: &App, texts: &[String; 2]) -> Option<[String; 2]> {
        if self.serial != app.picking_serial {
            *self = Self { serial: app.picking_serial, filled: texts.clone(), ..Self::default() };
        }
        let is_begun = app.picking.as_ref().is_some_and(|p| p.is_begun);
        if std::mem::replace(&mut self.was_begun, is_begun) && !is_begun {
            // What was typed for this song is of no use for the next one
            *self = Self { filled: texts.clone(), is_done: true, serial: self.serial, ..Self::default() };
        }
        if is_begun || self.is_done || !self.are_untouched(texts) {
            return None;
        }
        self.filled = app.picking_names();
        (self.filled != *texts).then(|| self.filled.clone())
    }
}
