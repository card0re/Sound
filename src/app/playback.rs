//! Что играет, что дальше, реакции на события плеера. События — в шину через st.events.

use super::jobs::Job;
use super::state::{
    FEED, HISTORY, LIKES, List, NowPlaying, PLAYLIST, PLAYLISTS, SEARCH, STATION, State, clear_status, flush_events, with_state,
};
use super::views::{open_in_chrome, refresh_rows};
use sound::api::ApiError;
use sound::bus::PlaybackEvent;
use sound::model::{Playability, classify};
use sound::player::{PlayerCmd, PlayerEvent};
use sound::queue::{AfterFailure, ClickAction, Next, Queue, QueueSource, Repeat, Unavailable, after_failure, click_action, time_rng};

pub fn view_of(source: QueueSource) -> Option<usize> {
    match source {
        QueueSource::Likes => Some(LIKES),
        QueueSource::Search => Some(SEARCH),
        QueueSource::Feed => Some(FEED),
        QueueSource::Station(_) | QueueSource::Playlist(_) | QueueSource::History => None,
    }
}

pub fn on_player(ev: PlayerEvent) {
    let need_change = with_state(|st| {
        let current = |g: u64| st.queue.as_ref().is_some_and(|q| q.is_current(g));
        match ev {
            PlayerEvent::Position { generation, secs } if current(generation) => {
                st.failures = 0;
                if let Some(n) = st.now.as_mut() {
                    let delta = secs - n.last_pos;
                    if delta > 0.0 && delta <= 2.5 {
                        n.played_secs += delta; // перемотки не считаются прослушиванием
                    }
                    n.last_pos = secs;
                }
                st.events.push(PlaybackEvent::Progress(secs));
                if let Some(ui) = st.ui.upgrade() {
                    ui.set_position(secs as f32);
                }
                false
            }
            PlayerEvent::Ended { generation } if current(generation) => {
                match (st.repeat, st.queue.as_ref().and_then(|q| q.pos)) {
                    (Repeat::One, Some(pos)) => st.pending_start = Some(pos),
                    _ => st.pending_next = true,
                }
                true
            }
            PlayerEvent::Error { generation, msg } if current(generation) => {
                track_failed(st, &ApiError::Net(msg));
                true
            }
            _ => false,
        }
    });
    if need_change {
        after_change();
    } else {
        flush_events(); // тик позиции: строки списка не трогаем
    }
}

/// Отложенные переходы: выполняем вне заимствования состояния.
pub fn after_change() {
    if let Some(i) = with_state(|st| st.pending_play_row.take()) {
        play_row(i);
    }
    let (start_at, next) = with_state(|st| (st.pending_start.take(), std::mem::take(&mut st.pending_next)));
    if let Some(i) = start_at {
        start(i);
    } else if next {
        match with_state(advance_step) {
            Step::Start(i) => start(i),
            Step::Wait => {}
            Step::Stop => with_state(|st| {
                stop(st);
                st.ended = true;
            }),
        }
    }
    flush_events();
    refresh_rows();
}

enum Step {
    Start(usize),
    /// Что-то догружается; когда придёт — переход случится сам (pending_next / continue_after_page).
    Wait,
    Stop,
}

fn load_ids(st: &mut State, ids: Vec<u64>) -> Step {
    st.continue_after_page = true; // когда пачка придёт — идти дальше
    if !st.ids_loading {
        st.ids_loading = true;
        let _ = st.jobs.send(Job::TracksByIds(ids));
    }
    Step::Wait
}

/// Следующий шаг по очереди: трек; догрузка; конец → ещё страницы / повтор / автостанция / стоп.
fn advance_step(st: &mut State) -> Step {
    let Some(q) = st.queue.as_ref() else { return Step::Stop };
    let source = q.source;
    match q.next_index() {
        Next::Play(i) => return Step::Start(i),
        Next::NeedLoad(ids) => return load_ids(st, ids),
        Next::End => {}
    }
    if load_next_page_for_queue(st) {
        return Step::Wait;
    }
    if matches!(source, QueueSource::Station(_)) && st.station_more_loading {
        st.continue_after_page = true; // станция ещё догружается
        return Step::Wait;
    }
    if st.repeat == Repeat::All {
        let shuffle = st.shuffle;
        let q = st.queue.as_mut().expect("queue");
        if shuffle {
            let mut rng = time_rng();
            q.restart(Some(&mut rng));
        } else {
            q.restart(None);
        }
        return match q.next_index() {
            Next::Play(i) => Step::Start(i),
            Next::NeedLoad(ids) => load_ids(st, ids),
            Next::End => Step::Stop,
        };
    }
    let seed = st.now.as_ref().map(|n| n.track.id);
    if let Some(seed) = seed.filter(|_| st.autostation && !matches!(source, QueueSource::Station(_))) {
        st.autostation_pending = true;
        st.station_seed = Some(seed);
        st.lists[STATION] = List {
            loading: true,
            ..Default::default()
        };
        let _ = st.jobs.send(Job::Station { seed, for_queue: None });
        st.set_status("The queue ended: starting a station from the last track");
        return Step::Wait;
    }
    Step::Stop
}

pub fn stop(st: &mut State) {
    st.playing = false;
    let _ = st.player.send(PlayerCmd::Stop);
    st.finish_current();
    st.events.push(PlaybackEvent::Stopped);
    if let Some(ui) = st.ui.upgrade() {
        ui.set_playing(false);
    }
}

pub fn play_row(i: usize) {
    if with_state(|st| st.current_view() == PLAYLISTS) {
        with_state(|st| super::jobs::open_playlist(st, i));
        refresh_rows();
        return;
    }
    if with_state(|st| st.current_view() == HISTORY) {
        // в истории только id: очередь с кликнутого трека дальше, треки догружаются пачками
        with_state(|st| {
            let ids: Vec<u64> = st.history.entries.iter().skip(i).map(|e| e.id).collect();
            let mut q = Queue::from_ids(ids, QueueSource::History);
            q.generation = st.queue.as_ref().map_or(0, |old| old.generation);
            st.queue = Some(q);
            st.failures = 0;
            st.set_status("");
            st.pending_next = true;
        });
        after_change();
        return;
    }
    let start_at = with_state(|st| {
        let view = st.current_view();
        let t = st.lists[view].tracks.get(i)?;
        match click_action(classify(t)) {
            ClickAction::Play => {
                let (q, idx) = build_queue(st, view, i);
                st.queue = Some(q);
                st.failures = 0;
                st.set_status("");
                Some(idx)
            }
            ClickAction::OpenInBrowser => {
                open_in_chrome(&t.permalink_url);
                None
            }
            ClickAction::Unavailable(why) => {
                st.set_status(match why {
                    Unavailable::Region => "Not available in your region",
                    Unavailable::Format => "Unsupported format",
                });
                None
            }
        }
    });
    if let Some(idx) = start_at {
        start(idx);
    }
    flush_events();
}

fn source_of(st: &State, view: usize) -> QueueSource {
    match view {
        SEARCH => QueueSource::Search,
        FEED => QueueSource::Feed,
        LIKES => QueueSource::Likes,
        PLAYLIST => QueueSource::Playlist(st.open_playlist.as_ref().map_or(0, |o| o.id)),
        _ => QueueSource::Station(st.station_seed.unwrap_or(0)),
    }
}

/// Очередь для клика по строке `i` вида `view`. С перемешиванием лайки берутся всей коллекцией (по id),
/// кликнутый трек — первым. Возвращает очередь и позицию, с которой играть.
fn build_queue(st: &State, view: usize, i: usize) -> (Queue, usize) {
    let source = source_of(st, view);
    let tracks = st.lists[view].tracks.clone();
    let clicked = tracks[i].id;
    let (mut q, pos) = if let Some(o) = st.open_playlist.as_ref().filter(|o| view == PLAYLIST && o.ids.len() > tracks.len()) {
        // плейлист ещё догружается: очередь по всем id, известные треки сразу на месте
        let mut q = Queue::from_ids(o.ids.clone(), source);
        q.fill(&[], tracks);
        (q, o.ids.iter().position(|&id| id == clicked).unwrap_or(0))
    } else if st.shuffle && view == LIKES && st.liked.len() > tracks.len() {
        let ids = std::iter::once(clicked)
            .chain(st.liked.iter().copied().filter(|&id| id != clicked))
            .collect();
        let mut q = Queue::from_ids(ids, source);
        q.fill(&[], tracks);
        (q, 0)
    } else {
        (Queue::new(tracks, source), i)
    };
    q.generation = st.queue.as_ref().map_or(0, |old| old.generation);
    if st.shuffle {
        q.pos = Some(pos);
        q.shuffle(&mut time_rng());
        q.pos = None;
        return (q, 0);
    }
    (q, pos)
}

/// Играть трек `i` текущей очереди.
pub fn start(i: usize) {
    with_state(|st| {
        let Some(q) = st.queue.as_mut() else { return };
        let generation = q.start_at(i);
        // пользователь выбрал трек сам: поздние догрузки уже не должны листать очередь
        st.continue_after_page = false;
        let Some(t) = q.current().cloned() else { return };
        let _ = st.player.send(PlayerCmd::Stop);
        let _ = st.resolve.send((generation, Box::new(t.clone())));
        if let Some(url) = &t.waveform_url {
            let _ = st.cover_jobs.send(super::jobs::MediaJob::Wave(generation, url.clone()));
        }
        if q.needs_more()
            && !st.station_more_loading
            && let Some(last) = q.last_id()
        {
            st.station_more_loading = true;
            let _ = st.jobs.send(Job::Station {
                seed: last,
                for_queue: Some(q.source),
            });
        }
        st.playing = true;
        st.ended = false;
        st.finish_current();
        st.events.push(PlaybackEvent::Started(Box::new(t.clone())));
        st.now = Some(NowPlaying {
            track: t.clone(),
            played_secs: 0.0,
            last_pos: 0.0,
        });
        if let Some(ui) = st.ui.upgrade() {
            ui.set_now_playing(format!("{} — {}", t.title, t.user.username).into());
            ui.set_duration(t.duration as f32 / 1000.0);
            ui.set_position(0.0);
            ui.set_wave(Default::default()); // до загрузки волны — тонкая линия
            ui.set_playing(true);
        }
    });
    refresh_rows();
}

pub fn play_pause() {
    enum Then {
        Nothing,
        PlayRow(usize),
        Restart(usize),
    }
    let then = with_state(|st| {
        let Some(q) = st.queue.as_mut() else {
            let view = st.current_view();
            return st.lists[view]
                .tracks
                .iter()
                .position(|t| classify(t) == Playability::Full)
                .map_or(Then::Nothing, Then::PlayRow);
        };
        if st.ended {
            // очередь доиграла — начинаем её заново
            q.restart(None);
            return q.next_playable().map_or(Then::Nothing, Then::Restart);
        }
        st.playing = !st.playing;
        let _ = st.player.send(if st.playing { PlayerCmd::Resume } else { PlayerCmd::Pause });
        st.events.push(if st.playing {
            PlaybackEvent::Resumed
        } else {
            PlaybackEvent::Paused
        });
        if let Some(ui) = st.ui.upgrade() {
            ui.set_playing(st.playing);
        }
        Then::Nothing
    });
    match then {
        Then::PlayRow(i) => play_row(i),
        Then::Restart(i) => start(i),
        Then::Nothing => {}
    }
    flush_events();
}

pub fn next() {
    clear_status();
    if let Step::Start(i) = with_state(advance_step) {
        start(i);
    }
    flush_events();
}

pub fn toggle_shuffle() {
    with_state(|st| {
        st.shuffle = !st.shuffle;
        if st.shuffle {
            let current = st.queue.as_ref().and_then(|q| q.current().cloned());
            if let (Some(q), Some(cur)) = (st.queue.as_mut(), current) {
                if q.source == QueueSource::Likes && st.liked.len() > q.slots.len() {
                    // лайки играли постранично — теперь вся коллекция, текущий трек остаётся первым
                    let ids = std::iter::once(cur.id)
                        .chain(st.liked.iter().copied().filter(|&id| id != cur.id))
                        .collect();
                    let known: Vec<_> = st.lists[LIKES].tracks.clone();
                    let mut fresh = Queue::from_ids(ids, QueueSource::Likes);
                    fresh.fill(&[], known);
                    fresh.generation = q.generation;
                    fresh.slots[0] = sound::queue::Slot::Loaded(Box::new(cur));
                    fresh.pos = Some(0);
                    *q = fresh;
                }
                q.shuffle(&mut time_rng());
            }
        }
        save_modes(st);
    });
}

pub fn cycle_repeat() {
    with_state(|st| {
        st.repeat = match st.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        save_modes(st);
    });
}

fn save_modes(st: &State) {
    sound::config::update(|c| {
        c.shuffle = st.shuffle;
        c.repeat = st.repeat;
        c.autostation = st.autostation;
    });
    if let Some(ui) = st.ui.upgrade() {
        ui.set_shuffle(st.shuffle);
        ui.set_repeat(match st.repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        });
    }
}

pub fn prev() {
    clear_status();
    if let Some(i) = with_state(|st| st.queue.as_ref().and_then(Queue::prev_playable)) {
        start(i);
    }
    flush_events();
}

pub fn seek(secs: f64) {
    with_state(|st| {
        let _ = st.player.send(PlayerCmd::Seek(secs));
        if let Some(n) = st.now.as_mut() {
            n.last_pos = secs;
        }
    });
}

pub fn set_volume(v: f32) {
    with_state(|st| {
        st.volume = v;
        let _ = st.player.send(PlayerCmd::Volume(v));
    });
}

/// Очередь из лайков/поиска кончилась, а страниц ещё есть — догружаем и играем дальше.
pub fn load_next_page_for_queue(st: &mut State) -> bool {
    if st
        .queue
        .as_ref()
        .is_some_and(|q| q.source == QueueSource::Likes && q.slots.len() >= st.liked.len())
    {
        return false;
    }
    let Some(view) = st.queue.as_ref().and_then(|q| view_of(q.source)) else {
        return false;
    };
    let Some(next) = st.lists[view].next.clone() else { return false };
    if !st.lists[view].loading
        && let Some(job) = st.page_job(view, Some(next))
    {
        st.lists[view].loading = true;
        let _ = st.jobs.send(job);
    }
    st.continue_after_page = true;
    true
}

/// Ошибка трека: протухший токен — экран входа; три подряд — стоп; иначе следующий трек.
pub fn track_failed(st: &mut State, e: &ApiError) {
    st.failures += 1;
    match after_failure(st.failures, matches!(e, ApiError::TokenInvalid)) {
        AfterFailure::AskToken => {
            stop(st);
            st.report(e);
        }
        AfterFailure::Stop => {
            stop(st);
            st.set_status(&format!("Can't play ({e}). Stopped."));
        }
        AfterFailure::Next => {
            st.set_status(&format!("{e}: skipping to the next track"));
            st.pending_next = true;
        }
    }
}

/// Горячая клавиша окна → действие. false — нажатие не наше (пусть обработает окно).
pub fn hotkey(key: &str, shift: bool, ctrl: bool, typing: bool) -> bool {
    use sound::hotkeys::{Action, action};
    let Some(a) = action(key, shift, ctrl, typing) else { return false };
    let Some(ui) = with_state(|st| st.ui.upgrade()) else { return false };
    match a {
        Action::PlayPause => play_pause(),
        Action::Next => next(),
        Action::Prev => prev(),
        Action::SeekBy(d) => {
            if let Some(to) = sound::hotkeys::seek_target(ui.get_position() as f64, d, ui.get_duration() as f64) {
                seek(to);
            }
        }
        Action::VolumeBy(d) => {
            let v = (ui.get_volume() + d).clamp(0.0, 1.0);
            ui.set_volume(v);
            set_volume(v);
        }
        Action::FocusSearch => ui.invoke_focus_search(),
        Action::Unfocus => ui.invoke_unfocus(),
        Action::ToggleMini => super::mini::toggle(),
    }
    true
}

/// Волна пришла: показываем, только если это всё ещё текущий трек.
pub fn set_wave(generation: u64, bars: Vec<f32>) {
    with_state(|st| {
        if st.queue.as_ref().is_some_and(|q| q.is_current(generation))
            && let Some(ui) = st.ui.upgrade()
        {
            let model = slint::ModelRc::new(slint::VecModel::from(bars));
            ui.set_wave(model.clone());
            super::mini::set_wave(model);
        }
    });
}
