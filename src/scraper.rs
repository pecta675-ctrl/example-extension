use super::{host, MediaStream, ProviderInfo, Query, Request, Server};

static NULL: Json = Json::Null;

#[derive(Default, Clone)]
enum Json {
    #[default]
    Null,
    Bool(bool),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        if let Json::Obj(items) = self {
            if let Some((_, value)) = items.iter().find(|(name, _)| name == key) {
                return value;
            }
        }
        &NULL
    }

    fn text(&self) -> &str {
        if let Json::Str(value) = self { value } else { "" }
    }

    fn list(&self) -> Vec<&str> {
        if let Json::Arr(items) = self { items.iter().map(Json::text).collect() } else { Vec::new() }
    }

    fn flag(&self) -> bool {
        matches!(self, Json::Bool(true))
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn value(text: &'a str) -> Json {
        let mut parser = Parser { bytes: text.as_bytes(), pos: 0 };
        parser.read()
    }

    fn read(&mut self) -> Json {
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Json::Str(self.string()),
            Some(b't') => { self.pos += 4; Json::Bool(true) }
            Some(b'f') => { self.pos += 5; Json::Bool(false) }
            Some(b'n') => { self.pos += 4; Json::Null }
            Some(_) => self.number(),
            None => Json::Null,
        }
    }

    fn peek(&mut self) -> Option<u8> {
        while self.bytes.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos += 1;
        }
        self.bytes.get(self.pos).copied()
    }

    fn object(&mut self) -> Json {
        self.pos += 1;
        let mut items = Vec::new();
        while let Some(byte) = self.peek() {
            if byte == b'}' {
                self.pos += 1;
                break;
            }
            if byte == b',' {
                self.pos += 1;
                continue;
            }
            let key = self.string();
            while self.peek().is_some_and(|byte| byte != b':') {
                self.pos += 1;
            }
            self.pos += 1;
            let value = self.read();
            items.push((key, value));
        }
        Json::Obj(items)
    }

    fn array(&mut self) -> Json {
        self.pos += 1;
        let mut items = Vec::new();
        while let Some(byte) = self.peek() {
            if byte == b']' {
                self.pos += 1;
                break;
            }
            if byte == b',' {
                self.pos += 1;
                continue;
            }
            items.push(self.read());
        }
        Json::Arr(items)
    }

    fn number(&mut self) -> Json {
        while self.bytes.get(self.pos).is_some_and(|byte| matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
            self.pos += 1;
        }
        Json::Null
    }

    fn string(&mut self) -> String {
        if self.peek() != Some(b'"') {
            return String::new();
        }
        self.pos += 1;
        let start = self.pos;
        while let Some(byte) = self.bytes.get(self.pos).copied() {
            if byte == b'"' {
                break;
            }
            self.pos += if byte == b'\\' { 2 } else { 1 };
        }
        let end = self.pos.min(self.bytes.len());
        let raw = String::from_utf8_lossy(&self.bytes[start..end]).into_owned();
        self.pos = (self.pos + 1).min(self.bytes.len());
        unescape(&raw)
    }
}

fn unescape(text: &str) -> String {
    if !text.contains('\\') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            out.push(char);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap_or(0)).unwrap_or('\u{fffd}'));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn config() -> Json {
    Parser::value(include_str!("../scraper/src/provider.json"))
}

fn useragent() -> &'static str {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
}

fn decode(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&apos;", "'")
        .replace("\\/", "/")
        .replace("\\u0026", "&")
        .replace("\\u002f", "/")
}

fn origin(url: &str) -> String {
    for scheme in ["https://", "http://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            if !host.is_empty() && !host.contains('@') {
                return format!("{scheme}{host}");
            }
        }
    }
    String::new()
}

fn absolute(value: &str, base: &str) -> String {
    let value = decode(value);
    if value.starts_with("https://") || value.starts_with("http://") {
        value
    } else if let Some(rest) = value.strip_prefix("//") {
        format!("https://{rest}")
    } else if value.starts_with('/') {
        format!("{}{value}", origin(base))
    } else {
        String::new()
    }
}

fn safe(value: &str, base: &str) -> String {
    let url = absolute(value, base);
    let blocked = ["googletagmanager", "magsrv", "doubleclick", "/ads/", "/candyai/", "/preview.", "/trailer."];
    if url.is_empty() || blocked.iter().any(|part| url.contains(part)) || url.contains(['<', '>', '"', '\r', '\n']) {
        String::new()
    } else {
        url
    }
}

fn escaped(value: &str) -> String {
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

fn request(url: &str, referer: &str) -> Request {
    Request {
        method: "GET".into(),
        url: url.into(),
        headers: vec![
            ("User-Agent".into(), useragent().into()),
            ("Accept".into(), "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8".into()),
            ("Accept-Language".into(), "en-US,en;q=0.9".into()),
            ("Sec-CH-UA".into(), "\"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"".into()),
            ("Sec-CH-UA-Mobile".into(), "?0".into()),
            ("Sec-CH-UA-Platform".into(), "\"Windows\"".into()),
            ("Referer".into(), referer.into()),
        ],
        body: None,
    }
}

fn accepted(reply: Result<super::anilili::provider::types::Response, String>) -> Option<String> {
    let reply = reply.ok()?;
    if reply.status < 200 || reply.status >= 300 {
        return None;
    }
    let html = String::from_utf8_lossy(&reply.body).into_owned();
    let lower = html.to_ascii_lowercase();
    let blocked = ["just a moment", "cf-chl-", "verify you are human", "checking your browser"];
    (!blocked.iter().any(|part| lower.contains(part))).then_some(html)
}

fn load(url: &str, referer: &str, budget: &mut u32) -> String {
    if *budget == 0 {
        return String::new();
    }
    *budget -= 1;
    let req = request(url, referer);
    accepted(host::browser_fetch(&origin(url), &req)).or_else(|| accepted(host::http(&req))).unwrap_or_default()
}

fn number_at(text: &str) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(u8::is_ascii_digit)?;
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
        end += 1;
    }
    text[start..end].trim_end_matches('.').parse().ok().map(|value| (value, end))
}

fn after_marker(lower: &str, marker: &str) -> Option<f64> {
    let mut from = 0;
    while let Some(relative) = lower[from..].find(marker) {
        let index = from + relative;
        let attached = lower[..index].chars().next_back().is_some_and(char::is_alphabetic);
        let rest = &lower[index + marker.len()..];
        let trimmed = rest.trim_start_matches([' ', '-', '_', '/', ':']);
        let separated = trimmed.len() != rest.len();
        let numeric = rest.starts_with(|char: char| char.is_ascii_digit());
        if !attached && (separated || numeric) {
            if let Some((value, _)) = number_at(trimmed) {
                return Some(value);
            }
        }
        from = index + marker.len();
    }
    None
}

fn marked_episode(lower: &str) -> Option<f64> {
    let words: Vec<&str> = lower.split(|char: char| !char.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    for (index, word) in words.iter().enumerate() {
        let numeric = word.parse::<f64>().is_ok() && word.chars().all(|char| char.is_ascii_digit() || char == '.');
        if numeric && words.get(index + 1).is_some_and(|next| ["subbed", "dubbed", "uncensored"].contains(next)) {
            return word.parse().ok();
        }
    }
    None
}

fn trailing_episode(lower: &str) -> Option<f64> {
    let head = lower.split(['?', '#']).next().unwrap_or(lower).trim_end_matches('/');
    let start = head.rfind(|char: char| !(char.is_ascii_digit() || char == '.')).map(|index| index + 1).unwrap_or(0);
    head[start..].parse().ok()
}

fn episode(value: &str) -> Option<f64> {
    let lower = value.to_lowercase();
    after_marker(&lower, "episode")
        .or_else(|| after_marker(&lower, "capitulo"))
        .or_else(|| after_marker(&lower, "ep"))
        .or_else(|| marked_episode(&lower))
        .or_else(|| trailing_episode(&lower))
}

fn normalized(value: &str) -> Vec<String> {
    let stop = ["episode", "ep", "subbed", "dubbed", "uncensored", "hentai", "watch", "all", "of"];
    value
        .to_lowercase()
        .split(|char: char| !char.is_alphanumeric())
        .filter(|word| word.len() > 1 && !stop.contains(word) && word.parse::<u32>().is_err())
        .map(str::to_string)
        .collect()
}

fn similarity(value: &str, title: &str) -> f64 {
    let words = normalized(title);
    if words.is_empty() {
        return 0.0;
    }
    let haystack = normalized(value);
    words.iter().filter(|word| haystack.contains(word)).count() as f64 / words.len() as f64
}

fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(relative) = lower[from..].find(&open) {
        let start = from + relative;
        let body = start + open.len();
        let boundary = lower[body..].chars().next().is_some_and(|char| char.is_ascii_whitespace() || char == '>' || char == '/');
        let Some(end) = lower[body..].find('>') else { break };
        let stop = body + end + 1;
        if boundary {
            out.push(&html[start..stop]);
        }
        from = stop;
    }
    out
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(relative) = lower[from..].find(name) {
        let index = from + relative;
        let boundary = index == 0 || lower.as_bytes()[index - 1].is_ascii_whitespace();
        let after = index + name.len();
        let rest = tag[after..].trim_start();
        from = after;
        let Some(value) = rest.strip_prefix('=') else { continue };
        if !boundary {
            continue;
        }
        let value = value.trim_start();
        if let Some(quote) = value.chars().next().filter(|char| *char == '"' || *char == '\'') {
            let body = &value[1..];
            if let Some(end) = body.find(quote) {
                return Some(decode(&body[..end]));
            }
        } else {
            let end = value.find(|char: char| char.is_whitespace() || char == '>').unwrap_or(value.len());
            if end > 0 {
                return Some(decode(&value[..end]));
            }
        }
    }
    None
}

fn collect(node: &Json, keys: &[&str], out: &mut Vec<String>) {
    match node {
        Json::Obj(items) => {
            for (key, value) in items {
                if keys.contains(&key.as_str()) {
                    match value {
                        Json::Str(text) => out.push(text.clone()),
                        Json::Arr(list) => out.extend(list.iter().filter_map(|item| match item { Json::Str(text) => Some(text.clone()), _ => None })),
                        _ => {}
                    }
                }
                collect(value, keys, out);
            }
        }
        Json::Arr(items) => items.iter().for_each(|item| collect(item, keys, out)),
        _ => {}
    }
}

fn links(html: &str, base: &str, config: &Json) -> Vec<String> {
    let base_origin = config.get("base").text();
    let pages = config.get("pages").list();
    tags(html, "a")
        .iter()
        .filter_map(|tag| attribute(tag, "href"))
        .map(|value| safe(&value, base))
        .filter(|url| origin(url) == base_origin && pages.iter().any(|page| url.contains(page)))
        .collect()
}

fn candidates(html: &str, base: &str, config: &Json, query: &Query, series: bool) -> Vec<String> {
    let mut out: Vec<String> = links(html, base, config)
        .into_iter()
        .filter(|url| query.titles.iter().any(|title| similarity(url, title) >= 0.6))
        .filter(|url| {
            let dubbed = url.contains("dubbed") || url.contains("english-dub");
            if series { episode(url).is_none() } else { episode(url) == Some(query.episode) && dubbed == query.dub }
        })
        .collect();
    out.dedup();
    out.truncate(4);
    out
}

fn format_of(url: &str) -> &'static str {
    if url.contains(".m3u8") {
        "hls"
    } else if url.contains(".mp4") {
        "mp4"
    } else {
        "embed"
    }
}

fn field_values<'a>(text: &'a str, keys: &[&str]) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    for key in keys {
        let mut from = 0;
        while let Some(relative) = lower[from..].find(key) {
            let after = from + relative + key.len();
            from = after;
            let rest = text[after..].trim_start_matches(['"', '\'', ' ', '\t', '\r', '\n']);
            let Some(value) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else { continue };
            let value = value.trim_start();
            let Some(quote) = value.chars().next().filter(|char| *char == '"' || *char == '\'') else { continue };
            let body = &value[1..];
            if let Some(end) = body.find(quote) {
                out.push(decode(&body[..end]));
            }
        }
    }
    out
}

fn calls(html: &str, names: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for name in names {
        let mut from = 0;
        while let Some(relative) = html[from..].find(name) {
            let start = from + relative + name.len();
            from = start;
            let rest = html[start..].trim_start();
            let Some(quote) = rest.chars().next().filter(|char| *char == '"' || *char == '\'') else { continue };
            let body = &rest[1..];
            if let Some(end) = body.find(quote) {
                if end > 8 && body[..end].contains("://") {
                    out.push(decode(&body[..end]));
                }
            }
        }
    }
    out
}

fn derive(config: &Json, source: &str) -> Option<String> {
    let pattern = config.get("derive").text();
    if pattern.is_empty() || !source.contains(&pattern) {
        return None;
    }
    let tail = source.rsplit('/').next().unwrap_or("");
    let template = config.get("deriveUrl").text();
    (!tail.is_empty() && !template.is_empty()).then(|| template.replace("{value}", tail))
}

fn media(values: Vec<String>, base: &str) -> Vec<MediaStream> {
    let mut urls: Vec<String> = values
        .into_iter()
        .map(|value| safe(&value, base))
        .filter(|url| !url.is_empty() && format_of(url) != "embed")
        .collect();
    urls.dedup();
    urls.truncate(8);
    urls.into_iter()
        .map(|url| MediaStream { format: format_of(&url).into(), url: url.replace(' ', "%20"), quality: None })
        .collect()
}

fn streams(html: &str, base: &str, config: &Json) -> Vec<MediaStream> {
    let tags = tags(html, "video").into_iter().chain(tags(html, "source")).collect::<Vec<_>>();
    let tagged = tags
        .iter()
        .filter_map(|tag| attribute(tag, "src").or_else(|| attribute(tag, "data-src")))
        .collect::<Vec<_>>();
    let mut keys = config.get("mediaKeys").list();
    if keys.is_empty() {
        keys = vec!["video_url", "video_alt_url2", "video_alt_url", "hlsurl", "mp4url", "contenturl", "file", "src", "videosource", "securedlink"];
    }
    let found = field_values(html, &keys);
    let called = calls(html, &config.get("calls").list());
    let mut merged: Vec<String> = tagged.into_iter().chain(found).chain(called).collect();
    if let Some(derived) = merged.iter().find_map(|value| derive(config, value)) {
        merged.push(derived);
    }
    media(merged, base)
}

fn base64(value: &str) -> String {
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
    String::from_utf8_lossy(&out).into_owned()
}

fn option_embeds(html: &str, base: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for tag in tags(html, "option") {
        let Some(value) = attribute(tag, "value").filter(|value| value.len() >= 40) else { continue };
        let decoded = base64(&value);
        for frame in tags(&decoded, "iframe").iter().chain(tags(&decoded, "embed").iter()) {
            if let Some(src) = attribute(frame, "src") {
                let url = safe(&src, base);
                if !url.is_empty() {
                    urls.push(url);
                }
            }
        }
    }
    urls
}

fn embeds(html: &str, base: &str, config: &Json) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for tag in tags(html, "iframe").iter().chain(tags(html, "li").iter()).chain(tags(html, "div").iter()) {
        for name in ["data-watch", "data-primary-player-url", "data-alternate-player-url", "data-video", "data-src", "src"] {
            if let Some(value) = attribute(tag, name) {
                urls.push(safe(&value, base));
            }
        }
    }
    urls.retain(|url| !url.is_empty() && !url.contains(".jpg") && !url.contains(".png") && !url.contains(".webp"));
    if config.get("optionEmbeds").flag() {
        urls.extend(option_embeds(html, base));
    }
    urls.dedup();
    urls.truncate(4);
    urls
}

fn server(config: &Json, streams: Vec<MediaStream>, referer: &str, dub: bool) -> Server {
    Server {
        name: config.get("name").text().into(),
        dub,
        headers: vec![
            ("User-Agent".into(), useragent().into()),
            ("Referer".into(), referer.into()),
            ("Origin".into(), origin(referer)),
        ],
        streams,
    }
}

fn page_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    if [".m3u8", ".mp4", ".webm", ".mkv"].iter().any(|ext| lower.contains(ext)) {
        return false;
    }
    ["/title/", "/watch/", "/anime/", "/series/", "/show/", "/movie/"].iter().any(|part| lower.contains(part))
}

fn extract(url: &str, config: &Json, dub: bool, budget: &mut u32) -> Vec<Server> {
    let strict = config.get("strict").flag();
    let html = load(url, config.get("base").text(), budget);
    let direct: Vec<MediaStream> = streams(&html, url, config).into_iter().filter(|stream| !(strict && page_url(&stream.url))).collect();
    if !direct.is_empty() {
        return vec![server(config, direct, url, dub)];
    }
    embeds(&html, url, config)
        .into_iter()
        .filter(|frame| !(strict && page_url(frame)))
        .map(|frame| {
            let nested = streams(&load(&frame, url, budget), &frame, config);
            if nested.is_empty() {
                server(config, vec![MediaStream { url: frame, quality: None, format: "embed".into() }], url, dub)
            } else {
                server(config, nested, &frame, dub)
            }
        })
        .collect()
}

fn resolve(url: &str, config: &Json, query: &Query, budget: &mut u32) -> Vec<Server> {
    let page = if config.get("watch").flag() {
        format!("{url}{}watch=1", if url.contains('?') { "&" } else { "?" })
    } else {
        url.to_string()
    };
    extract(&page, config, query.dub, budget)
}

pub fn info() -> ProviderInfo {
    let config = config();
    ProviderInfo {
        name: config.get("name").text().into(),
        hosts: config.get("hosts").list().into_iter().map(str::to_string).collect(),
    }
}

fn matches_query(url: &str, config: &Json, query: &Query, series: bool) -> bool {
    let enforce = !matches!(config.get("matchTitle"), Json::Bool(false));
    if enforce && !query.titles.iter().any(|title| similarity(url, title) >= 0.6) {
        return false;
    }
    let dubbed = url.contains("dubbed") || url.contains("english-dub");
    if series { episode(url).is_none() } else { episode(url) == Some(query.episode) && dubbed == query.dub }
}

fn search_candidates(html: &str, url: &str, config: &Json, query: &Query) -> Vec<String> {
    let keys = config.get("jsonLinks").list();
    let template = config.get("urlTemplate").text();
    let mut found = Vec::new();
    if keys.is_empty() {
        found.extend(candidates(html, url, config, query, false));
    } else {
        let mut values = Vec::new();
        collect(&Parser::value(html), &keys, &mut values);
        found.extend(values.into_iter().filter_map(|value| {
            if value.starts_with("http") {
                Some(value)
            } else if template.is_empty() {
                None
            } else {
                Some(template.replace("{value}", &value))
            }
        }));
    }
    found.retain(|candidate| matches_query(candidate, config, query, false));
    found.dedup();
    found.truncate(4);
    found
}

fn embed_target(html: &str, config: &Json, query: &Query) -> Option<String> {
    let template = config.get("embedTemplate").text();
    if template.is_empty() {
        return None;
    }
    let mut values = Vec::new();
    collect(&Parser::value(html), &config.get("jsonLinks").list(), &mut values);
    let value = values.into_iter().next()?;
    let episode = format!("{}", query.episode as u32);
    Some(template.replace("{value}", &value).replace("{ep}", &episode))
}

pub fn servers(query: &Query) -> Vec<Server> {
    if !query.episode.is_finite() || query.episode <= 0.0 {
        return Vec::new();
    }
    let config = config();
    let mut budget = 18;
    let titles: Vec<&str> = query.titles.iter().map(String::as_str).filter(|title| !normalized(title).is_empty()).take(3).collect();
    for title in titles {
        for path in config.get("search").list() {
            let url = format!("{}{}", config.get("base").text(), path.replace("{query}", &escaped(title)));
            let html = load(&url, config.get("base").text(), &mut budget);
            if let Some(target) = embed_target(&html, &config, query) {
                return vec![server(&config, vec![MediaStream { url: target, quality: None, format: "embed".into() }], &url, query.dub)];
            }
            let mut pages = search_candidates(&html, &url, &config, query);
            let direct: Vec<String> = pages.iter().filter(|page| format_of(page) != "embed").cloned().collect();
            pages.retain(|page| format_of(page) == "embed");
            if !direct.is_empty() {
                let streams = media(direct, &url);
                if !streams.is_empty() {
                    return vec![server(&config, streams, &url, query.dub)];
                }
            }
            for series in candidates(&html, &url, &config, query, true).into_iter().take(2) {
                pages.extend(candidates(&load(&series, &url, &mut budget), &series, &config, query, false));
            }
            for page in pages {
                let result = resolve(&page, &config, query, &mut budget);
                if !result.is_empty() {
                    return result;
                }
            }
        }
    }
    host::log("provider: no matching episode or supported player");
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_is_exact() {
        assert_eq!(episode("/demo-episode-12/"), Some(12.0));
        assert_ne!(episode("/demo-episode-12/"), Some(2.0));
    }

    #[test]
    fn wordpress_suffix_keeps_first_number() {
        assert_eq!(episode("/sample-title-1-subbed-2/"), Some(1.0));
    }

    #[test]
    fn source_is_not_an_image() {
        assert!(streams(r#"file: "https://cdn.example/poster.jpg""#, "https://example.org/", &Json::Null).is_empty());
    }

    #[test]
    fn source_keeps_signed_query() {
        assert_eq!(streams(r#"file: "https://cdn.example/master.m3u8?token=x&amp;y=1""#, "https://example.org/", &Json::Null)[0].url, "https://cdn.example/master.m3u8?token=x&y=1");
    }

    #[test]
    fn unrelated_title_is_rejected() {
        assert_eq!(similarity("/different-series-episode-2/", "sample title"), 0.0);
    }

    #[test]
    fn config_parser_reads_nested_values() {
        let config = Parser::value(r#"{"id":"demo","search":["/s?q={query}"],"watch":true,"nested":{"a":[1,2]}}"#);
        assert_eq!(config.get("id").text(), "demo");
        assert_eq!(config.get("search").list(), vec!["/s?q={query}"]);
        assert!(config.get("watch").flag());
        assert_eq!(config.get("missing").text(), "");
    }

    #[test]
    fn advertising_media_is_excluded() {
        assert!(streams(r#"<video src="https://cdn.example/candyai/ad.mp4"></video>"#, "https://example.org/", &Json::Null).is_empty());
    }

    #[test]
    fn page_only_response_yields_no_stream() {
        let shell = r#"<!doctype html><html><head><title>Gotaku</title></head><body><div id="root"></div></body></html>"#;
        let config = Parser::value(r#"{"strict":true}"#);
        assert!(streams(shell, "https://gotaku.to/title/f6i767", &config).is_empty());
        assert!(embeds(shell, "https://gotaku.to/title/f6i767").is_empty());
    }

    #[test]
    fn embed_template_builds_watch_target() {
        let config = Parser::value(r#"{"jsonLinks":["url"],"embedTemplate":"https://gotaku.to{value}?ep={ep}"}"#);
        let html = r#"{"data":[{"url":"/title/on8z1b","name":"Naruto"}]}"#;
        let query = Query { anilist_id: 20, mal_id: None, titles: vec!["Naruto".into()], episode: 3.0, dub: false };
        assert_eq!(embed_target(html, &config, &query).as_deref(), Some("https://gotaku.to/title/on8z1b?ep=3"));
    }

    #[test]
    fn base64_option_provides_embed() {
        let encoded = "PGlmcmFtZSBzcmM9Imh0dHBzOi8vcGxheS5kLnR1YmUvP3Y9YWJjIj48L2lmcmFtZT4=";
        let html = format!(r#"<select><option value="{encoded}">Server</option></select>"#);
        let config = Parser::value(r#"{"optionEmbeds":true}"#);
        assert_eq!(embeds(&html, "https://example.org/", &config), vec!["https://play.d.tube/?v=abc"]);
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