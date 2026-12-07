//! Экран настроек: значения из конфига в окно и обратно. Тема применяется сразу к обоим окнам.

use super::state::with_state;
use super::{AppWindow, SettingsData};
use slint::ComponentHandle;
use sound::config::{Config, Theme};
use sound::player::PlayerCmd;

use sound::config::update;

pub fn theme_index(t: Theme) -> i32 {
    match t {
        Theme::System => 0,
        Theme::Dark => 1,
        Theme::Light => 2,
    }
}

pub fn install(ui: &AppWindow, cfg: &Config) {
    let s = ui.global::<SettingsData>();
    s.set_theme(theme_index(cfg.theme));
    s.set_autostation(cfg.autostation);
    s.set_close_to_tray(cfg.close_to_tray);
    s.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_theme_mode(theme_index(cfg.theme));

    s.on_set_theme(|i| {
        let theme = match i {
            1 => Theme::Dark,
            2 => Theme::Light,
            _ => Theme::System,
        };
        update(|c| c.theme = theme);
        if let Some(ui) = with_state(|st| st.ui.upgrade()) {
            ui.set_theme_mode(i);
            ui.global::<SettingsData>().set_theme(i);
        }
        super::mini::apply_theme(i);
    });
    s.on_set_autostation(|on| {
        update(|c| c.autostation = on);
        with_state(|st| st.autostation = on);
    });
    s.on_set_close_to_tray(|on| update(|c| c.close_to_tray = on));
    s.on_logout(logout);
    s.on_open_url(|url| {
        let _ = opener::open(url.as_str());
    });
}

/// Выйти из аккаунта SoundCloud: стереть токены, остановить музыку, показать экран входа.
fn logout() {
    update(|c| {
        c.oauth_token = None;
        c.refresh_token = None;
    });
    with_state(|st| {
        let _ = st.player.send(PlayerCmd::Stop);
        st.finish_current();
        st.queue = None;
        st.playing = false;
        st.user_id = None;
        st.liked.clear();
        st.lists = Default::default();
        st.playlists.clear();
        st.playlists_next = None;
        st.playlists_fetched = false;
        st.playlists_loading = false;
        st.open_playlist = None;
        st.like_watch = None;
        st.like_timer.stop();
        st.api.set_token(String::new(), None);
        if let Some(ui) = st.ui.upgrade() {
            ui.set_playing(false);
            ui.set_now_playing("".into());
            ui.set_duration(0.0);
            super::state::ask_token(&ui, super::TOKEN_HELP);
        }
    });
    super::state::flush_events();
    super::views::refresh_rows();
}
