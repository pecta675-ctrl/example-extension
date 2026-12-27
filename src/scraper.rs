#![allow(non_upper_case_globals)]

use super::anilili::provider::types::Response;
use super::{host, MediaStream, ProviderInfo, Query, Request, Server};

const base: &str = "https://watchanimeworld.one";
const player: &str = "https://player.abyssplayer.com/";
const zephyrix: &str = "https://play.zephyrix.org";

fn useragent() -> &'static str {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
}

fn decode(value: &str) -> String {
    value.replace("&amp;", "&").replace("&#038;", "&").replace("\\/", "/").replace("&quot;", "\"").replace("&#039;", "'")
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
    accepted(host::browser_fetch(base, &req)).or_else(|| accepted(host::http(&req))).unwrap_or_default()
}

fn post(url: &str, referer: &str, body: &str) -> String {
    let req = Request {
        method: "POST".into(),
        url: url.into(),
        headers: vec![
            ("User-Agent".into(), useragent().into()),
            ("Accept".into(), "application/json, text/plain, */*".into()),
            ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
            ("X-Requested-With".into(), "XMLHttpRequest".into()),
            ("Origin".into(), "https://play.zephyrix.org".into()),
            ("Referer".into(), referer.into()),
        ],
        body: Some(body.as_bytes().to_vec()),
    };
    accepted(host::http(&req)).unwrap_or_default()
}

fn normalize(value: &str) -> Vec<String> {
    let stop = ["episode", "ep", "season", "series", "sub", "subbed", "dub", "dubbed", "watch", "anime", "all", "of"];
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

fn anchors(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(relative) = lower[from..].find("href=\"") {
        let start = from + relative + 6;
        let Some(end) = html[start..].find('"') else { break };
        out.push(decode(&html[start..start + end]));
        from = start + end;
    }
    out
}

fn series_slug(html: &str, titles: &[String]) -> Option<String> {
    let mut best: Option<(f64, String)> = None;
    for href in anchors(html) {
        let Some(rest) = href.split("/series/").nth(1) else { continue };
        let slug = rest.trim_end_matches('/');
        if slug.is_empty() || slug.contains('/') {
            continue;
        }
        let score = titles.iter().map(|title| similarity(slug, title)).fold(0.0f64, f64::max);
        if score >= 0.6 && best.as_ref().is_none_or(|(current, _)| score > *current) {
            best = Some((score, slug.to_string()));
        }
    }
    best.map(|(_, slug)| slug)
}

fn episode_of(url: &str) -> Option<u32> {
    let tail = url.trim_end_matches('/');
    let last = tail.rsplit('-').next()?;
    let (_, episode) = last.split_once('x')?;
    episode.parse().ok()
}

fn episode_url(html: &str, episode: f64) -> Option<String> {
    let target = episode as u32;
    anchors(html)
        .into_iter()
        .find(|href| href.contains("/episode/") && episode_of(href) == Some(target))
}

fn dub_config(html: &str) -> Option<(String, Vec<(String, String, String)>)> {
    let marker = ["var CONFIG", "const CONFIG", "let CONFIG", "window.CONFIG"]
        .iter().filter_map(|key| html.find(key)).min()?;
    let start = html[marker..].find('{')? + marker;
    let tail = html[start..].split("</script>").next()?;
    let end = start + tail.rfind('}')? + 1;
    let config = &html[start..end];
    let prefix = field(config, "prefix").unwrap_or_else(|| player.to_string()).replace("\\/", "/");
    let ready = flat_object(config, "ready");
    let langs = lang_names(config);
    let mut out = Vec::new();
    for (code, id) in ready {
        let name = langs.iter().find(|(key, _)| *key == code).map(|(_, name)| name.clone()).unwrap_or_else(|| code.clone());
        out.push((code, name, id));
    }
    (!out.is_empty()).then_some((prefix, out))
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
    Some(body[..end].to_string())
}

fn flat_object(source: &str, key: &str) -> Vec<(String, String)> {
    let needle = format!("\"{key}\"");
    let Some(start) = source.find(&needle) else { return Vec::new() };
    let rest = &source[start + needle.len()..];
    let Some(open) = rest.find('{') else { return Vec::new() };
    let Some(close) = rest[open..].find('}') else { return Vec::new() };
    let body = &rest[open + 1..open + close];
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((name, value, next)) = pair(body, from) {
        out.push((name, value));
        from = next;
    }
    out
}

fn pair(body: &str, from: usize) -> Option<(String, String, usize)> {
    let quote = body[from..].find('"')? + from;
    let key_end = body[quote + 1..].find('"')? + quote + 1;
    let name = body[quote + 1..key_end].to_string();
    let colon = body[key_end..].find(':')? + key_end;
    let value = body[colon + 1..].trim_start();
    let value_start = body.len() - value.len();
    let inner = value.strip_prefix('"')?;
    let end = inner.find('"')?;
    Some((name, inner[..end].to_string(), value_start + end + 2))
}

fn lang_names(source: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(quote) = source[from..].find("\":{\"name\":\"") {
        let start = from + quote;
        let Some(key_start) = source[..start].rfind('"') else { break };
        let code = source[key_start + 1..start].to_string();
        let after = start + "\":{\"name\":\"".len();
        let Some(end) = source[after..].find('"') else { break };
        out.push((code, source[after..after + end].to_string()));
        from = after + end;
    }
    out
}

fn zephyrix_stream(html: &str) -> Option<String> {
    let marker = "play.zephyrix.org/video/";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find(|char: char| !(char.is_ascii_alphanumeric() || char == '-' || char == '_'))?;
    let id = &rest[..end];
    if id.is_empty() {
        return None;
    }
    let referer = format!("{zephyrix}/video/{id}");
    let body = format!("hash={}&r={}", id, referer.replace(':', "%3A").replace('/', "%2F"));
    let reply = post(&format!("{zephyrix}/player/index.php?data={id}&do=getVideo"), &referer, &body);
    let link = field(&reply, "securedLink").or_else(|| field(&reply, "videoSource"))?;
    Some(decode(&link))
}

fn format_of(url: &str) -> &'static str {
    if url.contains(".m3u8") { "hls" } else if url.contains(".mp4") { "mp4" } else { "embed" }
}

fn server(name: String, dub: bool, streams: Vec<MediaStream>, referer: &str) -> crate::ServerV2 {
    crate::ServerV2 {
        language: None,
        audio_kind: Some(if dub { "dub" } else { "original" }.into()),
        name,
        dub,
        headers: vec![
            ("User-Agent".into(), useragent().into()),
            ("Referer".into(), referer.into()),
        ],
        streams,
    }
}

pub fn info() -> ProviderInfo {
    ProviderInfo {
        name: "WatchAnimeWorld".into(),
        hosts: vec![
            "watchanimeworld.one".into(),
            "player.abyssplayer.com".into(),
            "play.zephyrix.org".into(),
        ],
    }
}

fn tracks(prefix: &str, entries: Vec<(String, String, String)>, page: &str) -> Vec<crate::ServerV2> {
    let mut out = Vec::new();
    for (code, name, id) in entries {
        if id.trim().is_empty() || !prefix.starts_with("https://") { continue; }
        let language = match code.trim().to_ascii_lowercase().as_str() {
            "hin" | "hi" => Some("hi"),
            "tam" | "ta" => Some("ta"),
            "tel" | "te" => Some("te"),
            "ben" | "bn" => Some("bn"),
            "mal" | "ml" => Some("ml"),
            "eng" | "en" => Some("en"),
            "jpn" | "ja" => Some("ja"),
            _ => None,
        };
        let url = format!("{prefix}{}", id.trim());
        let dub = !matches!(language, Some("en" | "ja"));
        let stream = MediaStream { format: format_of(&url).into(), url, quality: None };
        let mut track = server(format!("WatchAnimeWorld [{name}]"), dub, vec![stream], page);
        track.language = language.map(str::to_owned);
        out.push(track);
    }
    out.sort_by(|a, b| (a.dub, &a.language).cmp(&(b.dub, &b.language)));
    out
}

pub fn servers_v2(query: &Query) -> Vec<crate::ServerV2> {
    let titles: Vec<String> = query.titles.iter().filter(|title| !normalize(title).is_empty()).take(3).cloned().collect();
    for title in &titles {
        let html = load(&format!("{base}/?s={}", encode(title)), &format!("{base}/"));
        let Some(slug) = series_slug(&html, &titles) else { continue };
        let series = load(&format!("{base}/series/{slug}/"), &format!("{base}/"));
        let Some(page) = episode_url(&series, query.episode) else { continue };
        let episode = load(&page, &format!("{base}/series/{slug}/"));
        let mut out = Vec::new();

        if let Some(id) = dub_player_id(&episode) {
            let dubs = load(&format!("{base}/dub-player/t/{id}/"), &page);
            if let Some((prefix, entries)) = dub_config(&dubs) {
                out = tracks(&prefix, entries, &page);
            }
        }

        if out.is_empty() {
            if let Some(stream) = zephyrix_stream(&episode) {
                out.push(server(
                    "WatchAnimeWorld".into(),
                    query.dub,
                    vec![MediaStream { format: format_of(&stream).into(), url: stream, quality: None }],
                    &page,
                ));
            }
        }

        if out.is_empty() {
            for (index, url) in iframe_sources(&episode).into_iter().enumerate() {
                let label = if index == 0 { "WatchAnimeWorld".to_string() } else { format!("WatchAnimeWorld [{}]", index + 1) };
                out.push(server(label, query.dub, vec![MediaStream { format: format_of(&url).into(), url, quality: None }], &page));
            }
        }

        if !out.is_empty() {
            return out;
        }
    }
    host::log("watchanimeworld: no matching episode or playable source");
    Vec::new()
}

fn iframe_sources(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(relative) = lower[from..].find("<iframe") {
        let start = from + relative;
        let Some(end) = lower[start..].find('>') else { break };
        let tag = &html[start..start + end];
        if let Some(value) = attr(tag, "src").or_else(|| attr(tag, "data-src")) {
            let url = decode(&value);
            let blocked = url.contains("play.zephyrflick.top")
                || url.contains("a-ads.com")
                || url.contains("doubleclick")
                || url.contains("googletagmanager")
                || url.contains("/ads/")
                || url.contains("ads.");
            if url.starts_with("http") && !blocked {
                out.push(url);
            }
        }
        from = start + end;
    }
    out.dedup();
    out.truncate(6);
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let start = lower.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let quote = rest.chars().next().filter(|char| *char == '"' || *char == '\'')?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

fn dub_player_id(html: &str) -> Option<String> {
    let marker = "/dub-player/t/";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find(|char: char| !char.is_ascii_digit())?;
    (end > 0).then(|| rest[..end].to_string())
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
    fn episode_number_is_parsed_from_season_marker() {
        assert_eq!(episode_of("https://watchanimeworld.one/episode/naruto-5x220/"), Some(220));
        assert_eq!(episode_of("https://watchanimeworld.one/episode/naruto-1x2/"), Some(2));
    }

    #[test]
    fn dub_config_lists_every_audio_track() {
        let html = r#"<script>var CONFIG = {"prefix":"https://player.abyssplayer.com/","ready":{"hin":"AAA","tam":"BBB","eng":"CCC"},"lang":{"hin":{"name":"Hindi","short":"HI"},"tam":{"name":"Tamil","short":"TA"},"eng":{"name":"English","short":"EN"}}};</script>"#;
        let (prefix, entries) = dub_config(html).expect("config");
        assert_eq!(prefix, "https://player.abyssplayer.com/");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].1, "Hindi");
        assert_eq!(entries[1].1, "Tamil");
    }

    #[test]
    fn spaced_config_preserves_the_actual_track_language_and_skips_empty_urls() {
        let html = r#"<script>const CONFIG = {"prefix":"https:\/\/player.abyssplayer.com\/","ready":{"tam": "a", "eng": "b", "hin": "c", "tel": "", "jpn": "d"}}</script>"#;
        let (prefix, entries) = dub_config(html).unwrap();
        let tracks = tracks(&prefix, entries, base);
        assert_eq!(tracks.iter().map(|t| t.language.as_deref()).collect::<Vec<_>>(),
                   vec![Some("en"), Some("ja"), Some("hi"), Some("ta")]);
        assert_eq!(tracks[2].streams[0].url, "https://player.abyssplayer.com/c");
        assert!(!tracks[1].dub);
        assert!(tracks[2].dub);
    }

    #[test]
    fn series_slug_prefers_title_match() {
        let html = r#"<a href="https://watchanimeworld.one/series/one-piece/">x</a><a href="https://watchanimeworld.one/series/naruto-shippuden/">y</a>"#;
        assert_eq!(series_slug(html, &["Naruto Shippuden".to_string()]), Some("naruto-shippuden".to_string()));
    }

    #[test]
    fn dub_player_id_is_digits_only() {
        assert_eq!(dub_player_id(r#"<iframe src="/dub-player/t/8543/"></iframe>"#), Some("8543".to_string()));
        assert_eq!(dub_player_id("<div>none</div>"), None);
    }

    #[test]
    fn secured_link_is_extracted() {
        assert_eq!(field(r#"{"securedLink":"https://x/master.m3u8?sig=1"}"#, "securedLink").as_deref(), Some("https://x/master.m3u8?sig=1"));
    }

    #[test]
    fn iframe_fallback_skips_ads_and_blocked_hosts() {
        let html = r#"<iframe src="https://ads.example/x"></iframe><iframe src="https://play.zephyrflick.top/v/1"></iframe><iframe data-src="https://player.ok.example/embed/1"></iframe>"#;
        assert_eq!(iframe_sources(html).len(), 1);
        assert!(iframe_sources(html)[0].contains("player.ok.example"));
    }
}

pub fn servers(query: &Query) -> Vec<Server> {
    servers_v2(query).into_iter().map(|track| Server {
        name: track.name,
        dub: track.dub,
        headers: track.headers,
        streams: track.streams,
    }).collect()
}
