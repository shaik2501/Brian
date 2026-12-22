//! Stage 3, consolidation: the knowledge graph. Entities with aliases, edges with validity and source.
//! Deduplication, entity resolution (certain matches only), contradictions (close the old edge and keep history,
//! or ask), and bounded multi-hop expansion that is safe against cycles.

use super::text::{content_tokens, sanitize};
use super::types::*;
use std::collections::{HashMap, HashSet};

pub const MAX_ENTITIES: usize = 1000;
pub const MAX_EDGES: usize = 5000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cardinality {
    Single,
    Multi,
    /// generic "X is Y": a second value may be another aspect, so ask
    Unclear,
}

const SINGLE: &[&str] = &["lives_in", "works_at", "current_project", "email", "phone", "birthday", "name", "age"];
const MULTI: &[&str] = &["uses", "likes", "prefers", "relation", "note", "knows", "visits"];

pub fn cardinality(rel: &str) -> Cardinality {
    if SINGLE.contains(&rel) {
        Cardinality::Single
    } else if MULTI.contains(&rel) {
        Cardinality::Multi
    } else if rel == "attr:is" {
        Cardinality::Unclear
    } else if rel.starts_with("attr:") {
        Cardinality::Single
    } else {
        Cardinality::Unclear
    }
}

#[derive(Clone)]
pub struct NewEdge {
    pub subj: u64,
    pub rel: String,
    pub obj: Obj,
    pub text: String,
    pub source: Source,
    pub confidence: f32,
    pub episode: Option<u64>,
}

#[derive(Clone)]
pub struct Conflict {
    pub old: u64,
    pub new: NewEdge,
    /// true when the old fact was explicitly asked and the new one was only understood
    pub asked_vs_extracted: bool,
}

pub enum AddResult {
    Added(u64),
    /// same fact again: confirmed, nothing new stored
    Confirmed(u64),
    /// single-valued relation: old edges closed (kept as history)
    Replaced { new: u64, closed: Vec<u64> },
    Ask(Conflict),
    Full,
}

#[derive(Clone, Default)]
pub struct Graph {
    pub entities: Vec<Entity>,
    pub edges: Vec<Edge>,
    pub next_id: u64,
    pub last_maint: i64,
}

pub fn key(s: &str) -> String {
    content_tokens(s).join(" ")
}

impl Graph {
    pub fn new(now: i64) -> Graph {
        let mut g = Graph { entities: vec![], edges: vec![], next_id: 2, last_maint: now };
        g.entities.push(Entity { id: USER_ID, kind: EntityKind::Person, name: "You".into(), aliases: vec![], created: now });
        g
    }
    pub fn from_file(f: GraphFile, now: i64) -> Graph {
        let mut g = Graph { entities: f.entities, edges: f.edges, next_id: f.next_id, last_maint: f.last_maint };
        if !g.entities.iter().any(|e| e.id == USER_ID) {
            g.entities.insert(0, Entity { id: USER_ID, kind: EntityKind::Person, name: "You".into(), aliases: vec![], created: now });
        }
        let max = g.entities.iter().map(|e| e.id).chain(g.edges.iter().map(|e| e.id)).max().unwrap_or(1);
        g.next_id = g.next_id.max(max + 1);
        g
    }
    pub fn to_file(&self) -> GraphFile {
        GraphFile { schema: 2, next_id: self.next_id, last_maint: self.last_maint, entities: self.entities.clone(), edges: self.edges.clone() }
    }
    pub fn nid(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }
    pub fn entity(&self, id: u64) -> Option<&Entity> {
        self.entities.iter().find(|e| e.id == id)
    }
    pub fn edge(&self, id: u64) -> Option<&Edge> {
        self.edges.iter().find(|e| e.id == id)
    }
    pub fn edge_mut(&mut self, id: u64) -> Option<&mut Edge> {
        self.edges.iter_mut().find(|e| e.id == id)
    }

    /// Entities whose name or alias is exactly this (case, accent and plural folded).
    pub fn find_exact(&self, name: &str) -> Vec<u64> {
        let k = key(name);
        if k.is_empty() {
            return vec![];
        }
        self.entities.iter().filter(|e| key(&e.name) == k || e.aliases.iter().any(|a| key(a) == k)).map(|e| e.id).collect()
    }

    /// Resolve or create. Merges only on a certain match: same folded name or alias, same kind.
    /// Returns (id, created).
    pub fn resolve(&mut self, name: &str, kind: EntityKind, alias: Option<&str>, now: i64) -> Option<(u64, bool)> {
        let name = sanitize(name, 60);
        if key(&name).is_empty() {
            return None;
        }
        let found = self.find_exact(&name).into_iter().find(|id| self.entity(*id).map(|e| e.kind == kind).unwrap_or(false));
        let (id, created) = match found {
            Some(id) => (id, false),
            None => {
                if self.entities.len() >= MAX_ENTITIES {
                    return None;
                }
                let id = self.nid();
                self.entities.push(Entity { id, kind, name, aliases: vec![], created: now });
                (id, true)
            }
        };
        if let Some(a) = alias {
            let a = sanitize(a, 40);
            if let Some(e) = self.entities.iter_mut().find(|e| e.id == id) {
                if !a.is_empty() && key(&a) != key(&e.name) && !e.aliases.iter().any(|x| key(x) == key(&a)) && e.aliases.len() < 8 {
                    e.aliases.push(a);
                }
            }
        }
        Some((id, created))
    }

    fn same_obj(&self, a: &Obj, b: &Obj) -> bool {
        match (a, b) {
            (Obj::Entity(x), Obj::Entity(y)) => x == y,
            (Obj::Literal(x), Obj::Literal(y)) => key(x) == key(y) && !key(x).is_empty() || x.to_lowercase() == y.to_lowercase(),
            _ => false,
        }
    }

    pub fn add(&mut self, n: NewEdge, now: i64) -> AddResult {
        let n = NewEdge { text: sanitize(&n.text, 240), rel: sanitize(&n.rel, 40), ..n };
        // 1. same fact again
        let olds: Vec<Edge> = match self.edges.iter().find(|e| e.active() && e.subj == n.subj && e.rel == n.rel && self.same_obj(&e.obj, &n.obj)) {
            Some(e) => {
                let id = e.id;
                let e = self.edge_mut(id).unwrap();
                e.confirmed = now;
                e.confirm_n += 1;
                if n.source == Source::Asked {
                    e.source = Source::Asked;
                }
                return AddResult::Confirmed(id);
            }
            None => self.edges.iter().filter(|e| e.active() && e.subj == n.subj && e.rel == n.rel).cloned().collect(),
        };
        // 2. contradictions
        let conflicting = !olds.is_empty() && cardinality(&n.rel) != Cardinality::Multi;
        if conflicting {
            let asked_old = olds.iter().find(|e| e.source == Source::Asked);
            if cardinality(&n.rel) == Cardinality::Unclear || (asked_old.is_some() && n.source == Source::Extracted) {
                let old = asked_old.unwrap_or(&olds[0]).id;
                return AddResult::Ask(Conflict { old, asked_vs_extracted: asked_old.is_some() && n.source == Source::Extracted, new: n });
            }
        }
        if self.edges.len() >= MAX_EDGES {
            return AddResult::Full;
        }
        let closed: Vec<u64> = if conflicting { olds.iter().map(|e| e.id).collect() } else { vec![] };
        for id in &closed {
            if let Some(e) = self.edge_mut(*id) {
                e.valid_to = Some(now);
            }
        }
        let id = self.insert(n, now);
        if closed.is_empty() {
            AddResult::Added(id)
        } else {
            AddResult::Replaced { new: id, closed }
        }
    }

    fn insert(&mut self, n: NewEdge, now: i64) -> u64 {
        let id = self.nid();
        self.edges.push(Edge {
            id,
            subj: n.subj,
            rel: n.rel,
            obj: n.obj,
            text: n.text,
            created: now,
            confirmed: now,
            confirm_n: 0,
            used_at: 0,
            uses: 0,
            valid_from: now,
            valid_to: None,
            source: n.source,
            confidence: n.confidence,
            episode: n.episode,
            archived: None,
        });
        id
    }

    /// Answer to a conflict question: replace (close the old, keep history) or keep both.
    pub fn resolve_conflict(&mut self, c: Conflict, replace: bool, now: i64) -> Option<u64> {
        if self.edges.len() >= MAX_EDGES {
            return None;
        }
        if replace {
            let ids: Vec<u64> = self.edges.iter().filter(|e| e.active() && e.subj == c.new.subj && e.rel == c.new.rel).map(|e| e.id).collect();
            for id in ids {
                if let Some(e) = self.edge_mut(id) {
                    e.valid_to = Some(now);
                }
            }
        }
        Some(self.insert(c.new, now))
    }

    /// Undo of an add: remove the new edge and reopen the ones it closed.
    pub fn undo_add(&mut self, new: u64, closed: &[u64]) {
        self.edges.retain(|e| e.id != new);
        for id in closed {
            if let Some(e) = self.edge_mut(*id) {
                e.valid_to = None;
            }
        }
        self.prune_orphans();
    }

    /// Everything said about (subject, relation), newest last: current value and closed history.
    pub fn history(&self, subj: u64, rel: &str) -> Vec<&Edge> {
        let mut v: Vec<&Edge> = self.edges.iter().filter(|e| e.subj == subj && e.rel == rel).collect();
        v.sort_by_key(|e| e.valid_from);
        v
    }

    /// Entities with no edge and no explicit alias are dropped (the user entity stays).
    pub fn prune_orphans(&mut self) {
        let used: HashSet<u64> = self.edges.iter().flat_map(|e| [Some(e.subj), if let Obj::Entity(o) = e.obj { Some(o) } else { None }]).flatten().collect();
        self.entities.retain(|e| e.id == USER_ID || used.contains(&e.id));
    }

    /// Remove an entity with its aliases, every edge that touches it, and then orphans.
    pub fn remove_entity(&mut self, id: u64) -> usize {
        if id == USER_ID {
            return 0;
        }
        let before = self.edges.len();
        self.edges.retain(|e| e.subj != id && e.obj != Obj::Entity(id));
        self.entities.retain(|e| e.id != id);
        self.prune_orphans();
        before - self.edges.len()
    }

    pub fn remove_edge(&mut self, id: u64) -> bool {
        let n = self.edges.len();
        self.edges.retain(|e| e.id != id);
        let removed = self.edges.len() != n;
        if removed {
            self.prune_orphans();
        }
        removed
    }

    /// Active edges touching a set of seed entities, expanded `hops` times (1 or 2) with limits.
    /// A visited set makes cycles harmless. Returns (edge id, hop) in discovery order.
    pub fn expand(&self, seeds: &[u64], hops: usize, per_hop: &[usize]) -> Vec<(u64, usize)> {
        let mut by_ent: HashMap<u64, Vec<&Edge>> = HashMap::new();
        for e in self.edges.iter().filter(|e| e.active()) {
            by_ent.entry(e.subj).or_default().push(e);
            if let Obj::Entity(o) = e.obj {
                by_ent.entry(o).or_default().push(e);
            }
        }
        let mut seen_e: HashSet<u64> = HashSet::new();
        let mut seen_n: HashSet<u64> = seeds.iter().copied().collect();
        let mut frontier: Vec<u64> = seeds.to_vec();
        let mut out = Vec::new();
        for h in 0..hops {
            let limit = per_hop.get(h).copied().unwrap_or(4);
            let mut next = Vec::new();
            let mut taken = 0;
            'outer: for n in &frontier {
                for e in by_ent.get(n).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if !seen_e.insert(e.id) {
                        continue;
                    }
                    if taken >= limit {
                        break 'outer;
                    }
                    taken += 1;
                    out.push((e.id, h + 1));
                    for end in [Some(e.subj), if let Obj::Entity(o) = e.obj { Some(o) } else { None }].into_iter().flatten() {
                        if seen_n.insert(end) {
                            next.push(end);
                        }
                    }
                }
            }
            frontier = next;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ne(subj: u64, rel: &str, obj: Obj, text: &str, src: Source) -> NewEdge {
        NewEdge { subj, rel: rel.into(), obj, text: text.into(), source: src, confidence: 0.8, episode: None }
    }

    #[test]
    fn resolve_merges_only_certain_matches() {
        let mut g = Graph::new(0);
        let (a, c1) = g.resolve("Sam", EntityKind::Person, Some("brother"), 1).unwrap();
        let (b, c2) = g.resolve("sam", EntityKind::Person, None, 2).unwrap();
        assert!(c1 && !c2 && a == b);
        let (c, c3) = g.resolve("Sam Khan", EntityKind::Person, None, 3).unwrap();
        assert!(c3 && c != a, "a longer name is not a certain match");
        assert_eq!(g.find_exact("my brother"), vec![a], "alias lookup folds my/the");
        let (d, _) = g.resolve("Sam", EntityKind::App, None, 4).unwrap();
        assert_ne!(d, a, "other kind is a different entity");
    }

    #[test]
    fn single_valued_closes_old_and_keeps_history() {
        let mut g = Graph::new(0);
        let (pune, _) = g.resolve("Pune", EntityKind::Place, None, 1).unwrap();
        let (delhi, _) = g.resolve("Delhi", EntityKind::Place, None, 1).unwrap();
        assert!(matches!(g.add(ne(USER_ID, "lives_in", Obj::Entity(delhi), "You live in Delhi", Source::Asked), 10), AddResult::Added(_)));
        let r = g.add(ne(USER_ID, "lives_in", Obj::Entity(pune), "You live in Pune", Source::Asked), 20);
        let AddResult::Replaced { new, closed } = r else { panic!("expected replace") };
        assert_eq!(closed.len(), 1);
        assert_eq!(g.edge(closed[0]).unwrap().valid_to, Some(20));
        assert!(g.edge(new).unwrap().active());
        let h = g.history(USER_ID, "lives_in");
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].text, "You live in Delhi", "history is readable");
    }

    #[test]
    fn multi_valued_adds_and_duplicates_confirm() {
        let mut g = Graph::new(0);
        let (w, _) = g.resolve("WhatsApp", EntityKind::App, None, 1).unwrap();
        let (s, _) = g.resolve("Slack", EntityKind::App, None, 1).unwrap();
        assert!(matches!(g.add(ne(USER_ID, "uses", Obj::Entity(w), "You use WhatsApp", Source::Extracted), 1), AddResult::Added(_)));
        assert!(matches!(g.add(ne(USER_ID, "uses", Obj::Entity(s), "You use Slack", Source::Extracted), 2), AddResult::Added(_)));
        let AddResult::Confirmed(id) = g.add(ne(USER_ID, "uses", Obj::Entity(w), "You use WhatsApp", Source::Asked), 3) else { panic!() };
        let e = g.edge(id).unwrap();
        assert_eq!((e.confirm_n, e.confirmed, e.source), (1, 3, Source::Asked), "asking again upgrades the source");
        assert_eq!(g.edges.len(), 2);
    }

    #[test]
    fn asked_vs_extracted_conflict_always_asks() {
        let mut g = Graph::new(0);
        g.add(ne(USER_ID, "lives_in", Obj::Literal("Delhi".into()), "You live in Delhi", Source::Asked), 1);
        let r = g.add(ne(USER_ID, "lives_in", Obj::Literal("Pune".into()), "You live in Pune", Source::Extracted), 2);
        let AddResult::Ask(c) = r else { panic!("must ask") };
        assert!(c.asked_vs_extracted);
        assert_eq!(g.edges.iter().filter(|e| e.active()).count(), 1, "nothing changed yet");
        let id = g.resolve_conflict(c, true, 3).unwrap();
        assert!(g.edge(id).unwrap().active());
        assert_eq!(g.edges.iter().filter(|e| e.active()).count(), 1);
        // extracted old + extracted new: replaced silently
        let mut g = Graph::new(0);
        g.add(ne(USER_ID, "works_at", Obj::Literal("Acme".into()), "You work at Acme", Source::Extracted), 1);
        assert!(matches!(g.add(ne(USER_ID, "works_at", Obj::Literal("Beta".into()), "You work at Beta", Source::Extracted), 2), AddResult::Replaced { .. }));
    }

    #[test]
    fn unclear_relation_asks_and_keep_both_works() {
        let mut g = Graph::new(0);
        let (s, _) = g.resolve("Sam", EntityKind::Person, None, 1).unwrap();
        g.add(ne(s, "attr:is", Obj::Literal("tall".into()), "Sam is tall", Source::Asked), 1);
        let AddResult::Ask(c) = g.add(ne(s, "attr:is", Obj::Literal("a doctor".into()), "Sam is a doctor", Source::Asked), 2) else { panic!() };
        g.resolve_conflict(c, false, 3).unwrap();
        assert_eq!(g.edges.iter().filter(|e| e.active()).count(), 2);
    }

    #[test]
    fn undo_reopens_closed_edges() {
        let mut g = Graph::new(0);
        g.add(ne(USER_ID, "lives_in", Obj::Literal("Delhi".into()), "You live in Delhi", Source::Extracted), 1);
        let AddResult::Replaced { new, closed } = g.add(ne(USER_ID, "lives_in", Obj::Literal("Pune".into()), "You live in Pune", Source::Extracted), 2) else { panic!() };
        g.undo_add(new, &closed);
        let act: Vec<_> = g.edges.iter().filter(|e| e.active()).collect();
        assert_eq!(act.len(), 1);
        assert_eq!(act[0].text, "You live in Delhi");
    }

    #[test]
    fn expansion_is_bounded_and_cycle_safe() {
        let mut g = Graph::new(0);
        let ids: Vec<u64> = ["Alpha", "Beta", "Gamma", "Delta"].iter().map(|n| g.resolve(n, EntityKind::Thing, None, 0).unwrap().0).collect();
        for (i, j) in [(0, 1), (1, 2), (2, 0), (2, 3)] {
            g.add(ne(ids[i], "knows", Obj::Entity(ids[j]), &format!("{i}-{j}"), Source::Asked), 0);
        }
        let one = g.expand(&[ids[0]], 1, &[10]);
        assert_eq!(one.len(), 2, "hop 1 sees A-B and C-A");
        let two = g.expand(&[ids[0]], 2, &[10, 10]);
        assert_eq!(two.len(), 4, "hop 2 reaches B-C and C-D once each despite the cycle");
        let mut seen = HashSet::new();
        assert!(two.iter().all(|(e, _)| seen.insert(*e)));
        assert_eq!(g.expand(&[ids[0]], 2, &[1, 1]).len(), 2, "per-hop limits");
    }

    #[test]
    fn remove_entity_takes_aliases_and_dangling_edges() {
        let mut g = Graph::new(0);
        let (s, _) = g.resolve("Sam", EntityKind::Person, Some("brother"), 0).unwrap();
        let (w, _) = g.resolve("WhatsApp", EntityKind::App, None, 0).unwrap();
        g.add(ne(s, "uses", Obj::Entity(w), "Sam uses WhatsApp", Source::Asked), 0);
        g.add(ne(USER_ID, "likes", Obj::Entity(s), "You like Sam", Source::Asked), 0);
        assert_eq!(g.remove_entity(s), 2);
        assert!(g.find_exact("brother").is_empty());
        assert!(g.entity(w).is_none(), "orphaned entity dropped");
        assert!(g.entity(USER_ID).is_some());
    }

    #[test]
    fn caps_hold() {
        let mut g = Graph::new(0);
        for i in 0..MAX_EDGES {
            assert!(matches!(g.add(ne(USER_ID, "note", Obj::Literal(format!("n{i}")), &format!("n{i}"), Source::Asked), 0), AddResult::Added(_)));
        }
        assert!(matches!(g.add(ne(USER_ID, "note", Obj::Literal("one more".into()), "x", Source::Asked), 0), AddResult::Full));
    }
}
