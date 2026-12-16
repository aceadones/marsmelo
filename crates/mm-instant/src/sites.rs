//! Web addresses: bare domains, spoken addresses and well-known site names.

/// (spoken names, address)
pub const SITES: &[(&[&str], &str)] = &[
    (&["youtube", "you tube", "yt"], "https://www.youtube.com"),
    (&["gmail", "google mail"], "https://mail.google.com"),
    (&["google", "google search"], "https://www.google.com"),
    (&["google maps", "maps online"], "https://maps.google.com"),
    (&["google calendar", "gcal"], "https://calendar.google.com"),
    (&["google drive", "drive", "gdrive"], "https://drive.google.com"),
    (&["google docs", "gdocs"], "https://docs.google.com"),
    (&["google sheets", "gsheets"], "https://sheets.google.com"),
    (&["google slides"], "https://slides.google.com"),
    (&["google photos"], "https://photos.google.com"),
    (&["google translate", "translate"], "https://translate.google.com"),
    (&["github", "git hub"], "https://github.com"),
    (&["gitlab"], "https://gitlab.com"),
    (&["stack overflow", "stackoverflow"], "https://stackoverflow.com"),
    (&["hacker news", "hackernews"], "https://news.ycombinator.com"),
    (&["twitter", "x", "x.com"], "https://x.com"),
    (&["facebook", "fb"], "https://www.facebook.com"),
    (&["instagram", "insta"], "https://www.instagram.com"),
    (&["linkedin", "linked in"], "https://www.linkedin.com"),
    (&["reddit"], "https://www.reddit.com"),
    (&["amazon"], "https://www.amazon.com"),
    (&["ebay"], "https://www.ebay.com"),
    (&["netflix"], "https://www.netflix.com"),
    (&["twitch"], "https://www.twitch.tv"),
    (&["tiktok", "tik tok"], "https://www.tiktok.com"),
    (&["pinterest"], "https://www.pinterest.com"),
    (&["wikipedia", "wiki"], "https://www.wikipedia.org"),
    (&["chatgpt", "chat gpt"], "https://chatgpt.com"),
    (&["claude", "claude ai"], "https://claude.ai"),
    (&["openrouter"], "https://openrouter.ai"),
    (&["outlook web", "hotmail"], "https://outlook.live.com"),
    (&["icloud"], "https://www.icloud.com"),
    (&["whatsapp web"], "https://web.whatsapp.com"),
    (&["whatsapp"], "https://web.whatsapp.com"),
    (&["spotify web", "spotify"], "https://open.spotify.com"),
    (&["notion"], "https://www.notion.so"),
    (&["figma"], "https://www.figma.com"),
    (&["canva"], "https://www.canva.com"),
    (&["paypal"], "https://www.paypal.com"),
    (&["apple", "apple website"], "https://www.apple.com"),
    (&["bing"], "https://www.bing.com"),
    (&["duckduckgo", "duck duck go"], "https://duckduckgo.com"),
    (&["bbc", "bbc news"], "https://www.bbc.com/news"),
    (&["cnn"], "https://www.cnn.com"),
    (&["new york times", "nytimes", "ny times"], "https://www.nytimes.com"),
    (&["product hunt", "producthunt"], "https://www.producthunt.com"),
    (&["imdb"], "https://www.imdb.com"),
    (&["weather"], "https://weather.com"),
];

/// A known site for a spoken name ("youtube", "hacker news").
pub fn site(name: &str) -> Option<&'static str> {
    let n = crate::apps::norm_name(name);
    let n = n.strip_suffix(" website").or_else(|| n.strip_suffix(" site")).or_else(|| n.strip_suffix(" com")).unwrap_or(&n);
    SITES.iter().find(|(names, _)| names.iter().any(|x| crate::apps::norm_name(x) == n)).map(|(_, u)| *u)
}

/// "youtube.com", "https://x.org/a?b=1", "localhost:3000", "youtube dot com" -> a full URL.
pub fn to_url(s: &str) -> Option<String> {
    let s = s.trim().trim_matches(['"', '\'', ',']);
    let s = s.strip_suffix('.').unwrap_or(s);
    let s = s.replace(" dot ", ".").replace(" slash ", "/").replace(" colon ", ":");
    let s = s.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return None;
    }
    let lower = s.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let host = lower.split("://").nth(1).unwrap_or("");
        return (host.len() > 2 && !host.starts_with('/')).then(|| s.to_string());
    }
    if lower.contains("://") || lower.starts_with("javascript:") || lower.starts_with("file:") || lower.starts_with("data:") {
        return None;
    }
    let host = lower.split(['/', '?', '#']).next().unwrap_or("");
    let (host_only, port) = match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h, true),
        _ => (host, false),
    };
    if host_only == "localhost" || host_only.starts_with("127.0.0.1") {
        return Some(format!("http://{s}"));
    }
    let _ = port;
    let labels: Vec<&str> = host_only.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty() || l.starts_with('-') || l.ends_with('-') || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
        return None;
    }
    let tld = labels[labels.len() - 1];
    let ip = labels.iter().all(|l| l.chars().all(|c| c.is_ascii_digit()));
    if !ip && !(tld.len() >= 2 && tld.len() <= 24 && tld.chars().all(|c| c.is_ascii_alphabetic())) {
        return None;
    }
    // "file.txt", "notes.md" etc. are not websites
    const FILE_EXT: &[&str] = &["txt", "md", "pdf", "doc", "docx", "png", "jpg", "jpeg", "gif", "zip", "rs", "py", "js", "json", "csv", "html", "css", "app", "dmg", "mov", "mp4", "mp3"];
    if !ip && FILE_EXT.contains(&tld) && labels.len() == 2 && !s.contains('/') {
        return None;
    }
    Some(format!("https://{s}"))
}

/// Percent-encode a search query.
pub fn encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// (spoken names, search URL prefix)
pub const SEARCH: &[(&[&str], &str)] = &[
    (&["google", "the web", "web", "the internet", "internet", "online"], "https://www.google.com/search?q="),
    (&["youtube", "you tube"], "https://www.youtube.com/results?search_query="),
    (&["wikipedia", "wiki"], "https://en.wikipedia.org/w/index.php?search="),
    (&["amazon"], "https://www.amazon.com/s?k="),
    (&["github"], "https://github.com/search?q="),
    (&["maps", "google maps"], "https://www.google.com/maps/search/"),
    (&["reddit"], "https://www.reddit.com/search/?q="),
    (&["duckduckgo", "duck duck go"], "https://duckduckgo.com/?q="),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(to_url("youtube.com").as_deref(), Some("https://youtube.com"));
        assert_eq!(to_url("https://example.org/a?b=1").as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(to_url("localhost:3000").as_deref(), Some("http://localhost:3000"));
        assert_eq!(to_url("youtube dot com").as_deref(), Some("https://youtube.com"));
        assert_eq!(to_url("notes.txt"), None);
        assert_eq!(to_url("javascript:alert(1)"), None);
        assert_eq!(to_url("file:///etc/passwd"), None);
        assert_eq!(to_url("hello"), None);
        assert_eq!(site("YouTube").unwrap(), "https://www.youtube.com");
        assert_eq!(site("hacker news").unwrap(), "https://news.ycombinator.com");
    }

    #[test]
    fn encoding() {
        assert_eq!(encode("cats & dogs"), "cats+%26+dogs");
    }
}
