//! Волна трека: SoundCloud отдаёт `{width, height, samples[]}` (обычно 1800 значений 0..height).

#[derive(serde::Deserialize)]
pub struct Waveform {
    pub height: u32,
    pub samples: Vec<u32>,
}

pub fn parse(json: &[u8]) -> Option<Waveform> {
    serde_json::from_slice(json).ok()
}

/// Ровно `n` столбиков 0..1: максимум по каждому окну (короткий вход растягивается).
pub fn bars(samples: &[u32], max: u32, n: usize) -> Vec<f32> {
    if samples.is_empty() || max == 0 || n == 0 {
        return Vec::new();
    }
    let len = samples.len();
    (0..n)
        .map(|i| {
            let from = i * len / n;
            let to = ((i + 1) * len / n).max(from + 1).min(len);
            let peak = samples[from.min(len - 1)..to].iter().copied().max().unwrap_or(0);
            (peak.min(max) as f32 / max as f32 * 100.0).round() / 100.0
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_downsample_by_max() {
        let samples = [1, 9, 2, 2, 7, 3];
        assert_eq!(bars(&samples, 10, 3), vec![0.9, 0.2, 0.7]);
    }

    #[test]
    fn bars_upsample_short_input() {
        assert_eq!(bars(&[5, 10], 10, 4), vec![0.5, 0.5, 1.0, 1.0]);
    }

    #[test]
    fn bars_empty_input_gives_empty() {
        assert!(bars(&[], 10, 100).is_empty());
        assert!(bars(&[1, 2], 0, 100).is_empty());
    }

    #[test]
    fn parses_waveform_json() {
        let w = parse(br#"{"width":1800,"height":140,"samples":[0,70,140]}"#).unwrap();
        assert_eq!(w.height, 140);
        assert_eq!(bars(&w.samples, w.height, 3), vec![0.0, 0.5, 1.0]);
        assert!(parse(b"not json").is_none());
    }
}
