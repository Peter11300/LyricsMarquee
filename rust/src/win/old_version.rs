//! The Electron version (1.x), which may still run from its ZIP. It knows nothing of our mutex: there would be two
//! bars, and both would write the settings.

use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Foundation::{CloseHandle, ERROR_TIMEOUT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE};

const LONGEST_END_MS: u32 = 5000;

/// The process of the Electron version whose files are in `dir`: Chromium makes a window with the name of the folder,
/// for its own second start to find.
fn find(dir: &HSTRING) -> Option<u32> {
    let mut process = 0;
    // SAFETY: plain calls; the strings live until they return
    unsafe {
        let window = FindWindowExW(Some(HWND_MESSAGE), None, w!("Chrome_MessageWindow"), dir).ok()?;
        GetWindowThreadProcessId(window, Some(&mut process));
        (process != 0 && process != GetCurrentProcessId()).then_some(process)
    }
}

/// It has no way to be asked from outside. Nothing is lost: it saves every change at once and swaps whole files in, and
/// its helpers end by themselves.
pub fn end(dir: &HSTRING) -> Result<()> {
    let Some(process) = find(dir) else { return Ok(()) };
    // SAFETY: the handle is closed once, after its last use
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, process)?;
        let result = TerminateProcess(handle, 0).and_then(|()| match WaitForSingleObject(handle, LONGEST_END_MS) {
            WAIT_OBJECT_0 => Ok(()),
            _ => Err(Error::from_hresult(ERROR_TIMEOUT.to_hresult())),
        });
        let _ = CloseHandle(handle);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::*;

    const FOLDER: &str = "LYRICSMARQUEE_TEST_FOLDER";

    /// Not a test: what the next one starts. Has the window of Chromium for a while.
    #[test]
    #[ignore]
    fn stands_in_for_the_electron_version() {
        let Some(dir) = std::env::var_os(FOLDER) else { return };
        unsafe extern "system" fn handle(window: windows::Win32::Foundation::HWND, message: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
            // SAFETY: passes on what was received
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        super::super::register_class(w!("Chrome_MessageWindow"), handle, WNDCLASS_STYLES(0)).unwrap();
        // SAFETY: the class was registered above
        let _window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("Chrome_MessageWindow"), &HSTRING::from(dir.as_os_str()), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn only_the_one_with_the_same_folder_is_ended() {
        let dirs = [crate::user_file::tests::TempDir::new(), crate::user_file::tests::TempDir::new()];
        let names = [0, 1].map(|i| HSTRING::from(dirs[i].0.as_os_str()));
        let mut others = [0, 1].map(|i: usize| {
            Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "win::old_version::tests::stands_in_for_the_electron_version"]).env(FOLDER, &dirs[i].0).spawn().unwrap()
        });
        let start = Instant::now();
        while names.iter().any(|name| find(name).is_none()) {
            assert!(start.elapsed() < Duration::from_secs(20), "the stand-ins did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        end(&names[0]).unwrap();
        let is_running = others.each_mut().map(|other| other.try_wait().unwrap().is_none());
        others[1].kill().unwrap();
        others.iter_mut().for_each(|other| drop(other.wait()));
        assert_eq!(is_running, [false, true]);
        end(&names[0]).unwrap(); // nobody there
    }
}
