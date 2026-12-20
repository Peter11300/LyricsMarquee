"""重錄網站與 README 的示範影片、GIF、教學圖（介面有改時重跑）。

需要：pip install playwright && playwright install chromium，以及 ffmpeg。
用法：python scripts/make-demo.py [zh-TW en ...] [--preview]   （--preview 只出幾張截圖到暫存資料夾）
歌詞是為示範自己寫的，請勿換成真實歌曲（版權）。
"""
import functools, http.server, json, pathlib, shutil, subprocess, sys, tempfile, threading
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / 'docs' / 'media'
FPS = 20
GIFS = {'zh-TW': 'demo.gif', 'en': 'demo.en.gif'}
SETTINGS = {'language': 'auto', 'isVisible': True, 'displayMode': 'synced', 'visualStyle': 'frostedPill', 'position': 'bottom',
            'visibleLines': 5, 'fontSize': 21, 'opacity': 0.84, 'marqueeSpeed': 'medium', 'showTrackBadge': True, 'showNextLine': True,
            'hideWhenNotFound': True, 'hideWhenFullscreen': True, 'filterNonMusic': True, 'autoMvSync': True, 'wordByWord': True}
TEXT = {
    'zh-TW': dict(title='雨停之後', artist='示範歌曲',
        captions=['播歌，歌詞自動出現、唱到哪亮到哪', '照常打字，不會被打斷', 'MV 還在演劇情？歌詞會等', '想看幾行，自己選'],
        typing='今天的待辦：\n回信、整理照片、買牛奶。邊聽歌邊打字，選字視窗不會跳掉。', mvStory='片頭劇情', mvSong='♪ 開始唱了',
        lyrics=['窗外的雨慢慢停了', '我把昨天摺成紙船', '讓它順著街燈漂走', '留一盞光等你回來', '風把雲推向海那邊', '我們在屋簷下數星', '如果明天還會想念', '就把這首歌再唱一遍']),
    'zh-CN': dict(title='雨停之后', artist='演示歌曲',
        captions=['放歌，歌词自动出现、唱到哪亮到哪', '照常打字，不会被打断', 'MV 还在演剧情？歌词会等', '想看几行，自己选'],
        typing='今天的待办：\n回邮件、整理照片、买牛奶。边听歌边打字，选字窗口不会跳掉。', mvStory='片头剧情', mvSong='♪ 开始唱了',
        lyrics=['窗外的雨慢慢停了', '我把昨天折成纸船', '让它顺着街灯漂走', '留一盏光等你回来', '风把云推向海那边', '我们在屋檐下数星', '如果明天还会想念', '就把这首歌再唱一遍']),
    'en': dict(title='After the Rain', artist='Demo Song',
        captions=['Play a song: lyrics appear and light up as sung', 'Keep typing, nothing interrupts', 'MV still in its story? Lyrics wait', 'Pick how many lines you see'],
        typing='To do today:\nReply to emails, sort the photos, buy milk. The lyrics never take over the keyboard.', mvStory='Story intro', mvSong='♪ Singing starts',
        lyrics=['The rain is slowing by the window', 'I fold up yesterday, a paper boat', 'And let it drift beneath the street lamps', 'One little light left on for you', 'The wind is pushing clouds out seaward', 'We count the stars below the eaves', 'And if tomorrow finds us missing this', "We'll sing the whole thing through again"]),
    'ja': dict(title='雨あがり', artist='デモ曲',
        captions=['曲を流すと歌詞が出て、歌に合わせて光る', '入力中も、じゃまをしない', 'MV のドラマ中は、歌詞が待つ', '表示する行数は自由'],
        typing='今日やること：\nメールの返信、写真の整理、牛乳を買う。変換候補が消えることもありません。', mvStory='冒頭のドラマ', mvSong='♪ 歌がスタート',
        lyrics=['窓の雨がゆっくりやんで', '昨日を紙の船に折った', '街灯のしたを流れてゆけ', 'ひとつ明かりを残しておく', '風が雲を海へと運び', '軒先でふたり星をかぞえた', '明日もまだ恋しいのなら', 'この歌をもう一度うたおう']),
}
# App 的 preload 在瀏覽器裡不存在，用同名的假 API 餵狀態；時間由舞台控制
STUB = """
if (location.pathname.startsWith('/src/renderer/')) {
  const cbs = [];
  window.__push = (s) => cbs.forEach((f) => f(s));
  if (parent !== window) { window.__now = 0; Date.now = () => window.__now; }
  window.lyricsAPI = new Proxy({
    onStateUpdate: (f) => cbs.push(f),
    requestInitialState: async () => window.__init || null,
    getEngineStatus: async () => ({ ready: true, platform: 'win32' }),
  }, { get: (o, k) => k === 'then' ? undefined : o[k] || (() => undefined) });
}
"""


def bundle(lang):
    js = 'process.stdout.write(JSON.stringify(require(process.argv[1]).getBundle(process.argv[2])))'
    return json.loads(subprocess.check_output(['node', '-e', js, str(ROOT / 'src/shared/i18n.js'), lang], encoding='utf-8'))


def ffmpeg(*args):
    subprocess.run(['ffmpeg', '-v', 'error', '-y', *map(str, args)], check=True)


def record(page, base, lang, tmp, preview):
    page.goto(f'{base}/scripts/demo-stage.html', wait_until='networkidle')
    page.evaluate('(c) => setup(c)', {**TEXT[lang], 'locale': lang, 'i18n': bundle(lang), 'settings': SETTINGS})
    page.evaluate("(s) => document.fonts.load('700 40px \"LXGW WenKai TC\"', s)", ''.join(TEXT[lang]['captions']))
    total = int(page.evaluate('DURATION') * FPS)
    for i in range(total):
        page.evaluate('([t, dt]) => renderAt(t, dt)', [i / FPS, 1 / FPS])
        if not preview or i % 45 == 40:
            page.screenshot(path=tmp / (f'{i:04d}.png' if not preview else f'p{lang}{i:04d}.png'))
    if preview:
        return
    src = ['-framerate', FPS, '-i', tmp / '%04d.png']
    ffmpeg(*src, '-c:v', 'libx264', '-crf', 24, '-preset', 'slow', '-pix_fmt', 'yuv420p', '-movflags', '+faststart', OUT / f'demo.{lang}.mp4')
    ffmpeg('-i', tmp / f'{int(4.4 * FPS):04d}.png', '-quality', 82, OUT / f'demo.{lang}.webp')
    if lang in GIFS:
        ffmpeg(*src, '-vf', 'fps=10,scale=840:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=none:diff_mode=rectangle',
               ROOT / 'assets' / GIFS[lang])


def stills(browser, base, lang, tmp):
    """教學用的圖：首次畫面、展開的設定、解鎖後可拖曳的歌詞列。"""
    t = TEXT[lang]
    state = {'locale': lang, 'i18n': bundle(lang), 'settings': {**SETTINGS, 'language': lang}, 'platform': 'win32',
             'appVersion': json.loads((ROOT / 'package.json').read_text('utf-8'))['version'], 'lyricsStatus': 'synced',
             'lyricsData': {'hasSynced': True, 'syncedLines': [{'time': i, 'text': x} for i, x in enumerate(t['lyrics'])]},
             'track': {'title': t['title'], 'artist': t['artist'], 'source': 'Spotify', 'isPlaying': False, 'playbackRate': 0,
                       'hasAccurateTimestamp': True, 'elapsedTime': 1, 'capturedAt': 0, 'duration': 200}}
    for name, url, size, extra in [
        ('start', 'welcome.html?first=1', (575, 300), {'track': None}),
        ('settings', 'welcome.html', (575, 740), {}),
        ('move', 'index.html', (760, 180), {'isUnlockedForDrag': True, 'settings': {**state['settings'], 'visibleLines': 3}}),
    ]:
        page = browser.new_page(viewport={'width': size[0], 'height': size[1]}, device_scale_factor=2)
        page.add_init_script(STUB + 'window.__init = ' + json.dumps({**state, **extra}) + ';')
        page.goto(f'{base}/src/renderer/{url}', wait_until='networkidle')
        if name == 'start':
            page.set_viewport_size({'width': 575, 'height': page.evaluate('Math.ceil(document.body.getBoundingClientRect().height)')})
        if name == 'move':
            page.add_style_tag(content='html{background:#e9dfca}')
        page.evaluate('Promise.all(document.getAnimations().filter(a => a.effect.getComputedTiming().endTime < 1e6).map(a => a.finished))')
        page.screenshot(path=tmp / 'still.png')
        ffmpeg('-i', tmp / 'still.png', '-quality', 84, OUT / f'{name}.{lang}.webp')
        page.close()


def main():
    preview = '--preview' in sys.argv
    langs = [a for a in sys.argv[1:] if a in TEXT] or list(TEXT)
    OUT.mkdir(exist_ok=True)

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a): pass
    srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Quiet, directory=str(ROOT)))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f'http://127.0.0.1:{srv.server_port}'
    tmp = pathlib.Path(tempfile.mkdtemp(prefix='lm-demo-'))
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch()
            for lang in langs:
                page = browser.new_page(viewport={'width': 1280, 'height': 720})
                page.on('pageerror', lambda e: print('PAGE ERROR', e))
                page.add_init_script(STUB)
                record(page, base, lang, tmp, preview)
                page.close()
                stills(browser, base, lang, tmp)
                print('done', lang, flush=True)
            browser.close()
    finally:
        if preview:
            print(tmp)
        else:
            shutil.rmtree(tmp, ignore_errors=True)


main()
