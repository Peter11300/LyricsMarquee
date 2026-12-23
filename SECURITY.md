# Security Policy

## Supported Versions

Only the latest release receives security updates.

## Reporting a Vulnerability

If you discover a security issue in LyricsMarquee, please open a private security advisory on GitHub or report it responsibly via the repository's Security tab rather than posting exploit details publicly.

## Privacy & Transparency

- LyricsMarquee requires **no account login** and collects **zero telemetry or analytics**.
- Network requests are strictly limited to:
  - `lrclib.net` (fetching lyrics; the song title, artist and length are sent)
  - `raw.githubusercontent.com` (word-by-word lyrics from the AMLL TTML database; its song list is downloaded and searched on your computer, then only the matching file is fetched)
  - `unison.betterlyrics.org` (word-by-word lyrics when the sources above have none; the song title and artist are sent)
  - `sponsor.ajay.app` (fetching public MV `music_offtopic` timestamps)
  - `youtube.com` / `music.youtube.com` (identifying MV video IDs, reading the subtitles and the description of the video when no lyrics were found, & optional audio alignment)
  - `api.github.com` / `github.com` (checking for app updates, downloading updates and yt-dlp)
- All releases are built transparently from source via GitHub Actions.
