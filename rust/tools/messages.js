// Writes the texts of the Electron version (src/shared/i18n.js) to assets/messages.json.
const fs = require('fs');
const path = require('path');
const { MESSAGES } = require('../../src/shared/i18n');

fs.writeFileSync(path.join(__dirname, '..', 'assets', 'messages.json'), `${JSON.stringify(MESSAGES, null, 1)}\n`);
console.log(Object.entries(MESSAGES).map(([lang, texts]) => `${lang}: ${Object.keys(texts).length}`).join(', '));
