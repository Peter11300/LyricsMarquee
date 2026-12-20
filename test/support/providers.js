'use strict';

// Two made-up lyrics sources, so that the lookup logic is tested without depending on which real ones are in use.

const FIRST = {
  name: 'first',
  async search(keyword, getJson) {
    const data = await getJson(`https://first.example/search/get?s=${encodeURIComponent(keyword)}`);
    return (data?.result?.songs || []).map((song) => ({
      id: String(song.id), trackName: song.name, artistName: song.artists.map((a) => a.name).join(' '), duration: song.duration / 1000
    }));
  },
  async lyric(candidate, getJson) {
    return (await getJson(`https://first.example/song/lyric?id=${candidate.id}`))?.lrc?.lyric || '';
  }
};

// Does not know how long a song is
const SECOND = {
  name: 'second',
  async search(keyword, getJson) {
    const data = await getJson(`https://second.example/smartbox?key=${encodeURIComponent(keyword)}`);
    return (data?.data?.song?.itemlist || []).map((item) => ({ id: item.mid, trackName: item.name, artistName: item.singer, duration: null }));
  },
  async lyric(candidate, getJson) {
    return (await getJson(`https://second.example/lyric?songmid=${candidate.id}`))?.lyric || '';
  }
};

module.exports = { TEST_PROVIDERS: [FIRST, SECOND] };
