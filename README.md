<p align="center"><img src="assets/icon.png" width="96" alt=""></p>

<h1 align="center">Sound</h1>

<p align="center">A lightweight native SoundCloud client for Windows, written in Rust.<br>
The official app is a web page inside Microsoft Edge/WebView2. Sound plays the same music in about <b>15 MB of RAM</b>.</p>

<p align="center"><img src="docs/screenshots/main.png" width="720" alt="Sound: search results with the waveform seek bar"></p>

> **Unofficial.** Sound is not affiliated with, endorsed by or connected to SoundCloud. It talks to the same internal API the SoundCloud website uses, which can change at any time.

## Why

| | Sound |
|---|---|
| Memory while playing (private) | 15 MB |
| CPU while playing | 0.7 % of one core |
| Processes | 1 |
| Cold start to window | ~0.1 s |

10 minutes of playing likes, see [docs/benchmark.md](docs/benchmark.md) for the method and how to measure the official app on your machine.

## Features

- **Your SoundCloud**: likes, the following feed, liked playlists, track stations, search with recent searches and suggestions.
- **Waveform seek bar**: the track's own waveform, click anywhere to jump.
- **Shuffle and repeat**: shuffle covers your whole likes collection (not just the loaded page); repeat all / one.
- **Autostation**: when a queue ends, Sound keeps going with a station based on the last track.
- **Mini player**: a small always-on-top window; hide everything to the tray and keep listening.
- **Tray and media keys**: play/pause/next from the keyboard media keys, the Windows media overlay and the tray menu.
- **Listening history**, stored locally.
- **Light and dark themes** (or follow Windows).
- **Keyboard shortcuts** (below).

<p align="center"><img src="docs/screenshots/mini.png" width="380" alt="Mini player"> &nbsp; <img src="docs/screenshots/light.png" width="420" alt="Light theme"></p>

## Install

**[Download sound.exe](https://github.com/card0re/Sound/releases/latest/download/sound.exe)** and run it. No installer, no runtime. All versions are in [Releases](https://github.com/card0re/Sound/releases).

The file is built by GitHub Actions from this repository. It isn't code-signed, so Windows SmartScreen may warn on first launch: **More info → Run anyway**.

On launch Sound adds itself to the Start menu: Windows takes the name and icon for the media controls from that shortcut.

Or build it yourself (Rust 1.88+):

```
cargo build --release
target\release\sound.exe
```

## Sign in

Click **Sign in with SoundCloud** and sign in as usual (email, Google, Apple or Facebook) in the window that opens. That's it: Sound picks up the session, closes the window and keeps you signed in.

The sign-in window is a Microsoft Edge WebView2 view (built into Windows 11). It only runs while that window is open; after it closes Sound is back to its usual footprint. Tokens are stored in `%APPDATA%\Sound\config.json`.

If the sign-in window doesn't work for you, the same screen accepts the `oauth_token` and `oauth_refresh_token` cookies from soundcloud.com (F12 → Application → Cookies).

## Keyboard shortcuts

| Key | Action |
|---|---|
| Space | Play / pause |
| ← / → | Seek −10 s / +10 s |
| Shift + ← / → | Previous / next track |
| ↑ / ↓ | Volume |
| `/` or Ctrl+F | Search |
| Esc | Leave the search box |
| M | Mini player |

## Limitations

- **Liking** opens the track in your browser: SoundCloud protects write requests with a captcha, and Sound does not try to get around it. The ♥ updates by itself a few seconds after you like it there.
- **DRM-protected tracks** (some label releases for Go+) are marked "protected" and open in the browser. Sound does not decrypt them.
- Windows 11 (icons use the Segoe Fluent Icons font that ships with it; Windows 10 works but shows missing icons).
- Turning shuffle off keeps the current shuffled order; click a track to start over in the original order.

## Command line

```
sound.exe --autoplay likes          start playing your likes
sound.exe --autoplay feed           start playing your feed
sound.exe --autoplay station:<id>   start a station from a track id
```

`SOUND_CONFIG_DIR` points Sound at another settings folder (a second profile, or tests).

## License

MIT, see [LICENSE](LICENSE).

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)

The UI is made with [Slint](https://slint.dev) under its royalty-free license.
