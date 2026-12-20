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

  function setStatus(text, isError = false) {
    statusText.textContent = text;
    statusText.classList.toggle('error', isError);
  }

  // Start from the song that is playing, so a wrong guess only needs a correction
  let prefilled = false;
  function prefill(track) {
    if (prefilled || !track) return;
    prefilled = true;
    if (titleInput.value || artistInput.value) return;
    titleInput.value = track.title || '';
    artistInput.value = track.artist || '';
    titleInput.select();
  }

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
    prefill(state.track);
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
      setStatus(tr('searchNeedTitle', 'Please enter a song title'), true);
      return;
    }

    submitBtn.disabled = true;
    setStatus(tr('searchSearching', 'Searching…'));

    try {
      const res = await window.lyricsAPI.submitManualSearch({ title, artist });
      if (!res || !res.ok) {
        setStatus(res?.message || tr('searchError', 'Search failed'), true);
      } else if (res.status === 'synced' || res.status === 'plain') {
        setStatus(tr('searchFound', 'Lyrics found!'));
        setTimeout(() => window.lyricsAPI.closeSearchWindow(), 1600); // long enough to read the message
      } else if (res.status === 'instrumental') {
        setStatus(tr('searchInstrumental', 'Instrumental track'));
      } else {
        setStatus(tr('searchNotFound', 'Lyrics not found'), true);
      }
    } catch (_) {
      setStatus(tr('searchError', 'Search failed'), true);
    } finally {
      submitBtn.disabled = false;
    }
  });
})();
