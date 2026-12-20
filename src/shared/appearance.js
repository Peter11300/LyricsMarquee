'use strict';

// Custom look of the lyrics bar. Loaded by the main process (require) and by both windows (<script>), so the settings
// preview, the stored settings and the real bar can never disagree.
(() => {
  const DEFAULT_APPEARANCE = Object.freeze({
    activeColor: '#ffffff', // line being sung
    textColor: '#e2e8f0',   // other lines and the track badge
    accentColor: '#6ee7b7', // equalizer icon and glow
    bgColor: '#0e1118',
    radius: 18,
    weight: 600,
    fontFamily: ''          // '' = system default
  });

  const WEIGHTS = [400, 600, 800];
  const MAX_RADIUS = 40;

  const colors = (activeColor, textColor, accentColor, bgColor) => ({ activeColor, textColor, accentColor, bgColor });
  const PRESETS = [
    { id: 'default', nameKey: 'presetDefault', colors: colors('#ffffff', '#e2e8f0', '#6ee7b7', '#0e1118') },
    { id: 'amber', nameKey: 'presetAmber', colors: colors('#ffd166', '#f3e3c3', '#ff9f43', '#1c1409') },
    { id: 'sakura', nameKey: 'presetSakura', colors: colors('#ffb3d1', '#f7dfe9', '#ff7eb6', '#26121d') },
    { id: 'ocean', nameKey: 'presetOcean', colors: colors('#7fdcff', '#d3e8f5', '#38bdf8', '#07192b') },
    { id: 'lime', nameKey: 'presetLime', colors: colors('#d9ff5c', '#e3ead2', '#a3e635', '#10150a') },
    { id: 'paper', nameKey: 'presetPaper', colors: colors('#1d1a16', '#4a433a', '#b4532a', '#f6f1e7') }
  ];

  function sanitizeAppearance(value) {
    const v = value && typeof value === 'object' ? value : {};
    const d = DEFAULT_APPEARANCE;
    const color = (key) => (/^#[0-9a-f]{6}$/i.test(v[key]) ? v[key].toLowerCase() : d[key]);
    const radius = Number(v.radius);
    return {
      activeColor: color('activeColor'),
      textColor: color('textColor'),
      accentColor: color('accentColor'),
      bgColor: color('bgColor'),
      radius: v.radius != null && Number.isFinite(radius) ? Math.round(Math.min(MAX_RADIUS, Math.max(0, radius))) : d.radius,
      weight: WEIGHTS.includes(Number(v.weight)) ? Number(v.weight) : d.weight,
      fontFamily: typeof v.fontFamily === 'string' ? v.fontFamily.replace(/[^\p{L}\p{N} ._-]/gu, '').trim().slice(0, 80) : d.fontFamily
    };
  }

  const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));

  function luminance(hex) {
    const [r, g, b] = rgb(hex).map((c) => {
      const s = c / 255;
      return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }

  /** WCAG contrast ratio, 1 (same) to 21 (black on white). */
  function contrastRatio(a, b) {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  }

  /** CSS variables for a sanitized appearance. */
  function appearanceVars(look, opacity) {
    return {
      '--line-active': look.activeColor,
      '--line-text': look.textColor,
      '--accent': look.accentColor,
      '--bg-rgb': rgb(look.bgColor).join(' '),
      '--bg-opacity': String(opacity),
      // Shadow / outline around the letters: the opposite of the letter colour, so it always separates them
      '--outline': luminance(look.activeColor) > 0.35 ? '0 0 0' : '255 255 255',
      '--bar-radius': `${look.radius}px`,
      '--lyric-weight': String(look.weight),
      '--font-custom': look.fontFamily ? `"${look.fontFamily}"` : 'system-ui'
    };
  }

  function applyAppearance(element, appearance, opacity) {
    for (const [name, value] of Object.entries(appearanceVars(sanitizeAppearance(appearance), opacity))) {
      element.style.setProperty(name, value);
    }
  }

  const api = { DEFAULT_APPEARANCE, WEIGHTS, MAX_RADIUS, PRESETS, sanitizeAppearance, contrastRatio, appearanceVars, applyAppearance };
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  else window.LyricsAppearance = api;
})();
