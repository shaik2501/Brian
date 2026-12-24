//! Several saved Gemini keys, and the move to a backup key when Google refuses the one in use.
//!
//! The keys live in settings.toml, like the single key did. `Settings::api_key` stays "the key in use", so the rest
//! of the program is unchanged; `keys` and `key_id` hold the list. Every function here keeps the two in step, so a
//! page may also set `api_key` directly (that changes the key in use). Keys from the Windows environment or a file
//! are never copied into the list by themselves.
//!
//! Page use: change the live settings with these functions, then `save()`. Check a key with
//! `setup::check_key(&key, model)` before `add`, and give the result to `record_check`.
use crate::settings::{KeySource, Settings};
use crate::setup::KeyCheck;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, RwLock};

pub const BACKUP_NOTE: &str = "A backup key is used if this one stops working. It doesn't add more free requests.";
/// The job's last line when no saved key is left; the page shows a button to the key part next to it.
pub const ALL_REFUSED: &str = "Google refused every saved Gemini key. Open Setup and check your key.";

/// A key value: stored as a plain string (as before), never shown by Debug.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([key])")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    #[default]
    Unchecked,
    Works,
    Refused,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedKey {
    pub id: u64,
    pub name: String,
    pub key: Secret,
    /// unix time of the last check, 0 = never
    pub checked: i64,
    pub state: KeyState,
}

/// One row of the list on the page. It holds no key.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyRow {
    pub id: u64,
    pub name: String,
    /// "ends in ...x7Qa"
    pub ends: String,
    pub state: KeyState,
    pub checked: i64,
    pub in_use: bool,
}

/// "ends in ...x7Qa": the last four characters, and nothing at all of a very short key.
pub fn ends(key: &str) -> String {
    let c: Vec<char> = key.trim().chars().collect();
    if c.len() < 8 {
        "ends in ...".into()
    } else {
        format!("ends in ...{}", c[c.len() - 4..].iter().collect::<String>())
    }
}

/// Bring the list and `api_key` in step. An old settings file with one key becomes "Main key".
pub fn normalize(s: &mut Settings) {
    let in_use = s.api_key.trim().to_string();
    if s.keys.is_empty() {
        if in_use.is_empty() {
            s.key_id = 0;
        } else {
            s.keys.push(SavedKey { id: 1, name: "Main key".into(), key: Secret(in_use), ..Default::default() });
            s.key_id = 1;
        }
        return;
    }
    let at = s.keys.iter().position(|k| k.id == s.key_id).unwrap_or(0);
    s.key_id = s.keys[at].id;
    if in_use.is_empty() {
        s.api_key = s.keys[at].key.0.clone();
    } else if s.keys[at].key.0 != in_use {
        match s.keys.iter().find(|k| k.key.0 == in_use) {
            Some(k) => s.key_id = k.id,
            // `api_key` was set to a new key: the key in use was changed
            None => s.keys[at] = SavedKey { key: Secret(in_use), checked: 0, state: KeyState::Unchecked, ..s.keys[at].clone() },
        }
    }
}

pub fn rows(s: &Settings) -> Vec<KeyRow> {
    let mut s = s.clone();
    normalize(&mut s);
    s.keys.iter().map(|k| KeyRow { id: k.id, name: k.name.clone(), ends: ends(&k.key.0), state: k.state, checked: k.checked, in_use: k.id == s.key_id }).collect()
}

/// The line "Main key, ends in ...x7Qa", with the source when the key is not saved in Brian. None = no key at all.
pub fn in_use_line(s: &Settings) -> Option<String> {
    if let Some(r) = rows(s).into_iter().find(|r| r.in_use) {
        return Some(format!("{}, {}", r.name, r.ends));
    }
    let from = match s.key_source()? {
        KeySource::Environment => "Windows environment",
        _ => "a file",
    };
    Some(format!("Key from {from}, {}", ends(&s.resolve_api_key()?)))
}

/// The value of one saved key, for checking it. Never show or log it.
pub fn value(s: &Settings, id: u64) -> Option<String> {
    let mut s = s.clone();
    normalize(&mut s);
    s.keys.into_iter().find(|k| k.id == id).map(|k| k.key.0)
}

fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(40).collect::<String>().trim().to_string()
}

/// Add a key that passed its check. The first one becomes the key in use; an empty name gets "Key 2" and so on.
pub fn add(s: &mut Settings, name: &str, key: &str) -> Result<u64, String> {
    normalize(s);
    let key = key.trim();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err("That doesn't look like a key.".into());
    }
    if let Some(k) = s.keys.iter().find(|k| k.key.0 == key) {
        return Err(format!("This key is already saved as \"{}\".", k.name));
    }
    let id = s.keys.iter().map(|k| k.id).max().unwrap_or(0) + 1;
    let name = match clean_name(name) {
        n if n.is_empty() && s.keys.is_empty() => "Main key".into(),
        n if n.is_empty() => format!("Key {id}"),
        n => n,
    };
    s.keys.push(SavedKey { id, name, key: Secret(key.to_string()), ..Default::default() });
    if s.keys.len() == 1 {
        s.key_id = id;
        s.api_key = key.to_string();
    }
    Ok(id)
}

pub fn rename(s: &mut Settings, id: u64, name: &str) -> Result<(), String> {
    normalize(s);
    let name = clean_name(name);
    if name.is_empty() {
        return Err("Give the key a name.".into());
    }
    s.keys.iter_mut().find(|k| k.id == id).map(|k| k.name = name).ok_or_else(|| "That key is gone.".into())
}

pub fn use_key(s: &mut Settings, id: u64) -> Result<(), String> {
    normalize(s);
    let k = s.keys.iter().find(|k| k.id == id).ok_or("That key is gone.")?;
    s.api_key = k.key.0.clone();
    s.key_id = id;
    Ok(())
}

/// Remove a key (ask first). The only key can't be removed; removing the one in use needs `next`.
pub fn remove(s: &mut Settings, id: u64, next: Option<u64>) -> Result<(), String> {
    normalize(s);
    if !s.keys.iter().any(|k| k.id == id) {
        return Err("That key is gone.".into());
    }
    if s.keys.len() == 1 {
        return Err("This is your only key. Add another one first.".into());
    }
    if id == s.key_id {
        let next = next.filter(|n| *n != id).ok_or("Choose which key to use instead.")?;
        use_key(s, next)?;
    }
    s.keys.retain(|k| k.id != id);
    Ok(())
}

/// Note the result of `setup::check_key` for a saved key. A limit or a busy server leaves its state as it was.
pub fn record_check(s: &mut Settings, id: u64, got: &KeyCheck, now: i64) {
    normalize(s);
    if let Some(k) = s.keys.iter_mut().find(|k| k.id == id) {
        k.checked = now;
        if got.passed() {
            k.state = KeyState::Works;
        } else if *got == KeyCheck::WrongKey {
            k.state = KeyState::Refused;
        }
    }
}

/// A page that saves an older copy of the settings keeps the live keys with this.
pub fn keep_live(new: &mut Settings, live: &Settings) {
    new.api_key = live.api_key.clone();
    new.keys = live.keys.clone();
    new.key_id = live.key_id;
}

// ---------------------------------------------------------------- the backup rule

/// Did Google refuse the key itself? Never for a limit, a busy server, a timeout, or a region, billing or model
/// refusal. `body` is Google's whole error answer.
pub fn refused(status: u16, body: &str) -> bool {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let message = v["error"]["message"].as_str().unwrap_or(body).to_lowercase();
    let reason = |r: &str| v["error"]["details"].as_array().is_some_and(|a| a.iter().any(|d| d["reason"].as_str() == Some(r)));
    let invalid = reason("API_KEY_INVALID") || message.contains("api key not valid") || message.contains("api key expired");
    match status {
        401 => true,
        400 => invalid,
        403 => invalid || (message.contains("api key") && ["leaked", "disabled", "deleted", "expired", "revoked"].iter().any(|w| message.contains(w))),
        _ => false,
    }
}

static LIVE: Mutex<Option<Arc<RwLock<Settings>>>> = Mutex::new(None);
static NOTICE: Mutex<Option<String>> = Mutex::new(None);

/// The settings the running program uses. Without this no key is ever switched.
pub fn install(live: Arc<RwLock<Settings>>) {
    *LIVE.lock().unwrap() = Some(live);
}

fn live() -> Option<Arc<RwLock<Settings>>> {
    LIVE.lock().unwrap().clone()
}

/// "Google refused ... Brian now uses ...", once per switch.
pub fn take_notice() -> Option<String> {
    NOTICE.lock().unwrap().take()
}

/// The key a request should use: a job that started on a key since refused carries on with the key now in use.
pub fn follow(key: &str) -> String {
    if let Some(l) = live() {
        let mut s = l.read().unwrap().clone();
        normalize(&mut s);
        let dead = |v: &str| s.keys.iter().any(|k| k.key.0 == v && k.state == KeyState::Refused);
        if dead(key) && !s.api_key.is_empty() && !dead(&s.api_key) {
            return s.api_key.clone();
        }
    }
    key.to_string()
}

#[derive(Debug, PartialEq)]
pub enum Failover {
    /// carry on with this key
    Next(Secret),
    /// every saved key is refused
    NoneLeft,
    /// the refused key is not one of the saved ones: keep Google's own error
    NotSaved,
}

/// Google refused `dead`: remember that, and move to the next saved key that was not refused.
pub fn fail_over(dead: &str) -> Failover {
    let Some(l) = live() else { return Failover::NotSaved };
    let mut s = l.write().unwrap();
    normalize(&mut s);
    let Some(at) = s.keys.iter().position(|k| k.key.0 == dead) else { return Failover::NotSaved };
    s.keys[at].state = KeyState::Refused;
    // another request may have moved on already
    let next = if s.api_key != dead && s.keys.iter().any(|k| k.id == s.key_id && k.state != KeyState::Refused) {
        Some(s.api_key.clone())
    } else {
        let n = s.keys.len();
        let found = (1..n).map(|i| &s.keys[(at + i) % n]).find(|k| k.state != KeyState::Refused).map(|k| (k.id, k.name.clone(), k.key.0.clone()));
        found.map(|(id, name, key)| {
            *NOTICE.lock().unwrap() = Some(format!("Google refused the key \"{}\". Brian now uses \"{name}\".", s.keys[at].name));
            s.key_id = id;
            s.api_key = key.clone();
            key
        })
    };
    // tests never write a settings file
    if !cfg!(test) {
        if let Err(e) = s.save() {
            crate::runlog::line(&format!("could not save the settings after a key change: {e}"));
        }
    }
    match next {
        Some(k) => Failover::Next(Secret(k)),
        None => Failover::NoneLeft,
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
