//! The user's rules. Two kinds:
//! - rules that cannot be broken: [Never | Always ask before] + [what] + [where], checked in code before every action;
//! - rules Brian only tries to follow: free text that goes into the prompt (and says so honestly).
//! Order: safety > rules > the user's command > memory. A rule can only make Brian stricter. Rules are added by the
//! user (on the Settings page, or by voice with a confirmation card); they are removed, switched off or edited ONLY
//! by a click on the Settings page: the functions that do so need a `RuleUi` token that only that page can make.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Never,
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Open,
    Click,
    Type,
    Goto,
    Send,
    Pay,
    Files,
    Cloud,
    /// a connector (MCP) tool
    Tool,
}

impl What {
    pub const ALL: [What; 9] = [What::Open, What::Click, What::Type, What::Goto, What::Send, What::Pay, What::Files, What::Cloud, What::Tool];
    pub fn label(&self) -> &'static str {
        match self {
            What::Open => "open an app",
            What::Click => "click in an app",
            What::Type => "type in an app",
            What::Goto => "go to a website",
            What::Send => "send or submit",
            What::Pay => "buy or pay",
            What::Files => "change files in a folder",
            What::Cloud => "send screenshots to the cloud model",
            What::Tool => "use a connector tool",
        }
    }
    pub fn where_hint(&self) -> &'static str {
        match self {
            What::Goto => "a website, e.g. facebook.com",
            What::Files => "a folder, e.g. D:\\Work",
            What::Pay => "an app or website (empty = anywhere)",
            What::Tool => "a connector or tool, e.g. firecrawl or firecrawl.scrape (empty = any)",
            _ => "an app, e.g. WhatsApp (empty = any app)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: u64,
    pub enabled: bool,
    pub effect: Effect,
    pub what: What,
    /// an app (exe name or Store app name), a domain, or a folder; empty = anywhere
    #[serde(default)]
    pub target: String,
}

impl Rule {
    pub fn shown(&self) -> String {
        readable(&self.text())
    }

    pub fn text(&self) -> String {
        let t = self.target.trim();
        let any = t.is_empty();
        let body = match (self.what, any) {
            (What::Open, _) => format!("open {}", if any { "any app" } else { t }),
            (What::Click, true) => "click in any app".into(),
            (What::Click, false) => format!("click in {t}"),
            (What::Type, true) => "type in any app".into(),
            (What::Type, false) => format!("type in {t}"),
            (What::Goto, _) => format!("go to {}", if any { "any website" } else { t }),
            (What::Send, true) => "send or submit anything".into(),
            (What::Send, false) => format!("send or submit in {t}"),
            (What::Pay, true) => "buy or pay".into(),
            (What::Pay, false) => format!("buy or pay in {t}"),
            (What::Files, _) => format!("change files in {}", if any { "any folder" } else { t }),
            (What::Cloud, true) => "send screenshots to the cloud model".into(),
            (What::Cloud, false) => format!("send screenshots of {t} to the cloud model"),
            (What::Tool, true) => "use any connector tool".into(),
            (What::Tool, false) => format!("use {t}"),
        };
        match self.effect {
            Effect::Never => format!("Never {body}"),
            Effect::Ask => format!("Always ask before {}", if body.starts_with("click in any") { "any click".to_string() } else { body }),
        }
    }
}

/// A rule's sentence as it is shown or said: "Always ask before sending", not "... before send". Display only.
pub fn readable(sentence: &str) -> String {
    let Some(rest) = sentence.strip_prefix("Always ask before ") else { return sentence.to_string() };
    for (verb, ing) in [("open ", "opening "), ("click in ", "clicking in "), ("type in ", "typing in "), ("go to ", "going to "), ("send or submit ", "sending or submitting "), ("send screenshots ", "sending screenshots "), ("buy or pay", "buying or paying"), ("change files ", "changing files "), ("use ", "using ")] {
        if let Some(x) = rest.strip_prefix(verb) {
            return format!("Always ask before {ing}{x}");
        }
    }
    sentence.to_string()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// free text Brian tries to follow
    #[serde(default)]
    pub text: Vec<String>,
    /// those of `text` the user switched off (all are on in a file from before)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_off: Vec<String>,
    /// "Always do" lines: what the user told Brian to do every time, in their words
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub always: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub always_off: Vec<String>,
    /// the Chrome profile to use whenever a job names none (kept in code)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome: Option<ChromeProfile>,
}

/// A Chrome profile by its folder, with the name it had when it was chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChromeProfile {
    pub dir: String,
    pub name: String,
}

/// A line that code keeps, not the model: the screen to work on, said without a condition. Returns those words.
pub fn kept_screen(line: &str) -> Option<&str> {
    let w = format!(" {} ", crate::soundlike::words(line).join(" "));
    let conditional = [" when ", " whenever ", " if ", " every time you open ", " for "].iter().any(|p| w.contains(p));
    (!conditional && crate::screenlock::named(line).is_some()).then_some(line)
}

/// Only the Settings page can make this: removing, switching off or editing a rule needs it.
#[derive(Clone, Copy, Debug)]
pub struct RuleUi(());
impl RuleUi {
    pub fn from_settings_page() -> RuleUi {
        RuleUi(())
    }
}

// ---------------------------------------------------------------- what an action is

/// Who an action lands on: identity from the process and the Store package, never from the window title.
#[derive(Clone, Debug, Default)]
pub struct Subject {
    pub exe: String,
    pub pkg: Option<String>,
    pub host: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Act {
    Open { name: String },
    Click(Subject),
    Type(Subject),
    Goto { host: String },
    Send(Subject),
    Pay(Subject),
    /// paths that would be created, changed or moved
    Files { paths: Vec<PathBuf> },
    Cloud(Subject),
    /// a connector tool: connector id and name, and the tool's own name
    Tool { conn_id: String, conn_name: String, tool: String },
}

/// Does a rule target ("firecrawl", "firecrawl.scrape", "scrape") name this connector tool?
pub fn tool_matches(target: &str, conn_id: &str, conn_name: &str, tool: &str) -> bool {
    let t = target.trim().to_lowercase();
    if t.is_empty() || t == "any" || t == "any tool" {
        return true;
    }
    let (id, name, tl) = (conn_id.to_lowercase(), conn_name.to_lowercase(), tool.to_lowercase());
    t == id || t == name || t == tl || t == format!("{id}.{tl}") || t == format!("{name}.{tl}") || t == crate::mcp::exposed_name(&id, tool).to_lowercase()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Ask(String),
    Block(String),
}

fn app_norm(s: &str) -> String {
    let s = s.trim().to_lowercase();
    s.strip_suffix(".exe").unwrap_or(&s).trim().to_string()
}

fn is_any(t: &str) -> bool {
    matches!(t.trim().to_lowercase().as_str(), "" | "any" | "anything" | "*" | "any app")
}

/// The app part of a Store family ("5319275a.whatsappdesktop_cv1g1gvanyjgm" -> "5319275a.whatsappdesktop").
fn pkg_name(p: &str) -> String {
    p.trim().to_lowercase().trim_start_matches("pkg:").split('_').next().unwrap_or("").to_string()
}

pub fn host_matches(target: &str, host: &str) -> bool {
    let t = target.trim().to_lowercase();
    let t = t.trim_start_matches("www.").trim_end_matches('/');
    let h = host.trim().to_lowercase();
    let h = h.trim_start_matches("www.");
    !t.is_empty() && (h == t || h.ends_with(&format!(".{t}")))
}

/// Does an app rule target name this process? By exe name or Store package, never by title.
pub fn app_matches(target: &str, s: &Subject) -> bool {
    if is_any(target) {
        return true;
    }
    let t = app_norm(target);
    if t.is_empty() {
        return false;
    }
    let exe = app_norm(Path::new(&s.exe).file_name().map(|n| n.to_string_lossy().to_string()).as_deref().unwrap_or(&s.exe));
    if !exe.is_empty() && exe == t {
        return true;
    }
    if let Some(p) = &s.pkg {
        let n = pkg_name(p);
        if t.len() >= 3 && n.contains(&t) {
            return true;
        }
    }
    // a browser rule names the browser (chrome) but also a site: the host counts as the app for "any click in chrome.com"
    s.host.as_deref().is_some_and(|h| host_matches(&t, h))
}

fn name_matches(target: &str, launch: &str) -> bool {
    if is_any(target) {
        return true;
    }
    let t = app_norm(target);
    let l = app_norm(launch);
    !t.is_empty() && !l.is_empty() && (l == t || (t.len() >= 3 && l.contains(&t)))
}

fn norm_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    s.strip_prefix("\\\\?\\").unwrap_or(&s).trim_end_matches('\\').to_lowercase()
}

/// Is `p` inside the rule's folder? Both sides are resolved first (symlinks, junctions).
pub fn in_folder(folder: &str, p: &Path) -> bool {
    if is_any(folder) {
        return true;
    }
    let real = |x: &Path| crate::files::resolve_real(x).unwrap_or_else(|_| x.to_path_buf());
    let f = norm_path(&real(Path::new(folder.trim())));
    let q = norm_path(&real(p));
    !f.is_empty() && (q == f || q.starts_with(&format!("{f}\\")))
}

impl Rules {
    fn hit(&self, r: &Rule, act: &Act) -> bool {
        if !r.enabled {
            return false;
        }
        match (r.what, act) {
            (What::Open, Act::Open { name }) => name_matches(&r.target, name),
            (What::Click, Act::Click(s)) | (What::Type, Act::Type(s)) | (What::Send, Act::Send(s)) | (What::Pay, Act::Pay(s)) | (What::Cloud, Act::Cloud(s)) => app_matches(&r.target, s),
            (What::Goto, Act::Goto { host }) => is_any(&r.target) || host_matches(&r.target, host),
            // already on a forbidden site: acting there counts as going there
            (What::Goto, Act::Click(s)) | (What::Goto, Act::Type(s)) | (What::Goto, Act::Send(s)) | (What::Goto, Act::Pay(s)) => !is_any(&r.target) && s.host.as_deref().is_some_and(|h| host_matches(&r.target, h)),
            (What::Files, Act::Files { paths }) => paths.iter().any(|p| in_folder(&r.target, p)),
            (What::Tool, Act::Tool { conn_id, conn_name, tool }) => tool_matches(&r.target, conn_id, conn_name, tool),
            _ => false,
        }
    }

    /// The strictest answer over all the rules: Block beats Ask beats Allow. Rules never allow anything extra.
    pub fn check(&self, acts: &[Act]) -> Verdict {
        let mut ask: Option<String> = None;
        for a in acts {
            for r in &self.rules {
                if self.hit(r, a) {
                    match r.effect {
                        Effect::Never => return Verdict::Block(r.text()),
                        Effect::Ask => ask = ask.or_else(|| Some(r.text())),
                    }
                }
            }
        }
        ask.map(Verdict::Ask).unwrap_or(Verdict::Allow)
    }

    /// Whether the cloud model may see this window (a "Never" rule says no).
    pub fn cloud_verdict(&self, s: &Subject) -> Verdict {
        self.check(&[Act::Cloud(s.clone())])
    }

    /// "Test a command": the rules whose subject the command mentions. Nothing is run.
    pub fn explain(&self, command: &str) -> Vec<String> {
        let c = command.to_lowercase();
        let mut out = Vec::new();
        for r in self.rules.iter().filter(|r| r.enabled) {
            let t = app_norm(&r.target);
            let mentioned = if is_any(&r.target) { true } else { c.contains(&t) || (r.what == What::Goto && c.contains(r.target.trim().trim_start_matches("www.").to_lowercase().as_str())) };
            let verb = match r.what {
                What::Open => c.contains("open") || c.contains("launch") || c.contains("start") || c.contains("go to"),
                What::Click => true,
                What::Type => c.contains("type") || c.contains("write") || c.contains("enter") || c.contains("search"),
                What::Goto => c.contains("go to") || c.contains("open") || c.contains("visit") || c.contains(".com") || mentioned,
                What::Send => c.contains("send") || c.contains("submit") || c.contains("post") || c.contains("reply"),
                What::Pay => c.contains("buy") || c.contains("pay") || c.contains("order") || c.contains("purchase"),
                What::Files => c.contains("move") || c.contains("copy") || c.contains("rename") || c.contains("file"),
                What::Cloud | What::Tool => true,
            };
            if mentioned && verb {
                out.push(format!("{} ({})", r.text(), if r.effect == Effect::Never { "Brian would stop" } else { "Brian would ask first" }));
            }
        }
        out
    }

    /// "Try a command": what the rules would mean for it, in plain words. Nothing is run. It goes by the words of
    /// the command, so it says "would" for what it can tell and never that something is allowed.
    pub fn try_command(&self, command: &str) -> String {
        if command.trim().is_empty() {
            return "Type a command to try it.".into();
        }
        let (mut stop, mut ask) = (Vec::new(), Vec::new());
        for r in self.rules.iter().filter(|r| r.enabled) {
            let one = Rules { rules: vec![r.clone()], ..Default::default() };
            if !one.explain(command).is_empty() {
                if r.effect == Effect::Never { stop.push(r.shown()) } else { ask.push(r.shown()) }
            }
        }
        let mut s = if !stop.is_empty() {
            format!("Brian would stop, because of your rule: {}.", stop.join("; "))
        } else if !ask.is_empty() {
            format!("Brian would ask you first, because of your rule: {}.", ask.join("; "))
        } else {
            "None of your always-kept rules seem to apply. Brian's safety checks and permissions still do.".into()
        };
        let tried = (0..self.text.len()).filter(|i| self.text_enabled(*i)).count();
        if tried > 0 {
            s.push_str(&format!(" Brian also tries to follow your {}, but can't promise.", if tried == 1 { "written rule".to_string() } else { format!("{tried} written rules") }));
        }
        s
    }

    // ---- changes. Adding is open to a confirmed voice command; everything else needs the Settings page token.

    pub fn add(&mut self, effect: Effect, what: What, target: &str) -> u64 {
        let id = self.rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        self.rules.push(Rule { id, enabled: true, effect, what, target: target.trim().to_string() });
        id
    }
    pub fn add_text(&mut self, t: &str) {
        let t: String = t.chars().filter(|c| !c.is_control()).take(300).collect();
        if !t.trim().is_empty() {
            // saying a switched-off rule again switches it back on
            self.text_off.retain(|x| x != t.trim());
            if !self.text.iter().any(|x| x == t.trim()) {
                self.text.push(t.trim().to_string());
            }
        }
    }
    /// Is the text rule at this place in `text` on?
    pub fn text_enabled(&self, i: usize) -> bool {
        self.text.get(i).is_some_and(|t| !self.text_off.contains(t))
    }
    pub fn set_text_enabled(&mut self, _ui: RuleUi, i: usize, on: bool) {
        let Some(t) = self.text.get(i).cloned() else { return };
        self.text_off.retain(|x| *x != t);
        if !on {
            self.text_off.push(t);
        }
    }
    /// Change the words of a text rule; it stays on or off as it was.
    pub fn edit_text(&mut self, _ui: RuleUi, i: usize, new: &str) {
        let new: String = new.chars().filter(|c| !c.is_control()).take(300).collect::<String>().trim().to_string();
        let Some(old) = self.text.get(i).cloned() else { return };
        if new.is_empty() {
            return;
        }
        self.text_off.iter_mut().filter(|x| **x == old).for_each(|x| *x = new.clone());
        self.text[i] = new;
    }
    pub fn remove(&mut self, _ui: RuleUi, id: u64) {
        self.rules.retain(|r| r.id != id);
    }
    pub fn set_enabled(&mut self, _ui: RuleUi, id: u64, on: bool) {
        if let Some(r) = self.rules.iter_mut().find(|r| r.id == id) {
            r.enabled = on;
        }
    }
    pub fn edit(&mut self, _ui: RuleUi, id: u64, effect: Effect, what: What, target: &str) {
        if let Some(r) = self.rules.iter_mut().find(|r| r.id == id) {
            r.effect = effect;
            r.what = what;
            r.target = target.trim().to_string();
        }
    }
    pub fn remove_text(&mut self, _ui: RuleUi, i: usize) {
        if i < self.text.len() {
            let t = self.text.remove(i);
            if !self.text.contains(&t) {
                self.text_off.retain(|x| *x != t);
            }
        }
    }

    // ---- "Always do". The user may change these by voice; they never allow anything.

    pub fn always_enabled(&self, i: usize) -> bool {
        self.always.get(i).is_some_and(|t| !self.always_off.contains(t))
    }
    pub fn always_on(&self) -> Vec<&str> {
        self.always.iter().filter(|t| !self.always_off.contains(t)).map(String::as_str).collect()
    }
    /// The screen an "Always do" line names, for a command that names none.
    pub fn screen_words(&self) -> Option<&str> {
        self.always_on().into_iter().find_map(kept_screen)
    }
    /// The lines this one would replace.
    pub fn replaced_by(&self, line: &str) -> Vec<String> {
        self.always.iter().filter(|o| crate::standing::contradicts(line, o)).cloned().collect()
    }
    pub fn add_always(&mut self, line: &str) {
        let t: String = line.chars().filter(|c| !c.is_control()).take(300).collect::<String>().trim().to_string();
        if t.is_empty() {
            return;
        }
        let gone = self.replaced_by(&t);
        self.always.retain(|x| !gone.contains(x) && *x != t);
        self.always_off.retain(|x| !gone.contains(x) && *x != t);
        self.always.push(t);
    }
    pub fn remove_always(&mut self, i: usize) {
        if i < self.always.len() {
            let t = self.always.remove(i);
            self.always_off.retain(|x| *x != t);
        }
    }
    pub fn set_always(&mut self, _ui: RuleUi, i: usize, on: bool) {
        let Some(t) = self.always.get(i).cloned() else { return };
        self.always_off.retain(|x| *x != t);
        if !on {
            self.always_off.push(t);
        }
    }
    pub fn edit_always(&mut self, _ui: RuleUi, i: usize, new: &str) {
        let new: String = new.chars().filter(|c| !c.is_control()).take(300).collect::<String>().trim().to_string();
        let Some(old) = self.always.get(i).cloned() else { return };
        if !new.is_empty() {
            self.always_off.iter_mut().filter(|x| **x == old).for_each(|x| *x = new.clone());
            self.always[i] = new;
        }
    }

    /// The prompt block: free-text rules (tried, not promised) and the enforced ones (so the model does not try).
    pub fn prompt_block(&self) -> String {
        let mut s = String::new();
        let on: Vec<&Rule> = self.rules.iter().filter(|r| r.enabled).collect();
        let words: Vec<&String> = self.text.iter().filter(|t| !self.text_off.contains(t)).collect();
        if on.is_empty() && words.is_empty() {
            return s;
        }
        s.push_str("\nUSER RULES (set by the user; they rank below safety and above memory; they can only make you stricter and never allow anything safety or permissions block)");
        if !on.is_empty() {
            s.push_str("\nEnforced by Brian in code (do not try another way round them; if one blocks a step, stop and tell the user):");
            for r in on {
                s.push_str(&format!("\n- {}", r.text()));
            }
        }
        if !words.is_empty() {
            s.push_str("\nTry to follow:");
            for t in &words {
                s.push_str(&format!("\n- {}", t.replace(['\n', '\r'], " ")));
            }
        }
        s.push('\n');
        s
    }
}

/// The order in the prompt: safety (the system text) > rules > the user's command > memory.
pub fn compose(rules: &str, command_block: &str, memory: &str) -> String {
    format!("{rules}{command_block}{memory}")
}

// ---------------------------------------------------------------- words to a rule

/// "never open WhatsApp", "always ask before any click in Chrome" ... as a rule. None when the text is not that shape.
pub fn parse(text: &str) -> Option<(Effect, What, String)> {
    clear(shape(text)?)
}

/// A target that carries a condition, a second thing or a pronoun is not a rule that code can keep: such words stay a
/// text rule.
fn clear((effect, what, target): (Effect, What, String)) -> Option<(Effect, What, String)> {
    let mut t = target.trim().to_string();
    let padded = format!(" {t} ");
    let unsure = [",", ";", "?", " unless ", " but ", " when ", " without ", " except ", " if ", " and ", " or ", " then ", " after ", " before ", " until ", " while ", " because ", " again ", " yet ", " now ", " today ", " tonight ", " for me ", " so "];
    if what != What::Files && unsure.iter().any(|w| padded.contains(w)) {
        return None;
    }
    if matches!(t.as_str(), "it" | "that" | "this" | "them" | "those" | "these" | "one") || t.ends_with('?') || (what != What::Files && t.split_whitespace().count() > 5) {
        return None;
    }
    if matches!(what, What::Open | What::Type | What::Click | What::Send | What::Pay) {
        if let Some(x) = t.strip_prefix("the ") {
            t = x.to_string();
        }
        if let Some(x) = t.strip_suffix(" app").filter(|x| *x != "any") {
            t = x.to_string();
        }
    }
    Some((effect, what, t))
}

fn shape(text: &str) -> Option<(Effect, What, String)> {
    let mut t = text.trim().trim_end_matches(['.', '!']).trim_end().to_lowercase().replace('\u{2019}', "'");
    for p in ["add a rule:", "add a rule", "add rule:", "new rule:", "rule:"] {
        if let Some(r) = t.strip_prefix(p) {
            t = r.trim().trim_start_matches([':', ',', '-']).trim().to_string();
            break;
        }
    }
    let strip = |s: &str, list: &[&str]| list.iter().find_map(|p| s.strip_prefix(p).map(str::to_string));
    if let Some(r) = strip(&t, &["please ", "brian, ", "brian ", "you must ", "you should "]) {
        t = r;
    }
    const NEVER: [&str; 10] = ["never ever ", "never ", "don't ever ", "don't ", "do not ever ", "do not ", "dont ", "you may not ", "you are not allowed to ", "you're not allowed to "];
    const ASK: [&str; 10] = ["always ask me first before ", "always ask me before ", "always ask before ", "ask me first before ", "ask me before ", "ask before ", "ask first before ", "always check with me before ", "check with me before ", "ask for permission before "];
    let (effect, rest) = strip(&t, &NEVER).map(|r| (Effect::Never, r)).or_else(|| strip(&t, &ASK).map(|r| (Effect::Ask, r)))?;
    let mut rest = rest.trim().to_string();
    // "ask before opening X" reads as "ask before open X"
    if effect == Effect::Ask {
        for (ing, verb) in [("opening ", "open "), ("launching ", "launch "), ("starting ", "start "), ("visiting ", "visit "), ("going to ", "go to "), ("typing in ", "type in "), ("typing into ", "type into "), ("writing in ", "write in "), ("clicking anything in ", "click anything in "), ("clicking in ", "click in "), ("using ", "use "), ("sending anything in ", "send anything in "), ("sending in ", "send in "), ("sending anything", "send anything"), ("sending", "send"), ("submitting", "submit"), ("buying anything", "buy anything"), ("buying in ", "buy in "), ("buying", "buy"), ("paying in ", "pay in "), ("paying", "pay"), ("spending money", "spend money"), ("changing files in ", "change files in "), ("moving files in ", "move files in ")] {
            if let Some(r) = rest.strip_prefix(ing) {
                rest = format!("{verb}{r}").trim().to_string();
                break;
            }
        }
    }
    let after = |p: &str| rest.strip_prefix(p).map(|r| r.trim().to_string());
    let is_domain = |x: &str| x.contains('.') && !x.contains(' ') && x.rsplit('.').next().is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()));
    for p in ["go to ", "visit ", "browse to ", "navigate to "] {
        if let Some(x) = after(p) {
            return Some((effect, What::Goto, x));
        }
    }
    for p in ["open ", "launch ", "start "] {
        if let Some(x) = after(p) {
            return Some(if is_domain(&x) { (effect, What::Goto, x) } else { (effect, What::Open, x) });
        }
    }
    for p in ["use the ", "use ", "call "] {
        if let Some(x) = after(p) {
            let x = x.trim_end_matches(" tool").trim_end_matches(" connector").trim().to_string();
            return Some((effect, What::Tool, if matches!(x.as_str(), "any tool" | "any connector" | "connectors" | "any connector tool") { String::new() } else { x }));
        }
    }
    for p in ["type in ", "type into ", "write in ", "write into ", "type text in "] {
        if let Some(x) = after(p) {
            return Some((effect, What::Type, x));
        }
    }
    for p in ["any click in ", "click in ", "click on anything in ", "click anything in ", "clicks in "] {
        if let Some(x) = after(p) {
            return Some((effect, What::Click, x));
        }
    }
    if let Some(x) = rest.strip_prefix("change files in ").or_else(|| rest.strip_prefix("touch files in ")).or_else(|| rest.strip_prefix("move files in ")).or_else(|| rest.strip_prefix("modify files in ")) {
        return Some((effect, What::Files, x.trim().to_string()));
    }
    if let Some(x) = rest.strip_prefix("send screenshots of ") {
        let app = x.split(" to ").next().unwrap_or(x).trim();
        return Some((effect, What::Cloud, app.to_string()));
    }
    for p in ["send or submit in ", "send anything in ", "send anything on ", "send messages in ", "send messages on ", "send a message in ", "send a message on ", "send in ", "submit in "] {
        if let Some(x) = after(p) {
            return Some((effect, What::Send, x));
        }
    }
    if matches!(rest.as_str(), "send anything" | "send messages" | "send a message" | "send or submit" | "send or submit anything" | "send" | "submit") {
        return Some((effect, What::Send, String::new()));
    }
    for p in ["buy or pay in ", "pay in ", "buy in ", "buy anything in "] {
        if let Some(x) = after(p) {
            return Some((effect, What::Pay, x));
        }
    }
    if matches!(rest.as_str(), "buy" | "pay" | "buy or pay" | "buy anything" | "spend money") {
        return Some((effect, What::Pay, String::new()));
    }
    None
}

/// Is a spoken command a request to add a rule? ("add a rule: never open WhatsApp")
pub fn voice_add(text: &str) -> Option<(Effect, What, String)> {
    let l = text.trim().to_lowercase();
    if l.starts_with("add a rule") || l.starts_with("add rule") || l.starts_with("new rule") || l.starts_with("make a rule") {
        let l = l.replacen("make a rule", "add a rule", 1);
        return parse(&l);
    }
    None
}

/// What the "Tell Brian a rule" box shows before saving.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// the rule code will keep, with the target written as the user wrote it; None = a text rule
    pub rule: Option<(Effect, What, String)>,
    pub line: String,
}

pub fn preview(text: &str) -> Preview {
    let rule = parse(text).map(|(e, w, t)| {
        // parse works in lower case (matching ignores case); show the name as typed
        let low = text.to_ascii_lowercase();
        let as_typed = match low.rfind(&t) {
            Some(i) if !t.is_empty() => text.get(i..i + t.len()).map(str::to_string),
            _ => None,
        };
        (e, w, as_typed.unwrap_or(t))
    });
    let line = match &rule {
        Some((e, w, t)) => format!("{}. Brian can't break this rule.", Rule { id: 0, enabled: true, effect: *e, what: *w, target: t.clone() }.shown()),
        None => "Brian will try to follow this, but can't promise.".into(),
    };
    Preview { rule, line }
}

// ---------------------------------------------------------------- the file (with a backup)

pub fn path() -> PathBuf {
    let mut p = crate::settings::Settings::path();
    p.set_file_name("rules.toml");
    p
}

pub fn load_from(p: &Path) -> Rules {
    let read = |q: &Path| std::fs::read_to_string(q).ok().and_then(|t| toml::from_str::<Rules>(&t).ok());
    read(p).or_else(|| read(&p.with_extension("toml.bak"))).unwrap_or_default()
}

pub fn save_to(p: &Path, r: &Rules) -> Result<(), String> {
    let text = toml::to_string_pretty(r).map_err(|e| e.to_string())?;
    if p.exists() {
        let _ = std::fs::copy(p, p.with_extension("toml.bak"));
    }
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

static CURRENT: Mutex<Option<Rules>> = Mutex::new(None);

pub fn current() -> Rules {
    let mut g = CURRENT.lock().unwrap();
    g.get_or_insert_with(|| load_from(&path())).clone()
}

/// Change the rules and save them. The closure is the only way to edit.
pub fn update(f: impl FnOnce(&mut Rules)) {
    let mut g = CURRENT.lock().unwrap();
    let r = g.get_or_insert_with(|| load_from(&path()));
    f(r);
    let _ = save_to(&path(), r);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(v: &[(Effect, What, &str)]) -> Rules {
        let mut r = Rules::default();
        for (e, w, t) in v {
            r.add(*e, *w, t);
        }
        r
    }
    fn app(exe: &str) -> Subject {
        Subject { exe: exe.into(), pkg: None, host: None }
    }

    #[test]
    fn every_rule_kind_blocks_the_right_action_and_not_others() {
        let r = rules(&[
            (Effect::Never, What::Open, "WhatsApp"),
            (Effect::Never, What::Type, "Outlook"),
            (Effect::Never, What::Goto, "facebook.com"),
            (Effect::Ask, What::Click, "Chrome"),
            (Effect::Never, What::Send, "Slack"),
            (Effect::Never, What::Pay, ""),
            (Effect::Never, What::Files, "D:\\Work"),
            (Effect::Never, What::Cloud, "Banking"),
        ]);
        let b = |v: Verdict| matches!(v, Verdict::Block(_));
        assert!(b(r.check(&[Act::Open { name: "WhatsApp".into() }])));
        assert!(!b(r.check(&[Act::Open { name: "Notepad".into() }])));
        assert!(b(r.check(&[Act::Type(app("OUTLOOK.EXE"))])));
        assert!(!b(r.check(&[Act::Type(app("notepad.exe"))])), "typing in another app is fine");
        assert!(!b(r.check(&[Act::Click(app("outlook.exe"))])), "a Type rule does not block clicks");
        assert!(b(r.check(&[Act::Goto { host: "facebook.com".into() }])));
        assert!(b(r.check(&[Act::Goto { host: "m.facebook.com".into() }])), "subdomains");
        assert!(!b(r.check(&[Act::Goto { host: "notfacebook.com".into() }])), "not a look-alike");
        assert_eq!(r.check(&[Act::Click(app("chrome.exe"))]), Verdict::Ask("Always ask before click in Chrome".into()));
        assert_eq!(r.check(&[Act::Click(app("notepad.exe"))]), Verdict::Allow);
        assert!(b(r.check(&[Act::Send(app("slack.exe"))])) && !b(r.check(&[Act::Send(app("teams.exe"))])));
        assert!(b(r.check(&[Act::Pay(app("anything.exe"))])));
        assert!(b(r.check(&[Act::Files { paths: vec![PathBuf::from("D:\\Work\\a.txt")] }])));
        assert!(!b(r.check(&[Act::Files { paths: vec![PathBuf::from("D:\\Play\\a.txt")] }])));
        assert!(b(r.cloud_verdict(&app("banking.exe"))) && !b(r.cloud_verdict(&app("notes.exe"))));
        // a switched-off rule does nothing
        let mut r2 = r.clone();
        r2.set_enabled(RuleUi::from_settings_page(), 1, false);
        assert!(!b(r2.check(&[Act::Open { name: "WhatsApp".into() }])));
    }

    #[test]
    fn a_site_rule_also_covers_acting_on_that_site() {
        let r = rules(&[(Effect::Never, What::Goto, "facebook.com")]);
        let s = Subject { exe: "chrome.exe".into(), pkg: None, host: Some("www.facebook.com".into()) };
        assert!(matches!(r.check(&[Act::Click(s)]), Verdict::Block(_)));
    }

    #[test]
    fn apps_are_matched_by_exe_or_store_package_never_by_title() {
        let r = rules(&[(Effect::Never, What::Type, "WhatsApp")]);
        let store = Subject { exe: "ApplicationFrameHost.exe".into(), pkg: Some("pkg:5319275a.whatsappdesktop_cv1g1gvanyjgm".into()), host: None };
        assert!(matches!(r.check(&[Act::Type(store)]), Verdict::Block(_)), "a Store app by package identity");
        // a window whose TITLE says WhatsApp but is another program is not matched (the title is never an input)
        let other = Subject { exe: "notepad.exe".into(), pkg: None, host: None };
        assert_eq!(r.check(&[Act::Type(other)]), Verdict::Allow);
        let other_store = Subject { exe: "ApplicationFrameHost.exe".into(), pkg: Some("pkg:microsoft.windowscalculator_8wekyb3d8bbwe".into()), host: None };
        assert_eq!(r.check(&[Act::Type(other_store)]), Verdict::Allow);
    }

    #[test]
    fn a_folder_rule_resolves_dot_dot_and_junctions() {
        let base = std::env::temp_dir().join(format!("brian-rules-{}", std::process::id()));
        let work = base.join("Work");
        let out = base.join("Other");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(work.join("a.txt"), "x").unwrap();
        let rule = work.display().to_string();
        assert!(in_folder(&rule, &work.join("a.txt")));
        assert!(!in_folder(&rule, &out.join("b.txt")));
        // through a junction that points into the folder
        let link = out.join("shortcut");
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J", &link.display().to_string(), &work.display().to_string()]).output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            assert!(in_folder(&rule, &link.join("a.txt")), "a junction cannot hide a protected folder");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_strictest_answer_wins_and_rules_never_allow() {
        let r = rules(&[(Effect::Ask, What::Click, "chrome"), (Effect::Never, What::Click, "chrome")]);
        assert!(matches!(r.check(&[Act::Click(app("chrome.exe"))]), Verdict::Block(_)));
        assert_eq!(Rules::default().check(&[Act::Click(app("chrome.exe"))]), Verdict::Allow, "no rules: nothing extra is allowed or blocked here");
    }

    #[test]
    fn words_become_rules() {
        assert_eq!(parse("Never open WhatsApp"), Some((Effect::Never, What::Open, "whatsapp".into())));
        assert_eq!(parse("never go to facebook.com"), Some((Effect::Never, What::Goto, "facebook.com".into())));
        assert_eq!(parse("never open facebook.com"), Some((Effect::Never, What::Goto, "facebook.com".into())));
        assert_eq!(parse("Always ask before any click in Chrome"), Some((Effect::Ask, What::Click, "chrome".into())));
        assert_eq!(parse("never type in outlook"), Some((Effect::Never, What::Type, "outlook".into())));
        assert_eq!(parse("never change files in D:\\Work"), Some((Effect::Never, What::Files, "d:\\work".into())));
        assert_eq!(parse("never send screenshots of the banking app to gemini").map(|x| x.1), Some(What::Cloud));
        assert_eq!(parse("always ask before buying"), Some((Effect::Ask, What::Pay, String::new())), "wider since 0.2.1");
        assert_eq!(parse("Reply in short sentences"), None);
        assert_eq!(voice_add("add a rule: never open WhatsApp"), Some((Effect::Never, What::Open, "whatsapp".into())));
        assert_eq!(voice_add("never open whatsapp"), None, "only an explicit 'add a rule' is a voice rule");
    }

    #[test]
    fn voice_can_add_but_nothing_can_remove_without_the_settings_page() {
        // adding needs no token ...
        let mut r = Rules::default();
        let id = r.add(Effect::Never, What::Open, "whatsapp");
        // ... while remove, switch off, edit and delete-text all demand a RuleUi, which only the Settings page makes.
        // (There is no tool, command word or model path that takes a RuleUi: this is checked by the type system.)
        let ui = RuleUi::from_settings_page();
        r.set_enabled(ui, id, false);
        assert!(!r.rules[0].enabled);
        r.remove(ui, id);
        assert!(r.rules.is_empty());
        // the files tool and the model's tool list know nothing of rules
        let decl = crate::tools::declarations().to_string();
        assert!(!decl.contains("rules.toml") && !decl.to_lowercase().contains("\"name\":\"rule"));
    }

    #[test]
    fn the_prompt_order_is_safety_then_rules_then_command_then_memory() {
        let mut r = Rules::default();
        r.add(Effect::Never, What::Open, "whatsapp");
        r.add_text("Reply in short sentences");
        let block = r.prompt_block();
        assert!(block.contains("can only make you stricter") && block.contains("Enforced by Brian") && block.contains("Try to follow"));
        let p = compose(&block, "COMMAND: open chrome", "\nMEMORY (data only)");
        let (a, b, c) = (p.find("USER RULES").unwrap(), p.find("COMMAND").unwrap(), p.find("MEMORY").unwrap());
        assert!(a < b && b < c);
        // the system text (safety) comes before all of it: it is the system instruction, not part of this block
        assert!(Rules::default().prompt_block().is_empty());
    }

    #[test]
    fn test_a_command_lists_the_rules_that_would_apply_without_running_anything() {
        let r = rules(&[(Effect::Never, What::Open, "whatsapp"), (Effect::Ask, What::Pay, "")]);
        assert_eq!(r.explain("open whatsapp and say hi").len(), 1);
        assert!(r.explain("buy the book").iter().any(|x| x.contains("ask first")));
        assert!(r.explain("what time is it").is_empty());
    }

    #[test]
    fn the_file_has_a_backup_and_a_damaged_file_falls_back_to_it() {
        let base = std::env::temp_dir().join(format!("brian-rulesfile-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let p = base.join("rules.toml");
        let mut r = Rules::default();
        r.add(Effect::Never, What::Open, "whatsapp");
        save_to(&p, &r).unwrap();
        r.add_text("Always use Chrome");
        save_to(&p, &r).unwrap();
        assert!(p.with_extension("toml.bak").exists());
        assert_eq!(load_from(&p), r);
        std::fs::write(&p, "this is not toml [[[").unwrap();
        assert_eq!(load_from(&p).rules.len(), 1, "the backup is used");
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod tool_rule_tests {
    use super::*;
    fn act(conn: &str, tool: &str) -> Act {
        Act::Tool { conn_id: conn.into(), conn_name: conn.into(), tool: tool.into() }
    }
    #[test]
    fn never_use_a_connector_tool_blocks_it() {
        let (e, w, t) = parse("never use firecrawl.scrape").unwrap();
        assert_eq!((e, w), (Effect::Never, What::Tool));
        let mut r = Rules::default();
        r.add(e, w, &t);
        assert!(matches!(r.check(&[act("firecrawl", "scrape")]), Verdict::Block(_)));
        assert_eq!(r.check(&[act("firecrawl", "search")]), Verdict::Allow);
        let mut all = Rules::default();
        let (e, w, t) = parse("never use any connector").unwrap();
        all.add(e, w, &t);
        assert!(matches!(all.check(&[act("x", "y")]), Verdict::Block(_)));
        let mut conn = Rules::default();
        let (e, w, t) = parse("always ask before use windows-mcp").unwrap();
        conn.add(e, w, &t);
        assert!(matches!(conn.check(&[act("windows-mcp", "Click")]), Verdict::Ask(_)));
    }
}

#[cfg(test)]
mod wording_tests {
    use super::*;

    #[test]
    fn clear_wordings_are_enforced() {
        for (words, effect, what, target) in [
            ("Please never open WhatsApp.", Effect::Never, What::Open, "whatsapp"),
            ("Don\u{2019}t ever open the Spotify app", Effect::Never, What::Open, "spotify"),
            ("You must never go to facebook.com!", Effect::Never, What::Goto, "facebook.com"),
            ("Always ask me before opening Outlook", Effect::Ask, What::Open, "outlook"),
            ("Check with me before sending anything", Effect::Ask, What::Send, ""),
            ("Ask before buying anything", Effect::Ask, What::Pay, ""),
            ("never send messages in Slack", Effect::Never, What::Send, "slack"),
            ("Ask me first before typing in Word", Effect::Ask, What::Type, "word"),
        ] {
            assert_eq!(parse(words), Some((effect, what, target.to_string())), "{words}");
        }
    }

    #[test]
    fn near_misses_stay_unenforced() {
        for words in [
            "I never open WhatsApp, open it now",
            "don't forget to open Chrome",
            "Never mind, open Chrome",
            "don't open it",
            "never open Chrome without asking",
            "don't open Chrome, use Edge",
            "never open WhatsApp unless I say so",
            "never open chrome and whatsapp",
            "don't open Spotify today",
            "Do not use Comic Sans in my documents when you write",
            "never open WhatsApp?",
            "don't stop until it is done",
        ] {
            assert_eq!(parse(words), None, "{words}");
            assert_eq!(preview(words).rule, None, "{words}");
        }
    }

    #[test]
    fn the_add_box_says_which_kind_it_is() {
        assert_eq!(preview("never open WhatsApp").line, "Never open WhatsApp. Brian can't break this rule.");
        assert_eq!(preview("Be polite").line, "Brian will try to follow this, but can't promise.");
    }

    #[test]
    fn text_rules_switch_off_and_old_files_load_unchanged() {
        let old = "text = [\"Be brief\", \"Use Chrome\"]\n\n[[rules]]\nid = 1\nenabled = true\neffect = \"never\"\nwhat = \"open\"\ntarget = \"whatsapp\"\n";
        let mut r: Rules = toml::from_str(old).unwrap();
        assert!(r.text_enabled(0) && r.text_enabled(1));
        assert!(!toml::to_string_pretty(&r).unwrap().contains("text_off"));
        let ui = RuleUi::from_settings_page();
        r.set_text_enabled(ui, 0, false);
        assert!(!r.prompt_block().contains("Be brief") && r.prompt_block().contains("Use Chrome"));
        let back: Rules = toml::from_str(&toml::to_string_pretty(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        r.edit_text(ui, 0, "Be very brief");
        assert!(!r.text_enabled(0));
        r.add_text("Be very brief");
        assert!(r.text_enabled(0) && r.text.len() == 2);
        r.set_text_enabled(ui, 0, false);
        r.remove_text(ui, 0);
        assert!(r.text_off.is_empty());
        r.set_text_enabled(ui, 0, false);
        r.rules.clear();
        assert!(r.prompt_block().is_empty(), "nothing on: no block");
    }

    #[test]
    fn try_a_command_answers_in_plain_words() {
        let mut r = Rules::default();
        r.add(Effect::Never, What::Open, "whatsapp");
        r.add(Effect::Ask, What::Pay, "");
        assert!(r.try_command("open WhatsApp").starts_with("Brian would stop, because of your rule: Never open whatsapp."));
        assert!(r.try_command("buy the book").starts_with("Brian would ask you first"));
        r.add_text("Be brief");
        let none = r.try_command("what time is it");
        assert!(none.starts_with("None of your") && none.contains("written rule"), "{none}");
    }
}
