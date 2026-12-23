<p align="center">
  <strong>🌐 言語 / Language：</strong>
  <a href="../README.md">繁體中文</a> ·
  <a href="README.en.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md"><strong>日本語</strong></a>
</p>

# LyricsMarquee ♫ — 無料・クロスプラットフォーム対応デスクトップ同期歌詞

**YouTube・Spotify・YouTube Music・Apple Music** を再生するだけで、デスクトップに同期歌詞を自動表示！  
**完全無料・ログイン不要・Windows & macOS 対応・日本語／英語／繁體中文／简体中文の 4 言語対応・1〜11 行＆全画面スクロール歌詞・動画視聴時の自動非表示・YouTube 公式 MV 自動タイミング補正を搭載。**

[![Download](https://img.shields.io/badge/最新版ダウンロード-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

<p align="center">
  <img src="../assets/demo.en.gif" alt="LyricsMarquee デモ — デスクトップ同期歌詞＆YouTube MV 自動補正" width="840" />
</p>

---

## 📥 かんたんインストール（プログラミング知識不要）

**[リリースページ（Releases）](https://github.com/Peter11300/LyricsMarquee/releases/latest)** からお使いの OS 用ファイルをダウンロードしてください：

### 🪟 Windows 10 / 11
1. **`LyricsMarquee-Setup-2.1.0.exe`** をダウンロード（ワンクリックインストーラー推奨。ポータブル版は `LyricsMarquee-2.1.0-win.zip`）。
2. ダブルクリックで数秒で自動インストール（管理者権限不要）、デスクトップアイコンを作成し **「クイック設定センター」** が開きます。
3. **「Windows によって PC が保護されました」と表示された場合**：個人の無料オープンソースソフトのため商用署名がありません。**「詳細情報」→「実行」** をクリックしてください。
4. Spotify、Chrome / Edge（YouTube / YouTube Music）、Apple Music で曲を再生すると歌詞が自動表示されます！

### 🍎 macOS 13 以降（Apple Silicon M1–M4 / Intel）
> macOS 11・12 では [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0) をダウンロードしてください。

1. Mac のチップに合わせてダウンロード：
   - **Apple Silicon（M1 / M2 / M3 / M4）**：**`LyricsMarquee-2.1.0-arm64.dmg`**
   - **Intel Mac**：**`LyricsMarquee-2.1.0-x64.dmg`**
2. `.dmg` を開き、**LyricsMarquee** を **Applications** フォルダへドラッグします。
3. **初回起動時に未署名警告が出た場合**：「システム設定 → プライバシーとセキュリティ」の下部から **「このまま開く」** を押してください。
4. 初回に Spotify / Apple Music のオートメーション権限を求められたら **「許可」** を選択してください。*(ブラウザの高精度同期には `brew install media-control` がおすすめです。)*

---

## ✨ 主な機能

- **4 言語対応（システム言語を自動検出）**：**日本語・English・繁體中文・简体中文** を設定画面からワンクリックで切替可能。
- **行数カスタマイズ＆全画面歌詞**：**1 / 2 / 3 / 5 / 7 / 11 行** と **全画面スクロール歌詞** に対応。
- **作業・日本語入力を邪魔しない**：クリック透過＆フォーカスを奪わない設計で、タイピングや変換候補を妨害しません。
- **動画視聴時は自動で非表示**：長尺動画（12 分超）・Vlog・解説動画・全画面映画やゲーム時は自動で隠れます。**`Ctrl + Shift + L`**（macOS は **`⌘ + ⇧ + L`**）でいつでも切替。
- **YouTube MV 自動タイミング補正**：イントロ劇や曲中ドラマがある公式 MV も SponsorBlock・公式字幕・音声波形解析の 3 層で自動同期（Windows は初回起動時に同期用コンポーネントをバックグラウンドで自動導入、macOS は `brew install yt-dlp ffmpeg`）。
- **歌に合わせて一文字ずつ色づけ**：1 行でも複数行・全画面でも、カラオケのように歌われた文字から明るくなります。**すべての曲ではありません**：文字ごとのデータがある曲だけで（今のところ 4 分の 1 ほど、人気曲ほど多め）、データがない曲は行単位で表示し、設定でオフにもできます。
- **見た目も自由に**：6 種類の配色をワンクリックで適用。文字や背景の色、濃さ、角の丸み、太さ、フォントもプレビューを見ながら変更できます。
- **位置も幅も自由に**：設定で「移動・幅調整」を選び、歌詞バーをドラッグして移動、左右の端を引いて幅を調整（端のハンドルをダブルクリックで自動幅に戻る）、最後にロックします。
- **自動アップデート＆自動起動**：新バージョン公開時に自動通知し、設定とキャッシュを保持したまま更新できます。

## License

[MIT](../LICENSE)
