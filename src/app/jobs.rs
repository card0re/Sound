//! Рабочие потоки: API (страницы, id, станции), разрешение потока трека, обложки.

use super::AppWindow;
use super::playback::after_change;
use super::state::{FEED, LIKES, List, OpenPlaylist, PLAYLIST, SEARCH, STATION, State, with_state};
use super::views::refresh_rows;
use sound::api::{Api, ApiError};
use sound::covers::decode_rgba;
use sound::hls::Playlist;
use sound::model::{Page, Playability, Track, classify};
use sound::player::{PlayerCmd, resolve_source};
use sound::queue::{Queue, QueueSource};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::Sender;

pub enum Job {
    Me,
    Feed(Option<String>),
    Likes(Option<String>),
    Search(String, Option<String>),
    /// `for_queue`: продолжение станции для этой очереди (а не открытие вкладки «Станция»).
    Station {
        seed: u64,
        for_queue: Option<QueueSource>,
    },
    LikedIds {
        full: bool,
    },
    TracksByIds(Vec<u64>),
    LikedPlaylists(Option<String>),
    OpenPlaylist(u64),
    Suggest(u64, String),
    PlaylistTracks(u64, Vec<u64>),
}

pub enum Done {
    Me(Result<u64, ApiError>),
    Page {
        view: usize,
        append: bool,
        res: Result<Page<Track>, ApiError>,
    },
    StationMore {
        source: QueueSource,
        res: Result<Page<Track>, ApiError>,
    },
    Liked {
        full: bool,
        res: Result<HashSet<u64>, ApiError>,
    },
    Resolved(u64, Result<Playlist, ApiError>),
    Tracks(Vec<u64>, Result<Vec<Track>, ApiError>),
    Playlists {
        append: bool,
        res: Result<Page<sound::model::Playlist>, ApiError>,
    },
    PlaylistOpened(Result<sound::model::Playlist, ApiError>),
    Suggestions(u64, Vec<String>),
    PlaylistTracks {
        playlist: u64,
        ids: Vec<u64>,
        res: Result<Vec<Track>, ApiError>,
    },
}

pub fn spawn_api_worker(api: Arc<Api>, ui: slint::Weak<AppWindow>) -> Sender<Job> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    std::thread::spawn(move || {
        api.ensure_client_id(); // первый запуск: client_id достаём здесь, а не в UI-потоке
        let mut user_id = None;
        for job in rx {
            let done = match job {
                Job::Me => {
                    let r = api.me();
                    user_id = r.as_ref().ok().copied();
                    Done::Me(r)
                }
                Job::Likes(next) => match user_id {
                    Some(id) => Done::Page {
                        view: LIKES,
                        append: next.is_some(),
                        res: api.likes(id, next.as_deref()),
                    },
                    None => Done::Page {
                        view: LIKES,
                        append: false,
                        res: Err(ApiError::Net("not signed in yet".into())),
                    },
                },
                Job::Feed(next) => Done::Page {
                    view: FEED,
                    append: next.is_some(),
                    res: api.feed(next.as_deref()),
                },
                Job::Search(q, next) => Done::Page {
                    view: SEARCH,
                    append: next.is_some(),
                    res: api.search(&q, next.as_deref()),
                },
                Job::Station { seed, for_queue: None } => Done::Page {
                    view: STATION,
                    append: false,
                    res: api.station(seed, None),
                },
                Job::Station {
                    seed,
                    for_queue: Some(source),
                } => Done::StationMore {
                    source,
                    res: api.station(seed, None),
                },
                Job::LikedIds { full: true } => Done::Liked {
                    full: true,
                    res: api.liked_ids(user_id.unwrap_or(0)),
                },
                Job::LikedIds { full: false } => Done::Liked {
                    full: false,
                    res: api.liked_ids_first_page(),
                },
                Job::LikedPlaylists(next) => match user_id {
                    Some(id) => Done::Playlists {
                        append: next.is_some(),
                        res: api.liked_playlists(id, next.as_deref()),
                    },
                    None => Done::Playlists {
                        append: false,
                        res: Err(ApiError::Net("not signed in yet".into())),
                    },
                },
                Job::OpenPlaylist(id) => Done::PlaylistOpened(api.playlist(id)),
                Job::Suggest(seq, q) => Done::Suggestions(seq, api.suggest(&q).unwrap_or_default()),
                Job::PlaylistTracks(playlist, ids) => {
                    let res = api.tracks_by_ids(&ids);
                    Done::PlaylistTracks { playlist, ids, res }
                }
                Job::TracksByIds(ids) => {
                    let res = api.tracks_by_ids(&ids);
                    Done::Tracks(ids, res)
                }
            };
            if ui.upgrade_in_event_loop(move |_| on_done(done)).is_err() {
                return;
            }
        }
    });
    tx
}

/// Отдельный поток, чтобы старт трека не ждал за пагинацией. Из пачки запросов берём только последний.
pub fn spawn_resolve_worker(api: Arc<Api>, ui: slint::Weak<AppWindow>) -> Sender<(u64, Box<Track>)> {
    let (tx, rx) = std::sync::mpsc::channel::<(u64, Box<Track>)>();
    std::thread::spawn(move || {
        while let Ok(mut job) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                job = newer; // быстрые ⏭: старые запросы уже неактуальны
            }
            let (generation, track) = job;
            let res = resolve_source(&api, &track);
            if ui.upgrade_in_event_loop(move |_| on_done(Done::Resolved(generation, res))).is_err() {
                return;
            }
        }
    });
    tx
}

/// Мелкие картинки и волна трека: отдельный поток, чтобы не задерживать API и плеер.
pub enum MediaJob {
    Cover(u64, String),
    Wave(u64, String),
}

/// Сколько столбиков у волны (под ширину окна хватает, перерисовка дешёвая).
const WAVE_BARS: usize = 160;

pub fn spawn_cover_worker(agent: ureq::Agent, ui: slint::Weak<AppWindow>) -> Sender<MediaJob> {
    let (tx, rx) = std::sync::mpsc::channel::<MediaJob>();
    std::thread::spawn(move || {
        let fetch = |url: &str| -> Option<Vec<u8>> {
            agent
                .get(url)
                .call()
                .ok()
                .filter(|r| r.status().is_success())
                .and_then(|mut r| r.body_mut().read_to_vec().ok())
        };
        for job in rx {
            let (id, url) = match job {
                MediaJob::Cover(id, url) => (id, url),
                MediaJob::Wave(generation, url) => {
                    let bars = fetch(&url.replace(".png", ".json"))
                        .and_then(|b| sound::waveform::parse(&b))
                        .map(|w| sound::waveform::bars(&w.samples, w.height, WAVE_BARS))
                        .unwrap_or_default();
                    let sent = ui.upgrade_in_event_loop(move |_| super::playback::set_wave(generation, bars));
                    if sent.is_err() {
                        return;
                    }
                    continue;
                }
            };
            let img = fetch(&url).and_then(|b| decode_rgba(&b));
            let sent = ui.upgrade_in_event_loop(move |_| {
                with_state(|st| {
                    st.cover_inflight.remove(&id);
                    if let Some((rgba, w, h)) = img {
                        st.covers.put(
                            id,
                            slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&rgba, w, h)),
                        );
                    }
                });
                refresh_rows();
            });
            if sent.is_err() {
                return;
            }
        }
    });
    tx
}

pub fn on_done(done: Done) {
    with_state(|st| match done {
        Done::Me(Ok(id)) => {
            st.user_id = Some(id);
            let _ = st.jobs.send(Job::Likes(None));
            let _ = st.jobs.send(Job::LikedIds { full: true });
        }
        Done::Me(Err(e)) => {
            st.lists[LIKES].loading = false;
            st.lists[LIKES].fetched = false; // при следующем открытии «Likes» попробуем снова
            st.report(&e);
        }
        Done::Page { view, append, res } => {
            st.lists[view].loading = false;
            st.lists[view].fetched = true;
            match res {
                Ok(page) => {
                    if !append {
                        st.lists[view] = List {
                            fetched: true,
                            ..List::default()
                        };
                    }
                    if let Some(q) = st
                        .queue
                        .as_mut()
                        .filter(|q| append && super::playback::view_of(q.source) == Some(view))
                    {
                        q.append(page.collection.clone());
                        if std::mem::take(&mut st.continue_after_page) {
                            st.pending_next = true;
                        }
                    }
                    let list = &mut st.lists[view];
                    list.tracks.extend(page.collection);
                    list.next = page.next_href;
                    let wanted = match st.autoplay {
                        Some(sound::cli::Autoplay::Likes) => Some(LIKES),
                        Some(sound::cli::Autoplay::Feed) => Some(FEED),
                        _ => None,
                    };
                    if !append && wanted == Some(view) {
                        st.autoplay = None;
                        if let Some(ui) = st.ui.upgrade() {
                            ui.set_view(view as i32);
                        }
                        st.pending_play_row = st.lists[view].tracks.iter().position(|t| classify(t) == Playability::Full);
                    }
                    if view == STATION && !append {
                        // станцию открыли кнопкой — сразу играем
                        let first = st.lists[STATION].tracks.iter().position(|t| classify(t) == Playability::Full);
                        let autostation = std::mem::take(&mut st.autostation_pending);
                        if let Some(i) = first.filter(|_| autostation || st.current_view() == STATION) {
                            let tracks = st.lists[STATION].tracks.clone();
                            st.queue = Some(Queue::replacing(
                                st.queue.as_ref(),
                                tracks,
                                QueueSource::Station(st.station_seed.unwrap_or(0)),
                            ));
                            st.set_status("");
                            st.pending_start = Some(i);
                        }
                    }
                }
                Err(e) => {
                    if std::mem::take(&mut st.continue_after_page) {
                        super::playback::stop(st);
                        st.ended = true;
                    }
                    st.report(&e);
                }
            }
        }
        Done::StationMore { source, res } => {
            st.station_more_loading = false;
            match res {
                Ok(page) => {
                    let appended = st
                        .queue
                        .as_mut()
                        .is_some_and(|q| q.append_if_source(source, page.collection.clone()));
                    if appended && std::mem::take(&mut st.continue_after_page) {
                        st.pending_next = true; // очередь ждала продолжения станции
                    }
                    if appended && matches!(source, QueueSource::Station(seed) if st.station_seed == Some(seed)) {
                        let list = &mut st.lists[STATION];
                        for t in page.collection {
                            if !list.tracks.iter().any(|x| x.id == t.id) {
                                list.tracks.push(t);
                            }
                        }
                    }
                }
                Err(e) => {
                    if std::mem::take(&mut st.continue_after_page) {
                        super::playback::stop(st);
                        st.ended = true;
                    }
                    st.report(&e);
                }
            }
        }
        Done::Liked { full, res: Ok(ids) } => {
            if full {
                st.liked = ids;
            } else if let Some(w) = st.like_watch.as_ref() {
                // первая страница: годится только чтобы заметить новый лайк
                if ids.contains(&w.id) {
                    st.liked.insert(w.id);
                }
            }
            if let Some(w) = st.like_watch.as_ref()
                && st.liked.contains(&w.id) != w.was_liked
            {
                st.like_watch = None;
                st.like_timer.stop();
            }
        }
        Done::Liked { res: Err(e), .. } => st.report(&e),
        Done::Playlists { append, res } => {
            st.playlists_loading = false;
            st.playlists_fetched = true;
            match res {
                Ok(page) => {
                    if !append {
                        st.playlists.clear();
                    }
                    st.playlists.extend(page.collection);
                    st.playlists_next = page.next_href;
                }
                Err(e) => {
                    if std::mem::take(&mut st.continue_after_page) {
                        super::playback::stop(st);
                        st.ended = true;
                    }
                    st.report(&e);
                }
            }
        }
        Done::Suggestions(seq, items) => {
            if seq == st.suggest_seq
                && let Some(ui) = st.ui.upgrade()
            {
                ui.set_suggestions(super::views::string_model(items));
            }
        }
        Done::PlaylistOpened(res) => match res {
            Ok(p) if st.open_playlist.as_ref().is_some_and(|o| o.id == p.id) => {
                let o = st.open_playlist.as_mut().expect("open playlist");
                o.ids = p.tracks.iter().map(|t| t.id).collect();
                o.known = p
                    .tracks
                    .into_iter()
                    .filter(|t| !sound::model::is_stub(t))
                    .map(|t| (t.id, t))
                    .collect();
                o.requested = 0;
                rebuild_playlist_list(st);
                request_playlist_batch(st);
            }
            Ok(_) => {}
            Err(e) => {
                st.lists[PLAYLIST].loading = false;
                st.report(&e);
            }
        },
        Done::PlaylistTracks { playlist, ids, res } => match res {
            Ok(tracks) => {
                if let Some(q) = st
                    .queue
                    .as_mut()
                    .filter(|q| q.source == sound::queue::QueueSource::Playlist(playlist))
                {
                    q.fill(&ids, tracks.clone());
                }
                if let Some(o) = st.open_playlist.as_mut().filter(|o| o.id == playlist) {
                    o.known.extend(tracks.into_iter().map(|t| (t.id, t)));
                    rebuild_playlist_list(st);
                    request_playlist_batch(st);
                }
            }
            Err(e) => {
                st.lists[PLAYLIST].loading = false;
                st.report(&e);
            }
        },
        Done::Tracks(ids, res) => {
            st.ids_loading = false;
            match res {
                Ok(tracks) => {
                    if let Some(q) = st.queue.as_mut() {
                        q.fill(&ids, tracks);
                    }
                    if std::mem::take(&mut st.continue_after_page) {
                        st.pending_next = true; // догрузили — идём дальше по очереди
                    }
                }
                Err(e) => super::playback::track_failed(st, &e),
            }
        }
        Done::Resolved(generation, res) => {
            if !st.queue.as_ref().is_some_and(|q| q.is_current(generation)) {
                return;
            }
            match res {
                Ok(playlist) => {
                    let _ = st.player.send(PlayerCmd::Load {
                        generation,
                        playlist,
                        start_secs: 0.0,
                    });
                }
                Err(e) => super::playback::track_failed(st, &e),
            }
        }
    });
    after_change();
}

/// Треки открытого плейлиста в его порядке (из уже известных).
fn rebuild_playlist_list(st: &mut State) {
    let Some(o) = st.open_playlist.as_ref() else { return };
    let tracks = o.ids.iter().filter_map(|id| o.known.get(id).cloned()).collect();
    let list = &mut st.lists[PLAYLIST];
    list.tracks = tracks;
    list.fetched = true;
}

/// Следующая пачка заглушек плейлиста (по 50); всё догружено — снять «Загрузка…».
fn request_playlist_batch(st: &mut State) {
    let Some(o) = st.open_playlist.as_mut() else { return };
    let mut batch = Vec::new();
    while o.requested < o.ids.len() && batch.len() < 50 {
        let id = o.ids[o.requested];
        if !o.known.contains_key(&id) {
            batch.push(id);
        }
        o.requested += 1;
    }
    let id = o.id;
    st.lists[PLAYLIST].loading = !batch.is_empty();
    if !batch.is_empty() {
        let _ = st.jobs.send(Job::PlaylistTracks(id, batch));
    }
}

/// Открыть плейлист `i` из списка лайкнутых.
pub fn open_playlist(st: &mut State, i: usize) {
    let Some(p) = st.playlists.get(i) else { return };
    st.open_playlist = Some(OpenPlaylist {
        id: p.id,
        ids: Vec::new(),
        known: Default::default(),
        requested: 0,
    });
    st.lists[PLAYLIST] = List {
        loading: true,
        ..Default::default()
    };
    if let Some(ui) = st.ui.upgrade() {
        ui.set_list_title(p.title.as_str().into());
        ui.set_view(PLAYLIST as i32);
    }
    let _ = st.jobs.send(Job::OpenPlaylist(p.id));
}
