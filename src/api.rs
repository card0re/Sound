//! Клиент внутреннего API сайта (api-v2.soundcloud.com).

use crate::model::{LikeItem, Page, Track, Transcoding};
use serde::de::DeserializeOwned;
use std::sync::RwLock;
use std::time::Duration;

pub const BASE: &str = "https://api-v2.soundcloud.com";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";

#[derive(Debug)]
pub enum ApiError {
    TokenInvalid,
    ClientIdRejected,
    Http(u16),
    Net(String),
    Parse(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::TokenInvalid => write!(f, "invalid token"),
            ApiError::ClientIdRejected => write!(f, "client_id rejected"),
            ApiError::Http(s) => write!(f, "HTTP {s}"),
            ApiError::Net(e) => write!(f, "network: {e}"),
            ApiError::Parse(e) => write!(f, "bad response: {e}"),
        }
    }
}

pub fn map_status(status: u16, authed: bool) -> ApiError {
    match (status, authed) {
        (401, true) => ApiError::TokenInvalid,
        (401 | 403, false) => ApiError::ClientIdRejected,
        (s, _) => ApiError::Http(s),
    }
}

/// Ответ secure.soundcloud.com/oauth/token: только 400/401 значат «refresh-токен мёртв».
pub fn classify_refresh_status(status: u16) -> ApiError {
    match status {
        400 | 401 => ApiError::TokenInvalid,
        s => ApiError::Http(s),
    }
}

/// Подсказки `/search/queries`: тексты запросов из поля `output`.
pub fn parse_suggestions(json: &str) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Item {
        output: Option<String>,
    }
    serde_json::from_str::<Page<Item>>(json)
        .map(|p| p.collection.into_iter().filter_map(|i| i.output).collect())
        .unwrap_or_default()
}

pub fn search_url(q: &str, client_id: &str) -> String {
    format!("{BASE}/search/tracks?q={}&limit=50&client_id={client_id}", urlencoding::encode(q))
}

pub fn new_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(UA)
        .build()
        .into()
}

type OnTokens = Box<dyn Fn(&str, &str) + Send + Sync>;

pub struct Api {
    agent: ureq::Agent,
    client_id: RwLock<String>,
    token: RwLock<Option<String>>,
    refresh: RwLock<Option<String>>,
    /// Refresh-токен одноразовый: обновляет один поток, остальные ждут и берут результат.
    refresh_lock: std::sync::Mutex<()>,
    on_tokens: Option<OnTokens>,
}

impl Api {
    pub fn new(client_id: String, token: Option<String>) -> Api {
        Api {
            agent: new_agent(),
            client_id: RwLock::new(client_id),
            token: RwLock::new(token),
            refresh: RwLock::new(None),
            refresh_lock: std::sync::Mutex::new(()),
            on_tokens: None,
        }
    }

    /// Включает автопродление: `on_tokens(access, refresh)` вызывается с новой парой, чтобы её сохранить.
    pub fn with_refresh(mut self, refresh: Option<String>, on_tokens: impl Fn(&str, &str) + Send + Sync + 'static) -> Api {
        self.refresh = RwLock::new(refresh);
        self.on_tokens = Some(Box::new(on_tokens));
        self
    }

    pub fn agent(&self) -> &ureq::Agent {
        &self.agent
    }

    pub fn client_id(&self) -> String {
        self.client_id.read().unwrap().clone()
    }

    pub fn set_token(&self, token: String, refresh: Option<String>) {
        *self.token.write().unwrap() = Some(token);
        *self.refresh.write().unwrap() = refresh;
    }

    /// Всегда текущий client_id: старый (из next_href или после смены) выкидываем.
    fn with_client_id(&self, url: &str) -> String {
        let (base, query) = url.split_once('?').unwrap_or((url, ""));
        let mut params: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && !p.starts_with("client_id=")).collect();
        let id = format!("client_id={}", self.client_id());
        params.push(&id);
        format!("{base}?{}", params.join("&"))
    }

    /// POST secure.soundcloud.com/oauth/token с client_id из самого JWT.
    /// Обновить токен, если его ещё не обновил другой поток, пока мы ждали замок.
    fn refresh_if_unchanged(&self, seen: &Option<String>) -> Result<(), ApiError> {
        let _guard = self.refresh_lock.lock().unwrap_or_else(|e| e.into_inner());
        if *self.token.read().unwrap() != *seen {
            return Ok(());
        }
        self.refresh_tokens()
    }

    pub fn refresh_tokens(&self) -> Result<(), ApiError> {
        let refresh = self.refresh.read().unwrap().clone().ok_or(ApiError::TokenInvalid)?;
        let token = self.token.read().unwrap().clone().unwrap_or_default();
        let client_id = crate::auth::jwt_claims(&token)
            .map(|c| c.client_id)
            .unwrap_or_else(|| self.client_id());
        #[derive(serde::Deserialize)]
        struct T {
            access_token: String,
            refresh_token: Option<String>,
        }
        let mut resp = self
            .agent
            .post("https://secure.soundcloud.com/oauth/token")
            .send_form([
                ("client_id", client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.as_str()),
            ])
            .map_err(|e| ApiError::Net(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(classify_refresh_status(resp.status().as_u16()));
        }
        let t: T = resp.body_mut().read_json().map_err(|e| ApiError::Parse(e.to_string()))?;
        let new_refresh = t.refresh_token.unwrap_or(refresh);
        if let Some(cb) = &self.on_tokens {
            cb(&t.access_token, &new_refresh);
        }
        self.set_token(t.access_token, Some(new_refresh));
        Ok(())
    }

    fn send(&self, url: &str, authed: bool) -> Result<ureq::http::Response<ureq::Body>, ApiError> {
        if authed && self.refresh.read().unwrap().is_some() {
            let exp = self
                .token
                .read()
                .unwrap()
                .as_deref()
                .and_then(crate::auth::jwt_claims)
                .map(|c| c.exp);
            if exp.is_some_and(|e| crate::auth::needs_refresh(e, crate::auth::now_secs())) {
                let seen = self.token.read().unwrap().clone();
                let _ = self.refresh_if_unchanged(&seen); // не вышло — пусть решит ответ сервера
            }
        }
        let mut retried_auth = false;
        let mut retried_client_id = false;
        loop {
            let url = self.with_client_id(url);
            let token = if authed { self.token.read().unwrap().clone() } else { None };
            let auth = token.as_ref().map(|t| format!("OAuth {t}"));
            let mut req = self.agent.get(&url);
            if let Some(a) = &auth {
                req = req.header("Authorization", a);
            }
            let resp = req.call().map_err(|e| ApiError::Net(e.to_string()))?;
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                return Ok(resp);
            }
            match map_status(status, authed) {
                ApiError::TokenInvalid if !retried_auth && self.refresh.read().unwrap().is_some() => {
                    retried_auth = true;
                    self.refresh_if_unchanged(&token)?;
                }
                ApiError::ClientIdRejected if !retried_client_id => {
                    retried_client_id = true;
                    let id = crate::client_id::fetch_client_id(&self.agent).map_err(ApiError::Net)?;
                    *self.client_id.write().unwrap() = id;
                }
                e => return Err(e),
            }
        }
    }

    fn get_json<T: DeserializeOwned>(&self, url: &str, authed: bool) -> Result<T, ApiError> {
        self.send(url, authed)?
            .body_mut()
            .with_config()
            .limit(50 * 1024 * 1024)
            .read_json::<T>()
            .map_err(|e| ApiError::Parse(e.to_string()))
    }

    /// Сырой JSON — для утилиты разведки.
    pub fn get_raw(&self, url: &str, authed: bool) -> Result<serde_json::Value, ApiError> {
        self.get_json(url, authed)
    }

    pub fn me(&self) -> Result<u64, ApiError> {
        #[derive(serde::Deserialize)]
        struct Me {
            id: u64,
        }
        Ok(self.get_json::<Me>(&format!("{BASE}/me"), true)?.id)
    }

    pub fn likes(&self, user_id: u64, next: Option<&str>) -> Result<Page<Track>, ApiError> {
        let url = next
            .map(str::to_string)
            .unwrap_or_else(|| format!("{BASE}/users/{user_id}/track_likes?limit=50"));
        let page: Page<LikeItem> = self.get_json(&url, true)?;
        Ok(Page {
            collection: page.collection.into_iter().filter_map(|l| l.track).collect(),
            next_href: page.next_href,
        })
    }

    /// Лента подписок: треки и репосты треков от тех, на кого подписан пользователь.
    pub fn feed(&self, next: Option<&str>) -> Result<Page<Track>, ApiError> {
        let url = next.map(str::to_string).unwrap_or_else(|| format!("{BASE}/stream?limit=50"));
        let page: Page<crate::model::StreamItem> = self.get_json(&url, true)?;
        Ok(Page {
            collection: crate::model::tracks_from_stream(page.collection),
            next_href: page.next_href,
        })
    }

    pub fn liked_playlists(&self, user_id: u64, next: Option<&str>) -> Result<Page<crate::model::Playlist>, ApiError> {
        let url = next
            .map(str::to_string)
            .unwrap_or_else(|| format!("{BASE}/users/{user_id}/playlist_likes?limit=50"));
        let page: Page<crate::model::PlaylistLike> = self.get_json(&url, true)?;
        Ok(Page {
            collection: page.collection.into_iter().filter_map(|l| l.playlist).collect(),
            next_href: page.next_href,
        })
    }

    pub fn playlist(&self, id: u64) -> Result<crate::model::Playlist, ApiError> {
        self.get_json(&format!("{BASE}/playlists/{id}"), true)
    }

    pub fn suggest(&self, q: &str) -> Result<Vec<String>, ApiError> {
        let url = format!("{BASE}/search/queries?q={}&limit=8", urlencoding::encode(q));
        let v: serde_json::Value = self.get_json(&url, false)?;
        Ok(parse_suggestions(&v.to_string()))
    }

    pub fn search(&self, q: &str, next: Option<&str>) -> Result<Page<Track>, ApiError> {
        let url = next.map(str::to_string).unwrap_or_else(|| search_url(q, &self.client_id()));
        self.get_json(&url, false)
    }

    /// Станция отдаёт ~50 треков без next_href; продолжение — станция от последнего трека (решает очередь).
    pub fn station(&self, track_id: u64, next: Option<&str>) -> Result<Page<Track>, ApiError> {
        let url = next
            .map(str::to_string)
            .unwrap_or_else(|| format!("{BASE}/stations/soundcloud:track-stations:{track_id}/tracks?limit=50"));
        match self.get_json(&url, true) {
            Err(ApiError::Http(404)) => self.get_json(&format!("{BASE}/tracks/{track_id}/related?limit=50"), true),
            r => r,
        }
    }

    /// Только первая страница id лайков (новые сверху) — хватает, чтобы заметить новый лайк.
    pub fn liked_ids_first_page(&self) -> Result<std::collections::HashSet<u64>, ApiError> {
        let page: Page<u64> = self.get_json(&format!("{BASE}/me/track_likes/ids?limit=200"), true)?;
        Ok(page.collection.into_iter().collect())
    }

    /// client_id ещё не известен (первый запуск) — достать с сайта. Вызывается из рабочего потока.
    pub fn ensure_client_id(&self) {
        if self.client_id().is_empty()
            && let Ok(id) = crate::client_id::fetch_client_id(&self.agent)
        {
            *self.client_id.write().unwrap() = id;
        }
    }

    pub fn liked_ids(&self, _user_id: u64) -> Result<std::collections::HashSet<u64>, ApiError> {
        let mut ids = std::collections::HashSet::new();
        let mut url = format!("{BASE}/me/track_likes/ids?limit=200");
        loop {
            let page: Page<u64> = self.get_json(&url, true)?;
            let got = page.collection.len();
            ids.extend(page.collection);
            match page.next_href {
                Some(n) if got > 0 => url = n,
                _ => return Ok(ids),
            }
        }
    }

    /// До 50 треков по id (порядок ответа не гарантирован; удалённых в ответе нет).
    pub fn tracks_by_ids(&self, ids: &[u64]) -> Result<Vec<Track>, ApiError> {
        let list = ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        self.get_json(&format!("{BASE}/tracks?ids={list}"), true)
    }

    pub fn stream_url(&self, t: &Track, tr: &Transcoding) -> Result<String, ApiError> {
        #[derive(serde::Deserialize)]
        struct S {
            url: String,
        }
        let mut url = tr.url.clone();
        if let Some(auth) = &t.track_authorization {
            url = format!("{url}{}track_authorization={auth}", if url.contains('?') { '&' } else { '?' });
        }
        Ok(self.get_json::<S>(&url, true)?.url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_status_401_authed_is_token_invalid() {
        assert!(matches!(map_status(401, true), ApiError::TokenInvalid));
    }

    #[test]
    fn map_status_401_anon_is_client_id_rejected() {
        assert!(matches!(map_status(401, false), ApiError::ClientIdRejected));
        assert!(matches!(map_status(403, false), ApiError::ClientIdRejected));
        assert!(matches!(map_status(404, true), ApiError::Http(404)));
    }

    #[test]
    fn with_client_id_replaces_stale_param() {
        let api = Api::new("NEW".into(), None);
        assert_eq!(
            api.with_client_id("https://a/b?q=1&client_id=OLD&x=2"),
            "https://a/b?q=1&x=2&client_id=NEW"
        );
        assert_eq!(api.with_client_id("https://a/b?client_id=OLD"), "https://a/b?client_id=NEW");
        assert_eq!(api.with_client_id("https://a/b"), "https://a/b?client_id=NEW");
    }

    #[test]
    fn refresh_status_classification() {
        assert!(matches!(classify_refresh_status(400), ApiError::TokenInvalid));
        assert!(matches!(classify_refresh_status(401), ApiError::TokenInvalid));
        assert!(matches!(classify_refresh_status(503), ApiError::Http(503)));
        assert!(matches!(classify_refresh_status(429), ApiError::Http(429)));
    }

    #[test]
    fn parses_suggestions() {
        let json =
            r#"{"collection":[{"output":"кино","query":"кино"},{"output":"кино группа крови"},{"query":"no output"}],"next_href":null}"#;
        assert_eq!(parse_suggestions(json), vec!["кино", "кино группа крови"]);
        assert!(parse_suggestions("garbage").is_empty());
    }

    #[test]
    fn search_url_encodes_cyrillic_and_ampersand() {
        let u = search_url("Кино & Би-2", "X");
        assert!(u.contains("q=%D0%9A%D0%B8%D0%BD%D0%BE%20%26%20%D0%91%D0%B8-2"), "{u}");
        assert!(u.starts_with("https://api-v2.soundcloud.com/search/tracks?"));
        assert!(u.contains("client_id=X"));
    }

    fn live_api() -> Api {
        let cfg = crate::config::Config::load_from(&crate::config::config_path());
        let path = crate::config::config_path();
        Api::new(cfg.client_id.clone().unwrap(), cfg.oauth_token.clone()).with_refresh(cfg.refresh_token.clone(), move |a, r| {
            let mut c = crate::config::Config::load_from(&path);
            c.oauth_token = Some(a.into());
            c.refresh_token = Some(r.into());
            c.save_to(&path).unwrap();
        })
    }

    #[test]
    #[ignore]
    fn live_search_station_liked_ids() {
        let api = live_api();
        let me = api.me().unwrap();
        let found = api.search("Кино & Би-2", None).unwrap();
        assert!(!found.collection.is_empty());
        let t = &found.collection[0];
        assert!(!api.station(t.id, None).unwrap().collection.is_empty());
        assert!(!api.liked_ids(me).unwrap().is_empty());
    }

    #[test]
    #[ignore]
    fn live_bad_client_id_is_refreshed() {
        let api = Api::new("x".repeat(32), None);
        assert!(!api.search("test", None).unwrap().collection.is_empty());
        assert_ne!(api.client_id(), "x".repeat(32));
    }

    #[test]
    #[ignore]
    fn live_feed_nonempty() {
        assert!(!live_api().feed(None).unwrap().collection.is_empty());
    }

    #[test]
    #[ignore]
    fn live_liked_playlists() {
        let api = live_api();
        let me = api.me().unwrap();
        let page = api.liked_playlists(me, None).unwrap();
        if let Some(p) = page.collection.first() {
            assert!(!api.playlist(p.id).unwrap().tracks.is_empty());
        }
    }

    #[test]
    #[ignore]
    fn live_suggest() {
        assert!(!Api::new(String::new(), None).suggest("кин").unwrap().is_empty());
    }
}
