//! Подписчики шины событий: локальная история прослушивания.

use super::state::{HISTORY, subscribe, with_state};
use sound::bus::PlaybackEvent;
use sound::history::Entry;
use sound::scrobble::counts_for_history;

pub fn history_path() -> std::path::PathBuf {
    sound::config::config_dir().join("history.json")
}

pub fn install() {
    subscribe(|e| {
        let PlaybackEvent::Finished { track, played_secs } = e else {
            return;
        };
        if !counts_for_history(track.duration as f64 / 1000.0, *played_secs) {
            return;
        }
        with_state(|st| {
            st.history.push(Entry::from_track(track, sound::auth::now_secs()));
            let _ = st.history.save(&history_path());
            rebuild_history_list(st);
        });
        super::views::refresh_rows();
    });
}

pub fn rebuild_history_list(st: &mut super::state::State) {
    st.lists[HISTORY].tracks = st.history.entries.iter().map(Entry::to_track).collect();
    st.lists[HISTORY].fetched = true;
}
