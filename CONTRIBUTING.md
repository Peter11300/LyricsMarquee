# Contributing to LyricsMarquee

Thank you for your interest in contributing to **LyricsMarquee**!

## Development Setup

```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee
npm install
npm test
npm start
```

## Guidelines

1. **Tests first**: Please add or update unit tests in `test/core.test.js` whenever modifying `trackParser.js`, `lyricsService.js`, `mvSyncService.js`, `updateService.js`, or `i18n.js`.
2. **i18n parity**: If adding any user-facing text, add the matching key to all 4 languages (`zh-TW`, `zh-CN`, `en`, `ja`) in `src/shared/i18n.js` (enforced by `npm test`).
3. **Zero focus-stealing on Windows**: Never call `setFocusable`, `setAlwaysOnTop`, or `setIgnoreMouseEvents` repeatedly on polling ticks.
4. **Clean commits**: Ensure `npm test` passes and no personal data, local paths, or secrets are included.
