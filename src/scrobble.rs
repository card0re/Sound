//! Когда прослушивание засчитывается в локальную историю.

/// В историю: сыграно ≥ 30 с или ≥ половины трека.
pub fn counts_for_history(duration_s: f64, played_s: f64) -> bool {
    played_s >= 30.0 || played_s >= duration_s / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_threshold() {
        assert!(!counts_for_history(200.0, 10.0));
        assert!(counts_for_history(200.0, 30.0));
        assert!(counts_for_history(20.0, 10.0)); // короткий трек: половина
        assert!(!counts_for_history(20.0, 9.0));
    }
}
