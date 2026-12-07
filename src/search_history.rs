//! Недавние поисковые запросы (как в оригинальном клиенте): новые сверху, без повторов, до 20.

use std::path::Path;

const CAP: usize = 20;

#[derive(Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct History {
    pub items: Vec<String>,
}

impl History {
    pub fn push(&mut self, q: &str) {
        let q = q.trim();
        if q.is_empty() {
            return;
        }
        self.remove(q);
        self.items.insert(0, q.to_string());
        self.items.truncate(CAP);
    }

    pub fn remove(&mut self, q: &str) {
        let key = q.trim().to_lowercase();
        self.items.retain(|x| x.to_lowercase() != key);
    }

    pub fn clear(&mut self) {
        self.items.clear();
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

    #[test]
    fn history_push_dedupes_case_insensitive_and_moves_to_top() {
        let mut h = History::default();
        h.push("Кино");
        h.push("lofi");
        h.push("  кино ");
        assert_eq!(h.items, vec!["кино", "lofi"]);
        h.push("   ");
        assert_eq!(h.items.len(), 2);
    }

    #[test]
    fn history_caps_at_20() {
        let mut h = History::default();
        for i in 0..25 {
            h.push(&format!("q{i}"));
        }
        assert_eq!(h.items.len(), 20);
        assert_eq!(h.items[0], "q24");
    }

    #[test]
    fn history_remove_and_clear() {
        let mut h = History::default();
        h.push("a");
        h.push("b");
        h.remove("A");
        assert_eq!(h.items, vec!["b"]);
        h.clear();
        assert!(h.items.is_empty());
    }

    #[test]
    fn history_roundtrip() {
        let dir = std::env::temp_dir().join("sound-test-search-history");
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("search_history.json");
        let mut h = History::default();
        h.push("x");
        h.save(&p).unwrap();
        assert_eq!(History::load(&p), h);
        assert!(!dir.join("search_history.json.tmp").exists());
    }
}
