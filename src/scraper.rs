#![allow(non_upper_case_globals)]

use super::anilili::provider::types::Response;
use super::{host, MediaStream, ProviderInfo, Query, Request, Server};

const BASE: &str = "https://aniwatch.co.at";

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
    let stop = ["episode", "ep", "season", "subbed", "dubbed", "english", "watch", "anime", "all", "of"];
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

fn episode_of(url: &str) -> Option<u32> {
    let lower = url.to_ascii_lowercase();
    let marker = "-episode-";
    let start = lower.find(marker)? + marker.len();
    let rest = &lower[start..];
    let end = rest.find(|char: char| !char.is_ascii_digit()).unwrap_or(rest.len());
    (end > 0).then(|| rest[..end].parse().ok()).flatten()
}

fn episode_page(html: &str, titles: &[String], episode: f64, dub: bool) -> Option<String> {
    if !episode.is_finite() || episode.fract() != 0.0 || episode <= 0.0 { return None; }
    let target = episode as u32;
    let mut best: Option<(f64, String)> = None;
    for href in hrefs(html) {
        if !href.contains("-episode-") || episode_of(&href) != Some(target) {
            continue;
        }
        let path = href.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
        if (dub && path.contains("-subbed")) || (!dub && path.contains("-dubbed")) { continue; }
        let score = titles.iter().map(|title| similarity(&href, title)).fold(0.0f64, f64::max);
        if score >= 0.5 && best.as_ref().is_none_or(|(current, _)| score > *current) {
            best = Some((score, href));
        }
    }
    best.map(|(_, href)| if href.starts_with("http") { href } else { format!("{BASE}{href}") })
}

fn base64(value: &str) -> Option<Vec<u8>> {
    if value.len() > 16384 { return None; }
    let raw = value.trim_end_matches('=');
    if value.len() - raw.len() > 2 || (value != raw && value.len() % 4 != 0) { return None; }
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0u32;
    for byte in raw.bytes() {
        let byte = match byte { b'-' => b'+', b'_' => b'/', _ => byte };
        let index = alphabet.iter().position(|item| *item == byte)?;
        acc = (acc << 6) | index as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    if bits == 6 || acc & ((1 << bits) - 1) != 0 { return None; }
    Some(out)
}

fn decode_hash(value: &str) -> Option<String> {
    let decoded = String::from_utf8(base64(value)?).ok()?;
    if decoded.chars().any(char::is_whitespace) || decoded.chars().any(char::is_control) { return None; }
    (decoded.starts_with("http://") || decoded.starts_with("https://")).then_some(decoded)
}

fn server_hash(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    for (pos, _) in lower.match_indices("data-hash") {
        let Some(value) = html[pos + 9..].trim_start().strip_prefix('=') else { continue };
        let value = value.trim_start();
        let Some(quote @ ('\'' | '"')) = value.chars().next() else { continue };
        if let Some((raw, _)) = value[1..].split_once(quote) {
            if let Some(url) = decode_hash(raw.trim()) { return Some(url); }
        }
    }
    None
}

fn media(html: &str) -> Option<String> {
    for marker in [".m3u8", ".mp4"] {
        for (position, _) in html.match_indices(marker) {
            let start = html[..position].rfind(['"', '\'', ' ']).map(|index| index + 1).unwrap_or(0);
            let mut end = position + marker.len();
            let bytes = html.as_bytes();
            while end < bytes.len() && !matches!(bytes[end], b'"' | b'\'' | b'<' | b'>' | b' ' | b'\n' | b'\r') {
                end += 1;
            }
            let url = html[start..end].replace("\\/", "/").replace("\\u0026", "&").replace("&amp;", "&");
            if url.starts_with("https://") || url.starts_with("http://") {
                return Some(url);
            }
        }
    }
    None
}

pub fn info() -> ProviderInfo {
    ProviderInfo {
        name: "AniWatch".into(),
        hosts: vec!["aniwatch.co.at".into(), "my.1anime.site".into()],
    }
}

pub fn servers(query: &Query) -> Vec<Server> {
    let titles: Vec<String> = query.titles.iter().filter(|title| !normalize(title).is_empty()).take(3).cloned().collect();
    for title in &titles {
        let search = load(&format!("{BASE}/?s={}", encode(title)), &format!("{BASE}/"));
        let Some(page) = episode_page(&search, &titles, query.episode, query.dub) else { continue };
        let episode = load(&page, &format!("{BASE}/"));
        let Some(player) = server_hash(&episode) else { continue };

        let resolved = load(&player, &page);
        let stream = media(&resolved).map(|url| MediaStream {
            format: if url.contains(".m3u8") { "hls".into() } else { "mp4".into() },
            url,
            quality: None,
        });
        let Some(streams) = stream else { continue };

        return vec![Server {
            name: "AniWatch".into(),
            dub: query.dub,
            headers: vec![
                ("User-Agent".into(), useragent().into()),
                ("Referer".into(), format!("{BASE}/")),
                ("Origin".into(), BASE.into()),
            ],
            streams: vec![streams],
        }];
    }
    host::log("aniwatch: no matching episode or playable source");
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
    fn hash_decodes_to_player_url() {
        let hash = "aHR0cHM6Ly9teS4xYW5pbWUuc2l0ZS9pbmRleC5waHA/YWN0aW9uPXBsYXk=";
        assert_eq!(decode_hash(hash).as_deref(), Some("https://my.1anime.site/index.php?action=play"));
        assert_eq!(decode_hash("not-base64!!"), None);
    }

    #[test]
    fn skips_invalid_hash_and_accepts_url_safe_unpadded_values() {
        let html = r#"<li data-hash="!bad"></li><li data-hash = 'aHR0cHM6Ly9teS4xYW5pbWUuc2l0ZS9pbmRleC5waHA_YWN0aW9uPXBsYXk'></li>"#;
        assert_eq!(server_hash(html).as_deref(), Some("https://my.1anime.site/index.php?action=play"));
        assert_eq!(decode_hash("aHR0cHM6Ly9leGFtcGxlLm9yZy9w!"), None);
    }

    #[test]
    fn preserves_signed_parameters_and_does_not_relabel_sub_as_dub() {
        let html = r#"<a href="/naruto-episode-5-english-subbed/">x</a>"#;
        assert_eq!(episode_page(html, &["Naruto".to_string()], 5.0, true), None);
        assert_eq!(media(r#"".m3u8" "https:\/\/media.example\/a.m3u8?a=1\u0026b=2""#).as_deref(),
                   Some("https://media.example/a.m3u8?a=1&b=2"));
    }

    #[test]
    fn server_hash_is_extracted_from_episode_page() {
        let html = r#"<li data-hash="aHR0cHM6Ly9leGFtcGxlLm9yZy9w" data-server-name="x"></li>"#;
        assert_eq!(server_hash(html).as_deref(), Some("https://example.org/p"));
    }

    #[test]
    fn episode_number_is_parsed() {
        assert_eq!(episode_of("https://aniwatch.co.at/one-punch-man-3-episode-5-english-subbed/"), Some(5));
        assert_eq!(episode_of("https://aniwatch.co.at/series/foo/"), None);
    }

    #[test]
    fn media_url_is_extracted() {
        assert_eq!(media(r#"<source src="https://cdn.example/a.mp4" type="video/mp4">"#).as_deref(), Some("https://cdn.example/a.mp4"));
    }

    #[test]
    fn episode_page_requires_title_match() {
        let html = r#"<a href="/other-show-episode-5-english-subbed/">x</a>"#;
        assert_eq!(episode_page(html, &["One Punch Man".to_string()], 5.0, false), None);
    }
}
pub fn servers_v2(query: &Query) -> Vec<crate::ServerV2> {
    servers(query)
        .into_iter()
        .map(|server| crate::ServerV2 {
            name: server.name,
            dub: server.dub,
            headers: server.headers,
            streams: server.streams,
            language: None,
            audio_kind: Some(if server.dub { "dub" } else { "original" }.to_string()),
        })
        .collect()
}
