'use strict';

(() => {
  const form = document.getElementById('searchForm');
  const titleInput = document.getElementById('titleInput');
  const artistInput = document.getElementById('artistInput');
  const cancelBtn = document.getElementById('cancelBtn');
  const submitBtn = document.getElementById('submitBtn');
  const statusText = document.getElementById('statusText');
  const searchHeading = document.getElementById('searchHeading');
  const searchIntro = document.getElementById('searchIntro');
  const titleLabel = document.getElementById('titleLabel');
  const artistLabel = document.getElementById('artistLabel');

  let i18n = {};
  const tr = (key, fallback = '') => i18n[key] || fallback || key;

  function applyState(state) {
    if (!state || !state.i18n) return;
    i18n = state.i18n;
    document.title = tr('searchWindowTitle');
    searchHeading.textContent = tr('searchHeading');
    searchIntro.textContent = tr('searchIntro');
    titleLabel.textContent = tr('searchTitleLabel');
    titleInput.placeholder = tr('searchTitlePh');
    artistLabel.textContent = tr('searchArtistLabel');
    artistInput.placeholder = tr('searchArtistPh');
    cancelBtn.textContent = tr('searchClose');
    submitBtn.textContent = tr('searchSubmit');
  }

  window.lyricsAPI.onStateUpdate(applyState);
  window.lyricsAPI.requestInitialState().then(applyState);

  cancelBtn.addEventListener('click', () => {
    window.lyricsAPI.closeSearchWindow();
  });

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const title = titleInput.value.trim();
    const artist = artistInput.value.trim();
    if (!title) {
      statusText.textContent = tr('searchNeedTitle', 'Please enter a song title');
      return;
    }

    submitBtn.disabled = true;
    statusText.textContent = tr('searchSearching', 'Searching…');

    try {
      const res = await window.lyricsAPI.submitManualSearch({ title, artist });
      if (!res || !res.ok) {
        statusText.textContent = res?.message || tr('searchError', 'Search failed');
      } else if (res.status === 'synced' || res.status === 'plain') {
        statusText.textContent = tr('searchFound', 'Lyrics found!');
        setTimeout(() => window.lyricsAPI.closeSearchWindow(), 500);
      } else if (res.status === 'instrumental') {
        statusText.textContent = tr('searchInstrumental', 'Instrumental track');
      } else {
        statusText.textContent = tr('searchNotFound', 'Lyrics not found');
      }
    } catch (_) {
      statusText.textContent = tr('searchError', 'Search failed');
    } finally {
      submitBtn.disabled = false;
    }
  });
})();
