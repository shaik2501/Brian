//! Acting from the screen map: a whole command that plainly names one thing on the page is planned here without a
//! model reply. The planned calls run like a model's calls, through every check. Anything unclear goes to the model.
use crate::safety;

#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// press the one control with this name (`tab`: it must be a tab)
    Click { name: String, tab: bool },
    /// type into the one search field and press Enter
    Search(String),
}

/// Never done from the map alone: sending, buying, deleting, signing in, submitting and closing.
const NEVER: &[&str] = &[
    "send", "reply", "forward", "post", "publish", "share", "tweet", "comment", "call", "hang up", "buy", "order", "pay", "purchase",
    "checkout", "check out", "donate", "transfer", "delete", "remove", "erase", "discard", "trash", "clear", "reset",
    "uninstall", "format", "sign in", "log in", "sign out", "log out", "signin", "login", "logout", "sign up", "register",
    "create account", "submit", "confirm", "save", "apply", "accept", "agree", "allow", "install", "ok", "yes", "done",
    "close", "exit", "quit", "shut down", "restart", "unsubscribe", "block", "report", "×",
];

/// Words that point at something instead of naming it, and keys.
const NOT_A_NAME: &[&str] = &[
    "it", "this", "that", "these", "those", "there", "here", "one", "first", "second", "third", "last", "next", "previous",
    "enter", "escape", "tab", "space", "backspace", "ctrl", "alt", "shift", "windows", "f5", "button", "link",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '×').filter(|w| !w.is_empty()).map(String::from).collect()
}

pub fn never(label: &str) -> bool {
    let w = format!(" {} ", words(label).join(" "));
    NEVER.iter().any(|n| w.contains(&format!(" {n} "))) || safety::risky_text(label).is_some()
}

fn tidy(cmd: &str) -> String {
    let mut s = cmd.trim().trim_end_matches(['.', '!', '?']).split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let l = s.to_lowercase();
        if let Some(p) = ["hey brian ", "hey brian, ", "okay brian ", "ok brian ", "brian ", "brian, ", "please ", "can you ", "could you ", "now ", "okay ", "ok "].iter().find(|p| l.starts_with(*p)) {
            s = s.get(p.len()..).unwrap_or("").to_string();
        } else if let Some(x) = [" please", " for me", " now"].iter().find(|x| l.ends_with(*x)) {
            s.truncate(s.len().saturating_sub(x.len()));
        } else {
            return s;
        }
    }
}

fn after<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    s.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).map(|_| &s[p.len()..])
}

pub fn parse(cmd: &str) -> Option<Want> {
    let s = tidy(cmd);
    let l = s.to_lowercase();
    if l.contains(" and ") || l.contains(" then ") || l.contains(',') || l.len() > 80 {
        return None;
    }
    if let Some(q) = after(&s, "search for ").or_else(|| after(&s, "search ")) {
        let ql = format!(" {} ", q.to_lowercase());
        // "search youtube for x" and "... on google" name a site: that is not the page's own search field
        let elsewhere = [" for ", " on ", " in "].iter().any(|w| ql.contains(w));
        return (!q.trim().is_empty() && !elsewhere).then(|| Want::Search(q.trim().to_string()));
    }
    let (rest, tab_only) = if let Some(r) = ["click on ", "click ", "press ", "tap "].iter().find_map(|p| after(&s, p)) {
        (r, false)
    } else {
        (["open ", "go to ", "switch to "].iter().find_map(|p| after(&s, p))?, true)
    };
    let mut name = after(rest, "the ").unwrap_or(rest).to_string();
    let mut tab = false;
    for suf in [" button", " link", " tab"] {
        let nl = name.to_lowercase();
        if nl.ends_with(suf) {
            tab = suf == " tab";
            name.truncate(name.len().saturating_sub(suf.len()));
            break;
        }
    }
    let w = words(&name);
    let vague = w.is_empty() || w.len() > 5 || name.contains('+') || w.iter().any(|x| NOT_A_NAME.contains(&x.as_str()));
    ((!tab_only || tab) && !vague && !never(&name)).then_some(Want::Click { name, tab })
}

/// A listed control as the matcher sees it.
pub struct Item<'a> {
    pub ctype: &'a str,
    pub name: &'a str,
    pub dialog: bool,
}

fn norm(s: &str) -> String {
    words(s).join(" ")
}

/// The one control the command means; None when there is none, more than one, or it must not be pressed from the map.
pub fn find(want: &Want, items: &[Item]) -> Option<usize> {
    // with a dialog open, only what is inside it can be meant
    let dialog = items.iter().any(|i| i.dialog);
    let pool = || items.iter().enumerate().filter(move |(_, i)| !dialog || i.dialog);
    let only = |v: Vec<usize>| (v.len() == 1).then(|| v[0]);
    match want {
        Want::Search(_) => only(pool().filter(|(_, i)| matches!(i.ctype, "Edit" | "ComboBox") && { let n = norm(i.name); n.contains("search") && !n.contains("address") }).map(|(n, _)| n).collect()),
        Want::Click { name, tab } => {
            let want = norm(name);
            let fits = |i: &Item| {
                if !matches!(i.ctype, "Button" | "Link" | "CheckBox" | "Radio" | "MenuItem" | "Tab" | "ListItem" | "TreeItem") || (*tab && !matches!(i.ctype, "Tab" | "Link" | "ListItem")) {
                    return false;
                }
                // "Play (k)" is "play"; "Subscribe to <channel>." is "subscribe"
                let shown = norm(i.name.split(" (").next().unwrap_or(i.name));
                shown == want || (want == "subscribe" && shown.starts_with("subscribe to "))
            };
            let found = only(pool().filter(|(_, i)| fits(i)).map(|(n, _)| n).collect())?;
            (!never(items[found].name)).then_some(found)
        }
    }
}

/// What is known about a chosen control at this moment.
pub trait Spot {
    /// its middle now and whether it is enabled; None: it is gone
    fn point(&mut self, i: usize) -> Option<(i32, i32, bool)>;
    /// the name of the control really under a point
    fn under(&mut self, x: i32, y: i32) -> Option<String>;
    /// the point is in the working window and on an allowed screen
    fn allowed(&mut self, x: i32, y: i32) -> bool;
}

/// The control to press and where, only when it is there, enabled and really the thing under that point.
pub fn pick(want: &Want, items: &[Item], spot: &mut dyn Spot) -> Option<(usize, i32, i32)> {
    let i = find(want, items)?;
    let (x, y, enabled) = spot.point(i)?;
    let under = spot.under(x, y)?;
    (enabled && spot.allowed(x, y) && under.trim() == items[i].name.trim()).then_some((i, x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item<'a>(ctype: &'a str, name: &'a str) -> Item<'a> {
        Item { ctype, name, dialog: false }
    }

    fn click(n: &str) -> Want {
        Want::Click { name: n.into(), tab: false }
    }

    #[test]
    fn plain_commands_that_name_one_thing() {
        assert_eq!(parse("Click Subscribe."), Some(click("Subscribe")));
        assert_eq!(parse("hey brian, please press Play"), Some(click("Play")));
        assert_eq!(parse("open the Videos tab"), Some(Want::Click { name: "Videos".into(), tab: true }));
        assert_eq!(parse("search for lo-fi beats"), Some(Want::Search("lo-fi beats".into())));
        for s in ["open YouTube", "click it", "click the first video", "press enter", "press ctrl+l", "click Subscribe and like", "search youtube for cats", "search for shoes on amazon", "scroll down", "what is this"] {
            assert_eq!(parse(s), None, "{s}");
        }
    }

    #[test]
    fn sending_buying_deleting_signing_in_submitting_and_closing_never_come_from_the_map() {
        for s in ["click Send", "press the Buy now button", "click Delete", "click Sign in", "press Submit", "click Close", "click Place order", "press Save", "click Post", "click Log out", "click Confirm", "click Remove", "press OK", "click Accept all", "click Pay"] {
            assert_eq!(parse(s), None, "{s}");
        }
        // and a harmless word that lands on such a control does not either
        assert_eq!(find(&click("Subscribe"), &[item("Button", "Subscribe to Delete Account.")]), None);
    }

    #[test]
    fn exactly_one_match_or_nothing() {
        let items = [item("Button", "Subscribe to Some Channel."), item("Tab", "Videos"), item("Button", "Play (k)"), item("Text", "Videos"), item("Link", "Home"), item("Link", "Home")];
        assert_eq!(find(&click("Subscribe"), &items), Some(0));
        assert_eq!(find(&Want::Click { name: "Videos".into(), tab: true }, &items), Some(1));
        assert_eq!(find(&click("play"), &items), Some(2));
        assert_eq!(find(&click("Home"), &items), None, "two of them");
        assert_eq!(find(&click("Shorts"), &items), None);
    }

    #[test]
    fn one_search_field_only_and_a_dialog_comes_first() {
        let s = Want::Search("cats".into());
        let one = [item("Edit", "Address and search bar"), item("ComboBox", "Search")];
        assert_eq!(find(&s, &one), Some(1));
        assert_eq!(find(&s, &[item("Edit", "Search"), item("Edit", "Search in channel")]), None);
        let covered = [item("Button", "Play"), Item { ctype: "Button", name: "No thanks", dialog: true }];
        assert_eq!(find(&click("Play"), &covered), None);
    }
}
