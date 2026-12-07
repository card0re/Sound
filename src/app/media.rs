//! Медиаклавиши и плашка Windows (SMTC) — подписчик шины событий.

use super::AppWindow;
use super::state::subscribe;
use slint::ComponentHandle;
use sound::bus::PlaybackEvent;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};

/// Нужен HWND, а он есть только у показанного окна — вызывать после показа.
pub fn attach(ui: &AppWindow) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    let Some(RawWindowHandle::Win32(h)) = handle.window_handle().ok().map(|w| w.as_raw()) else {
        return;
    };
    let Ok(mut controls) = MediaControls::new(PlatformConfig {
        display_name: "Sound",
        dbus_name: "sound",
        hwnd: Some(h.hwnd.get() as *mut std::ffi::c_void),
    }) else {
        return;
    };
    let weak = ui.as_weak();
    let attached = controls.attach(move |e: MediaControlEvent| {
        let _ = weak.upgrade_in_event_loop(move |ui| match e {
            MediaControlEvent::Play | MediaControlEvent::Pause | MediaControlEvent::Toggle => ui.invoke_play_pause(),
            MediaControlEvent::Next => ui.invoke_next(),
            MediaControlEvent::Previous => ui.invoke_prev(),
            _ => {}
        });
    });
    if attached.is_err() {
        return;
    }
    subscribe(move |e| {
        let _ = match e {
            PlaybackEvent::Started(t) => {
                let _ = controls.set_metadata(MediaMetadata {
                    title: Some(&t.title),
                    artist: Some(&t.user.username),
                    duration: Some(std::time::Duration::from_millis(t.duration)),
                    ..Default::default()
                });
                controls.set_playback(MediaPlayback::Playing { progress: None })
            }
            PlaybackEvent::Resumed => controls.set_playback(MediaPlayback::Playing { progress: None }),
            PlaybackEvent::Paused => controls.set_playback(MediaPlayback::Paused { progress: None }),
            PlaybackEvent::Stopped => controls.set_playback(MediaPlayback::Stopped),
            PlaybackEvent::Progress(_) | PlaybackEvent::Finished { .. } => Ok(()),
        };
    });
}
