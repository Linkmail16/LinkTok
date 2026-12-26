# Architecture

LinkTok is a Cargo workspace. Each crate does one thing, and dependencies only go down:

```
lk-ui  →  lk-api, lk-dm, lk-live, lk-media, lk-desktop, lk-update  →  lk-net  →  lk-model
                               lk-lang is used by all of them
```

| Crate | What it does |
|---|---|
| `lk-ui` | The app: window, themes, components and pages, drawn with egui |
| `lk-api` | Account, sign-in, feed, profiles, comments, search, settings |
| `lk-dm` | Direct messages: protobuf, WebSocket, local history, encrypted photos and videos |
| `lk-live` | LIVE rooms: list, chat, gifts and guests |
| `lk-media` | The player: cached downloads, quality by connection speed, MP4 and FLV, decoding and audio |
| `lk-net` | HTTP and WebSocket, cookies, proxy, and the precompiled request signer ([`firmador.wasm`](../crates/lk-net/FIRMADOR.md)) |
| `lk-desktop` | Notifications, tray icon, single instance |
| `lk-lang` | The 37 languages: texts, plurals, dates |
| `lk-model` | Shared types |
| `lk-data` | Files on this computer: settings and the encrypted session |
| `lk-spot` | Finds a known text inside a video frame, for translating it in place. Not switched on yet |
| `lk-update` | Finds, checks and applies new versions |
| `lk-setup` | The Windows installer |

## Rules

- **Nothing blocks the window.** Public calls return at once and the work runs on a tokio runtime owned by `lk-net`. Results come back as events through a channel, together with a callback that wakes the window up.
- **The window only paints when something changes**: input, an animation, a new video frame or an event.
- **Memory is a feature.** Images are decoded at the size they are shown and dropped when they leave the screen. Only the current video and the next one are open.
- **Texts are written in Spanish in the code** with `tr!("…")` and translated from `i18n/<code>.json`. A test walks the code and fails if a text is missing. Right-to-left languages mirror the whole window.
- **Cookies only go to TikTok's own domains**, and never to a log or an error message.

## Updates and releases

Each release has a signed manifest with its version and the hash of every file. The installer and the updater refuse anything that is not signed, does not match or is older than what is installed. The previous version is kept until the new one has started correctly.

## Tests

`cargo test --workspace` runs without network or account. Tests that need them are marked `#[ignore]`.
