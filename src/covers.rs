//! Маленькие обложки (50×50) и LRU-кэш на ограниченное число штук.

use std::collections::{HashMap, VecDeque};

/// `…/artworks-abc-large.jpg` → `…/artworks-abc-t50x50.jpg`
pub fn art_url_50(url: &str) -> String {
    let file_start = url.rfind('/').map_or(0, |i| i + 1);
    let (Some(dot), Some(dash)) = (url.rfind('.'), url.rfind('-')) else {
        return url.to_string();
    };
    if dash > dot || dash < file_start {
        return url.to_string();
    }
    format!("{}-t50x50{}", &url[..dash], &url[dot..])
}

pub struct CoverCache<V> {
    cap: usize,
    map: HashMap<u64, V>,
    order: VecDeque<u64>,
}

impl<V> CoverCache<V> {
    pub fn new(cap: usize) -> Self {
        CoverCache {
            cap,
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn touch(&mut self, id: u64) {
        self.order.retain(|&x| x != id);
        self.order.push_back(id);
    }

    pub fn get(&mut self, id: u64) -> Option<&V> {
        if self.map.contains_key(&id) {
            self.touch(id);
        }
        self.map.get(&id)
    }

    /// Без отметки об использовании — для перерисовки списка, чтобы не путать LRU.
    pub fn peek(&self, id: u64) -> Option<&V> {
        self.map.get(&id)
    }

    pub fn put(&mut self, id: u64, v: V) {
        self.map.insert(id, v);
        self.touch(id);
        while self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }
}

/// JPEG/PNG → (RGBA, ширина, высота).
pub fn decode_rgba(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_artwork_size() {
        assert_eq!(
            art_url_50("https://i1.sndcdn.com/artworks-abc-large.jpg"),
            "https://i1.sndcdn.com/artworks-abc-t50x50.jpg"
        );
        assert_eq!(
            art_url_50("https://i1.sndcdn.com/avatars-x-y-t500x500.png"),
            "https://i1.sndcdn.com/avatars-x-y-t50x50.png"
        );
    }

    #[test]
    fn art_url_keeps_host_dashes() {
        assert_eq!(art_url_50("https://a-v2.sndcdn.com/x.png"), "https://a-v2.sndcdn.com/x.png");
    }

    #[test]
    fn lru_evicts_least_recently_used() {
        let mut c = CoverCache::new(2);
        c.put(1, 'a');
        c.put(2, 'b');
        assert_eq!(c.get(1), Some(&'a'));
        c.put(3, 'c');
        assert_eq!(c.get(2), None);
        assert_eq!(c.get(1), Some(&'a'));
        assert_eq!(c.get(3), Some(&'c'));
    }

    #[test]
    fn put_same_id_does_not_grow() {
        let mut c = CoverCache::new(2);
        c.put(1, 'a');
        c.put(1, 'b');
        c.put(2, 'c');
        assert_eq!(c.get(1), Some(&'b'));
        assert_eq!(c.get(2), Some(&'c'));
    }
}
