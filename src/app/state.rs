//! Состояние UI-потока и шина событий. Всё живёт в thread_local и трогается только из цикла Slint.

use super::jobs::Job;
use super::{AppWindow, TrackRow};
use slint::VecModel;
use sound::api::{Api, ApiError};
use sound::bus::{Bus, PlaybackEvent};
use sound::covers::CoverCache;
use sound::model::Track;
use sound::player::PlayerCmd;
use sound::queue::{Queue, Repeat};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Sender;

// Номера экранов — как `view` в ui/app.slint: 3 плейлисты, 5 история, 6 настройки, 7 плейлист (добавляются своими задачами).
pub const SEARCH: usize = 0;
pub const FEED: usize = 1;
pub const LIKES: usize = 2;
pub const PLAYLISTS: usize = 3;
pub const STATION: usize = 4;
pub const HISTORY: usize = 5;
pub const PLAYLIST: usize = 7;
const VIEWS: usize = 8;

#[derive(Default)]
pub struct List {
    pub tracks: Vec<Track>,
    pub next: Option<String>,
    pub loading: bool,
    /// Первая страница уже запрашивалась (пустой ответ — не повод спрашивать снова).
    pub fetched: bool,
}

/// Слежка за ♥ после клика в Chrome.
pub struct LikeWatch {
    pub id: u64,
    pub was_liked: bool,
    pub ticks: u32,
    pub max_ticks: u32,
    pub full_scan: bool,
}

/// Открытый плейлист: все id по порядку и уже догруженные треки.
pub struct OpenPlaylist {
    pub id: u64,
    pub ids: Vec<u64>,
    pub known: std::collections::HashMap<u64, Track>,
    /// Сколько id (с начала списка) уже запрошено.
    pub requested: usize,
}

/// Что сейчас играет и сколько реально прослушано (для истории и скробблинга).
pub struct NowPlaying {
    pub track: Track,
    pub played_secs: f64,
    pub last_pos: f64,
}

pub struct State {
    pub ui: slint::Weak<AppWindow>,
    pub jobs: Sender<Job>,
    pub resolve: Sender<(u64, Box<Track>)>,
    pub cover_jobs: Sender<super::jobs::MediaJob>,
    pub player: Sender<PlayerCmd>,
    pub api: Arc<Api>,
    pub rows: Rc<VecModel<TrackRow>>,
    pub lists: [List; VIEWS],
    pub query: String,
    pub station_seed: Option<u64>,
    pub station_more_loading: bool,
    pub user_id: Option<u64>,
    pub liked: HashSet<u64>,
    pub queue: Option<Queue>,
    pub playing: bool,
    /// Очередь доиграла до конца — «play» начинает её заново.
    pub ended: bool,
    pub volume: f32,
    pub like_watch: Option<LikeWatch>,
    pub like_timer: slint::Timer,
    pub pending_start: Option<usize>,
    pub pending_next: bool,
    pub failures: u32,
    pub continue_after_page: bool,
    pub covers: CoverCache<slint::Image>,
    pub cover_inflight: HashSet<u64>,
    pub now: Option<NowPlaying>,
    /// События копятся здесь и раздаются подписчикам вне заимствования состояния (см. flush_events).
    pub events: Vec<PlaybackEvent>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub autostation: bool,
    /// Идёт догрузка пачки треков очереди по id.
    pub ids_loading: bool,
    /// Очередь кончилась и запрошена автостанция — её надо сразу играть, на каком бы экране ни был.
    pub autostation_pending: bool,
    pub playlists: Vec<sound::model::Playlist>,
    pub playlists_next: Option<String>,
    pub playlists_loading: bool,
    pub playlists_fetched: bool,
    pub open_playlist: Option<OpenPlaylist>,
    pub search_history: sound::search_history::History,
    pub history: sound::history::History,
    /// Подсказки запрашиваются через 250 мс после последнего нажатия; ответы старых запросов отбрасываются.
    pub suggest_timer: slint::Timer,
    pub suggest_seq: u64,
    /// `--autoplay`: начать играть, как только загрузится нужный список.
    pub autoplay: Option<sound::cli::Autoplay>,
    /// Строка текущего списка, которую надо запустить (после выхода из заимствования состояния).
    pub pending_play_row: Option<usize>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static BUS: RefCell<Bus> = RefCell::new(Bus::default());
}

pub fn install(st: State) {
    STATE.with(|s| *s.borrow_mut() = Some(st));
}

pub fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(s.borrow_mut().as_mut().expect("state")))
}

pub fn subscribe(f: impl FnMut(&PlaybackEvent) + 'static) {
    BUS.with(|b| b.borrow_mut().subscribe(f));
}

/// Раздать накопленные события. Подписчики могут вызывать with_state, но не publish.
pub fn flush_events() {
    let events = with_state(|st| std::mem::take(&mut st.events));
    BUS.with(|b| {
        let mut bus = b.borrow_mut();
        for e in &events {
            bus.publish(e);
        }
    });
}

impl State {
    pub fn current_view(&self) -> usize {
        self.ui.upgrade().map_or(LIKES, |ui| ui.get_view() as usize).min(VIEWS - 1)
    }

    pub fn set_status(&self, msg: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_status(msg.into());
        }
    }

    /// Общая реакция на ошибки API: протухший токен — экран входа, остальное — строка статуса.
    pub fn report(&self, e: &ApiError) {
        let Some(ui) = self.ui.upgrade() else { return };
        match e {
            ApiError::TokenInvalid => ask_token(
                &ui,
                "Your session expired: paste a new oauth_token and oauth_refresh_token from the soundcloud.com cookies.",
            ),
            e => ui.set_status(format!("Error: {e}").into()),
        }
    }

    /// Задание «следующая страница» для экрана со страницами (поиск, лента, лайки).
    pub fn page_job(&self, view: usize, next: Option<String>) -> Option<Job> {
        match view {
            SEARCH => Some(Job::Search(self.query.clone(), next)),
            FEED => Some(Job::Feed(next)),
            LIKES => Some(Job::Likes(next)),
            _ => None,
        }
    }

    /// Закрыть «сейчас играет»: в шину уходит Finished с реально прослушанным временем.
    pub fn finish_current(&mut self) {
        if let Some(n) = self.now.take() {
            self.events.push(PlaybackEvent::Finished {
                track: Box::new(n.track),
                played_secs: n.played_secs,
            });
        }
    }
}

pub fn ask_token(ui: &AppWindow, msg: &str) {
    ui.set_token_message(msg.into());
    ui.set_need_token(true);
}

pub fn clear_status() {
    with_state(|st| {
        st.failures = 0;
        st.set_status("");
    });
}
