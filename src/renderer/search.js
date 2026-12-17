'use strict';

(() => {
  const form = document.getElementById('searchForm');
  const titleInput = document.getElementById('titleInput');
  const artistInput = document.getElementById('artistInput');
  const cancelBtn = document.getElementById('cancelBtn');
  const submitBtn = document.getElementById('submitBtn');
  const statusText = document.getElementById('statusText');

  cancelBtn.addEventListener('click', () => {
    window.lyricsAPI.closeSearchWindow();
  });

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const title = titleInput.value.trim();
    const artist = artistInput.value.trim();
    if (!title) {
      statusText.textContent = '請先輸入歌名';
      return;
    }

    submitBtn.disabled = true;
    statusText.textContent = '正在從 LRCLIB 搜尋歌詞…';

    try {
      const res = await window.lyricsAPI.submitManualSearch({ title, artist });
      if (!res || !res.ok) {
        statusText.textContent = res?.message || '搜尋失敗';
      } else if (res.status === 'synced' || res.status === 'plain') {
        statusText.textContent = '已找到歌詞並開始跑馬燈！';
        setTimeout(() => window.lyricsAPI.closeSearchWindow(), 500);
      } else if (res.status === 'instrumental') {
        statusText.textContent = '此曲目為純音樂。';
      } else {
        statusText.textContent = '找不到對應歌詞，請試著縮短歌名或換個寫法。';
      }
    } catch (_) {
      statusText.textContent = '搜尋過程發生錯誤，請檢查網路連線。';
    } finally {
      submitBtn.disabled = false;
    }
  });
})();
