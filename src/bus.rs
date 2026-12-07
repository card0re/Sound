//! Шина событий воспроизведения: история, Discord, Last.fm, трей, мини-плеер и медиаклавиши
//! подписываются на одни и те же события. Живёт на UI-потоке.

use crate::model::Track;

#[derive(Clone, Debug)]
pub enum PlaybackEvent {
    Started(Box<Track>),
    Paused,
    Resumed,
    Progress(f64),
    Finished { track: Box<Track>, played_secs: f64 },
    Stopped,
}

type Sub = Box<dyn FnMut(&PlaybackEvent)>;

#[derive(Default)]
pub struct Bus {
    subs: Vec<Sub>,
}

impl Bus {
    pub fn subscribe(&mut self, f: impl FnMut(&PlaybackEvent) + 'static) {
        self.subs.push(Box::new(f));
    }

    pub fn publish(&mut self, e: &PlaybackEvent) {
        for s in &mut self.subs {
            s(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn bus_delivers_to_all_subscribers_in_order() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut bus = Bus::default();
        for name in ["a", "b"] {
            let log = log.clone();
            bus.subscribe(move |e| log.borrow_mut().push(format!("{name}:{e:?}")));
        }
        bus.publish(&PlaybackEvent::Paused);
        bus.publish(&PlaybackEvent::Resumed);
        assert_eq!(*log.borrow(), vec!["a:Paused", "b:Paused", "a:Resumed", "b:Resumed"]);
    }
}
