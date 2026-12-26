// 從 docs/index.html（繁體中文）產生其他語言的頁面：node scripts/website.mjs
// 每次改 index.html（包括發版後換下載連結）都要執行一次，再一起提交。
//
// index.html 裡的 data-i="key" 換掉元素的內容，data-i-<屬性>="key" 換掉那個屬性。
// 少翻譯、多翻譯、連到不存在的檔案都會中止，不會寫出半成品。
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SITE = 'https://peter11300.github.io/LyricsMarquee/';
const DOCS = join(dirname(fileURLToPath(import.meta.url)), '..', 'docs');
const PAGES = {
  'zh-CN': { tag: 'zh-Hans', locale: 'zh_CN' },
  en: { tag: 'en', locale: 'en_US' },
  ja: { tag: 'ja', locale: 'ja_JP' },
};
const LOCALES = ['zh_TW', ...Object.values(PAGES).map((p) => p.locale)];

const COPY = {
  'zh-CN': {
    metaTitle: 'LyricsMarquee 桌面歌词 — Spotify、YouTube 免费同步歌词',
    metaDesc: '免费的桌面歌词软件，支持 Windows 与 Mac。在 Spotify、YouTube、YouTube Music 或 Apple Music 放歌，桌面就会出现跟着唱的动态歌词。下载只有 2～3 MB，不用注册，MV 也会自动对时。',
    lightH: '很轻，开着也不碍事',
    lightLead: '歌词是程序自己画的，没有附带一整个浏览器，所以整天开着也占不了多少资源。',
    lDl: '下载大小',
    lMem: '放歌时的内存',
    lCpu: '放歌时的处理器占用',
    fwDl: '约 2 MB',
    fwMem: '不到 20 MB',
    fwCpu: '1～2%',
    fmDl: '约 3 MB',
    fmMem: '约 40 MB',
    fmCpu: '约 3%',
    fwNote: '在一台 Windows 电脑上放歌、显示 5 行歌词时测到的，处理器以单个核心计算。<a href="https://github.com/Peter11300/LyricsMarquee/blob/main/rust/README.md">怎么测的</a>',
    fmNote: '在一台 Apple 芯片的 Mac 上放歌、显示 2 行歌词时测到的，处理器以单个核心计算。<a href="https://github.com/Peter11300/LyricsMarquee/blob/main/rust/README.md">怎么测的</a>',
    q6: '为什么有的歌词不会跟着唱？',
    a6: '歌词主要来自 LRCLIB，大多有每一句的时间。只有纯文字的歌会整首慢慢往上滚，没办法逐句对准。LRCLIB 没有的 MV，会改用唱片公司或歌手写在视频简介里的歌词，那也是纯文字，歌词栏会写明来源。',
    navStart: '开始使用', navFaq: '常见问题',
    title: '打开音乐，歌词就<span class="marker">安静浮现</span>',
    lead: '在 Spotify、YouTube、YouTube Music 或 Apple Music 放歌，桌面上就会出现跟着唱的歌词。免费，不用注册。',
    dlWin: '下载 Windows 版', dlArm: '下载 Mac 版（Apple 芯片）', dlIntel: 'Intel 芯片', portable: '免安装版 ZIP', toMac: '我用 Mac', toWin: '我用 Windows',
    chip: '不确定芯片？点左上角苹果菜单 →“关于本机”', demoNote: '歌词栏是 App 的真实画面，歌曲仅供演示。逐字上色不是每首歌都有，要有逐字数据的歌才会。', pause: '暂停', play: '播放演示',
    startH: '三步开始用', startLead: '装好就能用，不需要先设置任何东西。',
    w1h: '下载，双击安装', w1p: '点上面的“下载 Windows 版”，再双击下载好的文件。几秒就装好，不需要管理员权限。',
    w1nH: '出现蓝色的“Windows 已保护你的电脑”？', w1nP: '点“更多信息”，再点“仍要运行”。这是免费的个人作品，没有购买商业签名，所以 Windows 会先提醒你。代码和打包过程都公开在 GitHub。',
    m1h: '下载，拖进“应用程序”', m1p: '打开下载好的 .dmg，把 LyricsMarquee 拖进“应用程序”文件夹，再从那里打开。',
    m1nH: 'macOS 不让你打开？', m1nP: '到“系统设置 → 隐私与安全性”，滚到最下面点“仍要打开”。这是免费的个人作品，没有购买商业签名，所以 macOS 会先拦下来。',
    brewH: '习惯用 Homebrew？', copy: '复制', copied: '已复制',
    s2h: '点“开始使用”', w2p: '第一次打开只有这一个画面，点绿色按钮就好。“MV 歌词对时组件”会自己在后台装好，不用等它。',
    m2p: '第一次打开只有一个画面，点绿色按钮就好。如果 macOS 问能不能控制 Spotify 或“音乐”，请点“允许”，这样才知道你在听哪首歌。',
    s3h: '放一首歌', s3p: '用 Spotify 或在浏览器打开 YouTube，歌词会自己出现在屏幕下方。鼠标可以直接点到歌词后面的东西，打字也不受影响。',
    m3nH: '常在 Mac 的浏览器看 MV？', m3nP: '多装这两个组件，浏览器的播放时间会更准，有剧情的 MV 也对得上：',
    useH: '常用操作', keyP: '先记这一个就够：', keyP2: '隐藏歌词，再按一次叫回来。',
    u1h: '打开设置', u1w: '双击桌面的 LyricsMarquee 图标。或点右下角的音符图标（看不到就先点 <b>^</b>），选“设置…”。', u1m: '点屏幕右上角的音符图标，选“设置…”。',
    u2h: '换行数、字体、外观', u2p: '在设置的“更多设置”里点一下就换，歌词会马上变给你看。可以选 1 到 11 行，或让歌词铺满整个屏幕。',
    u3h: '歌词太快或太慢', u3p: '点音符图标 →“歌词时间微调”，每次提前或延后 0.5 秒。每首歌会分开记住。',
    u4h: '找不到歌词，或抓错歌', u4p: '在设置里点“手动搜索歌词”，输入歌名和歌手，再从列出的版本里点一个。也可以导入自己的 .lrc 文件。选好会记住，下次播放这首歌会自动使用。',
    keyPlay: '播放或暂停正在播的歌，不用切回播放器。', keySkip: '上一首、下一首。按键不顺手，可以在设置的“更多设置”里更换。', u6h: '像 KTV 一样逐字上色', u6p: '<b>不是每首歌都有：</b>要有人做过逐字数据的歌才会逐字上色，目前大约四分之一的歌有，热门歌比较多。有的话，唱到哪个字就亮到哪个字，单行、多行和全屏都可以；没有的歌照常整句显示。不喜欢的话，点音符图标 →“显示偏好设置”，取消“逐字上色（像 KTV）”。',
    u5h: '搬到别的位置，或改宽度', u5p: '在设置里点“拖动移动／调宽度”。按住歌词栏拖到想要的地方，拉左右两侧的绿色把手改宽度，最后点“锁定位置”。',
    faqH: '常见问题', q1: '歌词没有出现？',
    a1: '以下情况歌词栏会自动收起来，避免挡到你：<ul><li>视频不像歌曲（教程、Vlog 等），或长度超过 12 分钟</li><li>正在全屏看视频或玩游戏</li><li>这首歌找不到歌词</li></ul>都不是的话，按一次快捷键，确认歌词没有被隐藏。不想自动收起，可以在“更多设置”关掉。',
    q2: 'MV 的歌词对不上？', a2: 'MV 常有片头或中段剧情，App 会自动找出歌声从哪里开始，第一次播放需要一点时间。还是对不上的话，先到设置确认“MV 歌词对时组件”显示已启用（Mac 要自己安装，见上面第 3 步），再用“歌词时间微调”调整。也欢迎<a href="https://github.com/Peter11300/LyricsMarquee/issues/new/choose">反馈是哪支 MV</a>。',
    q3: '支持哪些播放器？', a3: 'Spotify、Apple Music，以及在浏览器播放的 YouTube 和 YouTube Music。浏览器在 Windows 支持 Chrome、Edge、Firefox，在 Mac 支持 Chrome、Edge、Safari、Arc、Brave。',
    q4: '会收集我的数据吗？', a4: '不用账号，我们也没有收集数据的服务器。为了找歌词，App 会把歌名、歌手这类歌曲信息发到 LRCLIB，找逐字歌词时也可能发到 Unison，或从 GitHub 下载 AMLL 的歌词文件；对准 MV 时会查询 YouTube 和 SponsorBlock；检查更新时会连到 GitHub。',
    q5: '怎么卸载？', a5w: '到 Windows“设置 → 应用 → 安装的应用”，找到 LyricsMarquee 点卸载。', a5m: '先从音符图标选“退出 LyricsMarquee”，再把它从“应用程序”拖进废纸篓。',
    foot: 'MIT 许可，免费开源 · 作者 <a href="https://loneworkman.com/">Lone Workman</a>', footRel: '所有版本', footIssue: '反馈问题',
    altDemo: '演示视频：放歌后歌词出现并逐字上色、打字不受影响、MV 片头时歌词等待、切换行数', altStart: '第一次打开的画面，中间是“开始使用”按钮', altSettings: '设置画面，可选歌词行数、外观、位置与字体大小',
    altMove: '解锁后的歌词栏，左右有绿色把手，右上角是“锁定位置”按钮',
  },
  en: {
    metaTitle: 'LyricsMarquee — Free desktop lyrics for Spotify, YouTube and Apple Music',
    metaDesc: 'Free desktop lyrics for Windows and Mac. Play a song on Spotify, YouTube, YouTube Music or Apple Music and synced lyrics appear on your screen. A 2–3 MB download, no account, and music videos are synced for you.',
    lightH: 'Small enough to leave running',
    lightLead: 'The app draws the lyrics itself instead of bringing a whole browser along, so it needs very little even when it runs all day.',
    lDl: 'to download',
    lMem: 'of memory while playing',
    lCpu: 'of the processor while playing',
    fwDl: 'About 2 MB',
    fwMem: 'Under 20 MB',
    fwCpu: '1–2%',
    fmDl: 'About 3 MB',
    fmMem: 'About 40 MB',
    fmCpu: 'About 3%',
    fwNote: 'Measured on one Windows computer while a song played with five lines of lyrics. Processor use is of a single core. <a href="https://github.com/Peter11300/LyricsMarquee/blob/main/rust/README.md">How it was measured (in Chinese)</a>',
    fmNote: 'Measured on one Mac with an Apple chip while a song played with two lines of lyrics. Processor use is of a single core. <a href="https://github.com/Peter11300/LyricsMarquee/blob/main/rust/README.md">How it was measured (in Chinese)</a>',
    q6: 'Why do some lyrics not follow the song?',
    a6: 'Lyrics come mainly from LRCLIB, and most have a time for each line. Songs with plain text only scroll slowly from top to bottom, because there is nothing to match them to. For a music video that LRCLIB does not have, the app uses the lyrics the label or artist wrote in the video description. Those are plain text too, and the bar says where they are from.',
    navStart: 'Get started', navFaq: 'FAQ',
    title: 'Play music, and lyrics <span class="marker">quietly appear</span>',
    lead: 'Play a song on Spotify, YouTube, YouTube Music or Apple Music, and lyrics that follow along show up on your desktop. Free, no account.',
    dlWin: 'Download for Windows', dlArm: 'Download for Mac (Apple chip)', dlIntel: 'Intel chip', portable: 'Portable ZIP', toMac: 'I use a Mac', toWin: 'I use Windows',
    chip: 'Not sure which chip? Apple menu → About This Mac', demoNote: 'The lyrics bar is the real app. The song was made up for this demo. Not every song lights up word by word: only songs with word timing do.', pause: 'Pause', play: 'Play demo',
    startH: 'Up and running in three steps', startLead: 'It works as soon as it is installed. Nothing to set up first.',
    w1h: 'Download and double-click', w1p: 'Click “Download for Windows” above, then double-click the file. It installs in seconds and needs no administrator rights.',
    w1nH: 'Seeing a blue “Windows protected your PC” screen?', w1nP: 'Click “More info”, then “Run anyway”. This is a free personal project without a paid certificate, so Windows warns you first. The code and the build process are public on GitHub.',
    m1h: 'Download and drag to Applications', m1p: 'Open the .dmg, drag LyricsMarquee into your Applications folder, then open it from there.',
    m1nH: 'macOS won’t let you open it?', m1nP: 'Go to System Settings → Privacy & Security, scroll to the bottom and click “Open Anyway”. This is a free personal project without a paid certificate, so macOS blocks it at first.',
    brewH: 'Prefer Homebrew?', copy: 'Copy', copied: 'Copied',
    s2h: 'Click “Start using”', w2p: 'The first launch shows just this one window. Click the green button. The MV sync component installs itself in the background, so you don’t have to wait.',
    m2p: 'The first launch shows just one window. Click the green button. If macOS asks whether LyricsMarquee may control Spotify or Music, choose Allow, so it can tell which song is playing.',
    s3h: 'Play a song', s3p: 'Use Spotify, or open YouTube in your browser. Lyrics appear at the bottom of the screen. You can click straight through them, and typing is never interrupted.',
    m3nH: 'Watch a lot of music videos in a Mac browser?', m3nP: 'Install these two extras for more accurate browser timing and for videos with story scenes:',
    useH: 'Everyday use', keyP: 'The one shortcut to remember:', keyP2: 'hides the lyrics. Press it again to bring them back.',
    u1h: 'Open settings', u1w: 'Double-click the LyricsMarquee icon on your desktop. Or click the music note at the bottom right (click <b>^</b> if it is hidden) and choose “Settings…”.', u1m: 'Click the music note at the top right of the screen and choose “Settings…”.',
    u2h: 'Change lines, text size or style', u2p: 'Click an option under “More settings” and the lyrics change right away. Choose 1 to 11 lines, or let the lyrics fill the screen.',
    u3h: 'Lyrics too early or too late', u3p: 'Click the music note → “Lyrics Timing Offset” to shift them by half a second at a time. Each song remembers its own setting.',
    u4h: 'No lyrics, or the wrong song', u4p: 'Click “Manual Search” in settings and type the title and artist, then pick one of the versions listed. You can also import your own .lrc file. Your choice is remembered and used the next time the song plays.',
    keyPlay: 'plays or pauses the song without switching to the player.', keySkip: 'go to the previous or next song. You can change any of these keys under “More settings”.', u6h: 'Words light up as they are sung', u6p: '<b>Not every song has it:</b> only songs someone has timed word by word, about a quarter of songs for now, more of the popular ones. For those, each word lights up as the singer reaches it, like karaoke, in one line, several lines or full screen. Other songs show whole lines as usual. To turn it off, click the music note → “Preferences” and untick “Color words as they are sung”.',
    u5h: 'Move it or change its width', u5p: 'Click “Move / Resize” in settings. Drag the bar where you want it, pull the green handles on either side to change the width, then click “Lock Position”.',
    faqH: 'FAQ', q1: 'Lyrics aren’t showing?',
    a1: 'The bar hides itself in these cases so it stays out of your way:<ul><li>The video doesn’t look like a song (tutorials, vlogs), or is longer than 12 minutes</li><li>You are watching a video or playing a game in full screen</li><li>No lyrics were found for this song</li></ul>If none of these apply, press the shortcut once in case the lyrics are hidden. You can turn off automatic hiding under “More settings”.',
    q2: 'Lyrics don’t match the music video?', a2: 'Music videos often have story scenes. The app works out where the singing starts, which takes a moment the first time. If it is still off, check in settings that the MV Sync Component is enabled (on a Mac you install it yourself, see step 3 above), then adjust with “Lyrics Timing Offset”. You can also <a href="https://github.com/Peter11300/LyricsMarquee/issues/new/choose">tell us which video it was</a>.',
    q3: 'Which players work?', a3: 'Spotify, Apple Music, and YouTube or YouTube Music in a browser. On Windows: Chrome, Edge and Firefox. On a Mac: Chrome, Edge, Safari, Arc and Brave.',
    q4: 'Does it collect my data?', a4: 'There is no account, and we run no server that collects data. To find lyrics, the app sends song details such as title and artist to LRCLIB, and for word-by-word lyrics also to Unison, or it downloads a lyrics file of AMLL from GitHub. To match music videos it queries YouTube and SponsorBlock. Update checks go to GitHub.',
    q5: 'How do I remove it?', a5w: 'Go to Windows Settings → Apps → Installed apps, find LyricsMarquee and choose Uninstall.', a5m: 'Choose “Quit LyricsMarquee” from the music note, then drag the app from Applications to the Trash.',
    foot: 'MIT License, free and open source · by <a href="https://loneworkman.com/">Lone Workman</a>', footRel: 'All versions', footIssue: 'Report a problem',
    altDemo: 'Demo video: lyrics appear when a song plays and light up word by word, typing is not interrupted, lyrics wait during an MV intro, and the number of lines changes', altStart: 'First launch window with the “Start using” button', altSettings: 'Settings window with lines, style, position and text size',
    altMove: 'Unlocked lyrics bar with green handles on both sides and a “Lock Position” button',
  },
  ja: {
    metaTitle: 'LyricsMarquee — Spotify・YouTube の歌詞をデスクトップに表示（無料）',
    metaDesc: 'Windows と Mac で使える無料のデスクトップ歌詞アプリ。Spotify、YouTube、YouTube Music、Apple Music で曲を流すと、歌に合わせて進む歌詞が画面に表示されます。ダウンロードは 2〜3 MB、登録不要。MV のタイミングも自動で合わせます。',
    lightH: '軽いから、出しっぱなしでも平気',
    lightLead: '歌詞はアプリが自分で描いていて、ブラウザを丸ごと抱えていません。一日中動かしていても、使うのはほんの少しです。',
    lDl: 'ダウンロードの大きさ',
    lMem: '再生中のメモリ',
    lCpu: '再生中の CPU 使用率',
    fwDl: '約 2 MB',
    fwMem: '20 MB 未満',
    fwCpu: '1〜2%',
    fmDl: '約 3 MB',
    fmMem: '約 40 MB',
    fmCpu: '約 3%',
    fwNote: 'Windows パソコン 1 台で、曲を流して歌詞を 5 行表示したときの値です。CPU は 1 コアあたりの割合です。<a href="https://github.com/Peter11300/LyricsMarquee/blob/main/rust/README.md">測り方（中国語）</a>',
    fmNote: 'Apple チップの Mac 1 台で、曲を流して歌詞を 2 行表示したときの値です。CPU は 1 コアあたりの割合です。<a href="https://github.com/Peter11300/LyricsMarquee/blob/main/rust/README.md">測り方（中国語）</a>',
    q6: '歌に合わせて進まない歌詞があるのはなぜ？',
    a6: '歌詞は主に LRCLIB から取得していて、多くは 1 行ごとの時間が付いています。文字だけの歌詞は行ごとに合わせられないため、全体がゆっくり上へ流れます。LRCLIB にない MV では、レーベルやアーティストが動画の概要欄に書いた歌詞を使います。これも文字だけで、どこから取得したかを歌詞バーに表示します。',
    navStart: 'はじめかた', navFaq: 'よくある質問',
    title: '音楽を流せば、歌詞が<span class="marker">静かに浮かぶ</span>',
    lead: 'Spotify、YouTube、YouTube Music、Apple Music で曲を流すと、歌に合わせて進む歌詞がデスクトップに表示されます。無料、登録不要。',
    dlWin: 'Windows 版をダウンロード', dlArm: 'Mac 版（Apple チップ）', dlIntel: 'Intel チップ', portable: 'インストール不要の ZIP', toMac: 'Mac を使っている', toWin: 'Windows を使っている',
    chip: 'チップがわからないときは、アップルメニュー →「この Mac について」', demoNote: '歌詞バーは実際のアプリの画面です。曲はデモ用に作ったものです。一文字ずつの色づけは、文字ごとのデータがある曲だけです。', pause: '一時停止', play: 'デモを再生',
    startH: '3 ステップで使えます', startLead: 'インストールすればすぐ使えます。先に設定することはありません。',
    w1h: 'ダウンロードしてダブルクリック', w1p: '上の「Windows 版をダウンロード」を押し、届いたファイルをダブルクリックします。数秒で終わり、管理者権限もいりません。',
    w1nH: '青い「Windows によって PC が保護されました」が出たら', w1nP: '「詳細情報」→「実行」を押してください。無料の個人制作で有料の署名を付けていないため、Windows が先に警告します。コードとビルドの過程は GitHub で公開しています。',
    m1h: 'ダウンロードして「アプリケーション」へ', m1p: '.dmg を開き、LyricsMarquee を「アプリケーション」フォルダにドラッグして、そこから開きます。',
    m1nH: 'macOS に止められたら', m1nP: '「システム設定 → プライバシーとセキュリティ」を一番下までスクロールし、「このまま開く」を押してください。無料の個人制作で有料の署名を付けていないため、最初は止められます。',
    brewH: 'Homebrew を使うなら', copy: 'コピー', copied: 'コピーしました',
    s2h: '「使い始める」を押す', w2p: '最初に出るのはこの画面だけです。緑のボタンを押せば完了。「MV 同期コンポーネント」は裏で自動的に入るので、待つ必要はありません。',
    m2p: '最初に出る画面は 1 つだけです。緑のボタンを押せば完了。Spotify や「ミュージック」の制御を許可するか聞かれたら「許可」を押してください。再生中の曲を知るために必要です。',
    s3h: '曲を流す', s3p: 'Spotify か、ブラウザの YouTube で曲を流すと、画面の下に歌詞が出てきます。歌詞の後ろもそのままクリックでき、文字入力のじゃまもしません。',
    m3nH: 'Mac のブラウザで MV をよく見るなら', m3nP: 'この 2 つを入れると、ブラウザの再生位置がより正確になり、ドラマ入りの MV にも合うようになります：',
    useH: 'よく使う操作', keyP: 'まず覚えるのはこれだけ：', keyP2: 'で歌詞を隠し、もう一度押すと戻ります。',
    u1h: '設定を開く', u1w: 'デスクトップの LyricsMarquee アイコンをダブルクリックします。または右下の音符アイコン（見えないときは <b>^</b> を押す）から「設定…」を選びます。', u1m: '画面右上の音符アイコンから「設定…」を選びます。',
    u2h: '行数・文字サイズ・見た目を変える', u2p: '「その他の設定」で選ぶと、歌詞がすぐに変わります。1〜11 行のほか、画面いっぱいの表示も選べます。',
    u3h: '歌詞が早い・遅い', u3p: '音符アイコン →「タイミング微調整」で 0.5 秒ずつずらせます。設定は曲ごとに記憶されます。',
    u4h: '歌詞がない、違う曲になる', u4p: '設定の「手動検索」で曲名とアーティストを入力し、表示されたバージョンから選びます。手持ちの .lrc ファイルも読み込めます。選んだ歌詞は記憶され、次にその曲を再生したときも使われます。',
    keyPlay: 'で再生中の曲を再生・一時停止します。プレーヤーに切り替える必要はありません。', keySkip: 'で前の曲・次の曲へ移ります。キーは設定の「その他の設定」で変更できます。', u6h: 'カラオケのように一文字ずつ色づけ', u6p: '<b>すべての曲ではありません：</b>文字ごとのタイミングが用意された曲だけで、今のところ全体の 4 分の 1 ほど（人気曲ほど多め）です。対応曲では歌われた文字から順に明るくなり、1 行でも複数行・全画面でも使えます。データがない曲はいつもどおり行単位で表示します。オフにするには音符アイコン →「環境設定」で「歌に合わせて一文字ずつ色づけ」のチェックを外します。',
    u5h: '場所や幅を変える', u5p: '設定の「移動・幅調整」を押します。歌詞バーを好きな場所へドラッグし、左右の緑のハンドルで幅を変えたら「位置ロック」を押します。',
    faqH: 'よくある質問', q1: '歌詞が出てこない',
    a1: '次のときは、じゃまにならないよう自動で隠れます：<ul><li>動画が曲ではなさそう（解説、Vlog など）、または 12 分を超えている</li><li>全画面で動画やゲームを表示している</li><li>その曲の歌詞が見つからない</li></ul>どれにも当てはまらないときは、歌詞を隠していないか、ショートカットを一度押して確かめてください。自動で隠す機能は「その他の設定」でオフにできます。',
    q2: 'MV と歌詞が合わない', a2: 'MV には冒頭や途中にドラマが入ることがあります。アプリは歌の始まりを自動で探しますが、初回は少し時間がかかります。それでも合わないときは、設定で「MV 同期コンポーネント」が有効か確かめ（Mac では上の手順 3 のとおり自分で入れます）、「タイミング微調整」で直してください。<a href="https://github.com/Peter11300/LyricsMarquee/issues/new/choose">どの MV か教えてもらえる</a>と助かります。',
    q3: '対応しているプレーヤーは？', a3: 'Spotify、Apple Music、ブラウザで再生する YouTube と YouTube Music です。ブラウザは Windows では Chrome、Edge、Firefox、Mac では Chrome、Edge、Safari、Arc、Brave に対応しています。',
    q4: 'データは収集される？', a4: 'アカウントは不要で、データを集めるサーバーもありません。歌詞を探すために曲名やアーティスト名などの曲情報を LRCLIB に送り、一文字ずつの歌詞を探すときは Unison にも送るか、GitHub から AMLL の歌詞ファイルをダウンロードすることがあります。MV に合わせるときは YouTube と SponsorBlock、更新の確認では GitHub に接続します。',
    q5: 'アンインストールするには？', a5w: 'Windows の「設定 → アプリ → インストールされているアプリ」で LyricsMarquee を選び、アンインストールします。', a5m: '音符アイコンから「LyricsMarquee を終了」を選び、「アプリケーション」からゴミ箱へドラッグします。',
    foot: 'MIT ライセンス、無料のオープンソース · 作者 <a href="https://loneworkman.com/">Lone Workman</a>', footRel: 'すべてのバージョン', footIssue: '問題を報告',
    altDemo: 'デモ動画：曲を流すと歌詞が表示されて一文字ずつ色づき、入力をじゃませず、MV の冒頭では歌詞が待ち、行数も切り替えられる', altStart: '「使い始める」ボタンがある初回起動の画面', altSettings: '行数、見た目、位置、文字サイズを選べる設定画面',
    altMove: 'ロックを外した歌詞バー。左右に緑のハンドル、右上に「位置ロック」ボタン',
  },
};

function fail(message) {
  console.error(message);
  process.exit(1);
}

/** Replaces exactly `count` places, so that a change of index.html cannot be missed. */
function swap(html, pattern, replacement, count = 1) {
  const found = [...html.matchAll(new RegExp(pattern, 'g'))].length;
  if (found !== count) fail(`${pattern}: found ${found} times, expected ${count}`);
  return html.replace(new RegExp(pattern, 'g'), replacement);
}

function translate(source, lang) {
  const { tag, locale } = PAGES[lang];
  const copy = COPY[lang];
  const used = new Set();
  const text = (key) => {
    if (!Object.hasOwn(copy, key)) fail(`${lang}: no translation of ${key}`);
    used.add(key);
    return copy[key];
  };

  let html = source.replace(/<([a-z][a-z0-9]*)([^>]*) data-i="(\w+)"([^>]*)>[\s\S]*?<\/\1>/g,
    (_, name, before, key, after) => `<${name}${before}${after}>${text(key)}</${name}>`);
  html = html.replace(/<[a-z][^>]* data-i-[^>]*>/g, (element) => {
    for (const [mark, attribute, key] of [...element.matchAll(/ data-i-([a-z-]+)="(\w+)"/g)]) {
      element = swap(element.replace(mark, ''), ` ${attribute}="[^"]*"`, () => ` ${attribute}="${text(key).replaceAll('"', '&quot;')}"`);
    }
    return element;
  });
  const left = Object.keys(copy).filter((key) => !used.has(key));
  if (left.length) fail(`${lang}: not on the page: ${left}`);

  html = swap(html, '<!-- 改完這個檔.*? -->', '<!-- 由 scripts/website.mjs 產生，請改 docs/index.html 或那支程式裡的翻譯 -->');
  html = swap(html, '  <!-- root-only -->[\\s\\S]*?<!-- /root-only -->\n', '');
  html = swap(html, '<html lang="zh-Hant">', `<html lang="${tag}">`);
  html = swap(html, `<link rel="canonical" href="${SITE}" />`, `<link rel="canonical" href="${SITE}${lang}/" />`);
  html = swap(html, `<meta property="og:url" content="${SITE}" />`, `<meta property="og:url" content="${SITE}${lang}/" />`);
  html = swap(html, '(?:  <meta property="og:locale[^>]*>\n)+', [locale, ...LOCALES.filter((l) => l !== locale)]
    .map((l, i) => `  <meta property="og:locale${i ? ':alternate' : ''}" content="${l}" />\n`).join(''));
  // The picture of the root page is in Chinese; the others show the program in their language
  html = swap(html, 'social-preview\\.png(\\?v=\\d+)?', `media/share.${lang}.jpg`, 3);
  html = swap(html, 'og:image:height" content="640"', 'og:image:height" content="720"');
  html = swap(html, '<script type="application/ld\\+json">([\\s\\S]*?)</script>', (_, json) => {
    const data = { ...JSON.parse(json), url: `${SITE}${lang}/`, description: copy.metaDesc };
    return `<script type="application/ld+json">\n${JSON.stringify(data, null, 2)}\n</script>`;
  });

  html = html.replace(/(media\/\w+)\.zh-TW\./g, `$1.${lang}.`);
  html = swap(html, ' aria-current="page"', '');
  html = swap(html, `data-lang="${lang}"`, `data-lang="${lang}" aria-current="page"`);
  html = html.replace(/ (src|href|poster)="(?![a-z]+:|#)(?:\.\/)?/g, ' $1="../');

  for (const [, file] of html.matchAll(/ (?:src|href|poster)="\.\.\/([^"#?]*)"/g)) {
    const isPage = file === '' || Object.keys(PAGES).includes(file.replace(/\/$/, ''));
    if (!isPage && !existsSync(join(DOCS, file))) fail(`${lang}: there is no docs/${file}`);
  }
  if (!existsSync(join(DOCS, `media/share.${lang}.jpg`))) fail(`${lang}: there is no picture for sharing`);
  if (/data-i[-=]|zh-TW\./.test(html)) fail(`${lang}: something was not translated`);
  return html;
}

const source = readFileSync(join(DOCS, 'index.html'), 'utf8').replaceAll('\r\n', '\n');
const pages = Object.keys(PAGES).map((lang) => [lang, translate(source, lang)]);
for (const [lang, html] of pages) {
  mkdirSync(join(DOCS, lang), { recursive: true });
  writeFileSync(join(DOCS, lang, 'index.html'), html);
  console.log(`docs/${lang}/index.html`);
}
