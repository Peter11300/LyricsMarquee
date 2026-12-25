//! Work that takes time, each on its own thread. The end of it comes back as an [`Event`].

use super::lookup::Sources;
use super::{Event, Job};
use crate::http::Internet;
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
            Job::Lyrics { id, cancel, track, convert, bypass_cache, captions } => Event::Lyrics { id, result: guarded(|| sources.find_lyrics(&track, convert, bypass_cache, captions, &cancel)) },
            Job::Words { id, cancel, track, base, convert, bypass_cache } => Event::Words { id, result: guarded(|| sources.find_words(&track, base.as_ref(), convert, bypass_cache, &cancel)) },
            Job::Sync { id, cancel, track, lyrics, bypass_cache } => Event::Sync { id, result: guarded(|| sources.mv.resolve(&track, &lyrics, &cancel, bypass_cache)) },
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
    fn a_lookup_that_breaks_down_ends_as_a_failure() {
        assert!(matches!(guarded(|| -> Result<(), Error> { panic!("on purpose") }), Err(Error::Failed(_))));
        assert_eq!(guarded(|| Ok(1)), Ok(1));
    }
}
