//! What "play / pause" does when more than one player is there.

use std::time::{Duration, Instant};

/// Pressing it a second time soon after brings back what the first press paused, even when another player is still
/// running and has taken its place on the lyrics bar.
const UNDO_PAUSE: Duration = Duration::from_secs(10);

pub trait Player {
    /// Whether it still waits to go on. The user may have done that in the program itself.
    fn is_paused(&self) -> bool;
    /// False when it cannot be controlled.
    fn toggle(&self) -> bool;
}

pub type PausedByUs<P> = Option<(P, Instant)>;

/// `current` is the player whose song is on the lyrics bar. False when nothing could be done.
pub fn press<P: Player>(current: Option<P>, is_playing: bool, paused_by_us: &mut PausedByUs<P>, now: Instant) -> bool {
    let undo = paused_by_us.take().filter(|(player, at)| now.duration_since(*at) < UNDO_PAUSE && player.is_paused()).map(|(player, _)| player);
    let is_undo = undo.is_some();
    let Some(player) = undo.or(current) else { return false };
    let worked = player.toggle();
    if worked && !is_undo && is_playing {
        *paused_by_us = Some((player, now));
    }
    worked
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Fake {
        plays: Rc<Cell<bool>>,
        obeys: bool,
    }

    impl Player for Fake {
        fn is_paused(&self) -> bool {
            !self.plays.get()
        }
        fn toggle(&self) -> bool {
            if self.obeys {
                self.plays.set(!self.plays.get());
            }
            self.obeys
        }
    }

    struct Bench {
        players: [Fake; 2],
        paused: PausedByUs<Fake>,
        now: Instant,
    }

    impl Bench {
        fn new(plays: [bool; 2]) -> Self {
            Self { players: plays.map(|p| Fake { plays: Rc::new(Cell::new(p)), obeys: true }), paused: None, now: Instant::now() }
        }
        /// The lyrics bar shows the first one that plays, else the first.
        fn press(&mut self) -> bool {
            let current = self.players.iter().find(|p| p.plays.get()).unwrap_or(&self.players[0]).clone();
            press(Some(current.clone()), current.plays.get(), &mut self.paused, self.now)
        }
        fn plays(&self) -> [bool; 2] {
            [0, 1].map(|i| self.players[i].plays.get())
        }
    }

    #[test]
    fn pressing_twice_within_ten_seconds_leaves_everything_as_it_was() {
        for plays in [[true, true], [true, false], [false, true], [false, false]] {
            let mut b = Bench::new(plays);
            assert!(b.press());
            assert_ne!(b.plays(), plays, "one press does something");
            b.now += Duration::from_millis(9900);
            assert!(b.press());
            assert_eq!(b.plays(), plays);
        }
    }

    #[test]
    fn later_or_when_the_user_was_faster_it_is_an_ordinary_press() {
        let mut b = Bench::new([true, true]);
        b.press();
        b.now += Duration::from_secs(11);
        b.press();
        assert_eq!(b.plays(), [false, false], "the second one is on the bar by now");

        let mut b = Bench::new([true, true]);
        b.press();
        b.players[0].plays.set(true); // in the player itself
        b.press();
        assert_eq!(b.plays(), [false, true]);

        // Brought back by the second press, then paused by the user: that is not ours to undo
        let mut b = Bench::new([true, true]);
        b.press();
        b.press();
        b.players[0].plays.set(false);
        b.press();
        assert_eq!(b.plays(), [false, false]);
    }

    #[test]
    fn a_player_that_does_not_obey_is_reported_and_not_brought_back() {
        let mut b = Bench::new([true, false]);
        b.players[0].obeys = false;
        assert!(!b.press() && b.paused.is_none());
        assert!(!press::<Fake>(None, false, &mut None, b.now), "nobody there");
    }
}
