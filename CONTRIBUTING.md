# Contributing

Thanks for taking a look. LinkTok is a small project, so a few simple rules keep it manageable.

## Reporting a bug

Open an issue with the bug template. The version, your system, your graphics card and the steps matter most. **Never paste cookies, tokens or other people's messages**, and blur names in screenshots.

## Translations

Every language is a file in [`i18n/`](i18n): `{ "Spanish text": "translation" }`. Spanish is the source language, so the keys are in Spanish. Texts with a number (`%n`) take a list with the plural forms of your language, and a note between `⟦ ⟧` in the key explains the meaning and is not translated. `cargo test -p lk-lang` tells you if a mark or a plural is missing.

Fixing a sentence that sounds odd is as welcome as a whole language.

## Code

1. Open an issue first if it is more than a small fix, so nobody works twice.
2. One thing per pull request.
3. Before sending it: `cargo fmt`, `cargo clippy --workspace` without warnings and `cargo test --workspace`.
4. The code explains itself: clear names, small functions, no comments.
5. Memory and CPU are part of the job. If a change touches the player, the feed or the message list, say what it does to them.

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the pieces fit.

## What won't be accepted

Bots, bulk actions, inflating views, likes or followers, showing private content, reading messages without the other side knowing when TikTok would tell them, or anything whose point is to get around TikTok's limits.
