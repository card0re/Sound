# Benchmark

Measured with [`bench/bench.ps1`](../bench/bench.ps1): once a second it sums private bytes, working set and CPU time of the
app's **whole process tree** (web-based apps run many processes), for 10 minutes of playing likes.

## Sound

Windows 11, release build, software renderer, `--autoplay likes`, 10 minutes, 494 samples.

| | average | peak |
|---|---|---|
| Private memory | 15.0 MB | 16.2 MB |
| Working set | 43.9 MB | 45.2 MB |
| CPU (% of one core) | 0.74 % | |
| Processes | 1 | |
| Cold start to window | 104 ms | |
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
