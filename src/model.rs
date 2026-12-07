//! Типы ответов api-v2 и решение, можно ли трек играть.

use serde::Deserialize;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub user: User,
    /// миллисекунды
    pub duration: u64,
    pub permalink_url: String,
    pub waveform_url: Option<String>,
    pub artwork_url: Option<String>,
    pub policy: Option<String>,
    pub track_authorization: Option<String>,
    pub media: Media,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct User {
    pub id: u64,
    pub username: String,
    pub avatar_url: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Media {
    pub transcodings: Vec<Transcoding>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Transcoding {
    pub url: String,
    pub preset: String,
    pub snipped: bool,
    pub format: Format,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Format {
    pub protocol: String,
    pub mime_type: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Page<T> {
    pub collection: Vec<T>,
    #[serde(default)]
    pub next_href: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct LikeItem {
    pub track: Option<Track>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Playlist {
    pub id: u64,
    pub title: String,
    pub user: User,
    pub track_count: u32,
    pub artwork_url: Option<String>,
    pub permalink_url: String,
    /// В ответе `/playlists/{id}` первые треки полные, остальные — заглушки только с id.
    pub tracks: Vec<Track>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct PlaylistLike {
    pub playlist: Option<Playlist>,
}

/// Заглушка трека из плейлиста: есть id, нет названия и потоков — догружать через `/tracks?ids=`.
pub fn is_stub(t: &Track) -> bool {
    t.title.is_empty() && t.media.transcodings.is_empty()
}

/// Элемент ленты `/stream`: трек, репост трека, плейлист и т.п.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct StreamItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub track: Option<Track>,
}

/// Из ленты берём треки и репосты треков (плейлисты пропускаем), без повторов.
pub fn tracks_from_stream(items: Vec<StreamItem>) -> Vec<Track> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|i| i.kind == "track" || i.kind == "track-repost")
        .filter_map(|i| i.track)
        .filter(|t| seen.insert(t.id))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playability {
    Full,
    Preview,
    Blocked,
    Encrypted,
    Unsupported,
}

fn is_encrypted(tr: &Transcoding) -> bool {
    tr.format.protocol.contains("encrypted")
}

/// Чем меньше, тем лучше; None — не умеем играть (Opus, неизвестное).
fn rank(tr: &Transcoding) -> Option<u8> {
    // "audio/mpegurl" — ABR-плейлист, не mp3: сравниваем MIME без параметров целиком
    let mime = tr.format.mime_type.split(';').next().unwrap_or("").trim();
    let base = match (tr.format.protocol.as_str(), mime) {
        // progressive не берём: плеер умеет только HLS
        ("hls", "audio/mpeg") => 1,
        ("hls", "audio/mp4") => 2,
        _ => return None,
    };
    Some(base + if tr.snipped { 10 } else { 0 })
}

pub fn pick_transcoding(t: &Track) -> Option<&Transcoding> {
    t.media
        .transcodings
        .iter()
        .filter(|tr| !is_encrypted(tr))
        .filter_map(|tr| rank(tr).map(|r| (r, tr)))
        .min_by_key(|(r, _)| *r)
        .map(|(_, tr)| tr)
}

pub fn classify(t: &Track) -> Playability {
    if t.policy.as_deref() == Some("BLOCK") {
        return Playability::Blocked;
    }
    let trs = &t.media.transcodings;
    if !trs.is_empty() && trs.iter().all(is_encrypted) {
        return Playability::Encrypted;
    }
    match pick_transcoding(t) {
        None => Playability::Unsupported,
        Some(tr) if tr.snipped || t.policy.as_deref() == Some("SNIP") => Playability::Preview,
        Some(_) => Playability::Full,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(protocol: &str, mime: &str, snipped: bool) -> Transcoding {
        Transcoding {
            url: format!("https://x/{protocol}/{mime}"),
            preset: String::new(),
            snipped,
            format: Format {
                protocol: protocol.into(),
                mime_type: mime.into(),
            },
        }
    }

    fn track(policy: &str, trs: Vec<Transcoding>) -> Track {
        Track {
            policy: Some(policy.into()),
            media: Media { transcodings: trs },
            ..Default::default()
        }
    }

    #[test]
    fn prefers_progressive_mp3_then_hls_mp3_then_aac() {
        let t = track(
            "ALLOW",
            vec![tr("hls", "audio/mp4; codecs=\"mp4a.40.2\"", false), tr("hls", "audio/mpeg", false)],
        );
        assert_eq!(pick_transcoding(&t).unwrap().format.mime_type, "audio/mpeg");
        let t = track(
            "ALLOW",
            vec![tr("hls", "audio/mpeg", false), tr("progressive", "audio/mpeg", false)],
        );
        assert_eq!(pick_transcoding(&t).unwrap().format.protocol, "hls");
        // плеер умеет только HLS: трек лишь с progressive — неиграбельный, а не «играет другой»
        assert_eq!(
            classify(&track("ALLOW", vec![tr("progressive", "audio/mpeg", false)])),
            Playability::Unsupported
        );
        let t = track("ALLOW", vec![tr("hls", "audio/mp4; codecs=\"mp4a.40.2\"", false)]);
        assert_eq!(classify(&t), Playability::Full);
    }

    #[test]
    fn mpegurl_abr_playlist_is_not_mp3() {
        let t = track(
            "ALLOW",
            vec![
                tr("hls", "audio/mpegurl", false),
                tr("hls", "audio/mp4; codecs=\"mp4a.40.2\"", false),
            ],
        );
        assert!(pick_transcoding(&t).unwrap().format.mime_type.starts_with("audio/mp4"));
        assert_eq!(
            classify(&track("ALLOW", vec![tr("hls", "audio/mpegurl", false)])),
            Playability::Unsupported
        );
    }

    #[test]
    fn prefers_full_over_snipped() {
        let t = track("ALLOW", vec![tr("hls", "audio/mpeg", true), tr("hls", "audio/mp4", false)]);
        assert!(!pick_transcoding(&t).unwrap().snipped);
    }

    #[test]
    fn never_picks_encrypted_or_opus() {
        let t = track(
            "ALLOW",
            vec![
                tr("ctr-encrypted-hls", "audio/mp4", false),
                tr("hls", "audio/ogg; codecs=\"opus\"", false),
            ],
        );
        assert!(pick_transcoding(&t).is_none());
        assert_eq!(classify(&t), Playability::Unsupported);
    }

    #[test]
    fn only_encrypted_is_encrypted() {
        assert_eq!(
            classify(&track("MONETIZE", vec![tr("cbc-encrypted-hls", "audio/mp4", false)])),
            Playability::Encrypted
        );
    }

    #[test]
    fn snip_is_preview_and_block_is_blocked() {
        assert_eq!(classify(&track("SNIP", vec![tr("hls", "audio/mpeg", true)])), Playability::Preview);
        assert_eq!(
            classify(&track("BLOCK", vec![tr("hls", "audio/mpeg", false)])),
            Playability::Blocked
        );
    }

    #[test]
    fn parses_real_likes_fixture() {
        let page: Page<LikeItem> = serde_json::from_str(include_str!("../tests/fixtures/track_likes.json")).unwrap();
        let tracks: Vec<Track> = page.collection.into_iter().filter_map(|l| l.track).collect();
        assert!(!tracks.is_empty());
        assert!(tracks.iter().all(|t| !t.media.transcodings.is_empty()));
        assert_eq!(classify(&tracks[0]), Playability::Full);
    }

    #[test]
    fn feed_keeps_tracks_and_reposts_skips_playlists_and_dupes() {
        let page: Page<StreamItem> = serde_json::from_str(include_str!("../tests/fixtures/stream_handmade.json")).unwrap();
        let tracks = tracks_from_stream(page.collection);
        assert_eq!(tracks.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 2]);
        assert!(page.next_href.is_some());
    }

    #[test]
    fn playlist_stub_tracks_detected() {
        let p: Playlist = serde_json::from_str(include_str!("../tests/fixtures/playlist_handmade.json")).unwrap();
        assert_eq!(p.tracks.len(), 3);
        assert!(!is_stub(&p.tracks[0]));
        assert!(is_stub(&p.tracks[1]) && is_stub(&p.tracks[2]));
        assert_eq!(p.tracks[2].id, 3);
    }

    #[test]
    fn liked_playlists_page_parses() {
        let page: Page<PlaylistLike> = serde_json::from_str(include_str!("../tests/fixtures/playlist_likes_handmade.json")).unwrap();
        let p = page.collection[0].playlist.as_ref().unwrap();
        assert_eq!((p.id, p.track_count, p.user.username.as_str()), (77, 476, "dj"));
        assert!(page.next_href.is_some());
    }

    #[test]
    fn parses_real_search_and_station_fixtures() {
        for text in [
            include_str!("../tests/fixtures/search.json"),
            include_str!("../tests/fixtures/station.json"),
        ] {
            let page: Page<Track> = serde_json::from_str(text).unwrap();
            assert!(!page.collection.is_empty());
        }
    }
}
