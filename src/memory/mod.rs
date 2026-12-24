//! Brian's memory: short-term (RAM), episodic (what we did), a knowledge graph of facts, and how-tos.
//! Local, free, no database. Memory is data and never permission.
//!
//! Pipeline (one file per stage): ingest -> extract -> graph (consolidation) -> store -> retrieve -> lifecycle.
//! This file is the facade that wires the stages together: `Memory`.

pub mod extract;
pub mod graph;
pub mod ingest;
pub mod lifecycle;
pub mod parser;
pub mod retrieve;
pub mod secrets;
pub mod short;
pub mod store;
pub mod text;
pub mod time;
pub mod types;
pub mod vectors;

#[cfg(test)]
mod tests;

pub use extract::Proposal;
pub use ingest::{Event, JobFinished, Kind, UiAction, UiEvent, UserCommand, UserSource};
pub use short::ShortView;
pub use time::Now;
pub use types::*;
pub use vectors::{Api, Embedder, FakeEmbedder, HttpEmbedder};

use extract::{CObj, Candidate};
use graph::{AddResult, Conflict, Graph, NewEdge};
use parser::{Parsed, Pick};
use retrieve::{Index, Inputs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use store::{Job, Loaded, Writer};
use text::{content_tokens, fmt_clip, sanitize};
use time::{fmt_day, local_day, DAY};
use vectors::{fnv, VKey, VecStore};

/// The embedding of a query may take at most this long; after that recall falls back to keyword + graph.
pub const QUERY_EMBED_BUDGET: Duration = Duration::from_millis(150);
pub const MAX_HOWTOS: usize = 200;
pub const MAX_VECTORS: usize = 12_000;
const PENDING_TTL: Duration = Duration::from_secs(120);

/// What `handle` tells the caller.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// not a memory command: carry on with the normal path
    NotMemory,
    /// answered locally: show and speak this, no model call
    Say(String),
    /// a question for the user; the next utterance goes to `handle` first
    Ask(String),
}

/// A short message for the UI. `question` notices are waiting for an answer ("replace", "keep both", "cancel").
#[derive(Clone)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    pub question: bool,
    new_edge: Option<u64>,
    closed: Vec<u64>,
}
impl std::fmt::Debug for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Notice#{}", self.id)
    }
}

#[derive(Clone, Debug)]
pub struct PromptContext {
    /// short-term block then long-term block, ready to append to the user message ("" when nothing)
    pub text: String,
    /// the how-to that is in the prompt: pass it back in `JobFinished::howto_used`
    pub howto: Option<u64>,
    pub used_vectors: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub short: usize,
    pub entities: usize,
    pub facts: usize,
    pub closed: usize,
    pub archived: usize,
    pub howtos: usize,
    pub episodes: usize,
    pub vectors: usize,
    pub unembedded: usize,
    pub bytes_on_disk: u64,
}

#[derive(Clone)]
pub struct FactGroup {
    pub entity: Entity,
    pub current: Vec<Edge>,
    pub history: Vec<Edge>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaintReport {
    pub ran: bool,
    pub archived: usize,
    pub deleted: usize,
    pub condensed: usize,
    pub why_not: Option<String>,
}

#[derive(Clone)]
enum Target {
    Entity(u64),
    Edge(u64),
    HowTo(u64),
}

enum Pending {
    ForgetAll,
    Choose(Vec<Target>),
    Conflict(Conflict),
    ReplaceHowTo(HowTo),
}

#[derive(Clone, Copy)]
enum Saved {
    Edge(u64),
    HowTo(u64),
}

struct LastJob {
    command: String,
    steps: Vec<String>,
}

#[derive(Default)]
struct Dirty {
    graph: bool,
    howtos: bool,
    eps: bool,
    vectors: bool,
    scrub: bool,
    append: Vec<Vec<u8>>,
}

struct Config {
    enabled: bool,
    episodic: bool,
    extract: bool,
}

struct Inner {
    cfg: Config,
    short: short::ShortTerm,
    graph: Graph,
    howtos: Vec<HowTo>,
    eps: Vec<Episode>,
    idx: Index,
    vecs: VecStore,
    pending: Option<(Pending, std::time::Instant)>,
    last_job: Option<LastJob>,
    skip_episode: bool,
    busy: bool,
    /// the last job ended (or memory was opened)
    quiet_since: std::time::Instant,
    last_saved: Option<Saved>,
    notices: Vec<Notice>,
    undo_log: Vec<Notice>,
    dirty: Dirty,
}

impl Inner {
    fn reindex(&mut self) {
        self.idx = retrieve::build_index(&self.graph, &self.howtos, &self.eps);
    }
    /// records that a search can find
    fn stored(&self) -> usize {
        self.graph.edges.iter().filter(|e| e.active()).count() + self.howtos.len() + self.eps.len()
    }
}

pub struct Memory {
    inner: Mutex<Inner>,
    writer: Writer,
    dir: PathBuf,
    notes: Vec<String>,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn episodes_bytes(eps: &[Episode]) -> Vec<u8> {
    let mut b = Vec::new();
    for e in eps {
        if let Ok(l) = serde_json::to_vec(e) {
            b.extend(l);
            b.push(b'\n');
        }
    }
    b
}

fn contains_ci(hay: &[u8], needle: &str) -> bool {
    let (h, n) = (String::from_utf8_lossy(hay).to_lowercase(), needle.to_lowercase());
    !n.is_empty() && h.contains(&n)
}

impl Memory {
    // ------------------------------------------------------------------ open / files

    /// `memory` folder beside brian.exe.
    pub fn default_dir() -> PathBuf {
        std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("memory"))).unwrap_or_else(|| PathBuf::from("memory"))
    }

    /// Loads everything. A damaged file is set aside (never overwritten) and Brian still starts; see `load_notes`.
    pub fn open(dir: PathBuf, now: &Now) -> Memory {
        let _ = std::fs::create_dir_all(&dir);
        let mut notes = Vec::new();
        let writer = Writer::start();
        let mut dirty = Dirty::default();
        let gp = dir.join("facts.json");
        let graph = match store::load_json::<GraphFile>(&gp, 2, now.unix, &mut notes) {
            Loaded::Value(f) => Graph::from_file(f, now.unix),
            Loaded::Restored(f) => {
                dirty.graph = true;
                Graph::from_file(f, now.unix)
            }
            Loaded::Missing | Loaded::Empty => Graph::new(now.unix),
        };
        let hp = dir.join("howtos.json");
        let howtos = match store::load_json::<HowToFile>(&hp, 1, now.unix, &mut notes) {
            Loaded::Value(f) => f.howtos,
            Loaded::Restored(f) => {
                dirty.howtos = true;
                f.howtos
            }
            _ => vec![],
        };
        let ep = dir.join("episodes.jsonl");
        let (mut eps, bad) = store::load_lines::<Episode>(&ep, now.unix, &mut notes);
        let before = eps.len();
        eps.retain(|e| now.unix - e.ts < lifecycle::EPISODE_DAYS * DAY);
        if eps.len() > lifecycle::EPISODE_MAX {
            let n = eps.len() - lifecycle::EPISODE_MAX;
            eps.drain(..n);
        }
        if bad || eps.len() != before {
            dirty.eps = true;
        }
        let vecs = match std::fs::read(dir.join("vectors.bin")) {
            Ok(b) => VecStore::from_bytes(&b).unwrap_or_else(|| {
                notes.push("vectors.bin was damaged; Brian will rebuild it (the text is the source of truth).".into());
                dirty.vectors = true;
                VecStore::default()
            }),
            Err(_) => VecStore::default(),
        };
        let mut inner = Inner {
            cfg: Config { enabled: true, episodic: true, extract: true },
            short: short::ShortTerm::default(),
            idx: Index::default(),
            graph,
            howtos,
            eps,
            vecs,
            pending: None,
            last_job: None,
            skip_episode: false,
            busy: false,
            quiet_since: std::time::Instant::now(),
            last_saved: None,
            notices: vec![],
            undo_log: vec![],
            dirty,
        };
        inner.reindex();
        let m = Memory { inner: Mutex::new(inner), writer, dir, notes };
        {
            let mut g = lock(&m.inner);
            m.commit(&mut g);
        }
        m
    }

    pub fn open_default(now: &Now) -> Memory {
        Memory::open(Memory::default_dir(), now)
    }

    /// Plain sentences about files that were damaged, restored or set aside at start-up.
    pub fn load_notes(&self) -> &[String] {
        &self.notes
    }
    pub fn write_error(&self) -> Option<String> {
        self.writer.last_error()
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// Wait until everything queued is on disk (exit, tests).
    pub fn flush(&self) {
        {
            let mut g = lock(&self.inner);
            g.dirty.graph = true;
            self.commit(&mut g);
        }
        self.writer.flush();
    }

    fn commit(&self, i: &mut Inner) {
        let d = std::mem::take(&mut i.dirty);
        let write = |name: &str, data: Vec<u8>| {
            let path = self.dir.join(name);
            self.writer.send(if d.scrub { Job::Scrub { path, data } } else { Job::Write { path, data } });
        };
        if d.graph {
            write("facts.json", serde_json::to_vec_pretty(&i.graph.to_file()).unwrap_or_default());
        }
        if d.howtos {
            write("howtos.json", serde_json::to_vec_pretty(&HowToFile { schema: 1, howtos: i.howtos.clone() }).unwrap_or_default());
        }
        if d.eps {
            write("episodes.jsonl", episodes_bytes(&i.eps));
        } else {
            for line in d.append {
                self.writer.send(Job::Append { path: self.dir.join("episodes.jsonl"), line });
            }
        }
        if d.vectors {
            write("vectors.bin", i.vecs.to_bytes());
        }
    }

    /// Delete set-aside copies that still contain a forgotten word.
    fn scrub_aside(&self, term: &str) {
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.contains(".corrupt-") && std::fs::read(e.path()).map(|b| contains_ci(&b, term)).unwrap_or(false) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    // ------------------------------------------------------------------ switches

    pub fn set_enabled(&self, on: bool) {
        lock(&self.inner).cfg.enabled = on;
    }
    pub fn enabled(&self) -> bool {
        lock(&self.inner).cfg.enabled
    }
    pub fn set_episodic(&self, on: bool) {
        lock(&self.inner).cfg.episodic = on;
    }
    pub fn episodic(&self) -> bool {
        lock(&self.inner).cfg.episodic
    }
    pub fn set_extract_facts(&self, on: bool) {
        lock(&self.inner).cfg.extract = on;
    }
    pub fn extract_facts(&self) -> bool {
        lock(&self.inner).cfg.extract
    }

    // ------------------------------------------------------------------ jobs

    /// Call when a job starts: clears the "don't remember this one" flag and marks Brian busy (no maintenance now).
    pub fn begin_job(&self) {
        let mut g = lock(&self.inner);
        g.skip_episode = false;
        g.busy = true;
    }

    /// Stage 1 entry for a finished job. Never blocks on the disk.
    pub fn finish_job(&self, job: JobFinished, now: &Now) {
        self.ingest(Event::JobFinished(job), now);
    }

    fn on_job_finished(&self, i: &mut Inner, j: JobFinished, now: &Now) {
        i.busy = false;
        i.quiet_since = std::time::Instant::now();
        if !i.cfg.enabled {
            i.skip_episode = false;
            return;
        }
        if j.outcome != Outcome::Stopped {
            i.short.remember(&j.command, &j.result, &j.place, &j.notes, now.mono);
        }
        if j.outcome == Outcome::Done && !j.command.trim().is_empty() {
            i.last_job = Some(LastJob { command: sanitize(&j.command, 300), steps: j.steps.iter().map(|s| sanitize(s, 160)).collect() });
        }
        if let Some(id) = j.howto_used {
            if let Some(h) = i.howtos.iter_mut().find(|h| h.id == id) {
                match j.outcome {
                    Outcome::Done => h.success += 1,
                    Outcome::Failed => h.failure += 1,
                    _ => {}
                }
                h.used_at = now.unix;
                i.dirty.howtos = true;
            }
        }
        if i.cfg.episodic && !i.skip_episode && !j.command.trim().is_empty() {
            let id = i.graph.nid();
            let ep = ingest::clean_episode(&j, id, now);
            if let Ok(mut l) = serde_json::to_vec(&ep) {
                l.push(b'\n');
                i.dirty.append.push(l);
            }
            i.idx.p.add(retrieve::episode_doc(&ep));
            i.eps.push(ep);
            if i.eps.len() > lifecycle::EPISODE_MAX {
                let n = i.eps.len() - lifecycle::EPISODE_MAX;
                i.eps.drain(..n);
                i.dirty.eps = true;
                i.reindex();
            }
        }
        i.skip_episode = false;
    }

    // ------------------------------------------------------------------ the one door

    pub fn ingest(&self, ev: Event, now: &Now) -> Reply {
        let mut g = lock(&self.inner);
        let i = &mut *g;
        let r = match ev {
            Event::Command(c) => self.on_command(i, c, now),
            Event::JobFinished(j) => {
                self.on_job_finished(i, j, now);
                Reply::NotMemory
            }
            Event::ExplicitRemember { cmd: _, text } => self.save_explicit(i, &text, now),
            Event::Ui(_, ev) => match self.on_ui(i, ev, now) {
                Ok(s) | Err(s) => Reply::Say(s),
            },
        };
        self.commit(i);
        r
    }

    /// The user's own command, before it goes anywhere else. Memory commands are answered here; every other command
    /// returns `NotMemory` (and may quietly save a clear statement of fact: see `take_notices`).
    pub fn handle(&self, cmd: &UserCommand, now: &Now) -> Reply {
        self.ingest(Event::Command(cmd), now)
    }

    fn on_command(&self, i: &mut Inner, cmd: &UserCommand, now: &Now) -> Reply {
        let text = cmd.as_str();
        if let Some((p, at)) = i.pending.take() {
            if now.mono.saturating_duration_since(at) <= PENDING_TTL || at > now.mono {
                if let Some(r) = self.answer_pending(i, p, text, now) {
                    return r;
                }
            }
        }
        let parsed = parser::parse(text);
        if parsed == Parsed::NotMemory {
            if i.cfg.enabled && i.cfg.extract {
                self.auto_extract(i, text, now);
            }
            return Reply::NotMemory;
        }
        if !i.cfg.enabled {
            return Reply::Say("Memory is turned off. You can turn it on in Settings > Memory.".into());
        }
        match parsed {
            Parsed::NotMemory => Reply::NotMemory,
            Parsed::RememberFact(t) => self.save_explicit(i, &t, now),
            Parsed::RememberHowTo { name } => self.save_howto(i, name, now),
            Parsed::Recall { topic } => self.recall_voice(i, topic, now),
            Parsed::History(spec) => self.history(i, &spec, now),
            Parsed::LastTime(t) => self.last_time(i, &t, now),
            Parsed::ForgetTopic(t) => self.forget_topic(i, &t, now),
            Parsed::ForgetThat => self.forget_that(i),
            Parsed::ForgetEverything => {
                i.pending = Some((Pending::ForgetAll, now.mono));
                Reply::Ask("This deletes every fact, how-to and job record. Say yes to confirm, or no to keep them.".into())
            }
            Parsed::ForgetRecent => {
                i.short.forget();
                Reply::Say("Forgot the recent tasks.".into())
            }
            Parsed::SkipEpisode => {
                i.skip_episode = true;
                Reply::Say("Okay, I won't record this job.".into())
            }
        }
    }

    fn answer_pending(&self, i: &mut Inner, p: Pending, text: &str, now: &Now) -> Option<Reply> {
        match p {
            Pending::ForgetAll => match parser::yes_no(text)? {
                true => {
                    for k in [Kind::Facts, Kind::HowTos, Kind::Episodes, Kind::Short] {
                        self.delete_all_kind(i, k);
                    }
                    Some(Reply::Say("Done. I forgot everything I had saved.".into()))
                }
                false => Some(Reply::Say("Okay, I kept everything.".into())),
            },
            Pending::Choose(list) => {
                let r = match parser::parse_pick(text, list.len())? {
                    Pick::None => "Okay, I forgot nothing.".to_string(),
                    Pick::One(n) => self.forget_target(i, &list[n]),
                    Pick::All => list.iter().map(|t| self.forget_target(i, t)).collect::<Vec<_>>().join(" "),
                };
                Some(Reply::Say(r))
            }
            Pending::Conflict(c) => {
                let low = text.to_lowercase();
                let w: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
                let has = |s: &str| w.contains(&s);
                let choice = if has("both") || (has("keep") && has("both")) || has("add") || has("separate") {
                    Some(false)
                } else if has("replace") || has("update") || has("new") || (has("yes") && !has("no")) {
                    Some(true)
                } else if has("cancel") || has("no") || has("old") || has("never") || has("stop") {
                    return Some(Reply::Say("Okay, I changed nothing.".into()));
                } else {
                    None
                }?;
                let text = c.new.text.clone();
                match i.graph.resolve_conflict(c, choice, now.unix) {
                    Some(id) => {
                        i.last_saved = Some(Saved::Edge(id));
                        i.dirty.graph = true;
                        i.reindex();
                        Some(Reply::Say(format!("Saved: {text}")))
                    }
                    None => Some(Reply::Say("Memory is full, so I could not save that.".into())),
                }
            }
            Pending::ReplaceHowTo(h) => match parser::yes_no(text)? {
                true => {
                    if let Some(old) = i.howtos.iter_mut().find(|x| x.id == h.id) {
                        *old = h;
                    }
                    i.dirty.howtos = true;
                    i.reindex();
                    Some(Reply::Say("Replaced the how-to.".into()))
                }
                false => Some(Reply::Say("Okay, I kept the old how-to.".into())),
            },
        }
    }

    // ------------------------------------------------------------------ facts (consolidation glue)

    fn add_candidate(&self, i: &mut Inner, c: &Candidate, source: Source, now: &Now) -> Result<(AddResult, String), String> {
        let g = &mut i.graph;
        let subj = match &c.subject {
            None => USER_ID,
            Some(e) => g.resolve(&e.name, e.kind, c.subject_alias.as_deref(), now.unix).ok_or("I couldn't make sense of that name, or the memory is full.")?.0,
        };
        let obj = match &c.obj {
            CObj::Ent(e) => Obj::Entity(g.resolve(&e.name, e.kind, None, now.unix).ok_or("I couldn't make sense of that name, or the memory is full.")?.0),
            CObj::Lit(s) => Obj::Literal(sanitize(s, 160)),
        };
        let r = g.add(NewEdge { subj, rel: c.rel.clone(), obj, text: c.text.clone(), source, confidence: if source == Source::Asked { 1.0 } else { 0.7 }, episode: None }, now.unix);
        i.dirty.graph = true;
        i.reindex();
        Ok((r, sanitize(&c.text, 240)))
    }

    fn conflict_question(&self, i: &Inner, c: &Conflict) -> String {
        let old = i.graph.edge(c.old).map(|e| e.text.clone()).unwrap_or_default();
        if c.asked_vs_extracted {
            format!("You told me \"{old}\". Now I understood \"{}\". Should the new one replace it? Say replace, keep both, or cancel.", c.new.text)
        } else {
            format!("I already have \"{old}\". Does \"{}\" replace it, or are both true? Say replace, keep both, or cancel.", c.new.text)
        }
    }

    fn save_explicit(&self, i: &mut Inner, text: &str, now: &Now) -> Reply {
        let t = match ingest::clean_text(text, 240) {
            Ok(t) => t,
            Err(e) => return Reply::Say(e),
        };
        let cand = extract::parse_explicit(&t);
        match self.add_candidate(i, &cand, Source::Asked, now) {
            Err(e) => Reply::Say(e),
            Ok((AddResult::Added(id), t)) => {
                i.last_saved = Some(Saved::Edge(id));
                Reply::Say(format!("Saved: {t}"))
            }
            Ok((AddResult::Confirmed(id), _)) => {
                i.last_saved = Some(Saved::Edge(id));
                Reply::Say("I already knew that. I marked it as confirmed.".into())
            }
            Ok((AddResult::Replaced { new, closed }, t)) => {
                i.last_saved = Some(Saved::Edge(new));
                let old: Vec<String> = closed.iter().filter_map(|id| i.graph.edge(*id)).map(|e| e.text.clone()).collect();
                Reply::Say(format!("Saved: {t}. It replaces \"{}\"; I keep the old one as history.", old.join("; ")))
            }
            Ok((AddResult::Ask(c), _)) => {
                let q = self.conflict_question(i, &c);
                i.pending = Some((Pending::Conflict(c), now.mono));
                Reply::Ask(q)
            }
            Ok((AddResult::Full, _)) => Reply::Say("Memory is full. Delete something in Settings > Memory first.".into()),
        }
    }

    fn push_notice(&self, i: &mut Inner, text: String, question: bool, new_edge: Option<u64>, closed: Vec<u64>) {
        let id = i.graph.nid();
        let n = Notice { id, text, question, new_edge, closed };
        i.notices.push(n.clone());
        if !question {
            i.undo_log.push(n);
            if i.undo_log.len() > 20 {
                i.undo_log.remove(0);
            }
        }
    }

    fn auto_extract(&self, i: &mut Inner, text: &str, now: &Now) {
        for c in extract::extract_auto(text) {
            self.apply_extracted(i, &c, now);
        }
    }

    fn apply_extracted(&self, i: &mut Inner, c: &Candidate, now: &Now) {
        if secrets::refuse_reason(&c.text).is_some() || extract::is_sensitive(&c.text) {
            return;
        }
        match self.add_candidate(i, c, Source::Extracted, now) {
            Ok((AddResult::Added(id), t)) => self.push_notice(i, format!("Saved: {t}"), false, Some(id), vec![]),
            Ok((AddResult::Replaced { new, closed }, t)) => self.push_notice(i, format!("Saved: {t} (the old one is kept as history)"), false, Some(new), closed),
            Ok((AddResult::Confirmed(_), _)) => {}
            Ok((AddResult::Ask(cf), _)) => {
                let q = self.conflict_question(i, &cf);
                i.pending = Some((Pending::Conflict(cf), now.mono));
                self.push_notice(i, q, true, None, vec![]);
            }
            _ => {}
        }
    }

    /// The model may return a proposed fact in its normal reply. It is kept only when its subject and value occur in
    /// the user's own command (and the clause is a plain statement). Returns true when a fact was saved.
    pub fn propose_fact(&self, cmd: &UserCommand, p: &Proposal, now: &Now) -> bool {
        let mut g = lock(&self.inner);
        let i = &mut *g;
        if !i.cfg.enabled || !i.cfg.extract {
            return false;
        }
        let Some(c) = extract::verify_proposal(cmd.as_str(), p) else { return false };
        let before = i.notices.len();
        self.apply_extracted(i, &c, now);
        self.commit(i);
        i.notices.len() > before
    }

    /// Notices for the UI ("Saved: Sam is your brother" with Undo, or a question). Drains the queue.
    pub fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut lock(&self.inner).notices)
    }

    // ------------------------------------------------------------------ how-tos

    fn save_howto(&self, i: &mut Inner, name: Option<String>, now: &Now) -> Reply {
        let Some(job) = i.last_job.as_ref() else {
            return Reply::Say("I don't have a finished job to save yet. Do the task once, then say \"remember how to do this\".".into());
        };
        if i.howtos.len() >= MAX_HOWTOS {
            return Reply::Say("I already keep the maximum number of how-tos. Delete one in Settings > Memory first.".into());
        }
        let d = match extract::build_howto(&job.command, &job.steps, name.as_deref(), &[]) {
            Ok(d) => d,
            Err(e) => return Reply::Say(e),
        };
        let id = i.graph.nid();
        let h = HowTo { id, name: d.name.clone(), triggers: d.triggers, steps: d.steps.clone(), slots: d.slots.clone(), created: now.unix, updated: now.unix, success: 0, failure: 0, used_at: 0 };
        if let Some(old) = i.howtos.iter().find(|x| graph::key(&x.name) == graph::key(&h.name)) {
            let mut h = h;
            h.id = old.id;
            h.created = old.created;
            i.pending = Some((Pending::ReplaceHowTo(h), now.mono));
            return Reply::Ask(format!("I already have a how-to called \"{}\". Replace it with this one? Say yes or no.", d.name));
        }
        i.howtos.push(h);
        i.last_saved = Some(Saved::HowTo(id));
        i.dirty.howtos = true;
        i.reindex();
        let slots = if d.slots.is_empty() { String::new() } else { format!(", with {}", d.slots.iter().map(|s| format!("{{{s}}}")).collect::<Vec<_>>().join(" and ")) };
        let dropped = if d.dropped > 0 { format!(" I left out {} step(s) that were only clicks or key presses.", d.dropped) } else { String::new() };
        Reply::Say(format!("Saved the how-to \"{}\" with {} steps{slots}.{dropped}", d.name, d.steps.len()))
    }

    // ------------------------------------------------------------------ voice answers

    fn recall_voice(&self, i: &mut Inner, topic: Option<String>, now: &Now) -> Reply {
        let active: Vec<&Edge> = i.graph.edges.iter().filter(|e| e.active()).collect();
        let edges: Vec<String> = match &topic {
            Some(t) => {
                let inp = Inputs { graph: &i.graph, howtos: &i.howtos, episodes: &i.eps, idx: &i.idx, vecs: &i.vecs, qvec: None, now: now.unix, episodic: false };
                retrieve::recall(&inp, t).edges.iter().filter_map(|id| i.graph.edge(*id)).map(|e| e.text.clone()).collect()
            }
            None => {
                let mut v = active.clone();
                v.sort_by(|a, b| lifecycle::edge_weight(b, now.unix).partial_cmp(&lifecycle::edge_weight(a, now.unix)).unwrap_or(std::cmp::Ordering::Equal));
                v.iter().take(5).map(|e| e.text.clone()).collect()
            }
        };
        if topic.is_some() && edges.is_empty() {
            return Reply::Say("I don't remember anything about that.".into());
        }
        let head = if topic.is_none() { format!("I remember {} facts and {} how-tos. ", active.len(), i.howtos.len()) } else { String::new() };
        if edges.is_empty() {
            return Reply::Say("I haven't saved anything yet.".into());
        }
        Reply::Say(fmt_clip(&format!("{head}{}", edges.join(". ")), 700))
    }

    fn history(&self, i: &mut Inner, spec: &parser::DateSpec, now: &Now) -> Reply {
        if !i.cfg.episodic {
            return Reply::Say("Job history is turned off in Settings > Memory.".into());
        }
        let Some(day) = parser::resolve_date(spec, now.day()) else {
            return Reply::Say("Which date do you mean? Say it like 5 March 2026, so I don't mix up day and month.".into());
        };
        let mut v: Vec<&Episode> = i.eps.iter().filter(|e| local_day(e.ts, e.tz) == day).collect();
        v.sort_by_key(|e| (e.ts, e.id));
        let label = if day == now.day() { "today".to_string() } else if day == now.day() - 1 { "yesterday".to_string() } else { fmt_day(day) };
        if v.is_empty() {
            return Reply::Say(format!("I have nothing recorded for {label}."));
        }
        let items: Vec<String> = v
            .iter()
            .take(8)
            .map(|e| if e.summary { format!("{} (in {})", e.command, e.place) } else { format!("{} {}: {} ({})", time::fmt_clock(e.ts, e.tz), e.command, e.result, e.outcome.as_str()) })
            .collect();
        let more = if v.len() > 8 { format!(" and {} more", v.len() - 8) } else { String::new() };
        Reply::Say(fmt_clip(&format!("On {label} I did {} thing(s): {}{more}.", v.len(), items.join("; ")), 800))
    }

    fn last_time(&self, i: &mut Inner, topic: &str, now: &Now) -> Reply {
        if !i.cfg.episodic {
            return Reply::Say("Job history is turned off in Settings > Memory.".into());
        }
        let q = content_tokens(topic);
        let hits = i.idx.p.search(&q, 20);
        let Some(top) = hits.first().map(|h| h.1) else { return Reply::Say("I don't have anything like that in my history.".into()) };
        let best = hits.iter().filter(|h| h.1 >= top * 0.8).filter_map(|h| i.eps.iter().find(|e| e.id == h.0.id)).max_by_key(|e| (e.ts, e.id));
        match best {
            Some(e) => {
                let d = local_day(e.ts, e.tz);
                let when = if d == now.day() { "today".to_string() } else if d == now.day() - 1 { "yesterday".to_string() } else { fmt_day(d) };
                Reply::Say(format!("The last time was {when} at {}: {} ({}).", time::fmt_clock(e.ts, e.tz), e.command, e.outcome.as_str()))
            }
            None => Reply::Say("I don't have anything like that in my history.".into()),
        }
    }

    // ------------------------------------------------------------------ forgetting

    fn forget_topic(&self, i: &mut Inner, topic: &str, now: &Now) -> Reply {
        let mut targets: Vec<Target> = i.graph.find_exact(topic).into_iter().filter(|id| *id != USER_ID).map(Target::Entity).collect();
        if targets.is_empty() {
            let q = content_tokens(topic);
            targets.extend(i.idx.e.search(&q, 5).into_iter().map(|h| Target::Edge(h.0.id)));
            targets.extend(i.idx.h.search(&q, 3).into_iter().map(|h| Target::HowTo(h.0.id)));
            targets.truncate(5);
        }
        match targets.len() {
            0 => Reply::NotMemory,
            1 => Reply::Say(self.forget_target(i, &targets[0])),
            _ => {
                let lines: Vec<String> = targets.iter().enumerate().map(|(n, t)| format!("{}. {}", n + 1, self.describe(i, t))).collect();
                i.pending = Some((Pending::Choose(targets), now.mono));
                Reply::Ask(format!("I found {} matches: {}. Which one should I forget? Say the number, all, or none.", lines.len(), lines.join(" ")))
            }
        }
    }

    fn describe(&self, i: &Inner, t: &Target) -> String {
        match t {
            Target::Entity(id) => i.graph.entity(*id).map(|e| format!("everything about {}", e.name)).unwrap_or_default(),
            Target::Edge(id) => i.graph.edge(*id).map(|e| e.text.clone()).unwrap_or_default(),
            Target::HowTo(id) => i.howtos.iter().find(|h| h.id == *id).map(|h| format!("the how-to {}", h.name)).unwrap_or_default(),
        }
    }

    fn forget_target(&self, i: &mut Inner, t: &Target) -> String {
        let what = self.describe(i, t);
        match t {
            Target::Entity(id) => self.delete_entity(i, *id),
            Target::Edge(id) => {
                i.graph.remove_edge(*id);
                i.vecs.remove(VKey { kind: b'e', id: *id });
            }
            Target::HowTo(id) => {
                i.howtos.retain(|h| h.id != *id);
                i.vecs.remove(VKey { kind: b'h', id: *id });
                i.dirty.howtos = true;
            }
        }
        i.dirty.graph = true;
        i.dirty.vectors = true;
        i.dirty.scrub = true;
        i.reindex();
        format!("Forgot {what}.")
    }

    /// Entity, aliases, every edge that touches it, their vectors, episodes that mention it, short-term items,
    /// and set-aside copies. The caller scrubs the files (the .bak is rewritten too).
    fn delete_entity(&self, i: &mut Inner, id: u64) {
        let Some(en) = i.graph.entity(id).cloned() else { return };
        let mut names = vec![en.name.clone()];
        names.extend(en.aliases.clone());
        let gone: Vec<u64> = i.graph.edges.iter().filter(|e| e.subj == id || e.obj == Obj::Entity(id)).map(|e| e.id).collect();
        i.graph.remove_entity(id);
        for e in gone {
            i.vecs.remove(VKey { kind: b'e', id: e });
        }
        let mention = |s: &str| {
            let t = content_tokens(s);
            names.iter().any(|n| {
                let nt = content_tokens(n);
                !nt.is_empty() && t.windows(nt.len()).any(|w| w == nt.as_slice())
            })
        };
        let old: Vec<u64> = i.eps.iter().filter(|e| mention(&e.command) || mention(&e.result)).map(|e| e.id).collect();
        i.eps.retain(|e| !old.contains(&e.id));
        for o in old {
            i.vecs.remove(VKey { kind: b'p', id: o });
        }
        i.dirty.eps = true;
        let now = std::time::Instant::now();
        let keep: Vec<_> = i.short.list(now).into_iter().filter(|v| !(mention(&v.command) || mention(&v.result))).collect();
        i.short.forget();
        for v in keep {
            i.short.remember(&v.command, &v.result, &v.place, &v.notes, now);
        }
        for n in &names {
            self.scrub_aside(n);
        }
    }

    fn forget_that(&self, i: &mut Inner) -> Reply {
        let r = match i.last_saved.take() {
            Some(Saved::Edge(id)) if i.graph.edge(id).is_some() => Some(self.forget_target(i, &Target::Edge(id))),
            Some(Saved::HowTo(id)) if i.howtos.iter().any(|h| h.id == id) => Some(self.forget_target(i, &Target::HowTo(id))),
            _ => None,
        };
        if let Some(r) = r {
            return Reply::Say(r);
        }
        match i.eps.pop() {
            Some(e) => {
                i.vecs.remove(VKey { kind: b'p', id: e.id });
                i.dirty.eps = true;
                i.dirty.vectors = true;
                i.dirty.scrub = true;
                i.reindex();
                Reply::Say(format!("Forgot the last job record: {}.", e.command))
            }
            None => Reply::Say("There is nothing recent to forget.".into()),
        }
    }

    fn delete_all_kind(&self, i: &mut Inner, k: Kind) {
        match k {
            Kind::Short => i.short.forget(),
            Kind::Facts => {
                i.graph = Graph::new(0);
                i.graph.next_id = i.graph.next_id.max(1000);
                i.vecs.retain(|k| k.kind != b'e');
                i.dirty.graph = true;
            }
            Kind::HowTos => {
                i.howtos.clear();
                i.vecs.retain(|k| k.kind != b'h');
                i.dirty.howtos = true;
            }
            Kind::Episodes => {
                i.eps.clear();
                i.vecs.retain(|k| k.kind != b'p');
                i.dirty.eps = true;
            }
        }
        i.dirty.vectors = true;
        i.dirty.scrub = true;
        i.reindex();
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().contains(".corrupt-") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    // ------------------------------------------------------------------ UI page

    fn on_ui(&self, i: &mut Inner, ev: UiEvent, now: &Now) -> Result<String, String> {
        match ev {
            UiEvent::Undo(nid) => {
                let n = i.undo_log.iter().position(|n| n.id == nid).map(|p| i.undo_log.remove(p)).ok_or("Nothing to undo.")?;
                if let Some(e) = n.new_edge {
                    i.graph.undo_add(e, &n.closed);
                    i.vecs.remove(VKey { kind: b'e', id: e });
                    i.dirty.graph = true;
                    i.dirty.vectors = true;
                    i.dirty.scrub = true;
                    i.reindex();
                }
                Ok("Undone.".into())
            }
            UiEvent::EditEdge { id, text } => {
                let t = ingest::clean_text(&text, 240)?;
                let e = i.graph.edge_mut(id).ok_or("That fact no longer exists.")?;
                e.text = t;
                e.source = Source::Asked;
                e.confirmed = now.unix;
                e.confirm_n += 1;
                i.dirty.graph = true;
                i.reindex();
                Ok("Saved.".into())
            }
            UiEvent::EditHowTo { id, name, steps } => {
                let n = ingest::clean_text(&name, 60)?;
                let mut st = Vec::new();
                for s in steps.iter().take(12) {
                    st.push(ingest::clean_text(s, 160)?);
                }
                if st.is_empty() {
                    return Err("A how-to needs at least one step.".into());
                }
                let h = i.howtos.iter_mut().find(|h| h.id == id).ok_or("That how-to no longer exists.")?;
                h.name = n;
                h.steps = st;
                h.updated = now.unix;
                i.dirty.howtos = true;
                i.reindex();
                Ok("Saved.".into())
            }
            UiEvent::EditEpisode { id, command, result } => {
                let e = i.eps.iter_mut().find(|e| e.id == id).ok_or("That record no longer exists.")?;
                e.command = ingest::episode_command(&command);
                e.result = ingest::episode_result(&result);
                i.dirty.eps = true;
                i.reindex();
                Ok("Saved.".into())
            }
            UiEvent::Forget { kind, id } => {
                match kind {
                    Kind::Short => {
                        i.short.delete(id as usize);
                    }
                    Kind::Facts => {
                        self.forget_target(i, &Target::Edge(id));
                    }
                    Kind::HowTos => {
                        self.forget_target(i, &Target::HowTo(id));
                    }
                    Kind::Episodes => {
                        i.eps.retain(|e| e.id != id);
                        i.vecs.remove(VKey { kind: b'p', id });
                        i.dirty.eps = true;
                        i.dirty.vectors = true;
                        i.dirty.scrub = true;
                        i.reindex();
                    }
                }
                Ok("Deleted.".into())
            }
            UiEvent::ForgetEntity(id) => {
                self.forget_target(i, &Target::Entity(id));
                Ok("Deleted.".into())
            }
            UiEvent::DeleteAll(k) => {
                self.delete_all_kind(i, k);
                Ok("Deleted.".into())
            }
            UiEvent::Restore(id) => {
                let e = i.graph.edge_mut(id).ok_or("That fact no longer exists.")?;
                e.archived = None;
                e.confirmed = now.unix;
                i.dirty.graph = true;
                i.reindex();
                Ok("Restored.".into())
            }
        }
    }

    fn ui(&self, a: &UiAction, ev: UiEvent, now: &Now) -> Result<String, String> {
        match self.ingest(Event::Ui(a, ev), now) {
            Reply::Say(s) => Ok(s),
            _ => Ok(String::new()),
        }
    }

    pub fn ui_undo(&self, a: &UiAction, notice: u64, now: &Now) -> bool {
        self.ui(a, UiEvent::Undo(notice), now).map(|s| s == "Undone.").unwrap_or(false)
    }
    pub fn ui_edit_fact(&self, a: &UiAction, id: u64, text: &str, now: &Now) -> Result<(), String> {
        self.ui_result(self.ui(a, UiEvent::EditEdge { id, text: text.into() }, now))
    }
    pub fn ui_edit_howto(&self, a: &UiAction, id: u64, name: &str, steps: &[String], now: &Now) -> Result<(), String> {
        self.ui_result(self.ui(a, UiEvent::EditHowTo { id, name: name.into(), steps: steps.to_vec() }, now))
    }
    pub fn ui_edit_episode(&self, a: &UiAction, id: u64, command: &str, result: &str, now: &Now) -> Result<(), String> {
        self.ui_result(self.ui(a, UiEvent::EditEpisode { id, command: command.into(), result: result.into() }, now))
    }
    pub fn ui_delete(&self, a: &UiAction, kind: Kind, id: u64, now: &Now) {
        let _ = self.ui(a, UiEvent::Forget { kind, id }, now);
    }
    pub fn ui_delete_entity(&self, a: &UiAction, id: u64, now: &Now) {
        let _ = self.ui(a, UiEvent::ForgetEntity(id), now);
    }
    pub fn ui_delete_all(&self, a: &UiAction, kind: Kind, now: &Now) {
        let _ = self.ui(a, UiEvent::DeleteAll(kind), now);
    }
    pub fn ui_restore(&self, a: &UiAction, id: u64, now: &Now) {
        let _ = self.ui(a, UiEvent::Restore(id), now);
    }
    fn ui_result(&self, r: Result<String, String>) -> Result<(), String> {
        // `ui` flattens errors into Say text; edits that were refused start with "I didn't" or "That ..."
        match r {
            Ok(s) if s == "Saved." => Ok(()),
            Ok(s) => Err(s),
            Err(s) => Err(s),
        }
    }

    // ------------------------------------------------------------------ UI lists and counts

    pub fn list_short(&self, now: &Now) -> Vec<ShortView> {
        lock(&self.inner).short.list(now.mono)
    }
    pub fn list_facts(&self) -> Vec<FactGroup> {
        let g = lock(&self.inner);
        let mut out: Vec<FactGroup> = g
            .graph
            .entities
            .iter()
            .map(|en| {
                let mine: Vec<&Edge> = g.graph.edges.iter().filter(|e| e.subj == en.id && e.archived.is_none()).collect();
                FactGroup { entity: en.clone(), current: mine.iter().filter(|e| e.valid_to.is_none()).map(|e| (*e).clone()).collect(), history: mine.iter().filter(|e| e.valid_to.is_some()).map(|e| (*e).clone()).collect() }
            })
            .filter(|f| !f.current.is_empty() || !f.history.is_empty())
            .collect();
        out.sort_by_key(|f| (f.entity.kind as u8, f.entity.name.to_lowercase()));
        out
    }
    pub fn list_archived(&self) -> Vec<Edge> {
        lock(&self.inner).graph.edges.iter().filter(|e| e.archived.is_some()).cloned().collect()
    }
    pub fn list_howtos(&self) -> Vec<HowTo> {
        lock(&self.inner).howtos.clone()
    }
    pub fn list_episodes(&self) -> Vec<Episode> {
        lock(&self.inner).eps.clone()
    }
    /// "What did I say before?": every value ever stored for (subject, relation), oldest first, with when it was closed.
    pub fn fact_history(&self, subject: &str, rel: &str) -> Vec<(String, Option<i64>)> {
        let g = lock(&self.inner);
        let ids = if subject.is_empty() { vec![USER_ID] } else { g.graph.find_exact(subject) };
        ids.iter().flat_map(|id| g.graph.history(*id, rel)).map(|e| (e.text.clone(), e.valid_to)).collect()
    }
    pub fn counts(&self, now: &Now) -> Counts {
        let mut g = lock(&self.inner);
        let unembedded = self.missing_vectors(&g).len();
        Counts {
            short: g.short.len(now.mono),
            entities: g.graph.entities.len().saturating_sub(1),
            facts: g.graph.edges.iter().filter(|e| e.active()).count(),
            closed: g.graph.edges.iter().filter(|e| e.valid_to.is_some()).count(),
            archived: g.graph.edges.iter().filter(|e| e.archived.is_some() && e.valid_to.is_none()).count(),
            howtos: g.howtos.len(),
            episodes: g.eps.len(),
            vectors: g.vecs.len(),
            unembedded,
            bytes_on_disk: store::dir_size(&self.dir),
        }
    }
    pub fn clear_short(&self) {
        lock(&self.inner).short.forget();
    }

    // ------------------------------------------------------------------ retrieval

    /// Short-term first, then long-term. If `embedder` is given and answers within 150 ms the search is vector-first
    /// and hybrid; otherwise it falls back at once to keyword + graph. Never calls a cloud service.
    pub fn prompt_context(&self, query: &str, now: &Now, embedder: Option<&Arc<dyn Embedder>>) -> PromptContext {
        let (have_vecs, stored, model) = {
            let g = lock(&self.inner);
            if !g.cfg.enabled {
                return PromptContext { text: String::new(), howto: None, used_vectors: false };
            }
            (g.vecs.len() > 0, g.stored(), g.vecs.model.clone())
        };
        let qvec = match embedder {
            Some(e) if have_vecs && e.worth_loading(stored) && e.model_id() == model => embed_with_deadline(e.clone(), query),
            _ => None,
        };
        let mut g = lock(&self.inner);
        let i = &mut *g;
        let mut text = i.short.context(now.mono).unwrap_or_default();
        let inp = Inputs { graph: &i.graph, howtos: &i.howtos, episodes: &i.eps, idx: &i.idx, vecs: &i.vecs, qvec: qvec.as_ref().map(|v| (model.as_str(), v.clone())), now: now.unix, episodic: i.cfg.episodic };
        let r = retrieve::recall(&inp, query);
        let block = retrieve::render_block(&i.graph, &i.howtos, &i.eps, &r, now);
        if let Some(b) = block {
            text.push('\n');
            text.push_str(&b);
            for id in &r.edges {
                if let Some(e) = i.graph.edge_mut(*id) {
                    e.uses += 1;
                    e.used_at = now.unix;
                }
            }
            i.dirty.graph = true; // use counts are saved with the next write, not on the spot
        }
        PromptContext { text, howto: r.howto, used_vectors: r.used_vectors }
    }

    // ------------------------------------------------------------------ embeddings (background)

    fn missing_vectors(&self, i: &Inner) -> Vec<(VKey, u64, String)> {
        let mut v = Vec::new();
        let mut check = |k: VKey, t: String| {
            let h = fnv(&t);
            if i.vecs.hash_of(k) != Some(h) {
                v.push((k, h, t));
            }
        };
        for e in i.graph.edges.iter().filter(|e| e.active()) {
            check(VKey { kind: b'e', id: e.id }, retrieve::edge_embed_text(&i.graph, e));
        }
        for h in &i.howtos {
            check(VKey { kind: b'h', id: h.id }, retrieve::howto_embed_text(h));
        }
        for e in &i.eps {
            check(VKey { kind: b'p', id: e.id }, retrieve::episode_embed_text(e));
        }
        v
    }

    pub fn pending_embeddings(&self) -> usize {
        self.missing_vectors(&lock(&self.inner)).len()
    }

    /// Embed up to `max` records that have no vector yet (or a stale one). Call from a background thread, never during a
    /// task. A different model empties the old vectors first: they are never mixed. Returns how many were embedded.
    pub fn embed_pending(&self, emb: &dyn Embedder, max: usize) -> Result<usize, String> {
        let model = emb.model_id();
        let batch: Vec<(VKey, u64, String)> = {
            let mut g = lock(&self.inner);
            let quiet = if g.busy { Duration::ZERO } else { g.quiet_since.elapsed() };
            if !g.cfg.enabled || !emb.worth_loading(g.stored()) || !emb.batch_due(quiet) {
                return Ok(0);
            }
            if !g.vecs.model.is_empty() && g.vecs.model != model {
                g.vecs.clear();
                g.dirty.vectors = true;
                self.commit(&mut g);
            }
            let room = MAX_VECTORS.saturating_sub(g.vecs.len());
            self.missing_vectors(&g).into_iter().take(max.min(room)).collect()
        };
        if batch.is_empty() {
            return Ok(0);
        }
        let texts: Vec<String> = batch.iter().map(|b| b.2.clone()).collect();
        let vs = emb.embed(&texts)?;
        if vs.len() != batch.len() {
            return Err("the embedder returned the wrong number of vectors".into());
        }
        let mut g = lock(&self.inner);
        if !g.vecs.model.is_empty() && g.vecs.model != model {
            return Ok(0);
        }
        for ((k, h, _), v) in batch.iter().zip(vs) {
            g.vecs.set(&model, *k, *h, &v);
        }
        g.dirty.vectors = true;
        self.commit(&mut g);
        Ok(batch.len())
    }

    // ------------------------------------------------------------------ maintenance

    /// Archive, delete, condense. At most once a day and never while a task runs, unless `force` (tests, a button).
    pub fn maintain(&self, now: &Now, force: bool) -> MaintReport {
        let mut g = lock(&self.inner);
        let i = &mut *g;
        let skip = |why: &str| MaintReport { why_not: Some(why.into()), ..Default::default() };
        if i.busy && !force {
            return skip("a task is running");
        }
        if !force && now.unix - i.graph.last_maint < lifecycle::MAINT_EVERY {
            return skip("already ran today");
        }
        let plan = lifecycle::plan_edges(&i.graph, now.unix);
        let mut rep = MaintReport { ran: true, archived: plan.archive.len(), deleted: plan.delete.len(), ..Default::default() };
        for id in &plan.archive {
            if let Some(e) = i.graph.edge_mut(*id) {
                e.archived = Some(now.unix);
            }
        }
        for id in &plan.delete {
            i.graph.edges.retain(|e| e.id != *id);
            i.vecs.remove(VKey { kind: b'e', id: *id });
        }
        i.graph.prune_orphans();
        let before = i.eps.len();
        let eps = std::mem::take(&mut i.eps);
        let mut next = i.graph.next_id;
        let new = lifecycle::condense_episodes(eps, now.unix, || {
            next += 1;
            next
        });
        i.graph.next_id = next + 1;
        rep.condensed = new.iter().filter(|e| e.summary).count();
        i.eps = new;
        let live: std::collections::HashSet<u64> = i.eps.iter().map(|e| e.id).collect();
        i.vecs.retain(|k| k.kind != b'p' || live.contains(&k.id));
        let _ = before;
        i.graph.last_maint = now.unix;
        i.dirty.graph = true;
        i.dirty.eps = true;
        i.dirty.vectors = true;
        i.dirty.scrub = !plan.delete.is_empty() || rep.condensed > 0;
        i.reindex();
        self.commit(i);
        rep
    }
}

fn embed_with_deadline(e: Arc<dyn Embedder>, q: &str) -> Option<Vec<f32>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let q = q.to_string();
    std::thread::spawn(move || {
        let _ = tx.send(e.embed(&[q]).ok().and_then(|mut v| if v.len() == 1 { v.pop() } else { None }));
    });
    rx.recv_timeout(QUERY_EMBED_BUDGET).ok().flatten()
}
