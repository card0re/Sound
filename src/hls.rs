//! HLS (fMP4): начальный сегмент (#EXT-X-MAP) + куски .m4s, качаем по очереди в фоне.

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub url: String,
    pub duration: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playlist {
    pub init: Option<String>,
    pub segments: Vec<Segment>,
}

// shortcut: ссылки в плейлисте считаются абсолютными (у SoundCloud так); относительные — если появятся
pub fn parse_m3u8(text: &str) -> Result<Playlist, String> {
    let mut init = None;
    let mut segments = Vec::new();
    let mut pending: Option<f64> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(attrs) = line.strip_prefix("#EXT-X-KEY:") {
            if !attrs.contains("METHOD=NONE") {
                return Err("encrypted".into());
            }
        } else if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            init = attr(attrs, "URI");
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let d = rest.split(',').next().unwrap_or("").trim();
            pending = Some(d.parse().map_err(|_| format!("bad EXTINF: {line}"))?);
        } else if !line.starts_with('#')
            && let Some(duration) = pending.take()
        {
            segments.push(Segment {
                url: line.to_string(),
                duration,
            });
        }
    }
    if segments.is_empty() {
        return Err("playlist has no segments".into());
    }
    Ok(Playlist { init, segments })
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let start = attrs.find(&format!("{name}=\""))? + name.len() + 2;
    let end = attrs[start..].find('"')? + start;
    Some(attrs[start..end].to_string())
}

pub fn segment_for_time(segs: &[Segment], secs: f64) -> (usize, f64) {
    let mut t = 0.0;
    for (i, s) in segs.iter().enumerate() {
        if secs < t + s.duration {
            return (i, (secs - t).max(0.0));
        }
        t += s.duration;
    }
    (segs.len().saturating_sub(1), 0.0)
}

/// fMP4 (есть #EXT-X-MAP) → "mp4", иначе сегменты — mp3.
pub fn decoder_hint(p: &Playlist) -> &'static str {
    if p.init.is_some() { "mp4" } else { "mp3" }
}

pub struct HlsReader {
    rx: std::sync::mpsc::Receiver<io::Result<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    cancel: Arc<AtomicBool>,
}

impl HlsReader {
    pub fn new(agent: ureq::Agent, playlist: Playlist, start: usize) -> HlsReader {
        Self::with_fetcher(
            move |url| {
                let mut resp = agent
                    .get(url)
                    .config()
                    .timeout_global(Some(Duration::from_secs(8)))
                    .build()
                    .call()
                    .map_err(io::Error::other)?;
                if !resp.status().is_success() {
                    return Err(io::Error::other(format!("HTTP {}", resp.status())));
                }
                resp.body_mut()
                    .with_config()
                    .limit(64 * 1024 * 1024)
                    .read_to_vec()
                    .map_err(io::Error::other)
            },
            playlist,
            start,
        )
    }

    /// Фоновый поток качает init + сегменты с `start`, держа впереди не больше 3 кусков.
    pub fn with_fetcher(
        mut fetch: impl FnMut(&str) -> io::Result<Vec<u8>> + Send + 'static,
        playlist: Playlist,
        start: usize,
    ) -> HlsReader {
        let (tx, rx) = std::sync::mpsc::sync_channel(3);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::spawn(move || {
            let urls = playlist
                .init
                .into_iter()
                .chain(playlist.segments.into_iter().skip(start).map(|s| s.url));
            for url in urls {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let mut result = fetch(&url);
                for _ in 1..3 {
                    if result.is_ok() || stop.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    result = fetch(&url);
                }
                let failed = result.is_err();
                if tx.send(result).is_err() || failed {
                    return; // читатель ушёл или сеть умерла
                }
            }
        });
        HlsReader {
            rx,
            buf: Vec::new(),
            pos: 0,
            cancel,
        }
    }

    /// Выставить true — чтение сразу закончится (нужно, чтобы смена трека не ждала сеть).
    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
}

impl Read for HlsReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // читаем из звукового потока rodio: никогда не ждём сеть дольше 100 мс без проверки отмены
        while self.pos >= self.buf.len() {
            if self.cancel.load(Ordering::SeqCst) {
                return Ok(0);
            }
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(chunk) => {
                    self.buf = chunk?;
                    self.pos = 0;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(0), // всё скачано
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(url: &str, d: f64) -> Segment {
        Segment {
            url: url.into(),
            duration: d,
        }
    }

    #[test]
    fn parses_segments_and_init() {
        let p = parse_m3u8("#EXTM3U\n#EXT-X-MAP:URI=\"https://a/init.mp4?x=1\"\n#EXTINF:10.0,\nhttps://a/1.m4s\n#EXTINF:4.5,\nhttps://a/2.m4s\n#EXT-X-ENDLIST\n").unwrap();
        assert_eq!(p.init.as_deref(), Some("https://a/init.mp4?x=1"));
        assert_eq!(p.segments, vec![seg("https://a/1.m4s", 10.0), seg("https://a/2.m4s", 4.5)]);
    }

    #[test]
    fn handles_crlf() {
        let p = parse_m3u8("#EXTM3U\r\n#EXTINF:3,\r\nhttps://a/1\r\n").unwrap();
        assert_eq!(p.segments, vec![seg("https://a/1", 3.0)]);
    }

    #[test]
    fn rejects_encrypted_playlist() {
        assert!(parse_m3u8("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:10,\nhttps://a/1\n").is_err());
        assert!(parse_m3u8("#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:10,\nhttps://a/1\n").is_ok());
    }

    #[test]
    fn finds_segment_for_time() {
        let s = vec![seg("a", 10.0), seg("b", 10.0)];
        assert_eq!(segment_for_time(&s, 15.0), (1, 5.0));
        assert_eq!(segment_for_time(&s, 0.0), (0, 0.0));
        assert_eq!(segment_for_time(&s, 99.0).0, 1);
    }

    #[test]
    fn parses_real_playlist() {
        let p = parse_m3u8(include_str!("../tests/fixtures/playlist.m3u8")).unwrap();
        assert!(p.init.is_some());
        assert!(!p.segments.is_empty());
    }

    #[test]
    fn hls_reader_emits_init_then_segments_from_start() {
        let pl = Playlist {
            init: Some("i".into()),
            segments: vec![seg("a", 1.0), seg("b", 1.0), seg("c", 1.0)],
        };
        let mut r = HlsReader::with_fetcher(|u| Ok(u.as_bytes().to_vec()), pl, 1);
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"ibc");
    }

    #[test]
    fn hls_reader_retries_then_succeeds() {
        let pl = Playlist {
            init: None,
            segments: vec![seg("a", 1.0)],
        };
        let mut n = 0;
        let mut r = HlsReader::with_fetcher(
            move |_| {
                n += 1;
                if n < 3 { Err(io::Error::other("net")) } else { Ok(b"ok".to_vec()) }
            },
            pl,
            0,
        );
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"ok");
    }

    #[test]
    fn hint_from_playlist_kind() {
        let fmp4 = Playlist {
            init: Some("i".into()),
            segments: vec![seg("a", 1.0)],
        };
        let mp3 = Playlist {
            init: None,
            segments: vec![seg("a.mp3", 1.0)],
        };
        assert_eq!(decoder_hint(&fmp4), "mp4");
        assert_eq!(decoder_hint(&mp3), "mp3");
    }

    #[test]
    fn cancelled_reader_ends_promptly_even_if_fetch_hangs() {
        let pl = Playlist {
            init: None,
            segments: vec![seg("a", 1.0)],
        };
        let mut r = HlsReader::with_fetcher(
            |_| {
                std::thread::sleep(std::time::Duration::from_secs(5));
                Ok(b"late".to_vec())
            },
            pl,
            0,
        );
        r.cancel_handle().store(true, std::sync::atomic::Ordering::SeqCst);
        let t = std::time::Instant::now();
        let mut buf = [0u8; 4];
        assert_eq!(r.read(&mut buf).unwrap(), 0);
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn hls_reader_gives_error_after_3_failures() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = calls.clone();
        let pl = Playlist {
            init: None,
            segments: vec![seg("a", 1.0), seg("b", 1.0)],
        };
        let mut r = HlsReader::with_fetcher(
            move |_| {
                c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err(io::Error::other("net"))
            },
            pl,
            0,
        );
        let mut out = Vec::new();
        assert!(r.read_to_end(&mut out).is_err());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }
}
