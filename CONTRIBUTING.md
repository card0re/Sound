# Contributing

## Build and check

```
cargo build
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the same three checks on Windows for every pull request.

## Layout

| Path | What it is |
|---|---|
| `src/api.rs` | SoundCloud `api-v2` client: likes, feed, search, stations, playlists, token refresh |
| `src/model.rs` | API types and the "can this track be played" decision |
| `src/hls.rs`, `src/player.rs` | HLS (fMP4/AAC, MP3) download and playback on a background thread |
| `src/queue.rs` | Play queue: lazy slots (ids loaded in batches), shuffle, generations |
| `src/bus.rs` | Playback events (started, paused, finished…) shared by history, mini player, tray, media keys |
| `src/history.rs`, `src/search_history.rs` | Local listening and search history |
| `src/app/` | UI glue: state, worker threads, playback flow, views, mini player, tray, settings |
| `ui/*.slint` | The interface ([Slint](https://slint.dev)) |
| `src/bin/recon.rs` | Developer tool: inspect your likes' formats, regenerate test fixtures, play a track from the console |
| `bench/` | Memory/CPU benchmark scripts |

Most logic lives in the library (`src/*.rs`) and has unit tests; `src/app/` only wires it to the window.

## Tests that use the network

Tests marked `#[ignore]` talk to the real API with the token in your config:

```
cargo test -- --ignored
```

Careful: if your token is close to expiry these tests renew it, and the refresh token is single-use, so a Sound window running at the same time will be signed out.

## Test fixtures

`tests/fixtures/*.json` come from public search results, never from someone's account:

```
cargo run --bin recon -- fixtures
```

Please don't commit fixtures made from your own likes, history or playlists.

## Rules of the road

- No DRM circumvention and no captcha/anti-bot workarounds.
- Keep the memory footprint small: check `bench/mem.ps1` before and after UI changes.
