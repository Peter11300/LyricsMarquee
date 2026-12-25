# LyricsMarquee 2（Rust 版，Windows 與 macOS）

整個程式用 Rust 重寫：歌詞、設定、搜尋視窗都是原生繪製，沒有 HTML／JavaScript，也不帶瀏覽器引擎。
設定檔、歌詞快取、逐首時間微調沿用 Electron 版的同一個資料夾與格式（Windows：`%APPDATA%\lyrics-marquee`；macOS：`~/Library/Application Support/lyrics-marquee`），兩版可以互相切換（先結束其中一版再開另一版）。
使用者選的歌詞連內容存在同一個資料夾的 `picked-lyrics.json`（標題＋頻道＋長度對到一份），不是快取，刪掉就沒了。
macOS 版需要 macOS 13 以上，設計說明在 [`docs/2026-12-22-macos.md`](docs/2026-12-22-macos.md)。
推送 `v*` 標籤時由 `release.yml` 一起發佈兩個平台，版本號共用，標籤和 `Cargo.toml` 的版本號不同會中止。發佈後會自動更新 `homebrew-tap` 的版本與校驗碼。

| Windows，2026-12-22 在同一台電腦量測 | Rust 2.0.0 | Electron 1.5.1 |
|---|---|---|
| 安裝後大小 | 4.5 MB | 252 MB |
| 記憶體（5 行歌詞、逐字上色） | 12～18 MB | 227 MB |
| 播放中 CPU（單核心），5 行 | 3～4% | 22% |
| 播放中 CPU（單核心），全螢幕歌詞 | 18% | 28% |

記憶體是所有處理程序的私有工作集；CPU 是啟動 15 秒後、播放同一首歌 18 秒的平均，不含顯示卡。
2026-12-23 改成只重畫有變的部分後，同一台電腦以週期計數量測（各兩次）：5 行 3.3% → 0.8%，全螢幕歌詞 13% → 2.2%。

| macOS（Apple Silicon），2026-12-22 在同一台電腦量測 | Rust 2.0.0 | Electron 1.5.1 |
|---|---|---|
| 安裝後大小 | 4.4 MB | 223 MB |
| 記憶體，播放中（2 行歌詞、逐字上色） | 37 MB | 308 MB |
| 記憶體，沒在播歌 | 21 MB | 193 MB |
| CPU（單核心），播放中，2 行 | 3% | 15% |
| CPU（單核心），播放中，5 行 | 13% | 未量測 |
| CPU（單核心），沒在播歌 | 0.1% | 1.1% |
| CPU（單核心），全螢幕歌詞 | 27% | 未量測 |

記憶體是所有處理程序的 footprint 合計，含 `media-control`。量測時電腦正忙著編譯其他專案，CPU 數字只適合互相比較；不含視窗伺服器與顯示卡。

## 開發

Windows 需要 Rust（`x86_64-pc-windows-gnu`）與 MinGW-w64（`gcc`、`windres`）；macOS 需要 Rust 與 Xcode 命令列工具。

```bash
cargo test                      # 全部測試
cargo run                       # 開發版
bash -c 'LYRICSMARQUEE_DATA_DIR=/c/temp/lm cargo run'   # 用另外的設定資料夾，不動到平常用的設定
pwsh installer/build.ps1        # 安裝檔與免安裝 ZIP，放在 target/dist（另需 Node.js 與 NSIS 3）
pwsh installer/build.ps1 -Trial # 用別的名稱與資料夾的安裝檔，試裝時不影響已安裝的版本
installer/build-mac.sh          # macOS 的 .app 與 .dmg，放在 target/dist（另需 Node.js）
```

沒有真的在播歌時，Windows 可以用假播放器試：`cargo run --example fake_player -- 晴天 周杰倫 269 30 60`。
畫一格要多久：`cargo test --release --lib cost -- --ignored --nocapture`。所有事件的四步順序（約 7 分鐘）：`cargo test --release --lib orders_of_four -- --ignored`。

推送到 `main` 或對 `main` 開 PR 時，GitHub Actions（`.github/workflows/rust.yml`）會跑全部測試、建出安裝檔與 ZIP，再用已發佈的 1.5.1 實際升級一次（`installer/upgrade-test.ps1`，只在 CI 上跑），檔案可從該次執行的 Artifacts 下載。
macOS 的在 `.github/workflows/rust-mac.yml`：全部測試、兩種處理器的 `.dmg`，再用已發佈的 Electron 2.0.0 實際換一次（`installer/upgrade-test-mac.sh`，只在 CI 上跑）。

## 程式怎麼分工

| 位置 | 內容 |
|---|---|
| `src/app/` | 狀態機：收到事件（換歌、查到歌詞、按下選單）後決定要做什麼；不碰視窗也不碰網路 |
| `src/win/` | 視窗、系統匣、媒體偵測、螢幕報讀；只有這裡呼叫 Windows |
| `src/mac/` | 同樣的工作，只有這裡呼叫 macOS |
| `src/overlay.rs`、`src/panel.rs` | 歌詞列與設定畫面的內容 |
| `src/paint.rs`、`src/text.rs` | 畫圖形與文字 |
| `src/track_parser.rs`、`src/title_cleaner.rs` | 從影片標題認出歌名與歌手 |
| `src/lyrics_service.rs`、`src/word_lyrics/` | 找歌詞、找逐字時間 |
| `src/mv_sync/` | MV 對時 |
| `src/app/picking.rs`、`src/picks.rs`、`src/lrc_file.rs` | 使用者自己選的歌詞：搜尋視窗的清單、記住哪首歌用哪一份、讀 `.lrc` 檔 |

## 已知答案的測試

`tests/fixtures/` 是標題解析、繁簡轉換、歌詞評分與解析的上萬筆已知答案，最初由 JavaScript 版（2.0.0 以前）產生，`cargo test` 會逐筆比對。
刻意改了規則時，把環境變數 `BLESS` 設成 `1` 跑一次測試：測試會失敗並列出每一筆差異，同時更新答案檔。看過差異、拿掉變數再跑一次，通過後連同規則一起提交（`tests/golden/mod.rs`）。
MV 對時的答案（`mv_sync.json`）是數值計算的結果，沒有自動更新，要改就直接編輯。
`tests/data/` 是人工標註的真實標題：讀對的數量變多時，調高 `src/title_tests.rs` 的 `AT_LEAST`。

## 還沒驗證的部分

- 多螢幕插拔、不同縮放比例之間移動、實際的螢幕報讀軟體
- MSVC 工具鏈
- macOS：選歌詞版本與匯入 `.lrc` 的視窗只檢查過編譯，還沒在真機上打開過
- macOS：真的 Spotify／Apple Music／瀏覽器、用滑鼠拖曳歌詞列、實際按下全域快捷鍵、多螢幕、Intel 實機、登入時啟動；選單列與 Dock 都設成自動隱藏時，放到最大的視窗會被當成全螢幕
- macOS：沒有開發者憑證，下載後第一次開啟要到「系統設定 → 隱私權與安全性」按「仍要打開」
