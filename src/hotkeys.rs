//! Горячие клавиши окна: клавиша → действие. Само окно решает, кому достаётся нажатие.

#[derive(Debug, PartialEq)]
pub enum Action {
    PlayPause,
    SeekBy(f64),
    Prev,
    Next,
    VolumeBy(f32),
    FocusSearch,
    Unfocus,
    ToggleMini,
}

/// `key` — текст клавиши или имя спецклавиши ("Left", "Right", "Up", "Down", "Escape").
/// `typing` — фокус в поле ввода: тогда работает только Esc.
pub fn action(key: &str, shift: bool, ctrl: bool, typing: bool) -> Option<Action> {
    if key == "Escape" {
        return Some(Action::Unfocus);
    }
    if typing {
        return None;
    }
    Some(match (key, shift, ctrl) {
        (" ", _, false) => Action::PlayPause,
        ("Left", true, _) => Action::Prev,
        ("Right", true, _) => Action::Next,
        ("Left", false, _) => Action::SeekBy(-10.0),
        ("Right", false, _) => Action::SeekBy(10.0),
        ("Up", ..) => Action::VolumeBy(0.05),
        ("Down", ..) => Action::VolumeBy(-0.05),
        ("/" | ".", _, false) => Action::FocusSearch,
        ("f" | "F" | "а" | "А", _, true) => Action::FocusSearch,
        ("m" | "M" | "ь" | "Ь", _, false) => Action::ToggleMini,
        _ => return None,
    })
}

/// Куда перематывать по стрелке: в пределах трека, не в самый конец. None — трек неизвестной длины.
pub fn seek_target(pos: f64, delta: f64, duration: f64) -> Option<f64> {
    (duration > 0.0).then(|| (pos + delta).clamp(0.0, (duration - 1.0).max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_toggles() {
        assert_eq!(action(" ", false, false, false), Some(Action::PlayPause));
    }

    #[test]
    fn arrows_seek_and_shift_arrows_switch_tracks() {
        assert_eq!(action("Left", false, false, false), Some(Action::SeekBy(-10.0)));
        assert_eq!(action("Right", false, false, false), Some(Action::SeekBy(10.0)));
        assert_eq!(action("Left", true, false, false), Some(Action::Prev));
        assert_eq!(action("Right", true, false, false), Some(Action::Next));
        assert_eq!(action("Up", false, false, false), Some(Action::VolumeBy(0.05)));
        assert_eq!(action("Down", false, false, false), Some(Action::VolumeBy(-0.05)));
    }

    #[test]
    fn keys_ignored_while_typing_except_escape() {
        for k in [" ", "Left", "Right", "Up", "Down", "/", "m"] {
            assert_eq!(action(k, false, false, true), None, "{k}");
        }
        assert_eq!(action("Escape", false, false, true), Some(Action::Unfocus));
    }

    #[test]
    fn slash_and_ctrl_f_focus_search() {
        assert_eq!(action("/", false, false, false), Some(Action::FocusSearch));
        assert_eq!(action(".", false, false, false), Some(Action::FocusSearch)); // та же клавиша в русской раскладке
        assert_eq!(action("f", false, true, false), Some(Action::FocusSearch));
        assert_eq!(action("а", false, true, false), Some(Action::FocusSearch)); // Ф-клавиша в русской раскладке
        assert_eq!(action("f", false, false, false), None);
    }

    #[test]
    fn m_works_in_russian_layout() {
        for k in ["m", "M", "ь", "Ь"] {
            assert_eq!(action(k, false, false, false), Some(Action::ToggleMini), "{k}");
        }
    }

    #[test]
    fn seek_target_stays_inside_track_even_if_very_short() {
        assert_eq!(seek_target(5.0, 10.0, 100.0), Some(15.0));
        assert_eq!(seek_target(5.0, -10.0, 100.0), Some(0.0));
        assert_eq!(seek_target(95.0, 10.0, 100.0), Some(99.0));
        assert_eq!(seek_target(0.2, 10.0, 0.5), Some(0.0)); // трек короче секунды — без паники
        assert_eq!(seek_target(0.0, 10.0, 0.0), None);
    }
}
