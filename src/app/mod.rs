//! Склейка UI: создаёт окно, потоки и состояние, раздаёт колбэки модулям.

mod integrations;
mod jobs;
mod media;
mod mini;
mod playback;
mod settings;
mod state;
mod tray;
mod views;

use slint::{ComponentHandle, ModelRc, VecModel};
use sound::api::Api;
use sound::config::{Config, config_path};
use sound::covers::CoverCache;
use sound::player::{PlayerCmd, spawn_player};
use state::{LIKES, List, State, ask_token, with_state};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

slint::include_modules!();

pub const TOKEN_HELP: &str = "Open soundcloud.com in your browser (preferably in a private window) → F12 → Application → Cookies → https://soundcloud.com and copy the oauth_token and oauth_refresh_token values. Then close the private window without signing out.";

pub fn run(autoplay: Result<Option<sound::cli::Autoplay>, String>) {
    let cfg = Config::load_migrating();
    let ui = AppWindow::new().expect("окно");

    let api = Arc::new(
        Api::new(cfg.client_id.clone().unwrap_or_default(), cfg.oauth_token.clone()).with_refresh(cfg.refresh_token.clone(), |a, r| {
            sound::config::update(|c| {
                c.oauth_token = Some(a.into());
                c.refresh_token = Some(r.into());
            })
        }),
    );

    let weak = ui.as_weak();
    let player = spawn_player(api.agent().clone(), move |ev| {
        let _ = weak.upgrade_in_event_loop(move |_| playback::on_player(ev));
    });
    let _ = player.send(PlayerCmd::Volume(cfg.volume));

    let rows = Rc::new(VecModel::<TrackRow>::default());
    ui.set_rows(ModelRc::from(rows.clone()));
    ui.set_volume(cfg.volume);
    ui.set_view(LIKES as i32);
    state::install(State {
        ui: ui.as_weak(),
        jobs: jobs::spawn_api_worker(api.clone(), ui.as_weak()),
        resolve: jobs::spawn_resolve_worker(api.clone(), ui.as_weak()),
        cover_jobs: jobs::spawn_cover_worker(api.agent().clone(), ui.as_weak()),
        player,
        api: api.clone(),
        rows,
        lists: Default::default(),
        query: String::new(),
        station_seed: None,
        station_more_loading: false,
        user_id: None,
        liked: HashSet::new(),
        queue: None,
        playing: false,
        ended: false,
        volume: cfg.volume,
        like_watch: None,
        like_timer: slint::Timer::default(),
        pending_start: None,
        pending_next: false,
        failures: 0,
        continue_after_page: false,
        covers: CoverCache::new(300),
        cover_inflight: HashSet::new(),
        now: None,
        events: Vec::new(),
        shuffle: cfg.shuffle,
        repeat: cfg.repeat,
        autostation: cfg.autostation,
        ids_loading: false,
        autostation_pending: false,
        playlists: Vec::new(),
        playlists_next: None,
        playlists_loading: false,
        playlists_fetched: false,
        open_playlist: None,
        search_history: views::load_search_history(),
        history: sound::history::History::load(&integrations::history_path()),
        suggest_timer: slint::Timer::default(),
        suggest_seq: 0,
        autoplay: autoplay.clone().ok().flatten(),
        pending_play_row: None,
    });
    start_autoplay(&ui, autoplay);
    with_state(|st| {
        ui.set_recent(views::string_model(st.search_history.items.clone()));
        integrations::rebuild_history_list(st);
    });
    integrations::install();
    settings::install(&ui, &cfg);
    ui.set_shuffle(cfg.shuffle);
    ui.set_repeat(match cfg.repeat {
        sound::queue::Repeat::Off => 0,
        sound::queue::Repeat::All => 1,
        sound::queue::Repeat::One => 2,
    });

    if cfg.oauth_token.is_some() {
        with_state(|st| {
            st.lists[LIKES].loading = true;
            let _ = st.jobs.send(jobs::Job::Me);
        });
    } else {
        ask_token(&ui, TOKEN_HELP);
    }
    views::refresh_rows();

    ui.on_submit_token(|access, refresh| {
        let access = access.trim().to_string();
        if access.is_empty() {
            return;
        }
        let refresh = Some(refresh.trim().to_string()).filter(|r| !r.is_empty());
        sound::config::update(|c| {
            c.oauth_token = Some(access.clone());
            c.refresh_token = refresh.clone();
        });
        with_state(|st| {
            st.api.set_token(access, refresh);
            st.lists[LIKES] = List {
                loading: true,
                ..Default::default()
            };
            let _ = st.jobs.send(jobs::Job::Me);
            if let Some(ui) = st.ui.upgrade() {
                ui.set_need_token(false);
            }
        });
        views::refresh_rows();
    });
    ui.on_select_view(views::select_view);
    ui.on_search(|q| views::search(&q));
    ui.on_search_edited(|q| views::search_edited(&q));
    ui.on_remove_recent(|q| views::remove_recent(&q));
    ui.on_clear_recent(views::clear_recent);
    ui.on_load_more(views::load_more);
    ui.on_need_cover(|i| views::need_cover(i as usize));
    ui.on_play_row(|i| playback::play_row(i as usize));
    ui.on_start_station(|i| views::start_station(i as usize));
    ui.on_toggle_like(|i| views::toggle_like(i as usize));
    ui.on_play_pause(playback::play_pause);
    ui.on_next(playback::next);
    ui.on_prev(playback::prev);
    ui.on_seek(|secs| playback::seek(secs as f64));
    ui.on_set_volume(playback::set_volume);
    ui.on_toggle_shuffle(playback::toggle_shuffle);
    ui.on_cycle_repeat(playback::cycle_repeat);
    ui.on_key(|key, shift, ctrl, typing| playback::hotkey(&key, shift, ctrl, typing));

    ui.on_quit(quit);
    // крестик: в трей (по настройке) или выход
    ui.window().on_close_requested(|| {
        if sound::config::Config::load_from(&config_path()).close_to_tray {
            mini::hide_all();
        } else {
            quit();
        }
        slint::CloseRequestResponse::HideWindow
    });
    tray::create();

    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
        if let Some(ui) = weak.upgrade() {
            media::attach(&ui);
        }
    });

    // окна могут быть все спрятаны (только трей) — цикл живёт до явного выхода
    ui.show().expect("окно");
    slint::run_event_loop_until_quit().expect("цикл окна");
    persist();
}

/// Сохранить то, что меняется во время работы (громкость, client_id, позиция мини-плеера).
fn persist() {
    mini::save_position();
    let (volume, client_id) = with_state(|st| (st.volume, st.api.client_id()));
    sound::config::update(|c| {
        c.volume = volume;
        c.client_id = Some(client_id).filter(|id| !id.is_empty());
    });
}

/// Полный выход: остановить звук, сохранить состояние, закрыть цикл (остальные потоки умрут с процессом).
pub fn quit() {
    with_state(|st| {
        let _ = st.player.send(PlayerCmd::Stop);
        st.finish_current(); // недослушанный трек тоже попадает в историю
    });
    state::flush_events();
    mini::hide_all();
    let _ = slint::quit_event_loop();
}

/// `--autoplay`: лайки стартуют сами после загрузки; ленту и станцию запрашиваем сразу.
fn start_autoplay(ui: &AppWindow, autoplay: Result<Option<sound::cli::Autoplay>, String>) {
    use sound::cli::Autoplay;
    use state::{FEED, STATION};
    match autoplay {
        Err(e) => ui.set_status(e.into()),
        Ok(Some(Autoplay::Feed)) => with_state(|st| {
            st.lists[FEED].loading = true;
            let _ = st.jobs.send(jobs::Job::Feed(None));
            ui.set_view(FEED as i32);
        }),
        Ok(Some(Autoplay::Station(seed))) => with_state(|st| {
            st.station_seed = Some(seed);
            st.autostation_pending = true;
            st.lists[STATION].loading = true;
            let _ = st.jobs.send(jobs::Job::Station { seed, for_queue: None });
            ui.set_view(STATION as i32);
        }),
        Ok(Some(Autoplay::Likes)) | Ok(None) => {}
    }
}
