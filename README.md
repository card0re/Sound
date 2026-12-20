<img src="assets/icon.png" width="80" align="left" alt="">

# Sound

SoundCloud for Windows without a browser inside. A native Rust app that uses about 15 MB of RAM.

### [⬇ Download sound.exe](https://github.com/card0re/Sound/releases/latest/download/sound.exe)

![Sound](docs/screenshots/main.png)

## What's inside

- Your likes, feed, playlists and stations, plus search
- Seek by clicking the waveform
- Shuffle across all your likes, not just the ones on screen
- Mini player, tray, media keys
- Listening history, light and dark themes

<img src="docs/screenshots/light.png" width="480" alt="Light theme"> <img src="docs/screenshots/mini.png" width="320" alt="Mini player">

## First launch

There's nothing to install. The file isn't signed, so Windows may show a warning: click **More info**, then **Run anyway**.

Press **Sign in** and log in to SoundCloud as usual. Your session stays on your computer, in `%APPDATA%\Sound`.

## Shortcuts

| Key | |
|---|---|
| Space | Play or pause |
| ← → | Skip 10 seconds |
| Shift + ← → | Previous or next track |
| ↑ ↓ | Volume |
| Ctrl+F or / | Search |
| M | Mini player |

## Good to know

- The ♥ button opens the track in your browser. SoundCloud puts a captcha on likes from other apps.
- Some label tracks are DRM-protected and only play in the browser.
- Made for Windows 11. On Windows 10 some icons may be missing.

## Build it yourself

```
cargo build --release
```

Want to help? See [CONTRIBUTING.md](CONTRIBUTING.md). Memory and CPU numbers are in [docs/benchmark.md](docs/benchmark.md).

---

Unofficial, not affiliated with SoundCloud. [MIT license](LICENSE).

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)
