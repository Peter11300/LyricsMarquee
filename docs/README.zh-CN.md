<p align="center">
  <strong>🌐 语言 / Language：</strong>
  <a href="../README.md">繁體中文</a> ·
  <a href="README.en.md">English</a> ·
  <a href="README.zh-CN.md"><strong>简体中文</strong></a> ·
  <a href="README.ja.md">日本語</a>
</p>

# LyricsMarquee ♫ — 免费跨平台桌面动态歌词

打开 **YouTube、Spotify、YouTube Music、Apple Music** 即可在桌面自动浮出同步歌词！  
**完全免费、免注册登录、支持 Windows & macOS、内置简中／繁中／英文／日文界面、支持 1～11 行与全屏歌词、看视频自动隐身不挡字幕，连有片头剧情的 YouTube MV 也能自动对齐。**

[![Download](https://img.shields.io/badge/下载最新版-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

<p align="center">
  <img src="../assets/demo.gif" alt="LyricsMarquee 演示 — 桌面悬浮／全屏歌词与 YouTube MV 自动对时" width="840" />
</p>

---

## 📥 3 步快速开始（无需懂编程）

前往 **[下载页面（Releases）](https://github.com/Peter11300/LyricsMarquee/releases/latest)** 选择你的系统：

### 🪟 Windows 10 / 11
1. 下载 **`LyricsMarquee-Setup-2.1.0.exe`**（推荐一键安装；绿色免安装版可下载 `LyricsMarquee-2.1.0-win.zip`）。
2. 双击自动安装（无需管理员权限），自动创建桌面图标并打开 **「快速设置中心」**。
3. **如 Windows 弹出蓝色保护提示**「Windows 已保护你的电脑」：这是个人免费开源软件未购买商业证书的正常提示，点击 **「更多信息」→「仍要运行」** 即可。
4. 打开 Spotify、Chrome / Edge（YouTube / YouTube Music）或 Apple Music 放歌即可自动显示歌词！

### 🍎 macOS 13 及以上（Apple Silicon M1–M4 / Intel）
> macOS 11、12 请下载 [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0)。

1. 根据芯片下载对应安装包：
   - **M1 / M2 / M3 / M4 芯片**：**`LyricsMarquee-2.1.0-arm64.dmg`**
   - **Intel 芯片 Mac**：**`LyricsMarquee-2.1.0-x64.dmg`**
2. 双击 `.dmg`，将 **LyricsMarquee** 拖入 **Applications（应用程序）** 文件夹。
3. **首次打开若提示无法验证开发者**：打开「系统设置 → 隐私与安全性」滑到底部点击 **「仍要打开」**（或右键点击 App → 打开）。
4. 首次检测 Spotify / Apple Music 时请允许自动化权限。*(可选：安装 `brew install media-control` 可启用浏览器精准时间轴同步。)*

---

## ✨ 核心亮点

- **四语界面（自动识别系统语言）**：支持 **简体中文、繁體中文、English、日本語**，随时一键切换。
- **自由调整行数与全屏歌词**：支持 **1 / 2 / 3 / 5 / 7 / 11 行** 与 **全屏滚动歌词**，双击桌面图标（Windows）或点击右上角菜单栏音符（macOS）随时调整。
- **零干扰体验**：默认**鼠标穿透**，不影响打字选字、看网页或玩游戏。
- **看视频自动隐藏**：自动跳过长视频（>12 分钟）、Vlog、开箱、教程，全屏看片自动隐身；快捷键 **`Ctrl + Shift + L`**（macOS 为 **`⌘ + ⇧ + L`**）随时开关。
- **YouTube MV 三层自动对时**：自动扣除 MV 片头与中段剧情（SponsorBlock ＋ 官方手动 CC ＋ 音频波形对齐；Windows 首次启动会在后台自动装好对时组件，macOS 运行 `brew install yt-dlp ffmpeg`）。
- **逐字上色，像 KTV 一样**：唱到哪个字就亮到哪个字，单行、多行和全屏都可以。**不是每首歌都有**：要有逐字数据的歌才会（目前约四分之一，热门歌较多），没有的歌保持整句显示，也可以在设置中心关掉。
- **外观自己搭配**：六种配色一键应用，也能自己调文字与背景颜色、浓度、圆角、粗细和字体，边调边看效果。
- **位置、宽度自己决定**：在设置中心点「拖动移动／调宽度」，按住歌词条拖到喜欢的位置、拉左右两侧调整宽度（双击侧边把手恢复自动宽度），再点「锁定位置」。
- **自动检查更新 & 开机自启**：发现新版本自动提醒，一键升级并保留所有设置与歌词缓存。

## License

[MIT](../LICENSE)
