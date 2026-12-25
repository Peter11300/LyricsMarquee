//! Shortcuts that work whatever program has the keyboard. Only Carbon has them without asking for more rights.

use crate::shortcuts::{Command, Held, Keys, Refused, Shortcuts};
use objc2_core_graphics::{CGEventFlags, CGEventSource, CGEventSourceStateID};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const PRESSED: u32 = 5;
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const OWN: u32 = u32::from_be_bytes(*b"LyMq");

const COMMAND: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;
/// Refused when another program has the same keys. Those registered without it work in all programs that have them.
const EXCLUSIVE: u32 = 1;
/// The numbers before it are those of the commands.
const TRIAL: u32 = Command::ALL.len() as u32;

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, count: usize, types: *const EventType, data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(key: u32, modifiers: u32, id: HotKeyId, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    fn UnregisterEventHotKey(shortcut: *mut c_void) -> i32;
    fn GetEventParameter(event: *mut c_void, name: u32, kind: u32, actual_kind: *mut u32, size: usize, actual_size: *mut usize, data: *mut c_void) -> i32;
}

extern "C" fn pressed(_: *mut c_void, event: *mut c_void, on_press: *mut c_void) -> i32 {
    let mut id = HotKeyId::default();
    // SAFETY: the parameter is as large as told; `on_press` is the function given to `listen`
    unsafe {
        let status = GetEventParameter(event, DIRECT_OBJECT, HOT_KEY_ID, std::ptr::null_mut(), size_of::<HotKeyId>(), std::ptr::null_mut(), (&raw mut id).cast());
        if status == 0 {
            std::mem::transmute::<*mut c_void, fn(u32)>(on_press)(id.id);
        }
        status
    }
}

/// `on_press` gets the number of the command. On the main thread.
pub fn listen(on_press: fn(u32)) {
    let kind = EventType { class: KEYBOARD, kind: PRESSED };
    // SAFETY: the handler and the function live as long as the program
    unsafe { InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &kind, on_press as *mut c_void, std::ptr::null_mut()) };
}

struct Shortcut {
    id: u32,
    keys: Keys,
    /// Null while it is given back
    handle: *mut c_void,
}

thread_local! {
    static OURS: RefCell<Vec<Shortcut>> = const { RefCell::new(Vec::new()) };
    static ASKED: Cell<Shortcuts> = const { Cell::new(Shortcuts::NONE) };
    static IS_PAUSED: Cell<bool> = const { Cell::new(false) };
}

fn modifiers(held: Held) -> u32 {
    [(held.control, CONTROL), (held.alt, OPTION), (held.shift, SHIFT), (held.command, COMMAND)].into_iter().filter(|(is_held, _)| *is_held).map(|(_, bit)| bit).sum()
}

impl Shortcut {
    fn take(&mut self, options: u32) -> bool {
        // SAFETY: plain call; the handle is only used to give the shortcut back
        unsafe { RegisterEventHotKey(self.keys.code().into(), modifiers(self.keys.held()), HotKeyId { signature: OWN, id: self.id }, GetApplicationEventTarget(), options, &mut self.handle) == 0 }
    }

    fn give_back(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: a handle macOS gave, and only once
            unsafe { UnregisterEventHotKey(std::mem::replace(&mut self.handle, std::ptr::null_mut())) };
        }
    }
}

/// Whether each of them can be had. `None`: they are the same as before.
pub fn listen_for(wanted: Shortcuts) -> Option<[bool; 4]> {
    if ASKED.replace(wanted) == wanted {
        return None;
    }
    OURS.with_borrow_mut(|all| {
        all.drain(..).for_each(|mut s| s.give_back());
        Some(Command::ALL.map(|command| {
            let Some(keys) = wanted.get(command) else { return true };
            let mut new = Shortcut { id: command as u32, keys, handle: std::ptr::null_mut() };
            // While a menu is open `resume` does the rest
            let works = IS_PAUSED.get() || new.take(0);
            if works {
                all.push(new);
            }
            works
        }))
    })
}

/// What only macOS knows against these keys, which are none of ours.
pub fn check(keys: Keys) -> Option<Refused> {
    let mut trial = Shortcut { id: TRIAL, keys, handle: std::ptr::null_mut() };
    let is_free = trial.take(EXCLUSIVE);
    trial.give_back();
    (!is_free).then_some(Refused::Taken(keys))
}

/// Those that are down right now, whichever program gets to know of them.
pub fn down() -> Option<Result<Keys, Refused>> {
    let flags = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
    let is_held = |flag| flags.contains(flag);
    let held = Held {
        control: is_held(CGEventFlags::MaskControl),
        alt: is_held(CGEventFlags::MaskAlternate),
        shift: is_held(CGEventFlags::MaskShift),
        command: is_held(CGEventFlags::MaskCommand),
    };
    Keys::down(held, |code| CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, code))
}

/// For the time a menu is open. The menu knows the same keys; a shortcut would wait until it is closed, and then undo
/// what was chosen in the meantime.
pub fn pause() {
    IS_PAUSED.set(true);
    OURS.with_borrow_mut(|all| all.iter_mut().for_each(Shortcut::give_back));
}

/// Returns the numbers of those another program has taken meanwhile.
pub fn resume() -> Vec<u32> {
    IS_PAUSED.set(false);
    OURS.with_borrow_mut(|all| {
        let lost: Vec<u32> = all.iter_mut().filter(|s| s.handle.is_null()).filter_map(|s| (!s.take(0)).then_some(s.id)).collect();
        all.retain(|s| !lost.contains(&s.id));
        lost
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::tests::others;

    #[test]
    fn what_is_held_down_is_told_as_carbon_wants_it() {
        let held = |control, alt, shift, command| modifiers(Held { control, alt, shift, command });
        assert_eq!((held(false, false, true, true), held(false, true, false, true)), (0x300, 0x900)); // cmdKey 0x100, shiftKey 0x200, optionKey 0x800
        assert_eq!((held(true, false, false, false), held(false, false, false, false)), (0x1000, 0));
    }

    /// With keys nobody uses; nothing is pressed. As many calls as there are ways through it.
    #[test]
    fn an_open_menu_holds_back_what_is_asked_for_meanwhile() {
        let mut wanted = Shortcuts::NONE;
        wanted.set(Command::Next, Some(others(0)));
        assert_eq!(listen_for(wanted), Some([true; 4]));
        assert_eq!(listen_for(wanted), None);
        let is_held = || OURS.with_borrow(|all| all.iter().map(|s| !s.handle.is_null()).collect::<Vec<_>>());
        assert_eq!(is_held(), [true]);
        pause();
        wanted.set(Command::Previous, Some(others(1)));
        assert_eq!((listen_for(wanted), is_held()), (Some([true; 4]), vec![false, false]));
        assert!(resume().is_empty());
        assert_eq!(is_held(), [true, true]);
        assert_eq!(check(others(2)), None);
        assert_eq!((listen_for(Shortcuts::NONE), is_held()), (Some([true; 4]), vec![]));
    }
}
