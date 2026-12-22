//! Stored record types. Debug output never shows text: only ids, so a `{:?}` in a log cannot leak memory.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Done,
    Failed,
    Denied,
    Stopped,
}

impl Outcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Failed => "failed",
            Outcome::Denied => "denied",
            Outcome::Stopped => "stopped",
        }
    }
    /// Map the final summary line of a job (as agent.rs emits it) to an outcome.
    pub fn from_summary(summary: &str, any_denied: bool) -> Outcome {
        let s = summary.trim_start();
        if s.starts_with("Stopped") {
            Outcome::Stopped
        } else if any_denied {
            Outcome::Denied
        } else if s.starts_with("Stuck") || s.starts_with("Nothing moved") || s.starts_with("Question") || s.starts_with("Error") || s.starts_with("Failed") {
            Outcome::Failed
        } else {
            Outcome::Done
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntityKind {
    Person,
    App,
    Site,
    Project,
    Place,
    Thing,
    Preference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// the user said "remember ..."
    Asked,
    /// Brian understood it from a plain statement in the user's own command
    Extracted,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Obj {
    Entity(u64),
    Literal(String),
}

pub const USER_ID: u64 = 1;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub id: u64,
    pub kind: EntityKind,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub created: i64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub id: u64,
    pub subj: u64,
    pub rel: String,
    pub obj: Obj,
    /// readable sentence: the text shown to the user and to the model
    pub text: String,
    pub created: i64,
    pub confirmed: i64,
    #[serde(default)]
    pub confirm_n: u32,
    pub used_at: i64,
    #[serde(default)]
    pub uses: u32,
    pub valid_from: i64,
    #[serde(default)]
    pub valid_to: Option<i64>,
    pub source: Source,
    pub confidence: f32,
    #[serde(default)]
    pub episode: Option<u64>,
    #[serde(default)]
    pub archived: Option<i64>,
}

impl Edge {
    pub fn active(&self) -> bool {
        self.valid_to.is_none() && self.archived.is_none()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct GraphFile {
    pub schema: u32,
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub last_maint: i64,
    pub entities: Vec<Entity>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct HowTo {
    pub id: u64,
    pub name: String,
    pub triggers: Vec<String>,
    pub steps: Vec<String>,
    #[serde(default)]
    pub slots: Vec<String>,
    pub created: i64,
    pub updated: i64,
    #[serde(default)]
    pub success: u32,
    #[serde(default)]
    pub failure: u32,
    #[serde(default)]
    pub used_at: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct HowToFile {
    pub schema: u32,
    pub howtos: Vec<HowTo>,
}

fn one() -> u32 {
    1
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    #[serde(default = "one")]
    pub v: u32,
    pub id: u64,
    pub ts: i64,
    #[serde(default)]
    pub tz: i32,
    pub command: String,
    pub outcome: Outcome,
    pub result: String,
    pub place: String,
    pub secs: u32,
    /// a condensed line for one day and one app (old episodes are condensed before they are deleted)
    #[serde(default)]
    pub summary: bool,
    #[serde(default = "one")]
    pub count: u32,
}

macro_rules! id_debug {
    ($($t:ident),*) => {$(
        impl fmt::Debug for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($t), "#{}"), self.id)
            }
        }
    )*};
}
id_debug!(Entity, Edge, HowTo, Episode);

impl fmt::Debug for Obj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Obj::Entity(i) => write!(f, "Entity#{i}"),
            Obj::Literal(_) => write!(f, "Literal"),
        }
    }
}
