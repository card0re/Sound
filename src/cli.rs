//! Аргументы командной строки: `--autoplay likes|feed|station:<track_id>` — начать играть без кликов.

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Autoplay {
    Likes,
    Feed,
    Station(u64),
}

pub fn parse_autoplay(args: &[String]) -> Result<Option<Autoplay>, String> {
    let mut it = args.iter();
    let mut out = None;
    while let Some(a) = it.next() {
        if a != "--autoplay" {
            return Err(format!("unknown argument: {a}"));
        }
        let v = it.next().ok_or("--autoplay needs a value: likes, feed or station:<track_id>")?;
        out = Some(match v.as_str() {
            "likes" => Autoplay::Likes,
            "feed" => Autoplay::Feed,
            s => match s.strip_prefix("station:").map(str::parse) {
                Some(Ok(id)) => Autoplay::Station(id),
                _ => return Err(format!("bad --autoplay value: {s}")),
            },
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_autoplay_args() {
        assert_eq!(parse_autoplay(&args(&[])), Ok(None));
        assert_eq!(parse_autoplay(&args(&["--autoplay", "likes"])), Ok(Some(Autoplay::Likes)));
        assert_eq!(parse_autoplay(&args(&["--autoplay", "feed"])), Ok(Some(Autoplay::Feed)));
        assert_eq!(
            parse_autoplay(&args(&["--autoplay", "station:123"])),
            Ok(Some(Autoplay::Station(123)))
        );
        assert!(parse_autoplay(&args(&["--autoplay", "station:abc"])).is_err());
        assert!(parse_autoplay(&args(&["--autoplay", "radio"])).is_err());
        assert!(parse_autoplay(&args(&["--autoplay"])).is_err());
        assert!(parse_autoplay(&args(&["--wat"])).is_err());
    }
}
