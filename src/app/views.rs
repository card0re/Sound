//! Списки треков на экране: строки, обложки, переключение видов, поиск, станция, ♥.

use super::TrackRow;
use super::jobs::Job;
use super::state::{FEED, HISTORY, LIKES, LikeWatch, List, PLAYLIST, PLAYLISTS, SEARCH, STATION, with_state};
use slint::{Model, SharedString};
use sound::covers::art_url_50;
use sound::model::{Playability, classify};
use sound::queue::like_poll_plan;

fn fmt_duration(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn badge(p: Playability) -> String {
    match p {
        Playability::Full => String::new(),
        Playability::Preview => "30s".into(),
        Playability::Encrypted => "protected".into(),
        Playability::Blocked | Playability::Unsupported => "unavailable".into(),
    }
}

/// Перестраивает строки текущего вида; неизменённые строки не трогаем.
pub fn refresh_rows() {
    with_state(|st| {
        let Some(ui) = st.ui.upgrade() else { return };
        let view = st.current_view();
        let playing_id = st.queue.as_ref().and_then(|q| q.current()).map(|t| t.id);
        let list = &st.lists[view];
        let rows: Vec<TrackRow> = if view == PLAYLISTS {
            st.playlists
                .iter()
                .map(|p| TrackRow {
                    title: p.title.as_str().into(),
                    artist: p.user.username.as_str().into(),
                    duration: format!("{} tracks", p.track_count).into(),
                    cover: st.covers.peek(playlist_key(p.id)).cloned().unwrap_or_default(),
                    is_playlist: true,
                    ..Default::default()
                })
                .collect()
        } else {
            list.tracks
                .iter()
                .map(|t| TrackRow {
                    title: t.title.as_str().into(),
                    artist: t.user.username.as_str().into(),
                    duration: fmt_duration(t.duration).into(),
                    liked: st.liked.contains(&t.id),
                    // в истории треки без потоков (догружаются при игре) — метку не показываем
                    badge: if view == HISTORY { String::new() } else { badge(classify(t)) }.into(),
                    cover: st.covers.peek(t.id).cloned().unwrap_or_default(),
                    playing: playing_id == Some(t.id),
                    is_playlist: false,
                })
                .collect()
        };
        for (i, row) in rows.iter().enumerate() {
            if st.rows.row_data(i).as_ref() != Some(row) {
                if i < st.rows.row_count() {
                    st.rows.set_row_data(i, row.clone());
                } else {
                    st.rows.push(row.clone());
                }
            }
        }
        while st.rows.row_count() > rows.len() {
            st.rows.remove(st.rows.row_count() - 1);
        }
        ui.set_loading(if view == PLAYLISTS { st.playlists_loading } else { list.loading });
        ui.set_empty_text(SharedString::from(match view {
            SEARCH => "Find a track by title or artist",
            FEED => "Your feed is empty: follow some artists on soundcloud.com",
            STATION => "Start a station from any track: hover over it and click \"station\"",
            PLAYLISTS => "No liked playlists yet",
            PLAYLIST => "This playlist is empty",
            HISTORY => "Tracks you listen to will show up here",
            _ => "No likes yet",
        }));
    });
}

/// Строка появилась на экране — нужна её обложка (если её нет в кэше и она ещё не качается).
/// Обложки плейлистов и треков в одном кэше: у плейлистов свой диапазон ключей.
fn playlist_key(id: u64) -> u64 {
    id | (1 << 63)
}

pub fn need_cover(i: usize) {
    with_state(|st| {
        let view = st.current_view();
        if view == PLAYLISTS {
            let Some(p) = st.playlists.get(i) else { return };
            let key = playlist_key(p.id);
            if st.covers.get(key).is_none()
                && !st.cover_inflight.contains(&key)
                && let Some(url) = p.artwork_url.as_ref().or(p.user.avatar_url.as_ref())
            {
                st.cover_inflight.insert(key);
                let _ = st.cover_jobs.send(super::jobs::MediaJob::Cover(key, art_url_50(url)));
            }
            return;
        }
        let Some(t) = st.lists[view].tracks.get(i) else { return };
        if st.covers.get(t.id).is_some() || st.cover_inflight.contains(&t.id) {
            return;
        }
        if let Some(url) = t.artwork_url.as_ref().or(t.user.avatar_url.as_ref()) {
            st.cover_inflight.insert(t.id);
            let _ = st.cover_jobs.send(super::jobs::MediaJob::Cover(t.id, art_url_50(url)));
        }
    });
}

pub fn select_view(v: i32) {
    with_state(|st| {
        if let Some(ui) = st.ui.upgrade() {
            ui.set_view(v);
        }
        // ленту и плейлисты грузим при первом открытии, а не на старте
        let view = v as usize;
        if st.user_id.is_none() && (view == LIKES || view == PLAYLISTS) && !st.lists[LIKES].loading && !st.lists[LIKES].fetched {
            st.lists[LIKES].loading = true;
            let _ = st.jobs.send(Job::Me);
        }
        if view == FEED && !st.lists[view].fetched && !st.lists[view].loading {
            st.lists[view].loading = true;
            let _ = st.jobs.send(Job::Feed(None));
        }
        if view == PLAYLISTS && !st.playlists_fetched && !st.playlists_loading {
            st.playlists_loading = true;
            let _ = st.jobs.send(Job::LikedPlaylists(None));
        }
    });
    refresh_rows();
}

pub fn string_model(items: Vec<String>) -> slint::ModelRc<SharedString> {
    slint::ModelRc::new(slint::VecModel::from(items.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn history_path() -> std::path::PathBuf {
    sound::config::config_dir().join("search_history.json")
}

pub fn load_search_history() -> sound::search_history::History {
    sound::search_history::History::load(&history_path())
}

/// Обновить «Недавние запросы» в окне и на диске.
fn publish_history(st: &super::state::State) {
    let _ = st.search_history.save(&history_path());
    if let Some(ui) = st.ui.upgrade() {
        ui.set_recent(string_model(st.search_history.items.clone()));
    }
}

pub fn search_edited(q: &str) {
    let q = q.trim().to_string();
    with_state(|st| {
        st.suggest_seq += 1;
        let seq = st.suggest_seq;
        if q.chars().count() < 2 {
            st.suggest_timer.stop();
            if let Some(ui) = st.ui.upgrade() {
                ui.set_suggestions(string_model(Vec::new()));
            }
            return;
        }
        let jobs = st.jobs.clone();
        st.suggest_timer
            .start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(250), move || {
                let _ = jobs.send(Job::Suggest(seq, q.clone()));
            });
    });
}

pub fn remove_recent(q: &str) {
    with_state(|st| {
        st.search_history.remove(q);
        publish_history(st);
    });
}

pub fn clear_recent() {
    with_state(|st| {
        st.search_history.clear();
        publish_history(st);
    });
}

pub fn search(q: &str) {
    let q = q.trim().to_string();
    if q.is_empty() {
        return;
    }
    with_state(|st| {
        st.search_history.push(&q);
        publish_history(st);
        st.suggest_seq += 1; // поздние подсказки уже не нужны
        st.query = q.clone();
        st.lists[SEARCH] = List {
            loading: true,
            ..Default::default()
        };
        let _ = st.jobs.send(Job::Search(q, None));
    });
    refresh_rows();
}

pub fn load_more() {
    with_state(|st| {
        let view = st.current_view();
        if view == PLAYLISTS {
            if let Some(next) = st.playlists_next.clone().filter(|_| !st.playlists_loading) {
                st.playlists_loading = true;
                let _ = st.jobs.send(Job::LikedPlaylists(Some(next)));
            }
            return;
        }
        if view == STATION || view == PLAYLIST || view == HISTORY {
            return; // у станции нет страниц, плейлист догружается сам
        }
        let list = &st.lists[view];
        let Some(next) = list.next.clone().filter(|_| !list.loading) else {
            return;
        };
        if let Some(job) = st.page_job(view, Some(next)) {
            st.lists[view].loading = true;
            let _ = st.jobs.send(job);
        }
    });
}

pub fn start_station(i: usize) {
    with_state(|st| {
        let view = st.current_view();
        let Some(seed) = st.lists[view].tracks.get(i).map(|t| t.id) else {
            return;
        };
        st.station_seed = Some(seed);
        st.lists[STATION] = List {
            loading: true,
            ..Default::default()
        };
        let _ = st.jobs.send(Job::Station { seed, for_queue: None });
        if let Some(ui) = st.ui.upgrade() {
            ui.set_view(STATION as i32);
        }
    });
    refresh_rows();
}

/// ♥: лайк ставится в Chrome (API закрыт капчей), а мы следим, когда он появится/исчезнет.
pub fn toggle_like(i: usize) {
    let track = with_state(|st| {
        let view = st.current_view();
        st.lists[view].tracks.get(i).cloned()
    });
    if let Some(t) = track {
        toggle_like_track(&t);
    }
}

/// ♥ у текущего трека (мини-плеер).
pub fn toggle_like_current() {
    if let Some(t) = with_state(|st| st.queue.as_ref().and_then(|q| q.current().cloned())) {
        toggle_like_track(&t);
    }
}

fn toggle_like_track(t: &sound::model::Track) {
    with_state(|st| {
        open_in_chrome(&t.permalink_url);
        let was_liked = st.liked.contains(&t.id);
        let (interval, max_ticks, full_scan) = like_poll_plan(was_liked);
        st.like_watch = Some(LikeWatch {
            id: t.id,
            was_liked,
            ticks: 0,
            max_ticks,
            full_scan,
        });
        let jobs = st.jobs.clone();
        st.like_timer.start(slint::TimerMode::Repeated, interval, move || {
            let full = with_state(|st| match st.like_watch.as_mut() {
                Some(w) if w.ticks < w.max_ticks => {
                    w.ticks += 1;
                    Some(w.full_scan)
                }
                _ => {
                    st.like_watch = None;
                    st.like_timer.stop();
                    None
                }
            });
            if let Some(full) = full {
                let _ = jobs.send(Job::LikedIds { full });
            }
        });
    });
}

/// Страница трека в Google Chrome; если Chrome не найден — браузер по умолчанию.
pub fn open_in_chrome(url: &str) {
    let chrome = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(|base| std::path::Path::new(&base).join("Google\\Chrome\\Application\\chrome.exe"))
        .find(|p| p.exists());
    let launched = chrome.is_some_and(|p| std::process::Command::new(p).arg(url).spawn().is_ok());
    if !launched {
        let _ = opener::open(url);
    }
}
