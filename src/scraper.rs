#![allow(non_upper_case_globals)]

use super::anilili::provider::types::Response;
use super::{host, MediaStream, ProviderInfo, Query, Request, Server};

const BASE: &str = "https://anihosts.xyz";
const EDGE: &str = "https://edge.anihosts.xyz";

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
    let stop = ["episode", "ep", "season", "watch", "anime", "sub", "dub", "series", "all", "of"];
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

fn absolute(value: &str) -> String {
    if value.starts_with("http") {
        value.to_string()
    } else if value.starts_with('/') {
        format!("{BASE}{value}")
    } else {
        String::new()
    }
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

fn episode_of(url: &str) -> Option<u32> {
    let path = url.split('?').next()?.trim_end_matches('/');
    path.rsplit('/').next()?.parse().ok()
}

fn watch_url(html: &str, slug: &str, episode: f64) -> Option<String> {
    let target = episode as u32;
    hrefs(html)
        .into_iter()
        .filter(|href| href.contains("/watch/"))
        .map(|href| absolute(&href))
        .find(|href| href.contains(slug) && episode_of(href) == Some(target))
}

fn player_parts(html: &str) -> Option<(String, String)> {
    let marker = "/p/";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find(|char: char| !(char.is_ascii_digit() || char == '/'))?;
    let mut parts = rest[..end].split('/');
    let owner = parts.next()?.to_string();
    let episode = parts.next()?.to_string();
    (!owner.is_empty() && !episode.is_empty()).then_some((owner, episode))
}

fn edge_url(owner: &str, episode: &str, kind: &str) -> String {
    format!("{EDGE}/v/{owner}/{episode}/{kind}.m3u8")
}

pub fn info() -> ProviderInfo {
    ProviderInfo {
        name: "AniHost".into(),
        hosts: vec!["anihosts.xyz".into(), "edge.anihosts.xyz".into(), "cdn.anihosts.xyz".into()],
    }
}

pub fn servers_v2(query: &Query) -> Vec<crate::ServerV2> {
    let titles: Vec<String> = query.titles.iter().filter(|title| !normalize(title).is_empty()).take(3).cloned().collect();
    for title in &titles {
        let search = load(&format!("{BASE}/search?q={}", encode(title)), &format!("{BASE}/"));
        let Some(slug) = series_slug(&search, &titles) else { continue };
        let series = load(&format!("{BASE}/anime/{slug}"), &format!("{BASE}/"));
        let Some(watch) = watch_url(&series, &slug, query.episode) else { continue };
        let page = load(&watch, &format!("{BASE}/anime/{slug}"));
        let Some((owner, episode)) = player_parts(&page) else { continue };

        return tracks(&owner, &episode);
    }
    host::log("anihost: no matching episode or playable source");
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
    fn exposes_languages_as_track_metadata() {
        let tracks = tracks("sample", "1");
        assert_eq!(tracks[0].language.as_deref(), Some("ja"));
        assert!(!tracks[0].dub);
        assert_eq!(tracks[1].language.as_deref(), Some("en"));
        assert!(tracks[1].dub);
        assert!(tracks.iter().all(|t| t.headers.iter().all(|(name, _)| name != "X-Audio")));
    }

    #[test]
    fn player_parts_split_owner_and_episode() {
        assert_eq!(player_parts(r#"<iframe src="https://anihosts.xyz/p/20/1"></iframe>"#), Some(("20".into(), "1".into())));
        assert_eq!(player_parts("<div>none</div>"), None);
    }

    #[test]
    fn edge_url_matches_player_template() {
        assert_eq!(edge_url("20", "1", "sub"), "https://edge.anihosts.xyz/v/20/1/sub.m3u8");
        assert_eq!(edge_url("20", "1", "dub"), "https://edge.anihosts.xyz/v/20/1/dub.m3u8");
    }

    #[test]
    fn episode_of_ignores_season_query() {
        assert_eq!(episode_of("https://anihosts.xyz/watch/naruto-20/1?season=1"), Some(1));
    }

    #[test]
    fn series_slug_prefers_title_match() {
        let html = r#"<a href="/anime/tunshi-xingkong-4-56524">x</a><a href="/anime/naruto-20">y</a>"#;
        assert_eq!(series_slug(html, &["Naruto".to_string()]), Some("naruto-20".to_string()));
    }
}

fn tracks(owner: &str, episode: &str) -> Vec<crate::ServerV2> {
    let mut out = Vec::new();
    for (kind, flag, language) in [("sub", false, "ja"), ("dub", true, "en")] {
        let url = edge_url(owner, episode, kind);
        out.push(crate::ServerV2 {
            language: Some(language.into()),
            audio_kind: Some(if flag { "dub" } else { "original" }.into()),
            name: format!("AniHost [{}]", if kind == "sub" { "Sub" } else { "Dub" }),
            dub: flag,
            headers: vec![
                ("User-Agent".into(), useragent().into()),
                ("Referer".into(), format!("{BASE}/")),
                ("Origin".into(), BASE.into()),
            ],
            streams: vec![MediaStream { url, quality: None, format: "hls".into() }],
        });
    }
    out
}

pub fn servers(query: &Query) -> Vec<Server> {
    servers_v2(query).into_iter().map(|track| Server {
        name: track.name,
        dub: track.dub,
        headers: track.headers,
        streams: track.streams,
    }).collect()
}
