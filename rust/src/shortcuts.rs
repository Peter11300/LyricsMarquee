//! Shortcuts that work in every program: which keys they may have, how those are written, and which the user has chosen.

use crate::app::Action;
use crate::play_pause::Button;
use serde_json::{Map, Value};
use std::sync::LazyLock;

const IS_MAC: bool = cfg!(target_os = "macos");

/// Keys with a meaning of their own while a shortcut is chosen.
pub const ESCAPE: u16 = if IS_MAC { 53 } else { 0x1b };
pub const TAB: u16 = if IS_MAC { 48 } else { 0x09 };

/// What there is a shortcut for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Visible,
    PlayPause,
    Previous,
    Next,
}

impl Command {
    pub const ALL: [Self; 4] = [Self::Visible, Self::PlayPause, Self::Previous, Self::Next];

    pub fn action(self) -> Action {
        match self {
            Self::Visible => Action::ToggleVisible,
            Self::PlayPause => Action::Press(Button::PlayPause),
            Self::Previous => Action::Press(Button::Previous),
            Self::Next => Action::Press(Button::Next),
        }
    }

    /// In the settings file.
    fn stored(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::PlayPause => "playPause",
            Self::Previous => "previous",
            Self::Next => "next",
        }
    }

    /// The first two are older than the choice, so they stay as they were. The other two avoid what other programs use:
    /// Ctrl+Alt and an arrow turns the screen with some graphics drivers, and in many languages Ctrl+Alt (AltGr) and a
    /// letter types another letter. On a Mac Option+Command and an arrow changes the tab in browsers.
    fn default_on(self, is_mac: bool) -> &'static str {
        match (self, is_mac) {
            (Self::Visible, false) => "Ctrl+Shift+L",
            (Self::PlayPause, false) => "Ctrl+Alt+P",
            (Self::Previous, false) => "Ctrl+Alt+PageUp",
            (Self::Next, false) => "Ctrl+Alt+PageDown",
            (Self::Visible, true) => "⇧⌘L",
            (Self::PlayPause, true) => "⌥⌘P",
            (Self::Previous, true) => "⌥⌘,",
            (Self::Next, true) => "⌥⌘.",
        }
    }

    pub fn default_keys(self) -> Option<Keys> {
        Shortcuts::default().get(self)
    }
}

/// The keys held down together with another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub control: bool,
    /// Option on a Mac
    pub alt: bool,
    pub shift: bool,
    /// The Windows key on Windows
    pub command: bool,
}

/// Everything a shortcut can end with: its name and its code on Windows and on a Mac.
// ponytail: a Mac tells the place on the keyboard, and the names are those of the US layout, so on a French or Dvorak
// keyboard another letter is shown than the one that was pressed (it works all the same). UCKeyTranslate knows better.
const KEYS: [(&str, u16, u16); 59] = [
    ("A", 0x41, 0), ("B", 0x42, 11), ("C", 0x43, 8), ("D", 0x44, 2), ("E", 0x45, 14), ("F", 0x46, 3), ("G", 0x47, 5), ("H", 0x48, 4), ("I", 0x49, 34),
    ("J", 0x4a, 38), ("K", 0x4b, 40), ("L", 0x4c, 37), ("M", 0x4d, 46), ("N", 0x4e, 45), ("O", 0x4f, 31), ("P", 0x50, 35), ("Q", 0x51, 12), ("R", 0x52, 15),
    ("S", 0x53, 1), ("T", 0x54, 17), ("U", 0x55, 32), ("V", 0x56, 9), ("W", 0x57, 13), ("X", 0x58, 7), ("Y", 0x59, 16), ("Z", 0x5a, 6),
    ("0", 0x30, 29), ("1", 0x31, 18), ("2", 0x32, 19), ("3", 0x33, 20), ("4", 0x34, 21), ("5", 0x35, 23), ("6", 0x36, 22), ("7", 0x37, 26), ("8", 0x38, 28), ("9", 0x39, 25),
    ("F1", 0x70, 122), ("F2", 0x71, 120), ("F3", 0x72, 99), ("F4", 0x73, 118), ("F5", 0x74, 96), ("F6", 0x75, 97),
    ("F7", 0x76, 98), ("F8", 0x77, 100), ("F9", 0x78, 101), ("F10", 0x79, 109), ("F11", 0x7a, 103), ("F12", 0x7b, 111),
    (",", 0xbc, 43), (".", 0xbe, 47), ("Space", 0x20, 49),
    ("←", 0x25, 123), ("→", 0x27, 124), ("↑", 0x26, 126), ("↓", 0x28, 125), ("Home", 0x24, 115), ("End", 0x23, 119), ("PageUp", 0x21, 116), ("PageDown", 0x22, 121),
];
/// From here on the keys that move the cursor; with Shift they select text.
const FIRST_MOVING: usize = 51;

/// Used by the system, or in all programs while text is written. Windows refuses its own ones by itself.
const RESERVED: [&str; 29] = [
    "Ctrl+Shift+V", "Ctrl+Shift+Z",
    "⇧⌘V", "⌥⇧⌘V", "⇧⌘Z", // paste, redo
    "⇧⌘3", "⇧⌘4", "⇧⌘5", "⇧⌘6", "⌃⇧⌘3", "⌃⇧⌘4", "⌃⇧⌘6", // pictures of the screen
    "⇧⌘Q", "⌥⇧⌘Q", "⌃⌘Q", // log out, lock
    "⌃⌘F", "⌥⌘D", "⌥⌘H", "⌥⌘M", "⌥⌘W", "⌃⌘D", // windows, Dock, dictionary
    "⌃⌘Space", "⌥⌘Space", "⌃⌥Space", // characters, search, input method
    "⌥⌘8", "⌥⌘F5", "⌃⌥⌘8", "⌃⌥⌘,", "⌃⌥⌘.", // to see more
];

/// Why keys cannot become a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Too few of Ctrl, Alt and Shift, or a key that is none of [`KEYS`]
    Unusable,
    /// The system uses them, or they are needed to write
    Reserved(Keys),
    UsedBy(Keys, Command),
    /// By another program
    Taken(Keys),
}

/// A combination that may be used as a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    held: Held,
    /// Which of [`KEYS`]
    key: usize,
}

impl Keys {
    /// `code` as the system tells it.
    pub fn pressed(code: u16, held: Held) -> Result<Self, Refused> {
        Self::pressed_on(IS_MAC, code, held)
    }

    /// Two of the keys to hold down, as one of them alone belongs to the programs (Ctrl+C) or to writing (Shift+A).
    fn pressed_on(is_mac: bool, code: u16, held: Held) -> Result<Self, Refused> {
        let key = KEYS.iter().position(|(_, windows, mac)| code == if is_mac { *mac } else { *windows }).ok_or(Refused::Unusable)?;
        let count = [held.control, held.alt, held.shift, held.command].into_iter().filter(|h| *h).count();
        // On a Mac Option types other characters, with and without Shift
        if count < 2 || if is_mac { !held.control && !held.command } else { held.command } {
            return Err(Refused::Unusable);
        }
        let keys = Self { held, key };
        let selects_text = held.shift && !held.alt && key >= FIRST_MOVING;
        if selects_text || RESERVED.contains(&keys.label_on(is_mac).as_str()) {
            return Err(Refused::Reserved(keys));
        }
        Ok(keys)
    }

    /// Those that are down right now. `None`: at most Ctrl, Shift and their like.
    pub fn down(held: Held, is_down: impl Fn(u16) -> bool) -> Option<Result<Self, Refused>> {
        let code = KEYS.iter().map(|(_, windows, mac)| if IS_MAC { *mac } else { *windows }).find(|code| is_down(*code))?;
        Some(Self::pressed(code, held))
    }

    /// As the system writes it, like "Ctrl+Shift+L" or "⇧⌘L".
    pub fn label(self) -> String {
        self.label_on(IS_MAC)
    }

    fn label_on(self, is_mac: bool) -> String {
        let Held { control, alt, shift, command } = self.held;
        let names = if is_mac { [(control, "⌃"), (alt, "⌥"), (shift, "⇧"), (command, "⌘")] } else { [(control, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+"), (command, "Win+")] };
        names.into_iter().filter(|(is_held, _)| *is_held).map(|(_, name)| name).chain([KEYS[self.key].0]).collect()
    }

    /// The other way round. `None` for everything that may not be used.
    fn parse_on(is_mac: bool, text: &str) -> Option<Self> {
        Self::all_on(is_mac).find(|keys| keys.label_on(is_mac) == text)
    }

    fn all_on(is_mac: bool) -> impl Iterator<Item = Self> {
        KEYS.iter().flat_map(move |(_, windows, mac)| {
            let held = |bits: u8| Held { control: bits & 1 > 0, alt: bits & 2 > 0, shift: bits & 4 > 0, command: bits & 8 > 0 };
            (0..16).filter_map(move |bits| Self::pressed_on(is_mac, if is_mac { *mac } else { *windows }, held(bits)).ok())
        })
    }

    pub fn held(self) -> Held {
        self.held
    }
    /// As the system wants it.
    pub fn code(self) -> u16 {
        let (_, windows, mac) = KEYS[self.key];
        if IS_MAC { mac } else { windows }
    }
}

/// The keys of each [`Command`], never the same ones twice. `None`: the user wants no shortcut for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcuts([Option<Keys>; 4]);

impl Default for Shortcuts {
    fn default() -> Self {
        static DEFAULT: LazyLock<Shortcuts> = LazyLock::new(|| Shortcuts(Command::ALL.map(|c| Keys::parse_on(IS_MAC, c.default_on(IS_MAC)))));
        *DEFAULT
    }
}

impl Shortcuts {
    pub const NONE: Self = Self([None; 4]);

    pub fn get(&self, command: Command) -> Option<Keys> {
        self.0[command as usize]
    }

    pub fn user_of(&self, keys: Keys) -> Option<Command> {
        Command::ALL.into_iter().find(|c| self.get(*c) == Some(keys))
    }

    /// Changes nothing when another command has these keys.
    pub fn set(&mut self, command: Command, keys: Option<Keys>) {
        if keys.and_then(|k| self.user_of(k)).is_none() {
            self.0[command as usize] = keys;
        }
    }

    pub fn read(value: Option<&Value>) -> Self {
        let text = |c: Command| value.and_then(|v| v.get(c.stored())).and_then(Value::as_str);
        let mut all = Self::NONE;
        // What the user has chosen goes before what others have by default
        for c in Command::ALL {
            all.set(c, text(c).and_then(|t| Keys::parse_on(IS_MAC, t)));
        }
        for c in Command::ALL {
            if all.get(c).is_none() && text(c) != Some("") {
                all.set(c, c.default_keys());
            }
        }
        all
    }

    pub fn to_json(&self) -> Value {
        let texts = Command::ALL.map(|c| (c.stored().to_string(), Value::from(self.get(c).map_or(String::new(), Keys::label))));
        Value::Object(Map::from_iter(texts))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    const NOTHING: Held = Held { control: false, alt: false, shift: false, command: false };

    /// Keys nobody has by default, another one for each number.
    pub fn others(n: u16) -> Keys {
        Keys::pressed(if IS_MAC { [98, 100, 101][n as usize] } else { 0x76 + n }, Held { control: true, alt: true, shift: true, command: false }).unwrap()
    }

    /// With the longest names there are.
    pub fn longest() -> Shortcuts {
        let all: Vec<Keys> = Keys::all_on(IS_MAC).collect();
        let mut all: Vec<Keys> = all.into_iter().filter(|k| Command::ALL.iter().all(|c| c.default_keys() != Some(*k))).collect();
        all.sort_by_key(|k| std::cmp::Reverse(k.label().chars().count()));
        Shortcuts([0, 1, 2, 3].map(|i| Some(all[i])))
    }

    #[test]
    fn whatever_may_be_used_leaves_writing_alone_and_can_be_read_back() {
        for is_mac in [false, true] {
            let mut labels = HashSet::new();
            for keys in Keys::all_on(is_mac) {
                let Held { control, alt, shift, command } = keys.held;
                let label = keys.label_on(is_mac);
                assert!([control, alt, shift, command].into_iter().filter(|h| *h).count() >= 2, "{label}");
                assert!(if is_mac { control || command } else { !command }, "{label}");
                assert_eq!(Keys::parse_on(is_mac, &label), Some(keys));
                assert!(labels.insert(label));
            }
            assert!(labels.len() > 200, "{}", labels.len());
        }
        // Every code there is, in case the table has one twice
        for column in [KEYS.map(|k| k.1), KEYS.map(|k| k.2)] {
            assert_eq!(column.into_iter().collect::<HashSet<_>>().len(), KEYS.len());
        }
        assert_eq!(KEYS[FIRST_MOVING].0, "←");
    }

    #[test]
    fn what_would_get_in_the_way_is_refused() {
        let ctrl = Held { control: true, ..NOTHING };
        let shift = Held { shift: true, ..NOTHING };
        let alt = Held { alt: true, ..NOTHING };
        for held in [NOTHING, ctrl, shift, alt, Held { command: true, ..NOTHING }] {
            for (_, windows, mac) in KEYS {
                assert_eq!(Keys::pressed_on(false, windows, held), Err(Refused::Unusable));
                assert_eq!(Keys::pressed_on(true, mac, held), Err(Refused::Unusable));
            }
        }
        // With the Windows key; Option and Shift type characters on a Mac
        assert_eq!(Keys::pressed_on(false, 0x4c, Held { command: true, ..ctrl }), Err(Refused::Unusable));
        assert_eq!(Keys::pressed_on(true, 37, Held { alt: true, ..shift }), Err(Refused::Unusable));
        // Esc, Tab, Enter, Delete
        for (windows, mac) in [(0x1b, 53), (0x09, 48), (0x0d, 36), (0x2e, 117)] {
            assert_eq!(Keys::pressed_on(false, windows, Held { alt: true, ..ctrl }), Err(Refused::Unusable));
            assert_eq!(Keys::pressed_on(true, mac, Held { command: true, ..ctrl }), Err(Refused::Unusable));
        }
        let is_reserved = |is_mac, code, held| matches!(Keys::pressed_on(is_mac, code, held), Err(Refused::Reserved(_)));
        assert!(is_reserved(false, 0x25, Held { shift: true, ..ctrl }) && is_reserved(true, 123, Held { command: true, ..shift }), "selects words");
        assert!(is_reserved(true, 20, Held { command: true, ..shift }), "a picture of the screen");
        assert!(Keys::pressed_on(false, 0x25, Held { alt: true, ..ctrl }).is_ok());
    }

    #[test]
    fn a_reserved_combination_is_written_as_it_is_shown() {
        for text in RESERVED {
            let is_mac = !text.starts_with("Ctrl");
            let held = |bits: u8| Held { control: bits & 1 > 0, alt: bits & 2 > 0, shift: bits & 4 > 0, command: bits & 8 > 0 };
            assert!((0..KEYS.len()).any(|key| (0..16).any(|bits| Keys { held: held(bits), key }.label_on(is_mac) == text)), "{text} would never be found");
        }
    }

    #[test]
    fn the_defaults_can_be_used_and_the_old_ones_have_not_changed() {
        for is_mac in [false, true] {
            let all: HashSet<String> = Command::ALL.into_iter().map(|c| Keys::parse_on(is_mac, c.default_on(is_mac)).expect("may be used").label_on(is_mac)).collect();
            assert_eq!(all.len(), 4);
        }
        assert_eq!((Command::Visible.default_on(false), Command::PlayPause.default_on(false)), ("Ctrl+Shift+L", "Ctrl+Alt+P"));
        assert_eq!((Command::Visible.default_on(true), Command::PlayPause.default_on(true)), ("⇧⌘L", "⌥⌘P"));
    }

    #[test]
    fn the_codes_are_those_registered_before_there_was_a_choice() {
        let code = |command: Command| command.default_keys().map(|k| (k.code(), k.held()));
        let held = |control, alt, shift, command| Held { control, alt, shift, command };
        if IS_MAC {
            assert_eq!((code(Command::Visible), code(Command::PlayPause)), (Some((37, held(false, false, true, true))), Some((35, held(false, true, false, true)))));
        } else {
            assert_eq!((code(Command::Visible), code(Command::PlayPause)), (Some((b'L'.into(), held(true, false, true, false))), Some((b'P'.into(), held(true, true, false, false)))));
        }
    }

    #[test]
    fn what_cannot_be_read_becomes_the_default() {
        let default = Shortcuts::default();
        for bad in [json!(null), json!("x"), json!([]), json!({}), json!({ "visible": 3, "playPause": "L", "previous": "Ctrl+", "next": null })] {
            assert_eq!(Shortcuts::read(Some(&bad)), default, "{bad}");
        }
        assert_eq!(Shortcuts::read(None), default);
        // "" is a choice, and nothing takes its place
        let none = json!({ "visible": "", "playPause": "", "previous": "", "next": "" });
        assert_eq!(Shortcuts::read(Some(&none)), Shortcuts::NONE);
        assert_eq!(Shortcuts::NONE.to_json(), none);
    }

    #[test]
    fn no_keys_are_for_two_commands() {
        let default = Shortcuts::default();
        let label = |c: Command| default.get(c).unwrap().label();
        // Damaged by hand: the second one gets its own back
        let twice = json!({ "visible": others(0).label(), "playPause": others(0).label() });
        let read = Shortcuts::read(Some(&twice));
        assert_eq!((read.get(Command::Visible), read.get(Command::PlayPause)), (Some(others(0)), Command::PlayPause.default_keys()));
        // Chosen by the user before another command had it by default
        let swapped = Shortcuts::read(Some(&json!({ "next": label(Command::Visible) })));
        assert_eq!((swapped.get(Command::Next), swapped.get(Command::Visible)), (default.get(Command::Visible), None));

        let mut all = default;
        all.set(Command::Next, default.get(Command::Visible));
        assert_eq!(all, default, "it stays with the first one");
        all.set(Command::Next, default.get(Command::Next));
        assert_eq!(all, default);
        all.set(Command::Next, None);
        all.set(Command::Previous, None);
        assert_eq!((all.get(Command::Next), all.get(Command::Previous)), (None, None));
        assert_eq!(all.user_of(default.get(Command::Visible).unwrap()), Some(Command::Visible));
    }
}
