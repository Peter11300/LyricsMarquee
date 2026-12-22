#![windows_subsystem = "windows"]

fn main() {
    #[cfg(windows)]
    lyrics_marquee::win::run();
}
