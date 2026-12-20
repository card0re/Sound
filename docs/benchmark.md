# Benchmark

Measured with [`bench/bench.ps1`](../bench/bench.ps1): once a second it sums private bytes, working set and CPU time of the
app's **whole process tree** (web-based apps run many processes), while playing likes.

## Sound

Windows 11, release build, software renderer, `--autoplay likes`, v0.1.4, 4 minutes, 194 samples.

| | average | peak |
|---|---|---|
| Private memory | 17.7 MB | 19.1 MB |
| Working set | 58.2 MB | 59.6 MB |
| CPU (% of one core) | 0.79 % | |
| Processes | 1 | |
| Time to window | under 0.1 s, about 1 s on the very first launch | |
| `sound.exe` size | ~20 MB, no runtime to install | |

## Official app

Start the official SoundCloud app, start playing your likes, close other Edge windows (they share processes with
web apps and would inflate the numbers), then:

```
.\bench\bench.ps1 -App official -Minutes 10
```

## Why it's small

- Native UI ([Slint](https://slint.dev)) with the software renderer: no browser engine, no GPU context.
  The OpenGL renderer costs ~87 MB here, the software one ~12 MB.
- One process; network, decoding and covers on a few background threads.
- Covers are 50×50 and kept in a 300-entry LRU; a shuffled collection keeps only track ids until tracks are needed.
- Nothing polls the network while idle.
