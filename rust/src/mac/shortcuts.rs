//! Shortcuts that work whatever program has the keyboard. Only Carbon has them without asking for more rights.

use std::ffi::c_void;

const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const PRESSED: u32 = 5;
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const OWN: u32 = u32::from_be_bytes(*b"LyMq");

pub const COMMAND: u32 = 1 << 8;
pub const SHIFT: u32 = 1 << 9;
pub const OPTION: u32 = 1 << 11;
// ponytail: places on the keyboard, so on a Dvorak keyboard they are other letters
pub const KEY_L: u32 = 37;
pub const KEY_P: u32 = 35;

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

/// `on_press` gets the number the shortcut was registered with. On the main thread.
pub fn listen(on_press: fn(u32)) {
    let kind = EventType { class: KEYBOARD, kind: PRESSED };
    // SAFETY: the handler and the function live as long as the program
    unsafe { InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &kind, on_press as *mut c_void, std::ptr::null_mut()) };
}

/// False when it cannot be had.
pub fn register(id: u32, key: u32, modifiers: u32) -> bool {
    let mut shortcut = std::ptr::null_mut();
    // SAFETY: plain call; the shortcut stays until the program ends
    unsafe { RegisterEventHotKey(key, modifiers, HotKeyId { signature: OWN, id }, GetApplicationEventTarget(), 0, &mut shortcut) == 0 }
}
