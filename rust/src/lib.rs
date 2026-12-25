//! LyricsMarquee: everything that does not need a window. The program itself is `main.rs`.
pub mod app;
pub mod appearance;
pub mod chinese;
pub mod geometry;
pub mod http;
pub mod i18n;
pub mod lrc_file;
pub mod lyrics_service;
pub mod mv_sync;
pub mod offsets;
pub mod overlay;
pub mod paint;
pub mod panel;
pub mod picks;
pub mod play_pause;
pub mod reader;
pub mod settings;
pub mod shortcuts;
pub mod storage;
#[cfg(test)]
mod testing;
pub mod text;
pub mod timeline;
#[cfg(test)]
mod title_tests;
pub mod title_cleaner;
pub mod track_parser;
pub mod types;
pub mod update;
pub mod user_file;
pub mod util;
pub mod word_lyrics;
#[cfg(windows)]
pub mod win;
#[cfg(target_os = "macos")]
pub mod mac;
