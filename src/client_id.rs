//! Достаём публичный client_id веб-клиента SoundCloud из его JS-бандлов.

const SCRIPT_PREFIX: &str = "https://a-v2.sndcdn.com/assets/";

pub fn extract_script_urls(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("src=\"") {
        rest = &rest[i + 5..];
        let Some(end) = rest.find('"') else { break };
        let url = &rest[..end];
        if url.starts_with(SCRIPT_PREFIX) && url.ends_with(".js") {
            out.push(url.to_string());
        }
        rest = &rest[end..];
    }
    out
}

pub fn extract_client_id(js: &str) -> Option<String> {
    for marker in ["client_id:\"", "client_id="] {
        let mut rest = js;
        while let Some(i) = rest.find(marker) {
            rest = &rest[i + marker.len()..];
            let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            if id.len() == 32 {
                return Some(id);
            }
        }
    }
    None
}

pub fn fetch_client_id(agent: &ureq::Agent) -> Result<String, String> {
    let get = |url: &str| -> Result<String, String> {
        agent
            .get(url)
            .call()
            .map_err(|e| e.to_string())?
            .body_mut()
            .with_config()
            .limit(20 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| e.to_string())
    };
    let html = get("https://soundcloud.com")?;
    // client_id обычно лежит в одном из последних бандлов
    for url in extract_script_urls(&html).iter().rev() {
        if let Some(id) = extract_client_id(&get(url)?) {
            return Ok(id);
        }
    }
    Err("client_id not found in soundcloud.com scripts".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_client_id_quoted() {
        let js = r#"foo,client_id:"AbCdEfGhIjKlMnOpQrStUvWxYz012345",bar"#;
        assert_eq!(extract_client_id(js).as_deref(), Some("AbCdEfGhIjKlMnOpQrStUvWxYz012345"));
    }

    #[test]
    fn extracts_client_id_query_param() {
        let js = r#"url+"?client_id=AbCdEfGhIjKlMnOpQrStUvWxYz012345&x=1""#;
        assert_eq!(extract_client_id(js).as_deref(), Some("AbCdEfGhIjKlMnOpQrStUvWxYz012345"));
    }

    #[test]
    fn ignores_wrong_length_client_id() {
        assert_eq!(extract_client_id(r#"client_id:"short""#), None);
    }

    #[test]
    fn extracts_script_urls_in_order() {
        let html = r#"<script crossorigin src="https://a-v2.sndcdn.com/assets/0-a.js"></script><script src="https://a-v2.sndcdn.com/assets/49-b.js"></script>"#;
        assert_eq!(
            extract_script_urls(html),
            vec!["https://a-v2.sndcdn.com/assets/0-a.js", "https://a-v2.sndcdn.com/assets/49-b.js"]
        );
    }

    #[test]
    #[ignore]
    fn live_fetch_client_id() {
        let id = fetch_client_id(&crate::api::new_agent()).unwrap();
        assert_eq!(id.len(), 32);
    }
}
