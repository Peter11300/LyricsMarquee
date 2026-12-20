'use strict';

// "Custom look" card of the settings window: presets, live sample, colour / font controls.
(() => {
  const { PRESETS, DEFAULT_APPEARANCE, sanitizeAppearance, contrastRatio, applyAppearance } = window.LyricsAppearance;
  const DEFAULT_OPACITY = 0.84;
  const SAVE_DELAY_MS = 120; // colour pickers and sliders fire continuously; the sample follows at once, saving waits

  const $ = (id) => document.getElementById(id);
  const bar = $('lookBar');
  const presetRow = $('presetRow');
  const note = $('lookNote');
  const opacityInput = $('lookOpacity');
  const weightRow = $('weightRow');
  const fields = [...document.querySelectorAll('[data-look]')];
  const fontSelect = fields.find((f) => f.dataset.look === 'fontFamily');

  let look = { ...DEFAULT_APPEARANCE };
  let opacity = DEFAULT_OPACITY;
  let visualStyle = 'frostedPill';
  let tr = (key) => key;
  let saveTimer = null;

  const isPreset = (preset) => Object.entries(preset.colors).every(([key, value]) => look[key] === value);

  // Built once: the window re-renders every second while music plays, and replacing a button loses clicks and focus
  const presetButtons = PRESETS.map((preset) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'pill-btn';
    const swatch = document.createElement('span');
    swatch.className = 'swatch';
    swatch.style.background = preset.colors.bgColor;
    swatch.style.color = preset.colors.activeColor;
    swatch.textContent = 'A';
    const label = document.createElement('span');
    btn.append(swatch, label);
    btn.addEventListener('click', () => change(preset.colors, { now: true }));
    presetRow.append(btn);
    return { preset, btn, label };
  });

  function fillFonts(families) {
    const names = [...new Set([look.fontFamily, ...families].filter(Boolean))];
    const system = new Option(tr('apFontSystem'), '');
    fontSelect.replaceChildren(system, ...names.map((name) => new Option(name, name)));
    fontSelect.value = look.fontFamily;
  }

  // Reading the installed fonts needs a click first, so it happens when the list is about to be opened
  let fontsLoaded = false;
  async function loadFonts() {
    if (fontsLoaded || !window.queryLocalFonts) return;
    fontsLoaded = true;
    try {
      const fonts = await window.queryLocalFonts();
      // Names the settings would alter (quotes, brackets) could not be applied, so they are not offered
      const usable = fonts.map((f) => f.family).filter((name) => sanitizeAppearance({ fontFamily: name }).fontFamily === name);
      fillFonts([...new Set(usable)].sort((a, b) => a.localeCompare(b)));
    } catch (_) {
      fontsLoaded = false; // permission refused: the system default stays available, try again next time
    }
  }

  function render() {
    applyAppearance(bar, look, opacity);
    const noBackground = visualStyle === 'transparentText';
    bar.classList.toggle('no-bg', noBackground);

    for (const { preset, btn, label } of presetButtons) {
      btn.classList.toggle('active', isPreset(preset));
      btn.setAttribute('aria-pressed', String(isPreset(preset)));
      label.textContent = tr(preset.nameKey);
    }

    for (const field of fields) {
      if (field !== document.activeElement) field.value = look[field.dataset.look];
    }
    if (opacityInput !== document.activeElement) opacityInput.value = Math.round(opacity * 100);
    for (const btn of weightRow.children) btn.classList.toggle('active', Number(btn.dataset.val) === look.weight);
    for (const field of [opacityInput, ...fields.filter((f) => ['bgColor', 'radius'].includes(f.dataset.look))]) {
      field.disabled = noBackground;
    }
    fontSelect.options[0].textContent = tr('apFontSystem');

    const tooClose = Math.min(contrastRatio(look.activeColor, look.bgColor), contrastRatio(look.textColor, look.bgColor)) < 3;
    note.textContent = noBackground ? tr('apNoBackground') : (tooClose ? tr('apLowContrast') : '');
  }

  function save() {
    clearTimeout(saveTimer);
    saveTimer = null;
    window.lyricsAPI.updateSetting('appearance', look, false);
    window.lyricsAPI.updateSetting('opacity', opacity, false);
  }

  function change(patch, { now = false } = {}) {
    look = sanitizeAppearance({ ...look, ...patch });
    render();
    clearTimeout(saveTimer);
    if (now) save();
    else saveTimer = setTimeout(save, SAVE_DELAY_MS);
  }

  for (const field of fields) {
    field.addEventListener('input', () => change({ [field.dataset.look]: field.value }));
  }
  fontSelect.addEventListener('pointerdown', loadFonts);
  fontSelect.addEventListener('keydown', loadFonts);
  opacityInput.addEventListener('input', () => {
    opacity = Number(opacityInput.value) / 100;
    change({});
  });
  weightRow.addEventListener('click', (e) => {
    const btn = e.target.closest('[data-val]');
    if (btn) change({ weight: btn.dataset.val }, { now: true });
  });
  $('lookReset').addEventListener('click', () => {
    opacity = DEFAULT_OPACITY;
    change(DEFAULT_APPEARANCE, { now: true });
  });

  fillFonts([]);

  /** Called with every state update from the main process. */
  window.renderAppearanceSection = (settings, translate) => {
    tr = translate;
    visualStyle = settings.visualStyle;
    if (saveTimer === null) { // an unsaved change on screen is newer than the stored one
      const stored = sanitizeAppearance(settings.appearance);
      if (stored.fontFamily !== look.fontFamily && ![...fontSelect.options].some((o) => o.value === stored.fontFamily)) {
        look = stored;
        fillFonts([...fontSelect.options].map((o) => o.value));
      }
      look = stored;
      opacity = Number(settings.opacity);
    }
    render();
  };
})();
