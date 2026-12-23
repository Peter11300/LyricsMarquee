# Contributing to LyricsMarquee

Thank you for your interest in contributing to **LyricsMarquee**!

## Development Setup

```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee/rust
cargo test
cargo run
```

What has to be installed is in [`rust/README.md`](rust/README.md).

## Guidelines

1. **Tests first**: Please add or update a test whenever you change what the program does. When a rule for titles or lyrics changes on purpose, `BLESS=1 cargo test` renews the known answers (see `rust/tests/golden/mod.rs`); read what is different before you commit them.
2. **i18n parity**: If adding any user-facing text, add the matching key to all 4 languages (`zh-TW`, `zh-CN`, `en`, `ja`) in `rust/assets/messages.json` (enforced by `cargo test`).
3. **Zero focus-stealing on Windows**: The lyrics bar must never take the focus or interrupt typing.
4. **Clean commits**: Ensure `cargo test` passes and no personal data, local paths, or secrets are included.
