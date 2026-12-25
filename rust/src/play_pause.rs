//! What the buttons of a player do when more than one player is there.

use std::time::{Duration, Instant};

/// Pressing it a second time soon after brings back what the first press paused, even when another player is still
/// running and has taken its place on the lyrics bar.
const UNDO_PAUSE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    PlayPause,
    Previous,
    Next,
}

pub trait Player {
    /// Whether it still waits to go on. The user may have done that in the program itself.
    fn is_paused(&self) -> bool;
    /// False when it cannot be controlled, or does not have this button right now.
    fn obey(&self, button: Button) -> bool;
}

pub type PausedByUs<P> = Option<(P, Instant)>;

/// `current` is the player whose song is on the lyrics bar. False when nothing could be done.
pub fn press<P: Player>(button: Button, current: Option<P>, is_playing: bool, paused_by_us: &mut PausedByUs<P>, now: Instant) -> bool {
    if button != Button::PlayPause {
        let worked = current.is_some_and(|player| player.obey(button));
        if worked {
            *paused_by_us = None; // the user goes on with the one on the bar, so the next press is for that one as well
        }
        return worked;
    }
    let undo = paused_by_us.take().filter(|(player, at)| now.duration_since(*at) < UNDO_PAUSE && player.is_paused()).map(|(player, _)| player);
    let is_undo = undo.is_some();
    let Some(player) = undo.or(current) else { return false };
    let worked = player.obey(Button::PlayPause);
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
        /// Which song of its list
        song: Rc<Cell<i32>>,
        obeys: bool,
    }

    impl Player for Fake {
        fn is_paused(&self) -> bool {
            !self.plays.get()
        }
        fn obey(&self, button: Button) -> bool {
            if self.obeys {
                match button {
                    Button::PlayPause => self.plays.set(!self.plays.get()),
                    Button::Previous => self.song.set(self.song.get() - 1),
                    Button::Next => self.song.set(self.song.get() + 1),
                }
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
            Self { players: plays.map(|p| Fake { plays: Rc::new(Cell::new(p)), song: Rc::default(), obeys: true }), paused: None, now: Instant::now() }
        }
        /// The lyrics bar shows the first one that plays, else the first.
        fn press(&mut self) -> bool {
            self.push(Button::PlayPause)
        }
        fn push(&mut self, button: Button) -> bool {
            let current = self.players.iter().find(|p| p.plays.get()).unwrap_or(&self.players[0]).clone();
            press(button, Some(current.clone()), current.plays.get(), &mut self.paused, self.now)
        }
        fn songs(&self) -> [i32; 2] {
            [0, 1].map(|i| self.players[i].song.get())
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
        for button in [Button::PlayPause, Button::Previous, Button::Next] {
            assert!(!press::<Fake>(button, None, false, &mut None, b.now), "nobody there");
        }
        assert!(!b.push(Button::Next) && b.songs() == [0, 0]);
    }

    #[test]
    fn another_song_is_chosen_in_the_player_on_the_bar() {
        let mut b = Bench::new([false, true]);
        assert!(b.push(Button::Next) && b.push(Button::Next) && b.push(Button::Previous));
        assert_eq!((b.songs(), b.plays()), ([0, 1], [false, true]));

        // Paused the first one, then went on with the second: the next press is for the second and not to undo the first
        let mut b = Bench::new([true, true]);
        b.press();
        assert!(b.push(Button::Next));
        assert_eq!(b.songs(), [0, 1]);
        b.press();
        assert_eq!(b.plays(), [false, false]);

        // That one cannot do it, so nothing has happened since
        let mut b = Bench::new([true, true]);
        b.players[1].obeys = false;
        b.press();
        assert!(!b.push(Button::Next));
        b.press();
        assert_eq!(b.plays(), [true, true]);

        // Paused, another song, go on
        let mut b = Bench::new([true, false]);
        b.press();
        b.push(Button::Previous);
        b.press();
        assert_eq!((b.songs(), b.plays()), ([-1, 0], [true, false]));
    }
}
