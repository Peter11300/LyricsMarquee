<p align="center">
  <strong>🌐 言語 / Language：</strong>
  <a href="../README.md">繁體中文</a> ·
  <a href="README.en.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md"><strong>日本語</strong></a>
</p>

# LyricsMarquee ♫ — 無料・クロスプラットフォーム対応デスクトップ同期歌詞

**YouTube・Spotify・YouTube Music・Apple Music** を再生するだけで、デスクトップに同期歌詞を自動表示！  
**完全無料・ログイン不要・Windows & macOS 対応・日本語／英語／繁體中文／简体中文の 4 言語対応・1〜11 行＆全画面スクロール歌詞・動画視聴時の自動非表示・YouTube 公式 MV 自動タイミング補正を搭載。ダウンロードは 2〜3 MB、一日中動かしていても軽いままです。**

👉 **[公式サイト：デモ動画と画像つきの手順](https://peter11300.github.io/LyricsMarquee/ja/)**

[![Download](https://img.shields.io/badge/最新版ダウンロード-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![Version](https://img.shields.io/github/v/release/Peter11300/LyricsMarquee?label=%E3%83%90%E3%83%BC%E3%82%B8%E3%83%A7%E3%83%B3&color=10b981)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

<p align="center">
  <img src="../assets/demo.en.gif" alt="LyricsMarquee デモ — デスクトップ同期歌詞＆YouTube MV 自動補正" width="840" />
</p>

---

## 📥 かんたんインストール（プログラミング知識不要）

**[リリースページ（Releases）](https://github.com/Peter11300/LyricsMarquee/releases/latest)** からお使いの OS 用ファイルをダウンロードしてください：

### 🪟 Windows 10 / 11
1. **`LyricsMarquee-Setup-2.4.0.exe`** をダウンロード（ワンクリックインストーラー推奨。ポータブル版は `LyricsMarquee-2.4.0-win.zip`）。
2. ダブルクリックで数秒で自動インストール（管理者権限不要）、デスクトップアイコンを作成し **「クイック設定センター」** が開きます。
3. **「Windows によって PC が保護されました」と表示された場合**：個人の無料オープンソースソフトのため商用署名がありません。**「詳細情報」→「実行」** をクリックしてください。
4. Spotify、Chrome / Edge（YouTube / YouTube Music）、Apple Music で曲を再生すると歌詞が自動表示されます！

### 🍎 macOS 13 以降（Apple シリコン / Intel）
> macOS 11・12 では [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0) をダウンロードしてください。

1. Mac のチップに合わせてダウンロード（Homebrew なら `brew install --cask peter11300/tap/lyricsmarquee`）：
   - **Apple シリコン（M1 以降）**：**`LyricsMarquee-2.4.0-arm64.dmg`**
   - **Intel Mac**：**`LyricsMarquee-2.4.0-x64.dmg`**
2. `.dmg` を開き、**LyricsMarquee** を **Applications** フォルダへドラッグします。
3. **初回起動時に未署名警告が出た場合**：「システム設定 → プライバシーとセキュリティ」の下部から **「このまま開く」** を押してください。
4. 初回に Spotify / Apple Music のオートメーション権限を求められたら **「許可」** を選択してください。*(ブラウザの高精度同期には `brew install media-control` がおすすめです。)*

---

## ✨ 主な機能

- **軽い**：Rust で書かれていて、歌詞は自分で描き、ブラウザを丸ごと抱えていません。Windows で曲を流して歌詞を 5 行表示したとき、メモリは 20 MB 未満、CPU は 1 コアの 1〜2% です（[測り方と Mac の数値](../rust/README.md)、中国語）。
- **4 言語対応（システム言語を自動検出）**：**日本語・English・繁體中文・简体中文** を設定画面からワンクリックで切替可能。
- **行数カスタマイズ＆全画面歌詞**：**1 / 2 / 3 / 5 / 7 / 11 行** と **全画面スクロール歌詞** に対応。
- **作業・日本語入力を邪魔しない**：クリック透過＆フォーカスを奪わない設計で、タイピングや変換候補を妨害しません。
- **動画視聴時は自動で非表示**：長尺動画（12 分超）・Vlog・解説動画・全画面映画やゲーム時は自動で隠れます。**`Ctrl + Shift + L`**（macOS は **`⇧⌘L`**）でいつでも切替。
- **プレーヤーに戻らず操作**：再生／一時停止は **`Ctrl + Alt + P`**（macOS は **`⌥⌘P`**）、前の曲は **`Ctrl + Alt + PageUp`**（**`⌥⌘,`**）、次の曲は **`Ctrl + Alt + PageDown`**（**`⌥⌘.`**）。アイコンのメニューからも操作できます。プレーヤーが対応していないときは歌詞バーに表示されます。どのキーも「その他の設定 → ショートカット」で変更・無効化・標準に戻すことができます。
- **YouTube MV 自動タイミング補正**：イントロ劇や曲中ドラマがある公式 MV も SponsorBlock・公式字幕・音声波形解析の 3 層で自動同期（Windows は初回起動時に同期用コンポーネントをバックグラウンドで自動導入、macOS は `brew install yt-dlp`）。
- **歌に合わせて一文字ずつ色づけ**：1 行でも複数行・全画面でも、カラオケのように歌われた文字から明るくなります。**すべての曲ではありません**：文字ごとのデータがある曲だけで（今のところ 4 分の 1 ほど、人気曲ほど多め）、データがない曲は行単位で表示し、設定でオフにもできます。
- **見た目も自由に**：6 種類の配色をワンクリックで適用。文字や背景の色、濃さ、角の丸み、太さ、フォントもプレビューを見ながら変更できます。
- **位置も幅も自由に**：設定で「移動・幅調整」を選び、歌詞バーをドラッグして移動、左右の端を引いて幅を調整（端のハンドルをダブルクリックで自動幅に戻る）、最後にロックします。
- **自動アップデート＆自動起動**：新バージョン公開時に自動通知し、設定とキャッシュを保持したまま更新できます。

---

## ❓ よくある質問

- **設定をもう一度開くには？** Windows はデスクトップの **LyricsMarquee** アイコンをダブルクリック、macOS は画面右上の音符アイコンから「設定…」を選びます。
- **歌詞が見つからない、違う曲になる** 設定の **「手動検索」** で曲名やアーティスト名を入力し、表示されたバージョンから選んでください。手持ちの `.lrc` ファイルも読み込めます。選んだ歌詞は記憶され、次にその曲を再生したときも使われます。
- **歌に合わせて進まない歌詞があるのはなぜ？** 行ごとの時間がない文字だけの歌詞は、全体がゆっくり上へ流れます。LRCLIB にない MV では、レーベルやアーティストが動画の概要欄に書いた歌詞を使います。これも文字だけで、どこから取得したかを歌詞バーに表示します。
- **アンインストールするには？** Windows は「設定 → アプリ → インストールされているアプリ」で LyricsMarquee を削除、macOS は「アプリケーション」からゴミ箱へドラッグします。

---

<details>
<summary>🛠️ 開発者向け（クリックで展開）</summary>

すべて Rust で書かれ、ブラウザエンジンを使わずに描画しています。構成・パッケージ作成・測定値は [`rust/README.md`](../rust/README.md)（中国語）にあります。

```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee/rust
cargo test      # すべてのテストを実行
cargo run       # 開発版を起動
```

2.0.0 より前の Electron 版のソースはタグ [`electron-final`](https://github.com/Peter11300/LyricsMarquee/tree/electron-final) にあります。

### 謝辞
- [LRCLIB](https://lrclib.net/) · [SponsorBlock](https://sponsor.ajay.app/) · [opencc-js](https://github.com/nk2028/opencc-js)
- 一文字ずつの歌詞：[AMLL TTML DataBase](https://github.com/amll-dev/amll-ttml-db) · [LRCLIB](https://lrclib.net/) · [Unison](https://unison.betterlyrics.org)（使用時は Unison と投稿者を表示します）

</details>

## License

[MIT](../LICENSE)
