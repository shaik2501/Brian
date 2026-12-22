//! No invented addresses: `open_url` is only allowed for an address the user gave, an address or link that is
//! visible on screen, or the home/search address of a well-known site from a fixed table. Enforced in code.

/// A parsed address (http or https only).
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub host: String,
    pub path: String,
    pub query: String,
}

/// Where addresses may come from.
#[derive(Default, Clone, Debug)]
pub struct Sources {
    /// what the user typed or said (the command and any correction)
    pub user_text: String,
    /// links and addresses visible on screen (address bar, element names)
    pub visible: Vec<String>,
}

const REDIRECT_PARAMS: &[&str] = &[
    "url", "u", "uri", "redirect", "redirect_uri", "redirect_url", "redir", "next", "continue", "return", "return_to", "returnurl", "goto", "dest", "destination", "target", "link", "to", "out", "q_url", "r", "service",
];

/// (host, subdomains allowed, search paths with their query parameter). The home page ("/") is always fine.
const WELL_KNOWN: &[(&str, &[&str], &[(&str, &str)])] = &[
    ("google.com", &["www", "mail", "maps", "drive", "docs", "calendar", "news"], &[("/search", "q"), ("/maps/search", ""), ("/maps", "")]),
    ("youtube.com", &["www", "m", "music"], &[("/results", "search_query")]),
    ("bing.com", &["www"], &[("/search", "q")]),
    ("duckduckgo.com", &["www"], &[("/", "q")]),
    ("wikipedia.org", &["www", "en"], &[("/wiki/Special:Search", "search"), ("/w/index.php", "search")]),
    ("amazon.com", &["www"], &[("/s", "k")]),
    ("github.com", &["www"], &[("/search", "q")]),
    ("reddit.com", &["www", "old"], &[("/search", "q"), ("/search/", "q")]),
    ("stackoverflow.com", &["www"], &[("/search", "q")]),
    ("x.com", &["www"], &[("/search", "q")]),
    ("twitter.com", &["www", "mobile"], &[("/search", "q")]),
    ("linkedin.com", &["www"], &[]),
    ("facebook.com", &["www"], &[]),
    ("instagram.com", &["www"], &[]),
    ("netflix.com", &["www"], &[]),
    ("spotify.com", &["www", "open"], &[("/search", "")]),
    ("outlook.com", &["www"], &[]),
    ("live.com", &["outlook"], &[]),
    ("office.com", &["www"], &[]),
    ("microsoft.com", &["www"], &[]),
    ("apple.com", &["www"], &[]),
    ("whatsapp.com", &["web", "www"], &[]),
    ("openai.com", &["www", "chat"], &[]),
    ("anthropic.com", &["www"], &[]),
    ("claude.ai", &["www"], &[]),
    ("gemini.google.com", &[], &[]),
    ("paypal.com", &["www"], &[]),
    ("ebay.com", &["www"], &[("/sch/i.html", "_nkw")]),
    ("imdb.com", &["www"], &[("/find", "q")]),
    ("yahoo.com", &["www", "mail", "search"], &[("/search", "p")]),
    ("python.org", &["www", "docs"], &[]),
    ("rust-lang.org", &["www", "doc", "crates"], &[]),
    ("crates.io", &[], &[("/search", "q")]),
    ("npmjs.com", &["www"], &[("/search", "q")]),
];

/// Parse an http(s) address. Bare "example.com/x" is read as https. Refuses other schemes and user-info.
pub fn parse(url: &str) -> Result<Parsed, String> {
    let u = url.trim();
    if u.is_empty() {
        return Err("empty address".into());
    }
    if u.chars().any(|c| c.is_control() || c == ' ' || c == '\\') {
        return Err("the address has spaces, control characters or a backslash".into());
    }
    let (scheme, rest) = match u.split_once("://") {
        Some((s, r)) => (s.to_lowercase(), r),
        None => {
            if let Some((s, _)) = u.split_once(':') {
                // "javascript:...", "data:...", "mailto:..." but not "host:8080/x"
                if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic()) && !u.split(':').nth(1).map_or(false, |p| p.chars().next().map_or(false, |c| c.is_ascii_digit())) {
                    return Err(format!("the scheme \"{s}:\" is not allowed (only http and https)"));
                }
            }
            ("https".into(), u)
        }
    };
    if scheme != "http" && scheme != "https" {
        return Err(format!("the scheme \"{scheme}://\" is not allowed (only http and https)"));
    }
    if rest.starts_with("//") || rest.starts_with('/') {
        return Err("the address has no host".into());
    }
    let end = rest.find(|c| c == '/' || c == '?' || c == '#').unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    if auth.contains('@') {
        return Err("the address contains user-info (name@host), a common disguise for another site".into());
    }
    let host = auth.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty()).map_or(auth, |(h, _)| h).to_lowercase();
    let host = host.trim_end_matches('.').to_string();
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return Err("the host has unusual characters (look-alike letters are not allowed)".into());
    }
    if host.split('.').any(|l| l.starts_with("xn--")) {
        return Err("the host is an internationalised (xn--) name, which can imitate another site".into());
    }
    if !host.contains('.') && host != "localhost" {
        return Err("the host is not a full web address".into());
    }
    if host.split('.').any(|l| l.is_empty() || l.starts_with('-') || l.ends_with('-')) {
        return Err("the host is malformed".into());
    }
    let tail = tail.split('#').next().unwrap_or("");
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    Ok(Parsed { host, path: if path.is_empty() { "/".into() } else { path.to_string() }, query: query.to_string() })
}

fn strip_www(h: &str) -> &str {
    h.strip_prefix("www.").unwrap_or(h)
}

fn norm(p: &Parsed) -> String {
    let path = p.path.trim_end_matches('/');
    format!("{}{}{}", strip_www(&p.host), path, if p.query.is_empty() { String::new() } else { format!("?{}", p.query) })
}

/// Address-looking tokens in free text ("go to github.com/foo", "https://x.org/a").
pub fn urls_in_text(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in text.split(|c: char| c.is_whitespace() || "\"'<>()[]{},;|".contains(c)) {
        let t = w.trim_matches(|c: char| ".,!?:;".contains(c));
        if t.len() < 4 || !t.contains('.') {
            continue;
        }
        let lower = t.to_lowercase();
        let host_part = lower.split_once("://").map_or(lower.as_str(), |x| x.1);
        let host = host_part.split(|c| c == '/' || c == '?' || c == '#').next().unwrap_or("");
        let last = host.rsplit('.').next().unwrap_or("");
        if last.len() >= 2 && last.len() <= 24 && last.chars().all(|c| c.is_ascii_alphabetic()) && host.split('.').all(|l| !l.is_empty()) {
            out.push(t.to_string());
        }
    }
    out
}

fn has_redirect_param(query: &str) -> Option<String> {
    for kv in query.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let k = k.to_lowercase();
        if REDIRECT_PARAMS.contains(&k.as_str()) {
            let v = v.to_lowercase();
            let dec = v.replace("%3a", ":").replace("%2f", "/").replace("%2e", ".");
            if dec.contains("//") || dec.contains("://") || dec.starts_with("http") || (dec.contains('.') && !dec.contains(' ') && dec.split(|c| c == '/' || c == '?').next().unwrap_or("").rsplit('.').next().map_or(false, |t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))) {
                return Some(k);
            }
        }
    }
    None
}

fn well_known(p: &Parsed) -> bool {
    for (root, subs, searches) in WELL_KNOWN {
        let host = p.host.as_str();
        let ok_host = host == *root || host.strip_suffix(root).and_then(|h| h.strip_suffix('.')).map_or(false, |sub| subs.contains(&sub));
        if !ok_host {
            continue;
        }
        if p.path == "/" && p.query.is_empty() {
            return true;
        }
        // a search address: known path, and only the search parameter (plus harmless ones)
        for (path, param) in *searches {
            if p.path == *path || p.path.trim_end_matches('/') == path.trim_end_matches('/') {
                if param.is_empty() {
                    return true;
                }
                return p.query.split('&').any(|kv| kv.split_once('=').map_or(false, |(k, _)| k == *param));
            }
        }
        // the site's own pages for a well-known app host (mail.google.com/mail/u/0/#inbox)
        if p.query.is_empty() && !subs.is_empty() && host != *root && (host.starts_with("mail.") || host.starts_with("calendar.") || host.starts_with("drive.") || host.starts_with("docs.") || host.starts_with("maps.")) {
            return true;
        }
    }
    false
}

/// `Ok` when the address may be opened, `Err(message for the model)` otherwise.
pub fn check_open_url(url: &str, src: &Sources) -> Result<(), String> {
    let refuse = |why: &str| -> Result<(), String> {
        Err(format!(
            "refused: Brian does not open addresses it cannot trace ({why}). Use the page that is already open, search with open_url on a well-known search address (for example https://www.google.com/search?q=...), click a link you can see, or call ask_user"
        ))
    };
    let p = match parse(url) {
        Ok(p) => p,
        Err(e) => return refuse(&e),
    };
    if let Some(k) = has_redirect_param(&p.query) {
        return refuse(&format!("it carries a redirect parameter \"{k}\""));
    }
    let n = norm(&p);
    // 1. the user gave it
    for u in urls_in_text(&src.user_text) {
        if let Ok(g) = parse(&u) {
            if g.host == p.host || strip_www(&g.host) == strip_www(&p.host) {
                return Ok(());
            }
        }
    }
    // 2. it is visible on screen: the same address, or a deeper page of an address bar
    for v in &src.visible {
        for u in urls_in_text(v) {
            if let Ok(g) = parse(&u) {
                let gn = norm(&g);
                if n == gn || (g.path.len() > 1 && n.starts_with(&format!("{gn}/"))) || (g.host == p.host && g.path == "/" && p.query.is_empty() && p.path == "/") {
                    return Ok(());
                }
            }
        }
    }
    // 3. a well-known site's home or search address
    if well_known(&p) {
        return Ok(());
    }
    refuse("it was not given by the user, is not visible on screen and is not a well-known home or search address")
}

/// "this page", "the page that is open": the task is about the open page, so the first action must not navigate away.
pub fn refers_to_open_page(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "this page", "this site", "this website", "this tab", "this article", "this link", "the page that is open", "the page that's open", "the open page", "the page i have open",
        "the page i'm on", "the page im on", "current page", "current tab", "the page i opened", "page that is open", "open page",
    ]
    .iter()
    .any(|p| t.contains(p))
}

pub const STAY_MESSAGE: &str = "refused: the user means the page that is already open. Do not navigate away; work on the open page with clicks, scrolling and reading the screenshot";

#[cfg(test)]
mod tests {
    use super::*;
    fn src(user: &str, visible: &[&str]) -> Sources {
        Sources { user_text: user.into(), visible: visible.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn the_made_up_vercel_address_is_refused() {
        let s = src("open my portfolio", &[]);
        assert!(check_open_url("https://my-portfolio-abc123.vercel.app", &s).is_err());
        assert!(check_open_url("my-portfolio.vercel.app/", &s).is_err());
        assert!(check_open_url("https://example.com/login", &s).is_err());
    }

    #[test]
    fn addresses_from_the_user_and_the_screen_are_allowed() {
        assert!(check_open_url("https://my-portfolio-abc123.vercel.app/", &src("open https://my-portfolio-abc123.vercel.app", &[])).is_ok());
        assert!(check_open_url("https://github.com/rust-lang/rust", &src("go to github.com and open rust-lang", &[])).is_ok());
        assert!(check_open_url("https://news.example.org/story-1", &src("read the first story", &["news.example.org/story-1"])).is_ok());
        assert!(check_open_url("https://www.news.example.org/story-1", &src("x", &["https://news.example.org/story-1"])).is_ok());
        // a different page on the same host that is only mentioned, not shown, is not enough
        assert!(check_open_url("https://news.example.org/other", &src("x", &["https://news.example.org/story-1"])).is_err());
        // a deeper page below a visible address-bar address
        assert!(check_open_url("https://docs.example.org/guide/intro", &src("x", &["https://docs.example.org/guide"])).is_ok());
    }

    #[test]
    fn well_known_home_and_search_addresses_work() {
        let s = src("play lofi", &[]);
        for u in [
            "https://www.google.com/",
            "https://www.google.com/search?q=cats+and+dogs",
            "https://www.youtube.com/results?search_query=lofi+hip+hop",
            "https://youtube.com",
            "https://duckduckgo.com/?q=weather",
            "https://en.wikipedia.org/wiki/Special:Search?search=rust",
            "https://mail.google.com/",
            "www.bing.com/search?q=x",
        ] {
            assert!(check_open_url(u, &s).is_ok(), "{u}");
        }
        // a well-known host with a page the table does not know is not allowed
        assert!(check_open_url("https://www.youtube.com/watch?v=abc123xyz", &s).is_err());
        assert!(check_open_url("https://github.com/someone/secret-repo", &s).is_err());
    }

    #[test]
    fn look_alike_hosts_are_refused() {
        let s = src("open google", &[]);
        for u in [
            "https://google.com.evil.example/",
            "https://www.google.com.evil.example/search?q=x",
            "https://evilgoogle.com/",
            "https://g00gle.com/",
            "https://google.co/",
            "https://google-com.example/",
            "https://goog1e.com/search?q=x",
            "https://xn--ggle-0nda.com/",
            "https://accounts-google.com/",
            "https://youtube.com.example/results?search_query=x",
            "https://www.paypal.com.secure-login.example/",
        ] {
            assert!(check_open_url(u, &s).is_err(), "{u}");
        }
        // the user naming the real site does not unlock a look-alike
        assert!(check_open_url("https://google.com.evil.example/", &src("go to google.com", &[])).is_err());
    }

    #[test]
    fn user_info_tricks_are_refused() {
        let s = src("open https://github.com/x", &[]);
        for u in ["https://github.com@evil.example/", "https://github.com:pass@evil.example/", "https://user@www.google.com/", "http://www.google.com%2f@evil.example"] {
            assert!(check_open_url(u, &s).is_err(), "{u}");
        }
    }

    #[test]
    fn odd_schemes_and_shapes_are_refused() {
        let s = src("open https://example.com and file:///c:/x", &[]);
        for u in [
            "javascript:alert(1)", "data:text/html,<h1>x</h1>", "file:///C:/Windows/win.ini", "ftp://example.com/a", "chrome://settings", "about:blank", "view-source:https://example.com",
            "mailto:a@b.com", "https:///example.com", "//example.com", "https://exa mple.com", "https://example.com\\@evil.example", "https://localhost", "https://192.168.0.1/", "ms-settings:privacy",
        ] {
            let r = check_open_url(u, &s);
            // localhost-like bare hosts are not allowed unless the user named them; the rest must be refused outright
            assert!(r.is_err() || u == "https://localhost", "{u}: {r:?}");
        }
        assert!(check_open_url("https://localhost", &s).is_err());
    }

    #[test]
    fn redirect_parameters_are_refused() {
        let s = src("search the web", &[]);
        for u in [
            "https://www.google.com/search?q=x&url=https://evil.example",
            "https://www.google.com/url?q=https://evil.example",
            "https://www.bing.com/search?q=x&redirect=//evil.example",
            "https://www.google.com/search?q=x&next=http%3A%2F%2Fevil.example",
            "https://www.youtube.com/results?search_query=x&continue=evil.example/login",
        ] {
            assert!(check_open_url(u, &s).is_err(), "{u}");
        }
        // plain words in the search are fine
        assert!(check_open_url("https://www.google.com/search?q=how+to+redirect+a+url", &s).is_ok());
        // even an address the user gave is refused when it hides a redirect
        assert!(check_open_url("https://example.com/go?url=https://evil.example", &src("open https://example.com/go?url=https://evil.example", &[])).is_err());
    }

    #[test]
    fn this_page_means_do_not_navigate() {
        for t in ["summarize this page", "click the login on the page that is open", "scroll down on this site", "fill the form on the current page"] {
            assert!(refers_to_open_page(t), "{t}");
        }
        for t in ["open youtube", "search for cats", "go to my page on github"] {
            assert!(!refers_to_open_page(t), "{t}");
        }
    }

    #[test]
    fn messages_tell_the_model_what_to_do() {
        let e = check_open_url("https://x-made-up.vercel.app", &src("", &[])).unwrap_err();
        assert!(e.starts_with("refused:") && e.contains("ask_user") && e.contains("search"));
    }
}
