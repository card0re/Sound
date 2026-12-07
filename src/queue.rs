//! Очередь воспроизведения: текущий список, позиция, поколение (чтобы игнорировать события старых треков).

use crate::model::{Playability, Track, classify};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum QueueSource {
    Search,
    Feed,
    Likes,
    Station(u64),
    Playlist(u64),
    History,
}

/// Место в очереди: трек уже загружен, известен только id (догрузим), или его больше нет на сайте.
#[derive(Clone, Debug)]
pub enum Slot {
    Loaded(Box<Track>),
    Pending(u64),
    Gone(u64),
}

impl Slot {
    pub fn id(&self) -> u64 {
        match self {
            Slot::Loaded(t) => t.id,
            Slot::Pending(id) | Slot::Gone(id) => *id,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Next {
    Play(usize),
    NeedLoad(Vec<u64>),
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

pub struct Queue {
    pub slots: Vec<Slot>,
    pub pos: Option<usize>,
    pub generation: u64,
    pub source: QueueSource,
}

#[derive(Debug, PartialEq)]
pub enum ClickAction {
    Play,
    OpenInBrowser,
    Unavailable(Unavailable),
}

#[derive(Debug, PartialEq)]
pub enum Unavailable {
    Region,
    Format,
}

pub fn click_action(p: Playability) -> ClickAction {
    match p {
        Playability::Full | Playability::Preview => ClickAction::Play,
        Playability::Encrypted => ClickAction::OpenInBrowser,
        Playability::Blocked => ClickAction::Unavailable(Unavailable::Region),
        Playability::Unsupported => ClickAction::Unavailable(Unavailable::Format),
    }
}

/// Как следить за ♥ после клика в Chrome: новый лайк виден на первой странице id (новые сверху),
/// снятый — только полным обходом, поэтому реже. (интервал, сколько раз, полный обход)
pub fn like_poll_plan(was_liked: bool) -> (std::time::Duration, u32, bool) {
    use std::time::Duration;
    if was_liked {
        (Duration::from_secs(15), 8, true)
    } else {
        (Duration::from_secs(5), 24, false)
    }
}

#[derive(Debug, PartialEq)]
pub enum AfterFailure {
    Next,
    Stop,
    AskToken,
}

/// Что делать после ошибки трека: протухший токен — к экрану входа, 3 ошибки подряд — стоп.
pub fn after_failure(consecutive: u32, token_invalid: bool) -> AfterFailure {
    match (token_invalid, consecutive) {
        (true, _) => AfterFailure::AskToken,
        (false, n) if n >= 3 => AfterFailure::Stop,
        _ => AfterFailure::Next,
    }
}

impl Queue {
    /// Новая очередь продолжает счёт поколений старой, чтобы её поздние события не совпали с новыми.
    pub fn replacing(prev: Option<&Queue>, tracks: Vec<Track>, source: QueueSource) -> Queue {
        Queue {
            generation: prev.map_or(0, |q| q.generation),
            ..Queue::new(tracks, source)
        }
    }

    pub fn new(tracks: Vec<Track>, source: QueueSource) -> Queue {
        Queue {
            slots: tracks.into_iter().map(|t| Slot::Loaded(Box::new(t))).collect(),
            pos: None,
            generation: 0,
            source,
        }
    }

    /// Очередь из id (перемешанные лайки, плейлист, история): треки догружаются пачками по мере игры.
    pub fn from_ids(ids: Vec<u64>, source: QueueSource) -> Queue {
        Queue {
            slots: ids.into_iter().map(Slot::Pending).collect(),
            pos: None,
            generation: 0,
            source,
        }
    }

    pub fn start_at(&mut self, i: usize) -> u64 {
        self.pos = Some(i);
        self.generation += 1;
        self.generation
    }

    /// Следующий играбельный трек после текущего или первый незагруженный (тогда его надо догрузить).
    pub fn next_index(&self) -> Next {
        let from = self.pos.map_or(0, |p| p + 1);
        for i in from..self.slots.len() {
            match &self.slots[i] {
                Slot::Pending(_) => return Next::NeedLoad(self.pending_batch(i)),
                Slot::Loaded(_) if self.playable(i) => return Next::Play(i),
                _ => {}
            }
        }
        Next::End
    }

    /// Совместимость: следующий уже загруженный играбельный.
    pub fn next_playable(&self) -> Option<usize> {
        match self.next_index() {
            Next::Play(i) => Some(i),
            _ => None,
        }
    }

    pub fn prev_playable(&self) -> Option<usize> {
        (0..self.pos?).rev().find(|&i| self.playable(i))
    }

    /// До 50 незагруженных id начиная с позиции `from`.
    pub fn pending_batch(&self, from: usize) -> Vec<u64> {
        self.slots[from.min(self.slots.len())..]
            .iter()
            .filter_map(|s| match s {
                Slot::Pending(id) => Some(*id),
                _ => None,
            })
            .take(50)
            .collect()
    }

    /// Подставить догруженные треки; запрошенные, но не вернувшиеся (удалены) — помечаются пропавшими.
    pub fn fill(&mut self, requested: &[u64], tracks: Vec<Track>) {
        let mut by_id: std::collections::HashMap<u64, Track> = tracks.into_iter().map(|t| (t.id, t)).collect();
        for slot in &mut self.slots {
            if let Slot::Pending(id) = *slot {
                if let Some(t) = by_id.remove(&id) {
                    *slot = Slot::Loaded(Box::new(t));
                } else if requested.contains(&id) {
                    *slot = Slot::Gone(id);
                }
            }
        }
    }

    /// Перемешать (Фишер–Йейтс): текущий трек — первым, остальные в случайном порядке.
    pub fn shuffle(&mut self, rng: &mut impl FnMut(usize) -> usize) {
        let start = match self.pos {
            Some(p) if p < self.slots.len() => {
                self.slots.swap(0, p);
                self.pos = Some(0);
                1
            }
            _ => 0,
        };
        for i in (start + 1..self.slots.len()).rev() {
            let j = start + rng(i - start + 1);
            self.slots.swap(i, j);
        }
    }

    /// Повтор всей очереди: начать сначала (с перемешиванием — новая перестановка).
    pub fn restart(&mut self, rng: Option<&mut dyn FnMut(usize) -> usize>) {
        self.pos = None;
        if let Some(rng) = rng {
            self.shuffle(&mut |n| rng(n));
        }
    }

    pub fn needs_more(&self) -> bool {
        let QueueSource::Station(_) = self.source else { return false };
        let from = self.pos.map_or(0, |p| p + 1);
        (from..self.slots.len()).filter(|&i| self.playable(i)).count() < 3
    }

    pub fn append(&mut self, more: Vec<Track>) {
        for t in more {
            if !self.slots.iter().any(|s| s.id() == t.id) {
                self.slots.push(Slot::Loaded(Box::new(t)));
            }
        }
    }

    /// Догрузка станции приходит асинхронно: добавляем, только если очередь всё ещё та же.
    pub fn append_if_source(&mut self, source: QueueSource, more: Vec<Track>) -> bool {
        if self.source != source {
            return false;
        }
        self.append(more);
        true
    }

    pub fn is_current(&self, generation: u64) -> bool {
        generation == self.generation
    }

    pub fn current(&self) -> Option<&Track> {
        match self.slots.get(self.pos?)? {
            Slot::Loaded(t) => Some(t),
            _ => None,
        }
    }

    pub fn last_id(&self) -> Option<u64> {
        self.slots.last().map(Slot::id)
    }

    pub fn ids(&self) -> Vec<u64> {
        self.slots.iter().map(Slot::id).collect()
    }

    fn playable(&self, i: usize) -> bool {
        matches!(self.slots.get(i), Some(Slot::Loaded(t)) if classify(t) == Playability::Full)
    }
}

/// Генератор случайных индексов без крейта rand: xorshift от времени. `rng(n)` → 0..n.
pub fn time_rng() -> impl FnMut(usize) -> usize {
    let mut x = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9, |d| d.as_nanos() as u64)
        | 1;
    move |n| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Format, Media, Transcoding};

    fn t(id: u64, policy: &str, encrypted: bool) -> Track {
        let protocol = if encrypted { "cbc-encrypted-hls" } else { "hls" };
        Track {
            id,
            policy: Some(policy.into()),
            media: Media {
                transcodings: vec![Transcoding {
                    url: String::new(),
                    preset: String::new(),
                    snipped: policy == "SNIP",
                    format: Format {
                        protocol: protocol.into(),
                        mime_type: "audio/mp4; codecs=\"mp4a.40.2\"".into(),
                    },
                }],
            },
            ..Default::default()
        }
    }
    fn full(id: u64) -> Track {
        t(id, "ALLOW", false)
    }

    #[test]
    fn next_skips_preview_encrypted_blocked() {
        let mut q = Queue::new(
            vec![full(1), t(2, "SNIP", false), t(3, "ALLOW", true), t(4, "BLOCK", false), full(5)],
            QueueSource::Likes,
        );
        q.start_at(0);
        assert_eq!(q.next_playable(), Some(4));
    }

    #[test]
    fn next_none_when_nothing_playable_left() {
        let mut q = Queue::new(vec![full(1), t(2, "SNIP", false)], QueueSource::Likes);
        q.start_at(0);
        assert_eq!(q.next_playable(), None);
    }

    #[test]
    fn next_from_nothing_playing_is_first_playable() {
        let q = Queue::new(vec![t(1, "SNIP", false), full(2)], QueueSource::Likes);
        assert_eq!(q.next_playable(), Some(1));
    }

    #[test]
    fn prev_skips_unplayable() {
        let mut q = Queue::new(vec![full(1), t(2, "SNIP", false), full(3)], QueueSource::Likes);
        q.start_at(2);
        assert_eq!(q.prev_playable(), Some(0));
        q.start_at(0);
        assert_eq!(q.prev_playable(), None);
    }

    #[test]
    fn stale_generation_is_ignored() {
        let mut q = Queue::new(vec![full(1), full(2), full(3)], QueueSource::Likes);
        let g1 = q.start_at(0);
        let g2 = q.start_at(1);
        assert!(!q.is_current(g1));
        assert!(q.is_current(g2));
    }

    #[test]
    fn new_queue_continues_generations() {
        let mut a = Queue::new(vec![full(1)], QueueSource::Likes);
        let old = a.start_at(0);
        let mut b = Queue::replacing(Some(&a), vec![full(2)], QueueSource::Search);
        let new = b.start_at(0);
        assert!(new > old);
        assert!(!b.is_current(old));
    }

    #[test]
    fn failure_policy() {
        assert_eq!(after_failure(1, false), AfterFailure::Next);
        assert_eq!(after_failure(2, false), AfterFailure::Next);
        assert_eq!(after_failure(3, false), AfterFailure::Stop);
        assert_eq!(after_failure(1, true), AfterFailure::AskToken);
    }

    #[test]
    fn station_needs_more_near_end() {
        let mut q = Queue::new(vec![full(1), full(2), full(3), full(4)], QueueSource::Station(1));
        q.start_at(0);
        assert!(!q.needs_more());
        q.start_at(1);
        assert!(q.needs_more());
        let mut likes = Queue::new(vec![full(1), full(2), full(3), full(4)], QueueSource::Likes);
        likes.start_at(3);
        assert!(!likes.needs_more());
    }

    #[test]
    fn append_skips_duplicates() {
        let mut q = Queue::new(vec![full(1), full(2)], QueueSource::Station(1));
        q.append(vec![full(2), full(3)]);
        assert_eq!(q.ids(), vec![1, 2, 3]);
    }

    #[test]
    fn append_only_to_matching_source() {
        let mut q = Queue::new(vec![full(1)], QueueSource::Station(1));
        assert!(!q.append_if_source(QueueSource::Likes, vec![full(2)]));
        assert_eq!(q.slots.len(), 1);
        assert!(!q.append_if_source(QueueSource::Station(7), vec![full(2)]));
        assert!(q.append_if_source(QueueSource::Station(1), vec![full(2)]));
        assert_eq!(q.slots.len(), 2);
    }

    #[test]
    fn like_watch_policy() {
        use std::time::Duration;
        assert_eq!(like_poll_plan(false), (Duration::from_secs(5), 24, false));
        assert_eq!(like_poll_plan(true), (Duration::from_secs(15), 8, true));
    }

    #[test]
    fn click_actions() {
        assert_eq!(click_action(Playability::Full), ClickAction::Play);
        assert_eq!(click_action(Playability::Preview), ClickAction::Play);
        assert_eq!(click_action(Playability::Encrypted), ClickAction::OpenInBrowser);
        assert_eq!(click_action(Playability::Blocked), ClickAction::Unavailable(Unavailable::Region));
        assert_eq!(
            click_action(Playability::Unsupported),
            ClickAction::Unavailable(Unavailable::Format)
        );
    }

    fn seq_rng() -> impl FnMut(usize) -> usize {
        let mut k = 0usize;
        move |n| {
            k = k.wrapping_mul(31).wrapping_add(7);
            k % n.max(1)
        }
    }

    #[test]
    fn shuffle_keeps_current_first_and_all_tracks() {
        let mut q = Queue::new((1..=20).map(full).collect(), QueueSource::Likes);
        q.start_at(5); // играет id 6
        q.shuffle(&mut seq_rng());
        assert_eq!(q.pos, Some(0));
        assert_eq!(q.current().unwrap().id, 6);
        let mut ids = q.ids();
        assert_ne!(
            ids,
            (1..=20)
                .collect::<Vec<_>>()
                .iter()
                .map(|&x| if x == 6 { 6 } else { x })
                .collect::<Vec<_>>()
        );
        ids.sort();
        assert_eq!(ids, (1..=20).collect::<Vec<_>>());
    }

    #[test]
    fn repeat_one_replays() {
        let mut q = Queue::new(vec![full(1), full(2)], QueueSource::Likes);
        q.start_at(1);
        // повтор одного — играть текущую позицию ещё раз
        assert_eq!(q.pos, Some(1));
        assert!(q.current().is_some());
    }

    #[test]
    fn end_without_repeat() {
        let mut q = Queue::new(vec![full(1), full(2)], QueueSource::Likes);
        q.start_at(1);
        assert_eq!(q.next_index(), Next::End);
    }

    #[test]
    fn repeat_all_reshuffles_at_end() {
        let mut q = Queue::new((1..=10).map(full).collect(), QueueSource::Likes);
        q.start_at(9);
        assert_eq!(q.next_index(), Next::End);
        let before = q.ids();
        let mut rng = seq_rng();
        q.restart(Some(&mut rng));
        assert_eq!(q.pos, None);
        assert_ne!(q.ids(), before);
        assert_eq!(q.next_index(), Next::Play(0));
        // без перемешивания — просто сначала, порядок тот же
        let mut plain = Queue::new((1..=3).map(full).collect(), QueueSource::Likes);
        plain.start_at(2);
        plain.restart(None);
        assert_eq!(plain.ids(), vec![1, 2, 3]);
        assert_eq!(plain.next_index(), Next::Play(0));
    }

    #[test]
    fn shuffled_queue_loads_in_batches() {
        let mut q = Queue::from_ids((1..=120).collect(), QueueSource::Likes);
        let Next::NeedLoad(batch) = q.next_index() else {
            panic!("ждали догрузку")
        };
        assert_eq!(batch, (1..=50).collect::<Vec<_>>());
        q.fill(&batch, batch.iter().map(|&id| full(id)).collect());
        assert_eq!(q.next_index(), Next::Play(0));
        q.start_at(49);
        let Next::NeedLoad(batch2) = q.next_index() else {
            panic!("ждали вторую пачку")
        };
        assert_eq!(batch2, (51..=100).collect::<Vec<_>>());
    }

    #[test]
    fn pending_tracks_skipped_when_unplayable_or_gone() {
        let mut q = Queue::from_ids(vec![1, 2, 3], QueueSource::Likes);
        // 1 — превью, 2 — удалён с сайта (не вернулся), 3 — играет
        q.fill(&[1, 2, 3], vec![t(1, "SNIP", false), full(3)]);
        assert!(matches!(q.slots[1], Slot::Gone(2)));
        assert_eq!(q.next_index(), Next::Play(2));
    }
}
