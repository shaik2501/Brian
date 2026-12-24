//! Chrome profiles named in a command. The picker does not show while Chrome is running, so Brian opens a window of
//! the named profile itself, and works only in that window.

use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// the folder under "User Data", for --profile-directory
    pub dir: String,
    pub name: String,
    /// the theme colour of its picture (r, g, b)
    pub color: Option<(u8, u8, u8)>,
    /// it shows its own photo, not a drawn picture
    pub photo: bool,
}

pub fn parse(local_state: &str) -> Vec<Profile> {
    let v: serde_json::Value = serde_json::from_str(local_state).unwrap_or_default();
    let Some(cache) = v["profile"]["info_cache"].as_object() else { return Vec::new() };
    let mut out: Vec<Profile> = cache
        .iter()
        .filter_map(|(dir, p)| {
            let name = p["name"].as_str()?.trim().to_string();
            let color = p["profile_highlight_color"].as_i64().map(|c| ((c >> 16) as u8, (c >> 8) as u8, c as u8));
            (!name.is_empty()).then(|| Profile { dir: dir.clone(), name, color, photo: p["is_using_default_avatar"] == false })
        })
        .collect();
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

pub fn installed() -> Vec<Profile> {
    let Some(base) = std::env::var_os("LOCALAPPDATA") else { return Vec::new() };
    std::fs::read_to_string(std::path::Path::new(&base).join("Google\\Chrome\\User Data\\Local State")).map(|s| parse(&s)).unwrap_or_default()
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).map(|w| w.trim_matches('.').to_lowercase()).filter(|w| !w.is_empty()).collect()
}

fn color_word(c: (u8, u8, u8)) -> &'static str {
    let (r, g, b) = (c.0 as f32, c.1 as f32, c.2 as f32);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 14.0 {
        return "gray";
    }
    let d = max - min;
    let hue = 60.0 * if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    match hue as u32 {
        0..=14 | 341.. => "red",
        15..=44 => "orange",
        45..=69 => "yellow",
        70..=164 => "green",
        165..=194 => "teal",
        195..=254 => "blue",
        255..=299 => "purple",
        _ => "pink",
    }
}

#[derive(Debug, PartialEq)]
pub enum Named {
    /// the command names no Chrome profile
    None,
    One(Profile),
    /// several fit: ask once
    Several(Vec<Profile>),
}

/// Which profile the command means. Only for a command about Chrome (or a browser) that says "profile".
pub fn named(cmd: &str, all: &[Profile]) -> Named {
    let w = words(cmd);
    if !w.iter().any(|x| x == "chrome" || x == "browser") {
        return Named::None;
    }
    let Some(at) = w.iter().position(|x| x == "profile") else { return Named::None };
    // the name stands just before "profile" ("the gray robin profile") or just after it ("profile called robin")
    let near: Vec<&[String]> = vec![&w[at.saturating_sub(4)..at], &w[at + 1..(at + 5).min(w.len())]];
    let fits = |p: &&Profile| {
        let n = words(&p.name);
        !n.is_empty() && near.iter().any(|s| s.windows(n.len()).any(|x| x == n.as_slice()))
    };
    let mut hit: Vec<Profile> = all.iter().filter(fits).cloned().collect();
    let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
    if hit.is_empty() {
        // a name heard wrongly
        if let Some(h) = crate::soundlike::scan(cmd, &names, 3).first() {
            hit = h.names.iter().map(|i| all[*i].clone()).collect();
        }
    }
    if hit.len() > 1 {
        let among: Vec<&str> = hit.iter().map(|p| p.name.as_str()).collect();
        if let Some(i) = crate::soundlike::by_case(cmd, &among, &(0..among.len()).collect::<Vec<_>>()) {
            hit = vec![hit[i].clone()];
        }
    }
    if hit.is_empty() {
        // "choose the X profile" with a name Chrome does not have: ask; "my profile on YouTube" is not about Chrome's
        let choosing = w[at.saturating_sub(5)..at].iter().any(|x| matches!(x.as_str(), "choose" | "select" | "pick" | "use"));
        return match (choosing, all.len()) {
            (true, 1) => Named::One(all[0].clone()),
            (true, n) if n > 1 => Named::Several(all.to_vec()),
            _ => Named::None,
        };
    }
    if hit.len() > 1 {
        if let Some(one) = by_colour(&w, &hit) {
            return Named::One(one);
        }
        return Named::Several(hit);
    }
    Named::One(hit.remove(0))
}

fn by_colour(said: &[String], among: &[Profile]) -> Option<Profile> {
    let colour = said.iter().find_map(|x| match x.as_str() {
        "grey" | "black" => Some("gray"),
        "violet" => Some("purple"),
        c @ ("gray" | "red" | "orange" | "yellow" | "green" | "teal" | "blue" | "purple" | "pink") => Some(c),
        _ => None,
    })?;
    let mut m = among.iter().filter(|p| p.color.is_some_and(|c| color_word(c) == colour));
    match (m.next(), m.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

/// What tells the choices apart, in words.
pub fn labels(among: &[Profile]) -> Vec<String> {
    let base: Vec<String> = among
        .iter()
        .map(|p| format!("{} ({}{})", p.name, p.color.map_or("no colour", color_word), if p.photo { ", with a photo" } else { "" }))
        .collect();
    base.iter().enumerate().map(|(i, l)| if base.iter().filter(|x| x.eq_ignore_ascii_case(l)).count() > 1 { format!("{l} number {}", i + 1) } else { l.clone() }).collect()
}

/// The user's answer in their own words: a colour, "the lowercase one", "the capital one".
pub fn answered(reply: &str, among: &[Profile]) -> Option<Profile> {
    let w = words(reply);
    if let Some(p) = by_colour(&w, among) {
        return Some(p);
    }
    let Some(lower) = crate::soundlike::case_word(reply) else {
        let names: Vec<&str> = among.iter().map(|p| p.name.as_str()).collect();
        return match crate::soundlike::best(reply, &names, crate::soundlike::ANSWER) {
            crate::soundlike::Best::Clear(i) => among.get(i).cloned(),
            _ => None,
        };
    };
    let mut m = among.iter().filter(|p| p.name.starts_with(char::is_lowercase) == lower);
    match (m.next(), m.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

/// The profile folder this job works in.
static JOB: Mutex<Option<String>> = Mutex::new(None);

pub fn set_job(dir: Option<String>) {
    *JOB.lock().unwrap_or_else(|e| e.into_inner()) = dir;
}

pub fn job() -> Option<String> {
    JOB.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(dir: &str, name: &str, color: (u8, u8, u8)) -> Profile {
        Profile { dir: dir.into(), name: name.into(), color: Some(color), photo: false }
    }
    fn two() -> Vec<Profile> {
        vec![p("Profile 20", "Robin", (0x31, 0x19, 0x16)), p("Profile 36", "robin", (0x1f, 0x20, 0x20))]
    }

    #[test]
    fn the_local_state_is_read() {
        let s = r#"{"profile":{"info_cache":{"Default":{"name":"Work","profile_highlight_color":-14737377,"is_using_default_avatar":false}}}}"#;
        assert_eq!(parse(s), vec![Profile { dir: "Default".into(), name: "Work".into(), color: Some((0x1f, 0x20, 0x1f)), photo: true }]);
        assert!(parse("not json").is_empty());
    }

    #[test]
    fn names_that_differ_in_case_are_told_apart_by_colour_or_asked_once() {
        let all = two();
        assert_eq!(named("On the second screen, open Chrome, choose the gray robin profile with the R in the middle", &all), Named::One(all[1].clone()));
        assert_eq!(named("open Chrome with the red Robin profile", &all), Named::One(all[0].clone()));
        assert_eq!(named("open Chrome and use the profile called robin", &all), Named::Several(all.clone()));
        assert_eq!(labels(&all), ["Robin (red)", "robin (gray)"]);
        assert_eq!(answered("the gray one", &all), Some(all[1].clone()));
        assert_eq!(answered("the lowercase one", &all), Some(all[1].clone()));
        assert_eq!(answered("that one", &all), None);
    }

    #[test]
    fn a_profile_name_heard_wrongly_is_found_and_capitals_decide_between_two() {
        let all = vec![p("Profile 1", "marlow finch", (0x31, 0x19, 0x16)), p("Profile 2", "Marlow Finch", (0x1f, 0x20, 0x20)), p("Profile 3", "Devlin", (0, 0, 200))];
        assert_eq!(named("open Chrome and choose the dev lynn profile", &all), Named::One(all[2].clone()));
        assert_eq!(named("open Chrome, choose the mallow pinch profile with all small", &all), Named::One(all[0].clone()));
        assert_eq!(named("open Chrome, choose the mallow pinch profile", &all), Named::Several(all[..2].to_vec()));
        assert_eq!(answered("mallow pinch, small letters", &all[..2]), Some(all[0].clone()));
        assert_eq!(answered("dev lynn", &all), Some(all[2].clone()));
    }

    #[test]
    fn only_a_command_about_chrome_profiles_counts() {
        let all = two();
        for c in ["open my robin profile on LinkedIn", "open Chrome and go to my profile on YouTube", "open Chrome", "open Chrome and edit the profile picture"] {
            assert_eq!(named(c, &all), Named::None, "{c}");
        }
        assert_eq!(named("open Chrome and choose the Bob profile", &all), Named::Several(all.clone()));
        assert_eq!(named("open Chrome and choose the Bob profile", &all[..1]), Named::One(all[0].clone()));
        assert_eq!(named("open Chrome and choose the Bob profile", &[]), Named::None);
    }
}
