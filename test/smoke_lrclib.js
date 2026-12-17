'use strict';

const { parseTrackMetadata } = require('../src/main/trackParser');
const { LyricsService } = require('../src/main/lyricsService');

async function main() {
  const svc = new LyricsService();

  const samples = [
    { rawTitle: '周杰倫 Jay Chou【晴天 Sunny Day】Official Music Video - YouTube', rawArtist: '' },
    { rawTitle: 'Shape of You', rawArtist: 'Ed Sheeran' }
  ];

  for (const s of samples) {
    const parsed = parseTrackMetadata(s.rawTitle, s.rawArtist);
    const res = await svc.fetchLyrics(parsed, { convertTraditional: true });
    console.log(JSON.stringify({
      input: s.rawTitle,
      parsedTitle: parsed.title,
      parsedArtist: parsed.artist,
      found: Boolean(res),
      hasSynced: res?.hasSynced || false,
      syncedCount: res?.syncedLines?.length || 0,
      sampleLine: res?.syncedLines?.find((l) => l.text)?.text || res?.plainLines?.[0] || null
    }));
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
