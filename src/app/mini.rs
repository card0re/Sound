use super::playback;
use super::state::{subscribe, with_state};
use super::{AppWindow, MiniWindow};
use slint::ComponentHandle;
use sound::bus::PlaybackEvent;
use std::cell::{Cell, RefCell};

thread_local! {
    static MINI: RefCell<Option<MiniWindow>> = const { RefCell::new(None) };
    static MINI_MODE: Cell<bool> = const { Cell::new(false) };
}

fn main_window() -> Option<AppWindow> {
    with_state(|st| st.ui.upgrade())
}

fn with_mini<R>(f: impl FnOnce(&MiniWindow) -> R) -> Option<R> {
    MINI.with(|m| m.borrow().as_ref().map(f))
}

fn ensure() {
    if MINI.with(|m| m.borrow().is_some()) {
        return;
    }
    let Ok(mini) = MiniWindow::new() else { return };
    mini.on_play_pause(playback::play_pause);
    mini.on_next(playback::next);
    mini.on_prev(playback::prev);
    mini.on_seek(|s| playback::seek(s as f64));
    mini.on_like(super::views::toggle_like_current);
    mini.on_expand(show_main);
    mini.on_to_tray(hide_all);
    mini.on_quit(super::quit);
    let weak = mini.as_weak();
    mini.on_drag(move |dx, dy| {
        if let Some(m) = weak.upgrade() {
            let w = m.window();
            let s = w.scale_factor();
            let p = w.position();
            w.set_position(slint::PhysicalPosition::new(p.x + (dx * s) as i32, p.y + (dy * s) as i32));
        }
    });
    if let Some((x, y)) = sound::config::Config::load_from(&sound::config::config_path()).mini_pos {
        mini.window().set_position(slint::PhysicalPosition::new(x, y));
    }
    mini.set_theme_mode(super::settings::theme_index(
        sound::config::Config::load_from(&sound::config::config_path()).theme,
    ));
    MINI.with(|m| *m.borrow_mut() = Some(mini));
    subscribe(|e| {
        let _ = with_mini(|m| match e {
            PlaybackEvent::Started(t) => {
                m.set_track_title(t.title.as_str().into());
                m.set_artist(t.user.username.as_str().into());
                m.set_duration(t.duration as f32 / 1000.0);
                m.set_position(0.0);
                m.set_playing(true);
                m.set_wave(Default::default());
                sync_track_state(m);
            }
            PlaybackEvent::Progress(s) => {
                m.set_position(*s as f32);
                sync_track_state(m);
            }
            PlaybackEvent::Paused | PlaybackEvent::Stopped => m.set_playing(false),
            PlaybackEvent::Resumed => m.set_playing(true),
            PlaybackEvent::Finished { .. } => {}
        });
    });
    sync_from_main();
}

fn sync_track_state(m: &MiniWindow) {
    with_state(|st| {
        let Some(t) = st.queue.as_ref().and_then(|q| q.current()) else {
            return;
        };
        m.set_liked(st.liked.contains(&t.id));
        if let Some(img) = st
            .large_cover
            .as_ref()
            .filter(|(id, _)| *id == t.id)
            .map(|(_, img)| img)
            .or_else(|| st.covers.peek(t.id))
        {
            m.set_cover(img.clone());
        }
    });
}

fn sync_from_main() {
    let Some(ui) = main_window() else { return };
    let current = with_state(|st| st.queue.as_ref().and_then(|q| q.current().cloned()));
    let _ = with_mini(|m| {
        if let Some(t) = current {
            m.set_track_title(t.title.as_str().into());
            m.set_artist(t.user.username.as_str().into());
        }
        m.set_duration(ui.get_duration());
        m.set_position(ui.get_position());
        m.set_playing(ui.get_playing());
        m.set_wave(ui.get_wave());
        sync_track_state(m);
    });
}

pub fn apply_theme(mode: i32) {
    let _ = with_mini(|m| m.set_theme_mode(mode));
}

pub fn set_wave(bars: slint::ModelRc<f32>) {
    let _ = with_mini(|m| m.set_wave(bars));
}

pub fn show_mini() {
    ensure();
    sync_from_main();
    let _ = with_mini(|m| m.show());
    if let Some(ui) = main_window() {
        let _ = ui.hide();
    }
    MINI_MODE.with(|c| c.set(true));
}

pub fn show_main() {
    save_position();
    let _ = with_mini(|m| m.hide());
    if let Some(ui) = main_window() {
        let _ = ui.show();
    }
    MINI_MODE.with(|c| c.set(false));
}

pub fn toggle() {
    if MINI_MODE.with(Cell::get) { show_main() } else { show_mini() }
}

pub fn hide_all() {
    save_position();
    let _ = with_mini(|m| m.hide());
    if let Some(ui) = main_window() {
        let _ = ui.hide();
    }
}

pub fn restore() {
    if MINI_MODE.with(Cell::get) {
        show_mini();
        let _ = with_mini(|m| to_front(m.window()));
    } else {
        show_main();
        if let Some(ui) = main_window() {
            to_front(ui.window());
        }
    }
}

fn to_front(window: &slint::Window) {
    window.set_minimized(false);
    #[cfg(windows)]
    if let Some(hwnd) = super::media::hwnd(window) {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::SetForegroundWindow};
        let _ = unsafe { SetForegroundWindow(HWND(hwnd)) };
    }
}

pub fn save_position() {
    let pos = with_mini(|m| m.window().position()).filter(|_| MINI_MODE.with(Cell::get));
    if let Some(p) = pos {
        sound::config::update(|c| c.mini_pos = Some((p.x, p.y)));
    }
}
