#![allow(non_upper_case_globals)]

use super::anilili::provider::types::Response;
use super::{host, MediaStream, ProviderInfo, Query, Request, Server, ServerV2};

const BASE: &str = "https://anime.uniquestream.net";
const API: &str = "https://anime.uniquestream.net/api/v1";

fn useragent() -> &'static str {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
}

fn request(url: &str, referer: &str) -> Request {
    Request {
        method: "GET".into(),
        url: url.into(),
        headers: vec![
            ("User-Agent".into(), useragent().into()),
            ("Accept".into(), "application/json, text/plain, */*".into()),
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
    Some(String::from_utf8_lossy(&reply.body).into_owned())
}

fn get(url: &str, referer: &str) -> String {
    let req = request(url, referer);
    accepted(host::browser_fetch(BASE, &req)).or_else(|| accepted(host::http(&req))).unwrap_or_default()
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
    let text = body[..end].replace("\\/", "/");
    (text != "null" && !text.is_empty()).then_some(text)
}

fn normalize(value: &str) -> Vec<String> {
    let stop = ["the", "season", "episode", "ep", "sub", "dub", "dubbed", "anime", "all", "of"];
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

fn objects(source: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let Some(start) = source.find(&needle) else { return Vec::new() };
    let rest = &source[start..];
    let Some(open) = rest.find('[') else { return Vec::new() };
    let Some(close) = rest[open..].rfind(']') else { return Vec::new() };
    let body = &rest[open + 1..open + close];
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for char in body.chars() {
        match char {
            '{' => {
                depth += 1;
                if depth == 1 {
                    current.clear();
                }
                current.push(char);
            }
            '}' => {
                depth -= 1;
                current.push(char);
                if depth == 0 {
                    out.push(current.clone());
                }
            }
            _ => {
                if depth > 0 {
                    current.push(char);
                }
            }
        }
    }
    out
}

fn pick_series(json: &str, titles: &[String]) -> Option<String> {
    let mut best: Option<(f64, String)> = None;
    for entry in objects(json, "series") {
        let Some(id) = field(&entry, "content_id") else { continue };
        let title = field(&entry, "title").unwrap_or_default();
        let score = titles.iter().map(|want| similarity(&title, want)).fold(0.0f64, f64::max);
        if score >= 0.6 && best.as_ref().is_none_or(|(current, _)| score > *current) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

fn episode_id(series: &str, episode: f64) -> Option<String> {
    for season in objects(series, "seasons") {
        let Some(season_id) = field(&season, "content_id") else { continue };
        let list = get(&format!("{API}/season/{season_id}/episodes"), &format!("{BASE}/"));
        for entry in objects(&list, "content_id") {
            if field(&entry, "episode_number").and_then(|value| value.parse::<f64>().ok()) == Some(episode) {
                if let Some(id) = field(&entry, "content_id") {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn locale_for(media: &str, dub: bool) -> String {
    if dub && media.contains("\"en-US\"") {
        return "en-US".to_string();
    }
    if media.contains("\"ja-JP\"") {
        return "ja-JP".to_string();
    }
    field(media, "locale").unwrap_or_else(|| "ja-JP".to_string())
}

pub fn info() -> ProviderInfo {
    ProviderInfo {
        name: "UniqueStream".into(),
        hosts: vec![
            "anime.uniquestream.net".into(),
            "get3.mediacache.cc".into(),
            "get4.mediacache.cc".into(),
            "media.uniquestream.net".into(),
        ],
    }
}

pub fn servers(query: &Query) -> Vec<Server> {
    resolve(query).into_iter().map(|server| Server {
        name: server.name,
        dub: server.dub,
        headers: server.headers,
        streams: server.streams,
    }).collect()
}

pub fn servers_v2(query: &Query) -> Vec<ServerV2> {
    resolve(query)
}

fn resolve(query: &Query) -> Vec<ServerV2> {
    let titles: Vec<String> = query.titles.iter().filter(|title| !normalize(title).is_empty()).take(3).cloned().collect();
    for title in &titles {
        let search = get(&format!("{API}/search?query={}", encode(title)), &format!("{BASE}/"));
        let Some(series_id) = pick_series(&search, &titles) else { continue };
        let series = get(&format!("{API}/series/{series_id}"), &format!("{BASE}/"));
        let Some(episode) = episode_id(&series, query.episode) else { continue };

        let probe = get(&format!("{API}/episode/{episode}/media/dash/ja-JP"), &format!("{BASE}/watch/{episode}/"));
        let locale = locale_for(&probe, query.dub);
        let media = if locale == "ja-JP" {
            probe
        } else {
            get(&format!("{API}/episode/{episode}/media/dash/{locale}"), &format!("{BASE}/watch/{episode}/"))
        };
        let Some(url) = field(&media, "playlist") else {
            host::log("uniquestream: media payload has no playlist");
            continue;
        };
        if !url.contains(".m3u8") {
            host::log("uniquestream: playlist is not hls");
            continue;
        }

        return vec![ServerV2 {
            name: "UniqueStream".into(),
            dub: query.dub,
            headers: vec![
                ("User-Agent".into(), useragent().into()),
                ("Referer".into(), format!("{BASE}/")),
                ("Origin".into(), BASE.into()),
                ("Accept".into(), "application/vnd.apple.mpegurl,*/*".into()),
            ],
            streams: vec![MediaStream { url, quality: None, format: "hls".into() }],
            language: Some(if query.dub { "en".into() } else { "ja".into() }),
            audio_kind: Some(if query.dub { "dub".into() } else { "original".into() }),
        }];
    }
    host::log("uniquestream: no matching episode or playable source");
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
    fn series_id_is_picked_by_title() {
        let json = r#"{"series":[{"content_id":"AAA","title":"Naruto"},{"content_id":"BBB","title":"Honey Lemon Soda"}],"movies":[]}"#;
        assert_eq!(pick_series(json, &["Honey Lemon Soda".to_string()]), Some("BBB".to_string()));
    }

    #[test]
    fn playlist_is_extracted_from_media_payload() {
        let json = r#"{"content_id":"hGOX9ETE","hls":{"locale":"ja-JP","playlist":"https://get3.mediacache.cc/episode/a/b/c/master.m3u8?sign=x&expires=1"}}"#;
        assert_eq!(field(json, "playlist").as_deref(), Some("https://get3.mediacache.cc/episode/a/b/c/master.m3u8?sign=x&expires=1"));
    }

    #[test]
    fn objects_handles_nested_json() {
        let json = r#"{"seasons":[{"content_id":"s1","nested":{"a":1}},{"content_id":"s2"}]}"#;
        let list = objects(json, "seasons");
        assert_eq!(list.len(), 2);
        assert_eq!(field(&list[1], "content_id").as_deref(), Some("s2"));
    }

    #[test]
    fn null_fields_are_not_returned() {
        assert_eq!(field(r#"{"playlist":null}"#, "playlist"), None);
        assert_eq!(field(r#"{"playlist":""}"#, "playlist"), None);
    }

    #[test]
    fn dub_prefers_english_locale_only_when_present() {
        assert_eq!(locale_for(r#"{"locale":"ja-JP"}"#, true), "ja-JP");
        assert_eq!(locale_for(r#"{"locales":["en-US","ja-JP"]}"#, true), "en-US");
    }
}