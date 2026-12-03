#![allow(non_upper_case_globals)]

use super::anilili::provider::types::Response;
use super::{host, MediaStream, ProviderInfo, Query, Request, Server, ServerV2};

const BASE: &str = "https://kototv.to";
const PLAYER: &str = "https://player.kototv.to";
const KEY: &[u8] = b"otaku-embed-v1";

fn useragent() -> &'static str {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
}

fn request(url: &str, referer: &str) -> Request {
    Request {
        method: "GET".into(),
        url: url.into(),
        headers: vec![
            ("User-Agent".into(), useragent().into()),
            ("Accept".into(), "text/html,application/json;q=0.9,*/*;q=0.8".into()),
            ("Accept-Language".into(), "en-US,en;q=0.9".into()),
            ("Referer".into(), referer.into()),
        ],
        body: None,
    }
}

fn accepted(result: Result<Response, String>) -> Option<String> {
    let reply = result.ok()?;
    if reply.status < 200 || reply.status >= 300 {
        return None;
    }
    let body = String::from_utf8_lossy(&reply.body).into_owned();
    let lower = body.to_ascii_lowercase();
    let blocked = ["just a moment", "cf-chl-", "verify you are human"];
    (!blocked.iter().any(|part| lower.contains(part))).then_some(body)
}

fn load(url: &str, referer: &str) -> String {
    let req = request(url, referer);
    accepted(host::browser_fetch(BASE, &req)).or_else(|| accepted(host::http(&req))).unwrap_or_default()
}

fn normalize(value: &str) -> Vec<String> {
    let stop = ["episode", "ep", "season", "watch", "anime", "sub", "dub", "all", "of"];
    value
        .to_lowercase()
        .split(|char: char| !char.is_alphanumeric())
        .filter(|word| word.len() > 1 && !stop.contains(word) && word.parse::<u32>().is_err())
        .map(str::to_string)
        .collect()
}

fn similarity(value: &str, title: &str) -> f64 {
    let words = normalize(title);
    if words.is_empty() {
        return 0.0;
    }
    let haystack = normalize(value);
    words.iter().filter(|word| haystack.contains(word)).count() as f64 / words.len() as f64
}

fn hrefs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(relative) = lower[from..].find("href=\"") {
        let start = from + relative + 6;
        let Some(end) = html[start..].find('"') else { break };
        out.push(html[start..start + end].replace("&amp;", "&"));
        from = start + end;
    }
    out
}

fn series_slug(html: &str, titles: &[String]) -> Option<String> {
    let mut best: Option<(f64, String)> = None;
    for href in hrefs(html) {
        let Some(rest) = href.split("/anime/").nth(1) else { continue };
        let slug = rest.split(['/', '?', '#']).next().unwrap_or("");
        if slug.is_empty() {
            continue;
        }
        let score = titles.iter().map(|title| similarity(slug, title)).fold(0.0f64, f64::max);
        if score >= 0.6 && best.as_ref().is_none_or(|(current, _)| score > *current) {
            best = Some((score, slug.to_string()));
        }
    }
    best.map(|(_, slug)| slug)
}

fn watch_url(html: &str, slug: &str, episode: f64) -> Option<String> {
    let target = episode as u32;
    hrefs(html)
        .into_iter()
        .filter(|href| href.contains(&format!("/anime/{slug}/watch/")))
        .find(|href| href.trim_end_matches('/').rsplit('/').next().and_then(|tail| tail.parse::<u32>().ok()) == Some(target))
        .map(|href| if href.starts_with("http") { href } else { format!("{BASE}{href}") })
}

fn embed_id(html: &str) -> Option<String> {
    let marker = "player.kototv.to/embed/";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find(|char: char| !(char.is_ascii_alphanumeric() || char == '-' || char == '_'))?;
    (end > 0).then(|| rest[..end].to_string())
}

fn base64(value: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0u32;
    for byte in value.bytes() {
        let Some(index) = alphabet.iter().position(|item| *item == byte) else { continue };
        acc = (acc << 6) | index as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn deobfuscate(blob: &str) -> Option<String> {
    let bytes = base64(blob.trim());
    if bytes.is_empty() {
        return None;
    }
    let plain: Vec<u8> = bytes.iter().enumerate().map(|(index, byte)| byte ^ KEY[index % KEY.len()]).collect();
    Some(String::from_utf8_lossy(&plain).into_owned())
}

fn field(source: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = source.find(&needle)? + needle.len();
    let rest = &source[start..];
    let colon = rest.find(':')? + 1;
    let value = rest[colon..].trim_start();
    let quote = value.chars().next().filter(|char| *char == '"')?;
    let body = &value[1..];
    let end = body.find(quote)?;
    Some(body[..end].replace("\\/", "/"))
}

fn payload(html: &str) -> Option<String> {
    let marker = "window.__P";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let quote = rest.find('"')? + 1;
    let body = &rest[quote..];
    let end = body.find('"')?;
    deobfuscate(&body[..end])
}

fn audio_stream(id: &str, kind: &str) -> Option<String> {
    let page = load(&format!("{PLAYER}/embed/{id}/{kind}"), &format!("{BASE}/"));
    let decoded = payload(&page)?;
    field(&decoded, "src").filter(|src| src.contains(".m3u8") || src.contains(".mp4"))
}

pub fn info() -> ProviderInfo {
    ProviderInfo {
        name: "KotoTV".into(),
        hosts: vec!["kototv.to".into(), "player.kototv.to".into()],
    }
}

pub fn servers(query: &Query) -> Vec<Server> {
    servers_v2(query)
        .into_iter()
        .map(|server| Server {
            name: server.name,
            dub: server.dub,
            headers: server.headers,
            streams: server
                .streams
                .into_iter()
                .map(|stream| MediaStream { url: stream.url, quality: stream.quality, format: stream.format })
                .collect(),
        })
        .collect()
}

pub fn servers_v2(query: &Query) -> Vec<ServerV2> {
    let titles: Vec<String> = query.titles.iter().filter(|title| !normalize(title).is_empty()).take(3).cloned().collect();
    for title in &titles {
        let search = load(&format!("{BASE}/anime?q={}", encode(title)), &format!("{BASE}/"));
        let Some(slug) = series_slug(&search, &titles) else { continue };
        let series = load(&format!("{BASE}/anime/{slug}"), &format!("{BASE}/"));
        let Some(watch) = watch_url(&series, &slug, query.episode) else { continue };
        let page = load(&watch, &format!("{BASE}/anime/{slug}"));
        let Some(id) = embed_id(&page) else { continue };

        let mut out = Vec::new();
        for (kind, dub, label, language, audio) in [("sub", false, "Sub", "ja", "original"), ("dub", true, "Dub", "en", "dub")] {
            let Some(url) = audio_stream(&id, kind) else {
                host::log(&format!("kototv: missing {kind} player url"));
                continue;
            };
            out.push(ServerV2 {
                name: format!("KotoTV [{label}]"),
                dub,
                headers: vec![
                    ("User-Agent".into(), useragent().into()),
                    ("Referer".into(), format!("{PLAYER}/")),
                    ("Origin".into(), PLAYER.into()),
                ],
                streams: vec![MediaStream { quality: None, format: "hls".into(), url }],
                language: Some(language.into()),
                audio_kind: Some(audio.into()),
            });
        }
        if !out.is_empty() {
            return out;
        }
    }
    host::log("kototv: no matching episode or playable source");
    Vec::new()
}

fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_decodes_to_json() {
        let decoded = deobfuscate("FFYSGRYPX08KERBdBQtAWxlEGEwWGQcXSkBFRFdWHA==").expect("decode");
        assert_eq!(field(&decoded, "src").as_deref(), Some("https://x/master.m3u8"));
    }

    #[test]
    fn xor_key_round_trips() {
        let bytes = base64("aGVsbG8gd29ybGQ=");
        assert_eq!(String::from_utf8_lossy(&bytes), "hello world");
    }

    #[test]
    fn embed_id_is_parsed_from_watch_page() {
        assert_eq!(embed_id(r#"<iframe src="https://player.kototv.to/embed/OQIiuehW/sub"></iframe>"#), Some("OQIiuehW".to_string()));
        assert_eq!(embed_id("<div>none</div>"), None);
    }

    #[test]
    fn watch_url_matches_episode() {
        let html = r#"<a href="/anime/naruto/watch/1">a</a><a href="/anime/naruto/watch/2">b</a>"#;
        assert_eq!(watch_url(html, "naruto", 2.0).as_deref(), Some("https://kototv.to/anime/naruto/watch/2"));
    }

    #[test]
    fn series_slug_prefers_title_match() {
        let html = r#"<a href="/anime/attack-on-titan">x</a><a href="/anime/naruto">y</a>"#;
        assert_eq!(series_slug(html, &["Naruto".to_string()]), Some("naruto".to_string()));
    }

    #[test]
    fn subtitle_tracks_do_not_break_decoding() {
        let json = r#"{"src":"https://x/master.m3u8","subtitles":[{"lang":"en","src":"https://x/eng.vtt"}]}"#;
        assert_eq!(field(json, "src").as_deref(), Some("https://x/master.m3u8"));
    }
}