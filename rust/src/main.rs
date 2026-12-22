#![windows_subsystem = "windows"]

fn main() {
    #[cfg(windows)]
    lyrics_marquee::win::run();
    #[cfg(target_os = "macos")]
    lyrics_marquee::mac::run();
}
