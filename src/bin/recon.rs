use serde_json::Value;
use sound::api::{Api, BASE};
use sound::client_id::fetch_client_id;
use sound::config::{Config, config_path};
use sound::model::{LikeItem, Page, Playability, classify};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = config_path();
    let mut cfg = Config::load_from(&path);
    if args.first().map(String::as_str) == Some("icon") {
        std::fs::create_dir_all("assets").unwrap_or_else(|e| die(&e.to_string()));
        image::save_buffer(
            "assets/icon.png",
            &sound::icon::rgba(256),
            256,
            256,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap_or_else(|e| die(&e.to_string()));
        std::fs::write("assets/icon.ico", ico(&[16, 24, 32, 48, 64, 256])).unwrap_or_else(|e| die(&e.to_string()));
        println!("assets/icon.png, assets/icon.ico");
        return;
    }
    if args.first().map(String::as_str) == Some("fixtures") {
        public_fixtures();
        return;
    }
    if args.first().map(String::as_str) == Some("token") {
        let Some(t) = args.get(1) else {
            die("использование: recon token <OAUTH_TOKEN>")
        };
        cfg.oauth_token = Some(t.trim().to_string());
        cfg.refresh_token = args.get(2).map(|r| r.trim().to_string());
        cfg.save_to(&path).unwrap_or_else(|e| die(&format!("не сохранить конфиг: {e}")));
        println!("токен сохранён в {}", path.display());
        return;
    }
    let token = cfg
        .oauth_token
        .clone()
        .unwrap_or_else(|| die("нет токена: recon token <OAUTH_TOKEN>"));
    let client_id = match cfg.client_id.clone() {
        Some(id) => id,
        None => {
            let id = fetch_client_id(&sound::api::new_agent()).unwrap_or_else(|e| die(&e));
            cfg.client_id = Some(id.clone());
            cfg.save_to(&path).ok();
            id
        }
    };
    let cfg_path = path.clone();
    let api = Api::new(client_id.clone(), Some(token.clone())).with_refresh(cfg.refresh_token.clone(), move |a, r| {
        let mut c = Config::load_from(&cfg_path);
        c.oauth_token = Some(a.into());
        c.refresh_token = Some(r.into());
        c.save_to(&cfg_path).ok();
        println!("токен обновлён через refresh_token");
    });
    let redact = |v: Value| -> String {
        let mut s = serde_json::to_string_pretty(&strip(v)).unwrap();
        for secret in [&client_id, &token] {
            s = s.replace(secret.as_str(), "REDACTED");
        }
        s
    };
    let dump = sound::config::config_dir().join("recon");
    std::fs::create_dir_all(&dump).unwrap_or_else(|e| die(&e.to_string()));
    let save = |name: &str, text: String| {
        std::fs::write(dump.join(name), text).unwrap_or_else(|e| die(&e.to_string()));
    };

    if args.first().map(String::as_str) == Some("play") {
        let id = args
            .get(1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| die("recon play <TRACK_ID>"));
        let raw = api
            .get_raw(&format!("{BASE}/tracks/{id}"), true)
            .unwrap_or_else(|e| die(&e.to_string()));
        let track: sound::model::Track = serde_json::from_value(raw).unwrap_or_else(|e| die(&e.to_string()));
        let playlist = sound::player::resolve_source(&api, &track).unwrap_or_else(|e| die(&e.to_string()));
        println!("{} — {}: {} сегментов", track.user.username, track.title, playlist.segments.len());
        let tx = sound::player::spawn_player(api.agent().clone(), |e| println!("{e:?}"));
        tx.send(sound::player::PlayerCmd::Load {
            generation: 1,
            playlist,
            start_secs: 0.0,
        })
        .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(10));
        tx.send(sound::player::PlayerCmd::Seek(60.0)).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(5));
        return;
    }
    let user_id = api.me().unwrap_or_else(|e| die(&format!("/me: {e}")));
    if api.client_id() != client_id {
        let mut c = Config::load_from(&path);
        c.client_id = Some(api.client_id());
        c.save_to(&path).ok();
        println!("client_id обновлён");
    }
    save("me.json", format!("{{\"id\": {user_id}}}\n"));

    let raw = api
        .get_raw(&format!("{BASE}/users/{user_id}/track_likes?limit=50"), true)
        .unwrap_or_else(|e| die(&format!("лайки: {e}")));
    save("track_likes.json", redact(raw.clone()));
    if let Ok(v) = api.get_raw(&sound::api::search_url("Кино", &api.client_id()), false) {
        save("search.json", redact(v));
    }
    let page: Page<LikeItem> = serde_json::from_value(raw).unwrap_or_else(|e| die(&e.to_string()));
    let tracks: Vec<_> = page.collection.into_iter().filter_map(|l| l.track).collect();

    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    let mut opus_fixable = 0;
    println!("{:<12} {:<9} {:<12} форматы", "id", "policy", "итог");
    for t in &tracks {
        let p = classify(t);
        *counts.entry(format!("{p:?}")).or_default() += 1;
        let fmts: Vec<String> = t
            .media
            .transcodings
            .iter()
            .map(|tr| {
                format!(
                    "{}+{}{}",
                    tr.format.protocol,
                    tr.format.mime_type,
                    if tr.snipped { "(snip)" } else { "" }
                )
            })
            .collect();
        if p == Playability::Unsupported
            && t.media
                .transcodings
                .iter()
                .any(|tr| !tr.format.protocol.contains("encrypted") && tr.format.mime_type.contains("opus"))
        {
            opus_fixable += 1;
        }
        println!(
            "{:<12} {:<9} {:<12} {}",
            t.id,
            t.policy.as_deref().unwrap_or("-"),
            format!("{p:?}"),
            fmts.join(", ")
        );
    }
    println!(
        "\nвсего {}: {counts:?}; Unsupported, которые сыграли бы с Opus: {opus_fixable}",
        tracks.len()
    );

    if let Some(t) = tracks.first()
        && let Ok(v) = api.get_raw(&format!("{BASE}/stations/soundcloud:track-stations:{}/tracks?limit=50", t.id), true)
    {
        save("station.json", redact(v));
    }
    if let Some(t) = tracks.iter().find(|t| classify(t) == Playability::Full) {
        let tr = sound::model::pick_transcoding(t).unwrap();
        let mut url = tr.url.clone();
        if let Some(a) = &t.track_authorization {
            url = format!("{url}?track_authorization={a}");
        }
        match api.get_raw(&url, true) {
            Ok(v) => {
                save("stream.json", redact(v.clone()));
                if let Some(u) = v["url"].as_str().filter(|_| tr.format.protocol == "hls")
                    && let Ok(mut r) = api.agent().get(u).call()
                    && let Ok(text) = r.body_mut().read_to_string()
                {
                    save("playlist.m3u8", strip_query_lines(&text));
                }
                println!("stream ok: трек {} ({}+{})", t.id, tr.format.protocol, tr.format.mime_type);
            }
            Err(e) => println!("stream_url ошибка: {e}"),
        }
    }
}

fn strip(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(k, _)| k != "track_authorization" && k != "description")
                .map(|(k, v)| (k, strip(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(strip).collect()),
        Value::String(s) if s.starts_with("http") && s.contains('?') => Value::String(s.split('?').next().unwrap().to_string()),
        other => other,
    }
}

fn strip_query_lines(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let mut l = line.to_string();
        while let Some(q) = l.find('?') {
            let end = l[q..].find('"').map(|e| q + e).unwrap_or(l.len());
            l.replace_range(q..end, "");
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

fn public_fixtures() {
    let client_id = fetch_client_id(&sc_agent()).unwrap_or_else(|e| die(&e));
    let api = Api::new(client_id.clone(), None);
    let redact = |v: Value| serde_json::to_string_pretty(&strip(v)).unwrap().replace(&client_id, "REDACTED");
    let save = |name: &str, text: String| std::fs::write(format!("tests/fixtures/{name}"), text).unwrap_or_else(|e| die(&e.to_string()));

    let search = api
        .get_raw(&sound::api::search_url("lofi", &client_id), false)
        .unwrap_or_else(|e| die(&e.to_string()));
    save("search.json", redact(search.clone()));
    let mut tracks: Vec<Value> = search["collection"].as_array().cloned().unwrap_or_default();
    tracks.sort_by_key(|t| {
        let parsed: Option<sound::model::Track> = serde_json::from_value(t.clone()).ok();
        parsed.map_or(1, |t| (classify(&t) != Playability::Full) as u8)
    });
    tracks.truncate(20);
    let likes = serde_json::json!({ "collection": tracks.iter().map(|t| serde_json::json!({ "track": t })).collect::<Vec<_>>(), "next_href": null });
    save("track_likes.json", redact(likes));
    save(
        "me.json",
        "{\"id\": 1}
"
        .into(),
    );

    let first: sound::model::Track = serde_json::from_value(tracks[0].clone()).unwrap_or_else(|e| die(&e.to_string()));
    if let Ok(v) = api.get_raw(
        &format!("{BASE}/stations/soundcloud:track-stations:{}/tracks?limit=50", first.id),
        false,
    ) {
        save("station.json", redact(v));
    }
    let tr = sound::model::pick_transcoding(&first).unwrap_or_else(|| die("первый трек не играется"));
    let mut url = tr.url.clone();
    if let Some(a) = &first.track_authorization {
        url = format!("{url}?track_authorization={a}");
    }
    let stream = api.get_raw(&url, false).unwrap_or_else(|e| die(&e.to_string()));
    save("stream.json", redact(stream.clone()));
    if let Some(u) = stream["url"].as_str()
        && let Ok(mut r) = api.agent().get(u).call()
        && let Ok(text) = r.body_mut().read_to_string()
    {
        save("playlist.m3u8", strip_query_lines(&text));
    }
    println!("фикстуры обновлены из публичного поиска (трек {})", first.id);
}

fn sc_agent() -> ureq::Agent {
    sound::api::new_agent()
}

fn ico(sizes: &[u32]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&n| {
            let mut png = Vec::new();
            image::ImageEncoder::write_image(
                image::codecs::png::PngEncoder::new(&mut png),
                &sound::icon::rgba(n),
                n,
                n,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap_or_else(|e| die(&e.to_string()));
            png
        })
        .collect();
    let mut out = Vec::new();
    out.extend([0u16, 1, sizes.len() as u16].iter().flat_map(|v| v.to_le_bytes()));
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&n, png) in sizes.iter().zip(&pngs) {
        let side = if n >= 256 { 0 } else { n as u8 };
        out.extend([side, side, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((png.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    pngs.iter().for_each(|png| out.extend(png));
    out
}

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1)
}
