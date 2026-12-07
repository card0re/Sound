//! Поток плеера: HLS → rodio Decoder (symphonia: fMP4 + AAC) → звуковая карта.

use crate::api::{Api, ApiError};
use crate::hls::{HlsReader, Playlist, decoder_hint, parse_m3u8, segment_for_time};
use crate::model::{Track, pick_transcoding};
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub enum PlayerCmd {
    Load {
        generation: u64,
        playlist: Playlist,
        start_secs: f64,
    },
    Pause,
    Resume,
    Seek(f64),
    Volume(f32),
    Stop,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    Position { generation: u64, secs: f64 },
    Ended { generation: u64 },
    Error { generation: u64, msg: String },
}

/// Трек → готовый к игре плейлист (только незашифрованный HLS).
/// Ошибку API отдаём как есть: протухший токен должен вести к экрану входа, а не к следующему треку.
pub fn resolve_source(api: &Api, t: &Track) -> Result<Playlist, ApiError> {
    let unsupported = || ApiError::Parse("unsupported format".into());
    let tr = pick_transcoding(t).ok_or_else(unsupported)?;
    if tr.format.protocol != "hls" {
        return Err(unsupported());
    }
    let url = api.stream_url(t, tr)?;
    let mut resp = api.agent().get(&url).call().map_err(|e| ApiError::Net(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(ApiError::Http(resp.status().as_u16()));
    }
    let text = resp.body_mut().read_to_string().map_err(|e| ApiError::Net(e.to_string()))?;
    parse_m3u8(&text).map_err(ApiError::Parse)
}

/// rodio требует Seek и Sync; наш поток не перематывается — перемотка = перезапуск с нужного сегмента.
struct Stream {
    inner: Mutex<HlsReader>,
    failed: Arc<AtomicBool>,
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let r = self.inner.get_mut().unwrap().read(buf);
        if r.is_err() {
            self.failed.store(true, Ordering::SeqCst);
        }
        r
    }
}

impl Seek for Stream {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "stream is not seekable"))
    }
}

pub fn spawn_player(agent: ureq::Agent, on_event: impl Fn(PlayerEvent) + Send + 'static) -> Sender<PlayerCmd> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || run(agent, rx, on_event));
    tx
}

/// Перемотка перезапускает поток; если до неё стояла пауза — новый поток тоже на паузе.
pub fn should_autoplay_after_seek(was_paused: bool) -> bool {
    !was_paused
}

/// Столько секунд без движения позиции (после того как она уже шла) — считаем, что устройство пропало.
// shortcut: долгий сетевой затык тоже выглядит как «встал»; тогда просто перезапросим с той же позиции
const STALL_SECS: u32 = 6;

struct Current {
    /// Свой Player на каждый трек: старый просто бросаем (drop не ждёт звуковой поток, в отличие от clear()).
    player: rodio::Player,
    cancel: Arc<AtomicBool>,
    generation: u64,
    playlist: Playlist,
    base_secs: f64,
    failed: Arc<AtomicBool>,
    finished: bool,
    last_pos: f64,
    progressed: bool,
    stalled: u32,
}

impl Drop for Current {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn open_sink() -> Result<rodio::MixerDeviceSink, String> {
    let mut s = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| format!("no audio device: {e}"))?;
    s.log_on_drop(false);
    Ok(s)
}

fn run(agent: ureq::Agent, rx: Receiver<PlayerCmd>, on_event: impl Fn(PlayerEvent)) {
    let mut sink: Option<rodio::MixerDeviceSink> = None;
    let mut volume = 1.0f32;
    let mut cur: Option<Current> = None;

    let load = |sink: &rodio::MixerDeviceSink,
                generation: u64,
                playlist: Playlist,
                secs: f64,
                autoplay: bool,
                volume: f32|
     -> Result<Current, String> {
        let (idx, offset) = segment_for_time(&playlist.segments, secs);
        let base_secs: f64 = playlist.segments[..idx].iter().map(|s| s.duration).sum();
        let failed = Arc::new(AtomicBool::new(false));
        let reader = HlsReader::new(agent.clone(), playlist.clone(), idx);
        let cancel = reader.cancel_handle();
        let stream = Stream {
            inner: Mutex::new(reader),
            failed: failed.clone(),
        };
        let decoder = rodio::Decoder::builder()
            .with_data(stream)
            .with_seekable(false)
            .with_hint(decoder_hint(&playlist))
            .build()
            .map_err(|e| format!("decoder: {e}"))?;
        use rodio::Source;
        let player = rodio::Player::connect_new(sink.mixer());
        player.set_volume(volume);
        if !autoplay {
            player.pause();
        }
        player.append(decoder.skip_duration(Duration::from_secs_f64(offset)));
        if autoplay {
            player.play();
        }
        Ok(Current {
            player,
            cancel,
            generation,
            playlist,
            base_secs: base_secs + offset,
            failed,
            finished: false,
            last_pos: 0.0,
            progressed: false,
            stalled: 0,
        })
    };
    // открыть устройство при необходимости (его могли выдернуть и вернуть) и загрузить
    let start = |sink: &mut Option<rodio::MixerDeviceSink>, generation: u64, playlist: Playlist, secs: f64, autoplay: bool, volume: f32| {
        if sink.is_none() {
            *sink = Some(open_sink()?);
        }
        load(sink.as_ref().unwrap(), generation, playlist, secs, autoplay, volume)
    };

    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(PlayerCmd::Load {
                generation,
                playlist,
                start_secs,
            }) => {
                cur = None;
                match start(&mut sink, generation, playlist, start_secs, true, volume) {
                    Ok(c) => cur = Some(c),
                    Err(msg) => on_event(PlayerEvent::Error { generation, msg }),
                }
            }
            Ok(PlayerCmd::Seek(secs)) => {
                if let Some(c) = cur.take() {
                    let (generation, playlist, paused) = (c.generation, c.playlist.clone(), c.player.is_paused());
                    drop(c);
                    match start(&mut sink, generation, playlist, secs, should_autoplay_after_seek(paused), volume) {
                        Ok(c) => cur = Some(c),
                        Err(msg) => on_event(PlayerEvent::Error { generation, msg }),
                    }
                }
            }
            Ok(PlayerCmd::Pause) => cur.iter().for_each(|c| c.player.pause()),
            Ok(PlayerCmd::Resume) => cur.iter().for_each(|c| c.player.play()),
            Ok(PlayerCmd::Volume(v)) => {
                volume = v;
                cur.iter().for_each(|c| c.player.set_volume(v));
            }
            Ok(PlayerCmd::Stop) => cur = None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let mut reopen_at: Option<(u64, Playlist, f64)> = None;
        if let Some(c) = cur.as_mut().filter(|c| !c.finished) {
            if c.player.empty() {
                c.finished = true;
                on_event(if c.failed.load(Ordering::SeqCst) {
                    PlayerEvent::Error {
                        generation: c.generation,
                        msg: "network: stream interrupted".into(),
                    }
                } else {
                    PlayerEvent::Ended { generation: c.generation }
                });
            } else if !c.player.is_paused() {
                let pos = c.player.get_pos().as_secs_f64();
                if pos > c.last_pos {
                    c.last_pos = pos;
                    c.progressed = true;
                    c.stalled = 0;
                } else if c.progressed {
                    c.stalled += 1;
                }
                if c.stalled >= STALL_SECS {
                    reopen_at = Some((c.generation, c.playlist.clone(), c.base_secs + c.last_pos));
                } else {
                    on_event(PlayerEvent::Position {
                        generation: c.generation,
                        secs: c.base_secs + pos,
                    });
                }
            }
        }
        if let Some((generation, playlist, secs)) = reopen_at {
            cur = None;
            sink = None;
            match start(&mut sink, generation, playlist, secs, true, volume) {
                Ok(c) => cur = Some(c),
                Err(msg) => on_event(PlayerEvent::Error { generation, msg }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_seek_keeps_pause() {
        assert!(!should_autoplay_after_seek(true));
        assert!(should_autoplay_after_seek(false));
    }
}
