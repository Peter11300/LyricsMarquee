//! Work that takes time, each on its own thread. The end of it comes back as an [`Event`].

use super::lookup::Sources;
use super::{Event, Job};
use crate::http::Internet;
use crate::lrc_file;
use crate::lyrics_service::present_picked;
use crate::mv_sync::EngineError;
use crate::types::Error;
use crate::update;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// Not for [`Job::PlayPause`]: that belongs to whoever talks to the players.
pub fn start(job: Job, sources: Arc<Sources>, send: fn(Event)) {
    std::thread::spawn(move || {
        let may_ask_video = matches!(job, Job::Lyrics { .. } | Job::Sync { .. });
        send(match job {
            Job::Lyrics { id, track, convert, picked: Some(record), .. } => Event::Lyrics { id, result: guarded(|| Ok(Some(present_picked(&record, &track, convert)))) },
            Job::Lyrics { id, cancel, track, convert, bypass_cache, captions, picked: None } => Event::Lyrics { id, result: guarded(|| sources.find_lyrics(&track, convert, bypass_cache, captions, &cancel)) },
            Job::Words { id, cancel, track, base, convert, bypass_cache } => Event::Words { id, result: guarded(|| sources.find_words(&track, base.as_ref(), convert, bypass_cache, &cancel)) },
            Job::Sync { id, cancel, track, lyrics, bypass_cache } => Event::Sync { id, result: guarded(|| sources.mv.resolve(&track, &lyrics, &cancel, bypass_cache)) },
            Job::Versions { id, cancel, track } => Event::Versions { id, result: guarded(|| sources.find_versions(&track, &cancel)) },
            Job::Import { id, file } => Event::Imported { id, result: guarded(|| Ok(lrc_file::read(&file))).unwrap_or(Err(lrc_file::Problem::Unreadable)) },
            Job::UpdateCheck { by } => Event::UpdateCheck { by, result: guarded(|| update::check(&Internet::default(), update::CURRENT_VERSION)) },
            Job::Download(installer) => {
                let folder = std::env::temp_dir();
                Event::Downloaded(guarded(|| update::download(&Internet::default(), &installer, &folder, &mut |percent| send(Event::Downloading(percent)))))
            }
            Job::EngineStatus => Event::EngineReady(sources.mv.engine_ready()),
            Job::EngineInstall { even_beside_others } => {
                let result = guarded(|| Ok(sources.mv.install_engine(even_beside_others, &mut |percent| send(Event::EngineProgress(percent)))));
                Event::EngineInstalled(result.unwrap_or_else(|err| Err(EngineError { message: err.to_string(), is_unusable: false })))
            }
            Job::PlayPause => return,
        });
        if may_ask_video {
            send(Event::EngineTrouble(sources.mv.engine_trouble()));
        }
    });
}

/// Lyrics come from strangers: when one of them brings a lookup down, the program must hear of an end all the same.
fn guarded<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(Error::Failed("It broke down, see app-error.log".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_user_chose_or_imports_is_asked_of_nobody() {
        use crate::testing::FakeHttp;
        use crate::types::{Cancel, Track};
        static HEARD: std::sync::Mutex<Vec<Event>> = std::sync::Mutex::new(Vec::new());
        let dir = crate::user_file::tests::TempDir::new();
        let http = FakeHttp::new(|_| Err(Error::Failed("asked".into())));
        let sources = Arc::new(Sources::new(http.clone(), &dir.0));
        let file = dir.0.join("a.lrc");
        std::fs::write(&file, "a\nb").unwrap();
        let record = lrc_file::read(&file).unwrap();
        let track = Track { title: "A".into(), artist: "B".into(), duration: Some(200.0), ..Track::default() };
        let chosen = Job::Lyrics { id: 1, cancel: Cancel::new(), track, convert: true, bypass_cache: true, captions: true, picked: Some(record.clone()) };
        for job in [chosen, Job::Import { id: 2, file }] {
            start(job, sources.clone(), |event| if matches!(event, Event::Lyrics { .. } | Event::Imported { .. }) { HEARD.lock().unwrap().push(event) });
        }
        let started = std::time::Instant::now();
        while HEARD.lock().unwrap().len() < 2 {
            assert!(started.elapsed().as_secs() < 20, "no answer");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for event in HEARD.lock().unwrap().iter() {
            match event {
                Event::Lyrics { id: 1, result: Ok(Some(lyrics)) } => assert!(lyrics.is_picked && lyrics.plain_lines == ["a", "b"]),
                Event::Imported { id: 2, result: Ok(imported) } => assert_eq!(*imported, record),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(http.count(""), 0);
    }

    #[test]
    fn a_lookup_that_breaks_down_ends_as_a_failure() {
        assert!(matches!(guarded(|| -> Result<(), Error> { panic!("on purpose") }), Err(Error::Failed(_))));
        assert_eq!(guarded(|| Ok(1)), Ok(1));
    }
}
