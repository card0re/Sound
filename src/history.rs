//! Локальная история прослушивания: новые сверху, до 1000 записей.

use std::collections::VecDeque;
use std::path::Path;

const CAP: usize = 1000;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub permalink_url: String,
    #[serde(default)]
    pub artwork_url: Option<String>,
    /// unix-время, сек.
    pub played_at: u64,
}

#[derive(Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct History {
    pub entries: VecDeque<Entry>,
}

impl Entry {
    pub fn from_track(t: &crate::model::Track, played_at: u64) -> Entry {
        Entry {
            id: t.id,
            title: t.title.clone(),
            artist: t.user.username.clone(),
            duration_ms: t.duration,
            permalink_url: t.permalink_url.clone(),
            artwork_url: t.artwork_url.clone().or_else(|| t.user.avatar_url.clone()),
            played_at,
        }
    }

    /// Для показа в списке: трек без потоков (полный догрузится по id при игре).
    pub fn to_track(&self) -> crate::model::Track {
        crate::model::Track {
            id: self.id,
            title: self.title.clone(),
            user: crate::model::User {
                username: self.artist.clone(),
                ..Default::default()
            },
            duration: self.duration_ms,
            permalink_url: self.permalink_url.clone(),
            artwork_url: self.artwork_url.clone(),
            ..Default::default()
        }
    }
}

impl History {
    pub fn push(&mut self, e: Entry) {
        self.entries.push_front(e);
        self.entries.truncate(CAP);
    }

    pub fn load(path: &Path) -> History {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::config::write_atomic(path, serde_json::to_string(self)?.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u64) -> Entry {
        Entry {
            id,
            title: format!("t{id}"),
            artist: "a".into(),
            duration_ms: 1000,
            permalink_url: String::new(),
            artwork_url: None,
            played_at: id,
        }
    }

    #[test]
    fn history_caps_at_1000_newest_first() {
        let mut h = History::default();
        for i in 0..1005 {
            h.push(e(i));
        }
        assert_eq!(h.entries.len(), 1000);
        assert_eq!(h.entries.front().unwrap().id, 1004);
        assert_eq!(h.entries.back().unwrap().id, 5);
    }

    #[test]
    fn history_saved_atomically() {
        let dir = std::env::temp_dir().join("sound-test-history");
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("history.json");
        let mut h = History::default();
        h.push(e(1));
        h.push(e(2));
        h.save(&p).unwrap();
        assert!(!dir.join("history.json.tmp").exists());
        assert_eq!(History::load(&p), h);
    }
}
