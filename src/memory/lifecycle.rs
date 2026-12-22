//! Stage 6, lifecycle decay: scoring, archiving, deletion, condensing old episodes, caps.
//! Pure functions over the data; `Memory::maintain` applies them in the background, at most once a day.

use super::graph::Graph;
use super::time::{local_day, DAY};
use super::types::*;
use std::collections::BTreeMap;

pub const ARCHIVE_AFTER_DAYS: i64 = 90;
pub const DELETE_AFTER_ARCHIVE_DAYS: i64 = 30;
pub const CLOSED_KEEP_DAYS: i64 = 90;
pub const CONDENSE_AFTER_DAYS: i64 = 30;
pub const EPISODE_DAYS: i64 = 90;
pub const EPISODE_MAX: usize = 1000;
pub const MAINT_EVERY: i64 = DAY;

pub fn half_life_days(rel: &str) -> f32 {
    match rel {
        "relation" => 365.0,
        "lives_in" | "works_at" | "name" | "birthday" | "email" | "phone" => 180.0,
        "uses" | "likes" | "prefers" => 90.0,
        "current_project" => 45.0,
        _ => 60.0,
    }
}

pub fn last_touch(e: &Edge) -> i64 {
    e.created.max(e.confirmed).max(e.used_at)
}

/// Ranking multiplier 0.5 to 1.5 from recency (half-life per type), use and confirmation.
/// Asked facts only sink in ranking; they are never deleted by this module.
pub fn edge_weight(e: &Edge, now: i64) -> f32 {
    let age = ((now - last_touch(e)).max(0) as f32) / DAY as f32;
    let rec = 0.5f32.powf(age / half_life_days(&e.rel));
    let usef = ((1.0 + e.uses as f32).ln() / 11f32.ln()).min(1.0);
    let conf = if e.confirm_n > 0 || e.source == Source::Asked { 1.0 } else { 0.0 };
    0.5 + 0.55 * rec + 0.25 * usef + 0.2 * conf
}

pub fn howto_weight(h: &HowTo) -> f32 {
    let total = (h.success + h.failure) as f32;
    if total == 0.0 {
        1.0
    } else {
        0.6 + 0.8 * (h.success as f32 / total)
    }
}

pub fn episode_weight(ep: &Episode, now: i64) -> f32 {
    let age = ((now - ep.ts).max(0) as f32) / DAY as f32;
    0.6 + 0.8 * 0.5f32.powf(age / 14.0)
}

#[derive(Default, Debug, PartialEq)]
pub struct EdgePlan {
    pub archive: Vec<u64>,
    pub delete: Vec<u64>,
}

pub fn plan_edges(g: &Graph, now: i64) -> EdgePlan {
    let mut p = EdgePlan::default();
    for e in &g.edges {
        if let Some(to) = e.valid_to {
            if now - to >= CLOSED_KEEP_DAYS * DAY {
                p.delete.push(e.id);
            }
        } else if let Some(at) = e.archived {
            if now - at >= DELETE_AFTER_ARCHIVE_DAYS * DAY && e.source == Source::Extracted {
                p.delete.push(e.id);
            }
        } else if e.source == Source::Extracted && now - last_touch(e) >= ARCHIVE_AFTER_DAYS * DAY {
            p.archive.push(e.id);
        }
    }
    p
}

/// Condense episodes older than 30 days into one line per day and app, drop anything past 90 days, enforce the cap.
/// `new_id` hands out ids for the condensed lines.
pub fn condense_episodes(eps: Vec<Episode>, now: i64, mut new_id: impl FnMut() -> u64) -> Vec<Episode> {
    let mut keep = Vec::new();
    let mut groups: BTreeMap<(i64, String), Vec<Episode>> = BTreeMap::new();
    for e in eps {
        if now - e.ts >= EPISODE_DAYS * DAY {
            continue;
        }
        if e.summary || now - e.ts < CONDENSE_AFTER_DAYS * DAY {
            keep.push(e);
        } else {
            groups.entry((local_day(e.ts, e.tz), e.place.clone())).or_default().push(e);
        }
    }
    for ((_, place), g) in groups {
        let cnt = |o: Outcome| g.iter().filter(|e| e.outcome == o).count();
        let command = format!("{} jobs: {} done, {} failed, {} denied, {} stopped", g.len(), cnt(Outcome::Done), cnt(Outcome::Failed), cnt(Outcome::Denied), cnt(Outcome::Stopped));
        let first = &g[0];
        keep.push(Episode { v: 1, id: new_id(), ts: first.ts, tz: first.tz, command, outcome: Outcome::Done, result: String::new(), place, secs: g.iter().map(|e| e.secs).sum(), summary: true, count: g.len() as u32 });
    }
    keep.sort_by_key(|e| (e.ts, e.id));
    let n = keep.len();
    if n > EPISODE_MAX {
        keep.drain(..n - EPISODE_MAX);
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(id: u64, src: Source, touched_days_ago: i64, now: i64) -> Edge {
        let t = now - touched_days_ago * DAY;
        Edge { id, subj: 1, rel: "uses".into(), obj: Obj::Literal("x".into()), text: "t".into(), created: t, confirmed: t, confirm_n: 0, used_at: 0, uses: 0, valid_from: t, valid_to: None, source: src, confidence: 0.7, episode: None, archived: None }
    }

    #[test]
    fn extracted_archive_then_delete_asked_never() {
        let now = 1_000 * DAY;
        let mut g = Graph::new(0);
        g.edges.push(edge(10, Source::Extracted, 91, now));
        g.edges.push(edge(11, Source::Extracted, 10, now));
        g.edges.push(edge(12, Source::Asked, 5000, now));
        let p = plan_edges(&g, now);
        assert_eq!(p, EdgePlan { archive: vec![10], delete: vec![] });
        g.edge_mut(10).unwrap().archived = Some(now);
        assert!(plan_edges(&g, now + 29 * DAY).delete.is_empty());
        assert_eq!(plan_edges(&g, now + 30 * DAY).delete, vec![10]);
        assert!(!plan_edges(&g, now + 9999 * DAY).delete.contains(&12), "asked facts are never deleted automatically");
        assert!(!plan_edges(&g, now + 9999 * DAY).archive.contains(&12));
        // use or confirmation resets the clock
        let mut e = edge(13, Source::Extracted, 200, now);
        e.used_at = now - DAY;
        g.edges.push(e);
        assert!(!plan_edges(&g, now).archive.contains(&13));
    }

    #[test]
    fn closed_edges_kept_90_days() {
        let now = 1_000 * DAY;
        let mut g = Graph::new(0);
        let mut e = edge(10, Source::Asked, 400, now);
        e.valid_to = Some(now - 89 * DAY);
        g.edges.push(e.clone());
        assert!(plan_edges(&g, now).delete.is_empty());
        g.edges[0].valid_to = Some(now - 90 * DAY);
        assert_eq!(plan_edges(&g, now).delete, vec![10]);
    }

    #[test]
    fn weight_decays_with_half_life_and_asked_only_sinks() {
        let now = 1_000 * DAY;
        let fresh = edge_weight(&edge(1, Source::Extracted, 0, now), now);
        let old = edge_weight(&edge(1, Source::Extracted, 180, now), now);
        let asked_old = edge_weight(&edge(1, Source::Asked, 180, now), now);
        assert!(fresh > old && asked_old > old);
        assert!(old >= 0.5 && fresh <= 1.5);
        let mut used = edge(1, Source::Extracted, 180, now);
        used.uses = 10;
        assert!(edge_weight(&used, now) > old);
    }

    #[test]
    fn episodes_condense_per_day_and_app_then_expire() {
        let now = 1_000 * DAY;
        let mk = |id: u64, days_ago: i64, place: &str, o: Outcome| Episode { v: 1, id, ts: now - days_ago * DAY + 3600, tz: 0, command: format!("secret command {id}"), outcome: o, result: "r".into(), place: place.into(), secs: 10, summary: false, count: 1 };
        let eps = vec![mk(1, 40, "chrome.exe", Outcome::Done), mk(2, 40, "chrome.exe", Outcome::Failed), mk(3, 40, "notepad.exe", Outcome::Done), mk(4, 41, "chrome.exe", Outcome::Done), mk(5, 5, "chrome.exe", Outcome::Done), mk(6, 95, "chrome.exe", Outcome::Done)];
        let mut next = 100;
        let out = condense_episodes(eps, now, || {
            next += 1;
            next
        });
        let sums: Vec<&Episode> = out.iter().filter(|e| e.summary).collect();
        assert_eq!(sums.len(), 3, "day 40 chrome, day 40 notepad, day 41 chrome");
        let big = sums.iter().find(|e| e.count == 2).unwrap();
        assert!(big.command.starts_with("2 jobs: 1 done, 1 failed"));
        assert!(!out.iter().any(|e| e.command.contains("secret command 1")), "original text is gone after condensing");
        assert!(out.iter().any(|e| e.id == 5 && !e.summary), "recent episodes stay as they are");
        assert!(!out.iter().any(|e| e.id == 6), "older than 90 days is deleted");
    }

    #[test]
    fn episode_cap() {
        let now = 1_000 * DAY;
        let eps: Vec<Episode> = (0..1200).map(|i| Episode { v: 1, id: i, ts: now - 100 + i as i64, tz: 0, command: "c".into(), outcome: Outcome::Done, result: "".into(), place: "".into(), secs: 1, summary: false, count: 1 }).collect();
        let out = condense_episodes(eps, now, || 0);
        assert_eq!(out.len(), EPISODE_MAX);
        assert_eq!(out.last().unwrap().id, 1199);
    }
}
