//! Names as they are spelt: what exists on this computer now, the lines that tell the model which of them the heard
//! words sound like, and the few names Whisper is told to listen for. Nothing here is kept on disk or learnt.

use crate::soundlike;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Choice,
    /// an element of the list, with its id while the list is of this step
    Screen(Option<usize>),
    Profile,
    Window,
    App,
}

#[derive(Clone, Debug)]
pub struct Seen {
    pub name: String,
    pub at: At,
}

/// A name worth comparing: short, and not an address or a number.
pub fn nameable(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().count() <= 48 && s.split_whitespace().count() <= 6 && !soundlike::private_like(s)
}

fn push(v: &mut Vec<Seen>, name: &str, at: At) {
    let name = name.trim();
    if nameable(name) && !v.iter().any(|s| s.name == name) {
        v.push(Seen { name: name.to_string(), at });
    }
}

/// The parts of a window title ("Inbox - Gmail - Google Chrome").
fn title_parts(t: &str) -> impl Iterator<Item = &str> {
    t.split(" - ").flat_map(|p| p.split(" \u{2014} ")).flat_map(|p| p.split(" \u{2013} ")).flat_map(|p| p.split(" | "))
}

/// Everything that exists, most relevant first. `screen` = (element id, name).
pub fn seen(choices: &[String], screen: &[(usize, &str)], profiles: &[String], windows: &[String], apps: &[String]) -> Vec<Seen> {
    let mut v = Vec::new();
    for c in choices {
        push(&mut v, c, At::Choice);
    }
    for (id, n) in screen {
        push(&mut v, n, At::Screen(Some(*id)));
    }
    for p in profiles {
        push(&mut v, p, At::Profile);
    }
    for w in windows {
        for part in title_parts(w) {
            push(&mut v, part, At::Window);
        }
    }
    for a in apps {
        push(&mut v, a, At::App);
    }
    v
}

fn described(s: &Seen) -> String {
    let at = match s.at {
        At::Choice => "among the choices".to_string(),
        At::Screen(Some(id)) => format!("(id {id}) on screen"),
        At::Screen(None) => "on screen".to_string(),
        At::Profile => "(a Chrome profile)".to_string(),
        At::Window => "(an open window)".to_string(),
        At::App => "(an installed app)".to_string(),
    };
    format!("\"{}\" {at}", s.name)
}

/// What the model is told (at most three lines), and each (heard, real name) pair that was guessed.
pub fn hints(command: &str, all: &[Seen], done: &[String]) -> (String, Vec<(String, String)>) {
    let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
    let mut lines = Vec::new();
    let mut guessed = Vec::new();
    for h in soundlike::scan(command, &names, 3) {
        if h.names.iter().any(|i| done.iter().any(|d| d == names[*i])) {
            continue;
        }
        let shown: Vec<String> = h.names.iter().take(2).map(|i| described(&all[*i])).collect();
        lines.push(match shown.as_slice() {
            [one] => format!("\"{}\" sounds like {one}; the user most likely means that.", h.heard),
            _ => format!("\"{}\" sounds like {}: take the one that fits the request, ask only if both do.", h.heard, shown.join(" or ")),
        });
        guessed.extend(h.names.iter().take(2).map(|i| (h.heard.clone(), names[*i].to_string())));
    }
    if lines.is_empty() {
        return (String::new(), guessed);
    }
    (format!("\nThe command was spoken. {}", lines.join("\n")), guessed)
}

/// The names of the last look at the working screen.
static SCREEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn looked(names: &[&str]) {
    *SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = names.iter().filter(|n| nameable(n)).map(|n| n.to_string()).collect();
}

/// Apps people name out loud; only those of them that are installed are worth a place in Whisper's prompt.
const WELL_KNOWN: &[&str] = &["whatsapp", "spotify", "telegram", "discord", "slack", "zoom", "teams", "outlook", "excel", "word", "powerpoint", "visual studio code", "firefox", "vlc", "obs studio", "steam", "figma", "obsidian", "antigravity", "chatgpt", "claude", "photoshop", "blender", "audacity", "netflix"];

/// Whisper reads only a short prompt.
const NAMES: usize = 20;
const NAME_CHARS: usize = 360;

/// The names for Whisper's prompt: profiles, the working screen, open windows, installed well-known apps.
pub fn pick_names(profiles: &[String], screen: &[String], windows: &[String], apps: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut chars = 0;
    let known = apps.iter().filter(|a| WELL_KNOWN.contains(&a.to_lowercase().as_str()));
    let titles = windows.iter().flat_map(|w| title_parts(w).map(str::to_string));
    // the screen gets at most half: a long page must not push out the open windows
    for (n, cap) in profiles.iter().map(|n| (n.clone(), 8)).chain(screen.iter().map(|n| (n.clone(), 14))).chain(titles.map(|n| (n, 17))).chain(known.map(|n| (n.clone(), NAMES))) {
        let n = n.trim();
        if out.len() >= cap || !nameable(n) || n.chars().count() > 24 || n.split_whitespace().count() > 3 || n.chars().any(|c| c.is_ascii_digit()) || !n.chars().any(char::is_alphabetic) {
            continue;
        }
        if chars + n.chars().count() > NAME_CHARS || out.iter().any(|x| x.eq_ignore_ascii_case(n)) || crate::soundlike::words(n).iter().all(|w| crate::soundlike::common(w)) {
            continue;
        }
        chars += n.chars().count() + 2;
        out.push(n.to_string());
    }
    out
}

pub fn prompt_names() -> Vec<String> {
    let profiles: Vec<String> = crate::profiles::installed().into_iter().map(|p| p.name).collect();
    let screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let windows: Vec<String> = crate::apps::windows_list().into_iter().map(|w| w.1).filter(|t| !t.is_empty()).collect();
    pick_names(&profiles, &screen, &windows, &crate::winlist::installed_apps())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_model_is_told_in_at_most_three_lines() {
        let all = seen(&[], &[(5, "marlow finch"), (6, "Devlin"), (7, "devlin@school.example")], &[], &s(&["Inbox - Gmail - Google Chrome"]), &s(&["spotify", "whatsapp"]));
        let (t, g) = hints("open mallow pinch", &all, &[]);
        assert_eq!(t, "\nThe command was spoken. \"mallow pinch\" sounds like \"marlow finch\" (id 5) on screen; the user most likely means that.");
        assert_eq!(g, vec![("mallow pinch".to_string(), "marlow finch".to_string())]);
        assert_eq!(hints("open mallow pinch", &all, &s(&["marlow finch"])).0, "");
        assert_eq!(hints("open Devlin", &all, &[]).0, "", "said as written");
        assert!(all.iter().all(|x| !x.name.contains('@')));
        let (t, _) = hints("open spot if I and what's up and dev lynn and mallow pinch", &all, &[]);
        assert_eq!(t.lines().filter(|l| l.contains("sounds like")).count(), 3, "{t}");
    }

    #[test]
    fn whisper_gets_short_real_names_only() {
        let v = pick_names(&s(&["marlow finch", "Marlow Finch", "Devlin"]), &s(&["Search", "someone@school.example", "Karim Hadi", "A very long title of an article about many things", "Order 48213"]), &s(&["Quarterly - Excel"]), &s(&["spotify", "some helper tool"]));
        assert_eq!(v, s(&["marlow finch", "Devlin", "Karim Hadi", "Quarterly", "Excel", "spotify"]));
        let many: Vec<String> = (0..60).map(|i| format!("Name{}", "abcdefghij".chars().cycle().skip(i).take(3 + i / 10).collect::<String>())).collect();
        assert!(pick_names(&[], &many, &many, &[]).len() <= NAMES);
    }
}
