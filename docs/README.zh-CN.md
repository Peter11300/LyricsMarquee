<p align="center">
  <strong>🌐 语言 / Language：</strong>
  <a href="../README.md">繁體中文</a> ·
  <a href="README.en.md">English</a> ·
  <a href="README.zh-CN.md"><strong>简体中文</strong></a> ·
  <a href="README.ja.md">日本語</a>
</p>

# LyricsMarquee ♫ — 免费跨平台桌面动态歌词

打开 **YouTube、Spotify、YouTube Music、Apple Music** 即可在桌面自动浮出同步歌词！  
**完全免费、免注册登录、支持 Windows & macOS、内置简中／繁中／英文／日文界面、支持 1～11 行与全屏歌词、看视频自动隐身不挡字幕，连有片头剧情的 YouTube MV 也能自动对齐。下载只有 2～3 MB，整天开着也不碍事。**

👉 **[官方网站：看演示视频与图文安装教程](https://peter11300.github.io/LyricsMarquee/zh-CN/)**

[![Download](https://img.shields.io/badge/下载最新版-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![Version](https://img.shields.io/github/v/release/Peter11300/LyricsMarquee?label=%E7%89%88%E6%9C%AC&color=10b981)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

<p align="center">
  <img src="../assets/demo.gif" alt="LyricsMarquee 演示 — 桌面悬浮／全屏歌词与 YouTube MV 自动对时" width="840" />
</p>

---

## 📥 3 步快速开始（无需懂编程）

前往 **[下载页面（Releases）](https://github.com/Peter11300/LyricsMarquee/releases/latest)** 选择你的系统：

### 🪟 Windows 10 / 11
1. 下载 **`LyricsMarquee-Setup-2.4.0.exe`**（推荐一键安装；绿色免安装版可下载 `LyricsMarquee-2.4.0-win.zip`）。
2. 双击自动安装（无需管理员权限），自动创建桌面图标并打开 **「快速设置中心」**。
3. **如 Windows 弹出蓝色保护提示**「Windows 已保护你的电脑」：这是个人免费开源软件未购买商业证书的正常提示，点击 **「更多信息」→「仍要运行」** 即可。
4. 打开 Spotify、Chrome / Edge（YouTube / YouTube Music）或 Apple Music 放歌即可自动显示歌词！

### 🍎 macOS 13 及以上（Apple 芯片 / Intel）
> macOS 11、12 请下载 [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0)。

1. 根据芯片下载对应安装包（或用 Homebrew 一行安装：`brew install --cask peter11300/tap/lyricsmarquee`）：
   - **Apple 芯片（M1 及以后）**：**`LyricsMarquee-2.4.0-arm64.dmg`**
   - **Intel 芯片 Mac**：**`LyricsMarquee-2.4.0-x64.dmg`**
2. 双击 `.dmg`，将 **LyricsMarquee** 拖入 **Applications（应用程序）** 文件夹。
3. **首次打开若提示无法验证开发者**：打开「系统设置 → 隐私与安全性」滑到底部点击 **「仍要打开」**（macOS 13、14 也可以右键点击 App → 打开）。
4. 首次检测 Spotify / Apple Music 时请允许自动化权限。*(可选：安装 `brew install media-control` 可启用浏览器精准时间轴同步。)*

---

## ✨ 核心亮点

- **很轻**：用 Rust 写成，歌词自己画，不附带一整个浏览器。在 Windows 上放歌、显示 5 行歌词时，内存不到 20 MB、处理器约 1～2%（单核心）；[测量方式与 Mac 的数字](../rust/README.md)。
- **四语界面（自动识别系统语言）**：支持 **简体中文、繁體中文、English、日本語**，随时一键切换。
- **自由调整行数与全屏歌词**：支持 **1 / 2 / 3 / 5 / 7 / 11 行** 与 **全屏滚动歌词**，双击桌面图标（Windows）或点击右上角菜单栏音符（macOS）随时调整。
- **零干扰体验**：默认**鼠标穿透**，不影响打字选字、看网页或玩游戏。
- **看视频自动隐藏**：自动跳过长视频（>12 分钟）、Vlog、开箱、教程，全屏看片自动隐身；快捷键 **`Ctrl + Shift + L`**（macOS 为 **`⇧⌘L`**）随时开关。
- **不用切回播放器**：播放／暂停 **`Ctrl + Alt + P`**（macOS 为 **`⌥⌘P`**）、上一首 **`Ctrl + Alt + PageUp`**（**`⌥⌘,`**）、下一首 **`Ctrl + Alt + PageDown`**（**`⌥⌘.`**），图标菜单里也有。播放器不支持时，歌词栏会告诉你。每一组按键都能在设置的“更多设置 → 快捷键”更换、停用或恢复默认。
- **YouTube MV 三层自动对时**：自动扣除 MV 片头与中段剧情（SponsorBlock ＋ 官方手动 CC ＋ 音频波形对齐；Windows 首次启动会在后台自动装好对时组件，macOS 运行 `brew install yt-dlp`）。
- **逐字上色，像 KTV 一样**：唱到哪个字就亮到哪个字，单行、多行和全屏都可以。**不是每首歌都有**：要有逐字数据的歌才会（目前约四分之一，热门歌较多），没有的歌保持整句显示，也可以在设置中心关掉。
- **外观自己搭配**：六种配色一键应用，也能自己调文字与背景颜色、浓度、圆角、粗细和字体，边调边看效果。
- **位置、宽度自己决定**：在设置中心点「拖动移动／调宽度」，按住歌词条拖到喜欢的位置、拉左右两侧调整宽度（双击侧边把手恢复自动宽度），再点「锁定位置」。
- **自动检查更新 & 开机自启**：发现新版本自动提醒，一键升级并保留所有设置与歌词缓存。

---

## ❓ 常见问题

- **怎么重新打开设置？** Windows 双击桌面的 **LyricsMarquee** 图标；macOS 点屏幕右上角的音符图标，选「设置…」。
- **找不到歌词，或抓错歌？** 在设置里点 **「手动搜索歌词」**，输入歌名或歌手，再从列出的版本里点一个；也可以导入自己的 `.lrc` 文件。选好会记住，下次播放这首歌会自动使用。
- **为什么有的歌词不会跟着唱？** 只有纯文字、没有每句时间的歌词，会整首慢慢往上滚。LRCLIB 没有的 MV，会改用唱片公司或歌手写在视频简介里的歌词，那也是纯文字，歌词栏会写明来源。
- **怎么卸载？** Windows 到「设置 → 应用 → 安装的应用」卸载 LyricsMarquee；macOS 从「应用程序」把它拖进废纸篓。

---

<details>
<summary>🛠️ 给开发者（点击展开）</summary>

整个程序用 Rust 写成，歌词与设置画面都是原生绘制，不带浏览器引擎。架构、打包方式与测量数字在 [`rust/README.md`](../rust/README.md)。

```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee/rust
cargo test      # 运行全部测试
cargo run       # 启动开发版
```

2.0.0 以前的 Electron 版源代码在标签 [`electron-final`](https://github.com/Peter11300/LyricsMarquee/tree/electron-final)。

### 致谢
- [LRCLIB](https://lrclib.net/) · [SponsorBlock](https://sponsor.ajay.app/) · [opencc-js](https://github.com/nk2028/opencc-js)
- 逐字歌词：[AMLL TTML DataBase](https://github.com/amll-dev/amll-ttml-db) · [LRCLIB](https://lrclib.net/) · [Unison](https://unison.betterlyrics.org)（使用时会标示 Unison 与投稿者）

</details>

## License

[MIT](../LICENSE)
