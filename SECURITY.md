# Security Policy

## Supported Versions

Only the latest release (`v1.2.x`) receives security updates.

## Reporting a Vulnerability

If you discover a security issue in LyricsMarquee, please open a private security advisory on GitHub or report it responsibly via the repository's Security tab rather than posting exploit details publicly.

## Privacy & Transparency

- LyricsMarquee requires **no account login** and collects **zero telemetry or analytics**.
- Network requests are strictly limited to:
  - `lrclib.net` (fetching lyrics)
  - `sponsor.ajay.app` (fetching public MV `music_offtopic` timestamps)
  - `youtube.com` / `music.youtube.com` (identifying MV video IDs & optional audio alignment)
  - `api.github.com` / `github.com` (checking for app updates and optional engine download)
- All releases are built transparently from source via GitHub Actions.
