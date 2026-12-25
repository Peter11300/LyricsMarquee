//! Shortcuts that work whatever program has the keyboard.

use crate::shortcuts::{Command, Held, Keys, Refused, Shortcuts};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// The numbers before it are those of the commands.
const TRIAL: i32 = Command::ALL.len() as i32;

fn register(window: HWND, id: i32, keys: Keys) -> bool {
    let Held { control, alt, shift, .. } = keys.held();
    let held = [(control, MOD_CONTROL), (alt, MOD_ALT), (shift, MOD_SHIFT)].into_iter().filter(|(is_held, _)| *is_held).fold(MOD_NOREPEAT, |all, (_, one)| all | one);
    // SAFETY: plain call for our own window
    unsafe { RegisterHotKey(Some(window), id, held, keys.code().into()) }.is_ok()
}

fn unregister(window: HWND, id: i32) {
    // SAFETY: plain call; one that was never had only makes it fail
    let _ = unsafe { UnregisterHotKey(Some(window), id) };
}

pub struct Hotkeys {
    window: HWND,
    /// What Windows was asked for.
    asked: Shortcuts,
}

impl Hotkeys {
    /// `window` gets a WM_HOTKEY with the number of the command.
    pub fn new(window: HWND) -> Self {
        Self { window, asked: Shortcuts::NONE }
    }

    /// Whether each of them can be had. `None`: they are the same as before.
    pub fn listen(&mut self, wanted: Shortcuts) -> Option<[bool; 4]> {
        if wanted == self.asked {
            return None;
        }
        // All at once: one may take over the keys of another
        Command::ALL.into_iter().for_each(|c| unregister(self.window, c as i32));
        self.asked = wanted;
        Some(Command::ALL.map(|c| wanted.get(c).is_none_or(|keys| register(self.window, c as i32, keys))))
    }

    /// What only Windows knows against these keys, which are none of ours.
    pub fn check(&self, keys: Keys) -> Option<Refused> {
        // SAFETY: plain call
        if types_something(keys, unsafe { GetKeyboardLayout(0) }) {
            return Some(Refused::Reserved(keys));
        }
        let is_free = register(self.window, TRIAL, keys);
        unregister(self.window, TRIAL);
        (!is_free).then_some(Refused::Taken(keys))
    }
}

/// Ctrl+Alt is the same as AltGr, which types another character with some keys on many keyboards: "@" on a German one.
fn types_something(keys: Keys, layout: HKL) -> bool {
    let Held { control, alt, shift, .. } = keys.held();
    control && alt && !typed(keys.code(), &[(true, VK_CONTROL), (true, VK_MENU), (shift, VK_SHIFT)], layout).is_empty()
}

fn typed(code: u16, held: &[(bool, VIRTUAL_KEY)], layout: HKL) -> Vec<u16> {
    let mut state = [0u8; 256];
    held.iter().filter(|(is_held, _)| *is_held).for_each(|(_, key)| state[key.0 as usize] = 0x80);
    let mut letters = [0u16; 8];
    const LEAVE_THE_REAL_KEYBOARD_ALONE: u32 = 4;
    // SAFETY: plain calls; the length goes along with the buffer
    let count = unsafe { ToUnicodeEx(code.into(), MapVirtualKeyW(code.into(), MAPVK_VK_TO_VSC), &state, &mut letters, LEAVE_THE_REAL_KEYBOARD_ALONE, Some(layout)) };
    // Below 0: an accent that waits for its letter
    letters[..count.unsigned_abs() as usize].iter().copied().filter(|c| *c >= 0x20).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::shortcuts::tests::others;
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_EX_TOOLWINDOW, WS_POPUP};
    use std::sync::{Mutex, MutexGuard};

    /// There is only one keyboard, so tests with real shortcuts take turns.
    pub fn my_turn() -> MutexGuard<'static, ()> {
        static KEYBOARD: Mutex<()> = Mutex::new(());
        KEYBOARD.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn window() -> HWND {
        // SAFETY: a window without a procedure of its own, which is never shown
        unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None) }.unwrap()
    }

    /// With keys nobody uses, as this is the real keyboard of whoever runs the tests. Nothing is pressed.
    #[test]
    fn what_another_window_has_cannot_be_had_until_it_is_given_back() {
        let _turn = my_turn();
        let (mut ours, mut theirs) = (Hotkeys::new(window()), Hotkeys::new(window()));
        let with = |command, keys| { let mut all = Shortcuts::NONE; all.set(command, Some(keys)); all };
        assert_eq!(theirs.listen(with(Command::Next, others(0))), Some([true; 4]));
        assert_eq!(ours.check(others(0)), Some(Refused::Taken(others(0))));
        assert_eq!(ours.check(others(1)), None);
        assert_eq!(ours.check(others(1)), None, "trying does not keep it");
        assert_eq!(ours.listen(with(Command::Previous, others(0))), Some([true, true, false, true]));
        assert_eq!(ours.listen(with(Command::Previous, others(0))), None);
        assert_eq!(theirs.listen(Shortcuts::NONE), Some([true; 4]));
        assert_eq!(ours.check(others(0)), None);
        assert_eq!(ours.listen(with(Command::Visible, others(0))), Some([true; 4]));
        assert_eq!(theirs.check(others(0)), Some(Refused::Taken(others(0))));
        ours.listen(Shortcuts::NONE);
    }

    #[test]
    fn keys_that_type_something_are_found() {
        // SAFETY: plain call
        let layout = unsafe { GetKeyboardLayout(0) };
        assert!(!typed(b'A'.into(), &[(true, VK_SHIFT)], layout).is_empty());
        assert!(typed(b'A'.into(), &[(true, VK_CONTROL)], layout).is_empty(), "a sign nobody sees");
        assert!(!types_something(others(0), layout));
    }
}
