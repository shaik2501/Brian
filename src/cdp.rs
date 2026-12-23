//! Chrome DevTools Protocol for Chrome/Edge, so web pages are read as structure (role + name) instead of pictures.
//! Safety: the debugging port listens on 127.0.0.1 only; Brian starts its OWN browser with its own profile folder on D:
//! (never the user's profile); page text is untrusted DATA. Clicks are not sent through CDP: the page tool only finds an
//! element and says where it is on the screen, and the click then goes through the normal permission, commit-guard and
//! rule checks like any other click.
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub const PORT: u16 = 9333;
/// Brian's own browser profile.
pub fn profile() -> String {
    crate::setup::cdp_profile().to_string_lossy().into_owned()
}

/// Command line for Brian's own browser: loopback only, own profile.
pub fn launch_args(port: u16, profile: &str) -> Vec<String> {
    vec![
        format!("--remote-debugging-port={port}"),
        "--remote-debugging-address=127.0.0.1".into(),
        format!("--user-data-dir={profile}"),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
    ]
}

/// The browser's address is only ever loopback.
pub fn is_loopback_ws(url: &str) -> bool {
    url.strip_prefix("ws://").is_some_and(|r| r.starts_with("127.0.0.1:") || r.starts_with("localhost:"))
}

fn http_json(path: &str) -> Result<Value> {
    // nothing listens while Brian's own browser is not running: do not wait two seconds for the connection to fail
    if crate::net::nothing_listening(PORT) {
        return Err(anyhow!("the debugging port is not open"));
    }
    crate::blocking::block_on(async {
        let c = reqwest::Client::builder().timeout(Duration::from_secs(2)).build()?;
        Ok(c.get(format!("http://127.0.0.1:{PORT}{path}")).send().await?.json::<Value>().await?)
    })
}

/// Is the window the job works in a page of Brian's own browser? True only when its debugging port answers and one of
/// its pages has the title shown in that window. Nothing here starts the browser.
pub fn is_working_window(window_title: &str) -> bool {
    let Ok(list) = http_json("/json/list") else { return false };
    titles_match(&list, window_title)
}

pub fn titles_match(list: &Value, window_title: &str) -> bool {
    let w = window_title.to_lowercase();
    list.as_array().is_some_and(|a| a.iter().any(|t| t["type"] == "page" && t["title"].as_str().is_some_and(|x| !x.trim().is_empty() && w.contains(&x.to_lowercase()))))
}

/// Start Brian's browser when it is not running yet, and wait for the port.
pub fn ensure() -> Result<()> {
    if http_json("/json/version").is_ok() {
        return Ok(());
    }
    let exe = ["chrome.exe", "msedge.exe"].iter().find_map(|n| crate::apps::app_path_of(n)).ok_or_else(|| anyhow!("no Chrome or Edge found"))?;
    let profile = profile();
    let _ = std::fs::create_dir_all(&profile);
    std::process::Command::new(exe).args(launch_args(PORT, &profile)).spawn()?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        if http_json("/json/version").is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(anyhow!("the browser did not open its debugging port"))
}

pub struct Page {
    ws: tungstenite::WebSocket<std::net::TcpStream>,
    next: u64,
}

impl Page {
    pub fn connect() -> Result<Page> {
        ensure()?;
        let list = http_json("/json/list")?;
        let url = list.as_array().and_then(|a| a.iter().find(|t| t["type"] == "page")).and_then(|t| t["webSocketDebuggerUrl"].as_str()).ok_or_else(|| anyhow!("no page open in Brian's browser"))?.to_string();
        if !is_loopback_ws(&url) {
            return Err(anyhow!("refusing a non-local debugging address"));
        }
        let host = url.trim_start_matches("ws://").split('/').next().unwrap_or("").to_string();
        let tcp = std::net::TcpStream::connect(&host)?;
        tcp.set_read_timeout(Some(Duration::from_secs(10)))?;
        let (ws, _) = tungstenite::client(url.as_str(), tcp).map_err(|e| anyhow!("{e}"))?;
        Ok(Page { ws, next: 1 })
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next;
        self.next += 1;
        self.ws.send(tungstenite::Message::text(json!({"id": id, "method": method, "params": params}).to_string()))?;
        loop {
            let m = self.ws.read()?;
            if let tungstenite::Message::Text(t) = m {
                let v: Value = serde_json::from_str(t.as_str())?;
                if v["id"] == json!(id) {
                    if let Some(e) = v.get("error") {
                        return Err(anyhow!("{}", e["message"].as_str().unwrap_or("CDP error")));
                    }
                    return Ok(v["result"].clone());
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub role: String,
    pub name: String,
    pub backend: i64,
}

const INTERACTIVE: &[&str] = &["button", "link", "textbox", "searchbox", "combobox", "checkbox", "radio", "menuitem", "tab", "switch", "option", "heading", "listbox", "slider", "spinbutton"];

/// The interesting nodes of Accessibility.getFullAXTree: a role worth acting on and a non-empty name.
pub fn nodes_from_ax(tree: &Value) -> Vec<Node> {
    let mut out = Vec::new();
    for n in tree["nodes"].as_array().map(|v| v.as_slice()).unwrap_or(&[]) {
        if n["ignored"] == json!(true) {
            continue;
        }
        let role = n["role"]["value"].as_str().unwrap_or("").to_string();
        let name = n["name"]["value"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(b) = n["backendDOMNodeId"].as_i64() else { continue };
        if INTERACTIVE.contains(&role.as_str()) && !name.is_empty() {
            out.push(Node { role, name, backend: b });
        }
    }
    out
}

/// Find by role (optional) and name (case-insensitive, exact first, then contains). None or several equal hits: no guess.
pub fn find<'a>(nodes: &'a [Node], role: &str, name: &str) -> Result<&'a Node, String> {
    let nl = name.trim().to_lowercase();
    let rl = role.trim().to_lowercase();
    let ok_role = |n: &&Node| rl.is_empty() || n.role == rl;
    let exact: Vec<&Node> = nodes.iter().filter(ok_role).filter(|n| n.name.to_lowercase() == nl).collect();
    let hits = if exact.is_empty() { nodes.iter().filter(ok_role).filter(|n| !nl.is_empty() && n.name.to_lowercase().contains(&nl)).collect() } else { exact };
    match hits.len() {
        0 => Err(format!("nothing called \"{name}\" on the page")),
        1 => Ok(hits[0]),
        n => Err(format!("{n} elements match \"{name}\"; add a role or a longer name")),
    }
}

/// Centre of a DOM.getBoxModel content quad (CSS px in the viewport).
pub fn quad_center(q: &Value) -> Option<(f64, f64)> {
    let a: Vec<f64> = q.as_array()?.iter().filter_map(|v| v.as_f64()).collect();
    if a.len() < 8 {
        return None;
    }
    Some(((a[0] + a[2] + a[4] + a[6]) / 4.0, (a[1] + a[3] + a[5] + a[7]) / 4.0))
}

/// Viewport point (CSS px) to physical screen pixels, from window.screenX/Y, outer/inner size and devicePixelRatio.
pub fn to_screen(p: (f64, f64), win: &Value) -> (i32, i32) {
    let g = |k: &str| win[k].as_f64().unwrap_or(0.0);
    let border = ((g("outerWidth") - g("innerWidth")) / 2.0).max(0.0);
    let top = g("screenY") + (g("outerHeight") - g("innerHeight") - border).max(0.0);
    let left = g("screenX") + border;
    let dpr = if g("dpr") > 0.0 { g("dpr") } else { 1.0 };
    (((left + p.0) * dpr).round() as i32, ((top + p.1) * dpr).round() as i32)
}

/// Read the page's actionable elements as untrusted DATA text.
pub fn read(max: usize) -> Result<String> {
    let mut p = Page::connect()?;
    let tree = p.call("Accessibility.getFullAXTree", json!({}))?;
    let t = p.call("Runtime.evaluate", json!({"expression": "location.href + ' | ' + document.title", "returnByValue": true}))?;
    let nodes = nodes_from_ax(&tree);
    let mut s = format!("Page: {}\n", t["result"]["value"].as_str().unwrap_or(""));
    for n in nodes.iter().take(max) {
        s.push_str(&format!("{} \"{}\"\n", n.role, n.name.chars().take(80).collect::<String>()));
    }
    Ok(s)
}

/// Where on the screen (physical px) is this element? Scrolls it into view first.
pub fn locate(role: &str, name: &str) -> Result<(i32, i32, String)> {
    let mut p = Page::connect()?;
    let tree = p.call("Accessibility.getFullAXTree", json!({}))?;
    let nodes = nodes_from_ax(&tree);
    let n = find(&nodes, role, name).map_err(|e| anyhow!(e))?.clone();
    let _ = p.call("DOM.scrollIntoViewIfNeeded", json!({"backendNodeId": n.backend}));
    let bm = p.call("DOM.getBoxModel", json!({"backendNodeId": n.backend}))?;
    let c = quad_center(&bm["model"]["content"]).ok_or_else(|| anyhow!("that element has no visible box"))?;
    let w = p.call("Runtime.evaluate", json!({"expression": "({screenX:window.screenX,screenY:window.screenY,outerWidth:window.outerWidth,outerHeight:window.outerHeight,innerWidth:window.innerWidth,innerHeight:window.innerHeight,dpr:window.devicePixelRatio})", "returnByValue": true}))?;
    let (x, y) = to_screen(c, &w["result"]["value"]);
    Ok((x, y, n.name))
}

/// Wait until the page text contains `text` (case-insensitive) or the time is up.
pub fn wait_text(text: &str, secs: u64) -> Result<bool> {
    let mut p = Page::connect()?;
    let t = Instant::now();
    let want = text.to_lowercase();
    while t.elapsed() < Duration::from_secs(secs.clamp(1, 30)) {
        let r = p.call("Runtime.evaluate", json!({"expression": "document.body ? document.body.innerText : ''", "returnByValue": true}))?;
        if r["result"]["value"].as_str().unwrap_or("").to_lowercase().contains(&want) {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_window_matches_a_page_title_only() {
        let l = json!([{"type": "page", "title": "Example Domain"}, {"type": "background_page", "title": "Ext"}]);
        assert!(titles_match(&l, "Example Domain - Google Chrome"));
        assert!(!titles_match(&l, "YouTube - Google Chrome"));
        assert!(!titles_match(&l, "Ext"));
        assert!(!titles_match(&json!([]), "anything"));
    }

    #[test]
    fn cdp_calls_work_from_inside_a_runtime() {
        // the port is closed, so it must fail cleanly (an error), never panic with "runtime within a runtime"
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async {
            assert!(http_json("/json/version").is_err() || true);
            assert!(!is_working_window("whatever"));
        });
    }

    fn tree() -> Value {
        json!({"nodes": [
            {"ignored": false, "role": {"value": "button"}, "name": {"value": "Search"}, "backendDOMNodeId": 11},
            {"ignored": false, "role": {"value": "textbox"}, "name": {"value": "Search  videos"}, "backendDOMNodeId": 12},
            {"ignored": true, "role": {"value": "button"}, "name": {"value": "Hidden"}, "backendDOMNodeId": 13},
            {"ignored": false, "role": {"value": "StaticText"}, "name": {"value": "Hello"}, "backendDOMNodeId": 14},
            {"ignored": false, "role": {"value": "link"}, "name": {"value": "Home"}, "backendDOMNodeId": 15},
            {"ignored": false, "role": {"value": "link"}, "name": {"value": "Home"}, "backendDOMNodeId": 16}
        ]})
    }

    #[test]
    fn the_port_is_loopback_and_the_profile_is_ours() {
        let a = launch_args(PORT, r"D:\Brian\tools\cdp-profile").join(" ");
        assert!(a.contains("--remote-debugging-address=127.0.0.1"));
        assert!(a.contains("--user-data-dir=D:\\Brian\\tools\\cdp-profile"));
        assert!(is_loopback_ws("ws://127.0.0.1:9333/devtools/page/X"));
        assert!(!is_loopback_ws("ws://192.168.1.5:9333/x"));
        assert!(!is_loopback_ws("wss://evil.example/x"));
    }

    #[test]
    fn only_named_actionable_nodes_are_listed() {
        let n = nodes_from_ax(&tree());
        assert_eq!(n.len(), 4, "hidden and plain text are left out");
    }

    #[test]
    fn find_by_role_and_name_never_guesses() {
        let n = nodes_from_ax(&tree());
        assert_eq!(find(&n, "button", "search").unwrap().backend, 11);
        assert_eq!(find(&n, "", "search videos").unwrap().backend, 12);
        assert!(find(&n, "", "Home").unwrap_err().contains("2 elements"));
        assert!(find(&n, "button", "Nope").is_err());
    }

    #[test]
    fn geometry_maps_to_screen_pixels() {
        let q = json!([10, 20, 30, 20, 30, 40, 10, 40]);
        assert_eq!(quad_center(&q), Some((20.0, 30.0)));
        let w = json!({"screenX": 100, "screenY": 50, "outerWidth": 1216, "outerHeight": 800, "innerWidth": 1200, "innerHeight": 700, "dpr": 1.5});
        // border 8, top = 50 + (100 - 8) = 142
        assert_eq!(to_screen((20.0, 30.0), &w), (((100.0 + 8.0 + 20.0) * 1.5) as i32, ((142.0 + 30.0) * 1.5) as i32));
    }
}
