<p align="center"><a href="https://github.com/Linkmail16/LinkTok/releases/latest"><img src="docs/social.png" alt="LinkTok, a native TikTok client for Windows and Linux, written in Rust"></a></p>

<p align="center">
  <a href="https://github.com/Linkmail16/LinkTok/releases/latest"><b>Download</b></a>&nbsp; · &nbsp;<a href="#what-it-does">What it does</a>&nbsp; · &nbsp;<a href="#is-my-account-safe">Is my account safe?</a>&nbsp; · &nbsp;<a href="#build-it-yourself">Build it</a>&nbsp; · &nbsp;<a href="README.es.md">Español</a>
</p>

<p align="center">
  <a href="https://github.com/Linkmail16/LinkTok/releases/latest"><img src="https://img.shields.io/github/v/release/Linkmail16/LinkTok?style=for-the-badge&color=fe2c55&labelColor=161823&label=version" alt="version"></a>
  <img src="https://img.shields.io/badge/Windows%20%C2%B7%20Linux-161823?style=for-the-badge" alt="Windows, Linux">
  <img src="https://img.shields.io/badge/Rust-161823?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/GPL--3.0-161823?style=for-the-badge" alt="GPL-3.0"></a>
</p>

TikTok in its own window, without a browser behind it. LinkTok has its own video player and draws its own interface, so it opens quickly and stays light.

<table align="center">
  <tr>
    <td align="center" width="260"><h1>90 %</h1><b>less memory</b><br>about 50 MB instead of 530</td>
    <td align="center" width="260"><h1>70 %</h1><b>less CPU</b><br>about 2 % instead of 7 %</td>
    <td align="center" width="260"><h1>1</h1><b>process</b><br>instead of 8</td>
  </tr>
</table>
<p align="center"><sub>Compared with tiktok.com in Edge, watching For You on the same PC. <a href="#how-i-measured-it">How I measured it</a></sub></p>

> [!WARNING]
> **LinkTok is unofficial.** It is not affiliated with, endorsed by or sponsored by TikTok or ByteDance, and using an unofficial client may be against TikTok's Terms of Service. [Read this before you sign in](#is-my-account-safe).

## What it does

| | LinkTok | tiktok.com |
|---|:---:|:---:|
| Works without a browser | **Yes** | No |
| Themes | **11** | Light and dark |
| Keeps LIVE rooms out of your feed | **Yes** | No |
| Downloads sounds | **Yes** | No |
| `Ctrl+K` to jump to any chat, page or setting | **Yes** | No |
| Pauses if your connection changes country, to protect your account | **Yes** | No |
| Uploading, reposting, collections, sending gifts | Not yet | **Yes** |


<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/feed-dark.png" alt="The For You feed"><br><b>The feed you know</b><br>For You, Following, Friends, Explore, search, stories, photo posts and captions. You choose the quality and the speed, and you can keep LIVE rooms out of it.</td>
    <td width="50%" valign="top"><img src="docs/messages.png" alt="Messages"><br><b>Full messages</b><br>Private chats and groups, replies, reactions, photos, videos, stickers, streaks, bubbles and backgrounds. What you were writing waits for you in each chat.</td>
  </tr>
  <tr>
    <td valign="top"><img src="docs/live.png" alt="A LIVE room"><br><b>LIVE</b><br>Chat, guests, gifts and top viewers. You only join a room after staying a few seconds, so passing by doesn't announce you.</td>
    <td valign="top"><img src="docs/feed-light.png" alt="The light theme"><br><b>Your way</b><br>11 themes, light and dark, and 37 languages, including right-to-left ones. It follows your system on its own.</td>
  </tr>
</table>

And also:

- **A floating player** that keeps a video or a LIVE on top while you do something else.
- **Sounds:** their pages, the ones you saved and the Music tab of artists, to listen to and download.
- **Protection for your account:** if your connection moves to another country, with a VPN for example, LinkTok pauses and asks before going on. TikTok may take that for a stolen account and sign you out everywhere.
- **Link previews** in chats. TikTok profiles, LIVEs, videos and sounds get their own card and open inside LinkTok.
- **Several accounts:** switch between them without signing in again. Only the open one gets messages and notifications.
- **Sign in** with a QR code, or with the cookies of your browser in whatever format you have them.
- **Made for the desktop:** notifications, tray icon, keyboard shortcuts, `Ctrl+K` to jump anywhere, and a limit for the space it uses.

**Not there yet:** voice messages and calls (TikTok only allows them from its phone app), uploading videos, reposting, collections and playlists, reporting, voting in polls, buying coins, sending gifts, and macOS.

## Install

| Your computer | File |
|---|---|
| **Windows** | [`LinkTok-Installer.exe`](https://github.com/Linkmail16/LinkTok/releases/latest). It is 1 MB: it looks at your computer and downloads the right version |
| Windows, without installing | `LinkTok-…-windows-x64.zip`, `-x86.zip` for 32-bit or `-arm64.zip` |
| **Linux**, 64-bit | `LinkTok-…-linux-x64.tar.gz` |

You need Windows 10 version 1809 or newer, or a Linux with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36). LinkTok updates itself, and you can turn that off in Settings.

<details>
<summary><b>Windows shows a blue "Windows protected your PC" screen</b></summary>

The programs are not signed with a paid certificate, so it may appear the first time. If you got the file from this page, choose *More info* and then *Run anyway*. Every release has a `SHA256SUMS` file if you want to check it.
</details>

<details>
<summary><b>Captchas</b></summary>

They need a web component. On Windows it is WebView2, from Microsoft, which Windows 11 and most Windows 10 computers already have; if yours doesn't, the installer adds it. On Linux it is WebKitGTK, which is optional: `libwebkit2gtk-4.1-0` on Debian and Ubuntu, `webkit2gtk4.1` on Fedora, `webkit2gtk-4.1` on Arch. Without it, LinkTok uses Edge, Chrome, Chromium or Brave if you have one.
</details>

<details>
<summary><b>Proxies</b></summary>

LinkTok uses the one set in Windows, and notices if you change it. On Linux, the one in `HTTPS_PROXY` or `ALL_PROXY`. Proxy scripts (PAC) are not supported.
</details>

<details>
<summary><b>What has been tested</b></summary>

I use it on 64-bit Windows 11 and test it on Ubuntu. The 32-bit version opens but has had little testing, and the ARM64 one compiles but nobody has tried it yet. Tell me how it goes.
</details>

## Is my account safe?

I can't promise it. Using an unofficial client may be against TikTok's Terms of Service, and TikTok could restrict or close an account that uses one. If losing your account would be a serious problem for you, don't use LinkTok.

LinkTok only does what you click. It will never automate likes, follows or messages, inflate views, or show private content you can't already see.

If TikTok asks for a captcha, you solve it yourself: inside LinkTok on Windows, in a small window on Linux. It is TikTok's own captcha, and LinkTok never solves it for you.

## Privacy

- There is no LinkTok server. The app talks to TikTok directly, and to GitHub to look for updates. If WebView2 is missing and you choose to install it, it is downloaded from Microsoft.
- Link previews in chats ask that website for its title and picture, without your cookies. If someone sends you a link to a site that is not well known, nothing is requested until you press *Load preview*.
- Nothing is sent to me: no analytics, no crash reports.
- Your session is stored on your computer only, encrypted with Windows DPAPI, or with a key from the system keyring on Linux (without a keyring it is a plain file only your user can read). Signing out deletes it, along with the saved messages. Saved messages and settings are plain files on your computer.
- Like its website, LinkTok tells TikTok which videos you play. That is what your For You feed is built from.

## How I measured it

- Ryzen 5 4600G, Radeon RX 580, 32 GB of RAM, Windows 11. Videos decoded by the graphics card.
- LinkTok: release build, signed in. Edge: a new profile with a single tab and no extensions, signed out.
- A reading every few seconds for 40 seconds, with a video playing. "Private memory" is the private working set, the number Task Manager shows by default. For Edge it is the sum of all its processes.
- CPU is the share of the whole processor, all 12 threads.
- They were not playing the same videos, and a longer session, a LIVE room or a long chat uses more. Memory reserved but not in RAM (commit) was about 340 MB for LinkTok.
- On Linux it needs more: 164 to 187 MB in the same feed, signed out, on Ubuntu.

With the pages it shares with other programs, LinkTok uses 72 to 84 MB and Edge 916 to 1,013 MB.

## Build it yourself

You need [Rust](https://rustup.rs) 1.96 or newer.

```sh
git clone https://github.com/Linkmail16/LinkTok
cd LinkTok
cargo run --release
```

**Windows** also needs the Visual Studio Build Tools (C++ and the Windows SDK), CMake, [NASM](https://nasm.us) and LLVM, with `LIBCLANG_PATH` pointing to its `bin` folder.

**Linux** also needs some packages and a small build of FFmpeg, which a script makes for you:

```sh
sudo apt install build-essential cmake ninja-build git pkg-config curl xz-utils nasm libclang-dev
bash tools/ffmpeg_linux.sh ~/ffmpeg
FFMPEG_DIR=~/ffmpeg cargo run --release
```

The code is split into small crates; [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains what each one does.

## Contributing

Bug reports, translations and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) has the details. The translations live in [`i18n/`](i18n), one file per language, and most of them have not been checked by a native speaker yet, so if something reads badly in yours, that is a very useful thing to report.

## License

LinkTok is free software under the [GPL-3.0-or-later](LICENSE), except for the small module that signs requests, which [comes compiled](crates/lk-net/FIRMADOR.md) to avoid trouble and keep this repository around for longer. It bundles SQLite and BoringSSL (and, on Linux, a minimal LGPL build of FFmpeg), and uses the [TikTok Sans](https://github.com/tiktok/TikTokSans) font (OFL 1.1). Trademarks, videos, stickers and gifts belong to their owners and are not covered by this license. The screenshots use made-up people and frames from Blender open movies ([credits](docs/CREDITS.md)).

<p align="center"><sub>Made by <a href="https://github.com/Linkmail16">Linkmail</a>. If you like LinkTok, a star helps more people find it.</sub></p>
