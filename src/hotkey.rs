//! Global hotkeys: the talk key (press/release) and a stop key active only while a task runs.
//! Also the key table used by the Settings key picker: names, labels, virtual-key codes, warnings.

use anyhow::{anyhow, Result};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    TalkPressed,
    TalkReleased,
    Stop,
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    talk: Option<HotKey>,
    stop: Option<HotKey>,
    stop_registered: bool,
    held: Option<HotKey>,
}

pub struct KeyDef {
    pub code: Code,
    pub name: String,
    pub label: String,
    pub vk: u16,
}

/// Every key the picker accepts. Esc is the stop key and is deliberately absent.
pub fn key_table() -> &'static [KeyDef] {
    static T: OnceLock<Vec<KeyDef>> = OnceLock::new();
    T.get_or_init(|| {
        let mut v = Vec::new();
        let mut add = |code: Code, name: &str, label: &str, vk: u16| v.push(KeyDef { code, name: name.into(), label: label.into(), vk });
        let f = [Code::F1, Code::F2, Code::F3, Code::F4, Code::F5, Code::F6, Code::F7, Code::F8, Code::F9, Code::F10, Code::F11, Code::F12, Code::F13, Code::F14, Code::F15, Code::F16, Code::F17, Code::F18, Code::F19, Code::F20, Code::F21, Code::F22, Code::F23, Code::F24];
        for (i, c) in f.iter().enumerate() {
            add(*c, &format!("f{}", i + 1), &format!("F{}", i + 1), 0x70 + i as u16);
        }
        let letters = [Code::KeyA, Code::KeyB, Code::KeyC, Code::KeyD, Code::KeyE, Code::KeyF, Code::KeyG, Code::KeyH, Code::KeyI, Code::KeyJ, Code::KeyK, Code::KeyL, Code::KeyM, Code::KeyN, Code::KeyO, Code::KeyP, Code::KeyQ, Code::KeyR, Code::KeyS, Code::KeyT, Code::KeyU, Code::KeyV, Code::KeyW, Code::KeyX, Code::KeyY, Code::KeyZ];
        for (i, c) in letters.iter().enumerate() {
            let ch = (b'a' + i as u8) as char;
            add(*c, &ch.to_string(), &ch.to_ascii_uppercase().to_string(), 0x41 + i as u16);
        }
        let digits = [Code::Digit0, Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4, Code::Digit5, Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9];
        for (i, c) in digits.iter().enumerate() {
            add(*c, &i.to_string(), &i.to_string(), 0x30 + i as u16);
        }
        let pad = [Code::Numpad0, Code::Numpad1, Code::Numpad2, Code::Numpad3, Code::Numpad4, Code::Numpad5, Code::Numpad6, Code::Numpad7, Code::Numpad8, Code::Numpad9];
        for (i, c) in pad.iter().enumerate() {
            add(*c, &format!("numpad{i}"), &format!("Numpad {i}"), 0x60 + i as u16);
        }
        add(Code::NumpadMultiply, "numpadmultiply", "Numpad *", 0x6A);
        add(Code::NumpadAdd, "numpadadd", "Numpad +", 0x6B);
        add(Code::NumpadSubtract, "numpadsubtract", "Numpad -", 0x6D);
        add(Code::NumpadDecimal, "numpaddecimal", "Numpad .", 0x6E);
        add(Code::NumpadDivide, "numpaddivide", "Numpad /", 0x6F);
        add(Code::Space, "space", "Space", 0x20);
        add(Code::Enter, "enter", "Enter", 0x0D);
        add(Code::Tab, "tab", "Tab", 0x09);
        add(Code::Backspace, "backspace", "Backspace", 0x08);
        add(Code::Insert, "insert", "Insert", 0x2D);
        add(Code::Delete, "delete", "Delete", 0x2E);
        add(Code::Home, "home", "Home", 0x24);
        add(Code::End, "end", "End", 0x23);
        add(Code::PageUp, "pageup", "Page Up", 0x21);
        add(Code::PageDown, "pagedown", "Page Down", 0x22);
        add(Code::ArrowLeft, "left", "Left", 0x25);
        add(Code::ArrowUp, "up", "Up", 0x26);
        add(Code::ArrowRight, "right", "Right", 0x27);
        add(Code::ArrowDown, "down", "Down", 0x28);
        add(Code::Pause, "pause", "Pause", 0x13);
        add(Code::ScrollLock, "scrolllock", "Scroll Lock", 0x91);
        add(Code::Semicolon, "semicolon", ";", 0xBA);
        add(Code::Equal, "equal", "=", 0xBB);
        add(Code::Comma, "comma", ",", 0xBC);
        add(Code::Minus, "minus", "-", 0xBD);
        add(Code::Period, "period", ".", 0xBE);
        add(Code::Slash, "slash", "/", 0xBF);
        add(Code::Backquote, "backquote", "`", 0xC0);
        add(Code::BracketLeft, "bracketleft", "[", 0xDB);
        add(Code::Backslash, "backslash", "\\", 0xDC);
        add(Code::BracketRight, "bracketright", "]", 0xDD);
        add(Code::Quote, "quote", "'", 0xDE);
        v
    })
}

fn code_from_name(name: &str) -> Option<Code> {
    let n = name.trim().to_ascii_lowercase();
    let n = match n.as_str() {
        "esc" => "escape",
        "return" => "enter",
        "del" => "delete",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "arrowup" => "up",
        "arrowdown" => "down",
        "arrowleft" => "left",
        "arrowright" => "right",
        o => o,
    };
    if n == "escape" {
        return Some(Code::Escape);
    }
    key_table().iter().find(|k| k.name == n).map(|k| k.code)
}

fn name_of(code: Code) -> Option<&'static str> {
    if code == Code::Escape {
        return Some("Escape");
    }
    key_table().iter().find(|k| k.code == code).map(|k| k.name.as_str())
}

/// Windows virtual-key code -> key the picker supports (None for modifiers, mouse buttons, Esc, unknown keys).
pub fn vk_to_code(vk: u16) -> Option<Code> {
    key_table().iter().find(|k| k.vk == vk).map(|k| k.code)
}

/// Settings text for a hotkey, e.g. "Ctrl+Shift+F9". Round-trips through `parse_hotkey`.
pub fn format_hotkey(k: &HotKey) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (m, n) in [(Modifiers::CONTROL, "Ctrl"), (Modifiers::ALT, "Alt"), (Modifiers::SHIFT, "Shift"), (Modifiers::META, "Win")] {
        if k.mods.contains(m) {
            parts.push(n.into());
        }
    }
    parts.push(name_of(k.key).unwrap_or("?").to_string());
    parts.join("+")
}

/// What to show the user for a stored key: "F9", "Ctrl+Shift+Numpad 5". Unreadable text is shown as typed.
pub fn display_hotkey(s: &str) -> String {
    let Ok(k) = parse_hotkey(s) else { return s.to_string() };
    let mut parts: Vec<String> = Vec::new();
    for (m, n) in [(Modifiers::CONTROL, "Ctrl"), (Modifiers::ALT, "Alt"), (Modifiers::SHIFT, "Shift"), (Modifiers::META, "Win")] {
        if k.mods.contains(m) {
            parts.push(n.into());
        }
    }
    parts.push(key_table().iter().find(|d| d.code == k.key).map(|d| d.label.clone()).unwrap_or_else(|| "Esc".into()));
    parts.join("+")
}

/// Why a captured key can't be the talk key, if it can't.
pub fn reject_reason(k: &HotKey) -> Option<&'static str> {
    if k.key == Code::Escape {
        return Some("Esc is the stop key, so it can't be the talk key.");
    }
    if !key_table().iter().any(|d| d.code == k.key) {
        return Some("That key isn't supported.");
    }
    None
}

/// Keys that would break normal typing or navigation everywhere while Brian owns them.
pub fn needs_warning(k: &HotKey) -> bool {
    let plain = !k.mods.intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::META);
    if !plain {
        return false;
    }
    let c = format!("{:?}", k.key);
    c.starts_with("Key") && c.len() == 4
        || c.starts_with("Digit")
        || matches!(k.key, Code::Space | Code::Enter | Code::Tab | Code::Backspace | Code::ArrowLeft | Code::ArrowRight | Code::ArrowUp | Code::ArrowDown)
}

pub const WARNING_TEXT: &str = "Brian will take over this key in every app while it's open. Use it anyway?";

/// Registration seam so rollback is testable without the operating system.
pub trait Reg {
    fn reg(&mut self, k: HotKey) -> Result<(), String>;
    fn unreg(&mut self, k: HotKey);
}

/// Swap the talk key. The old key is released first (so it can be picked again); if the new key can't be
/// registered the old one is registered again and the error says so plainly.
pub fn switch_talk(r: &mut impl Reg, old: Option<HotKey>, new: HotKey) -> Result<(), String> {
    if let Some(o) = old {
        r.unreg(o);
    }
    match r.reg(new) {
        Ok(()) => Ok(()),
        Err(e) => {
            if let Some(o) = old {
                let _ = r.reg(o);
            }
            let _ = e;
            Err(format!("{} is in use by another app, so Brian kept {}.", format_label(&new), old.map(|o| format_label(&o)).unwrap_or_else(|| "the old key".into())))
        }
    }
}

fn format_label(k: &HotKey) -> String {
    display_hotkey(&format_hotkey(k))
}

impl Reg for GlobalHotKeyManager {
    fn reg(&mut self, k: HotKey) -> Result<(), String> {
        self.register(k).map_err(|e| e.to_string())
    }
    fn unreg(&mut self, k: HotKey) {
        let _ = self.unregister(k);
    }
}
/// Parse "F9", "Escape", "Ctrl+Shift+X".
pub fn parse_hotkey(s: &str) -> Result<HotKey> {
    let mut mods = Modifiers::empty();
    let mut code = None;
    for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "shift" => mods |= Modifiers::SHIFT,
            "alt" => mods |= Modifiers::ALT,
            "win" | "super" | "meta" => mods |= Modifiers::META,
            other => {
                code = Some(code_from_name(other).ok_or_else(|| anyhow!("unknown key '{part}' in '{s}'"))?);
            }
        }
    }
    let code = code.ok_or_else(|| anyhow!("no key in hotkey '{s}'"))?;
    Ok(HotKey::new(if mods.is_empty() { None } else { Some(mods) }, code))
}

impl Hotkeys {
    /// Must be created on the main (UI) thread so the message loop services it.
    pub fn new(push_to_talk: &str, stop_key: &str) -> Result<Hotkeys> {
        let manager = GlobalHotKeyManager::new().map_err(|e| anyhow!("hotkey manager: {e}"))?;
        let mut h = Hotkeys { manager, talk: None, stop: None, stop_registered: false, held: None };
        h.reconfigure(push_to_talk, stop_key)?;
        Ok(h)
    }

    /// Re-register keys after settings change. Returns an error describing bad keys (others still applied).
    pub fn reconfigure(&mut self, push_to_talk: &str, stop_key: &str) -> Result<()> {
        if let Some(t) = self.talk.take() {
            let _ = self.manager.unregister(t);
        }
        if let Some(s) = self.stop.take() {
            if self.stop_registered {
                let _ = self.manager.unregister(s);
            }
        }
        let was_active = self.stop_registered;
        self.stop_registered = false;
        let mut err = None;
        match parse_hotkey(push_to_talk) {
            Ok(k) => match self.manager.register(k) {
                Ok(()) => self.talk = Some(k),
                Err(e) => err = Some(anyhow!("cannot register push-to-talk '{push_to_talk}': {e}")),
            },
            Err(e) => err = Some(e),
        }
        match parse_hotkey(stop_key) {
            Ok(k) => self.stop = Some(k),
            Err(e) => err = Some(e),
        }
        if was_active {
            self.set_stop_active(true);
        }
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    pub fn set_stop_active(&mut self, active: bool) {
        let Some(k) = self.stop else { return };
        if active && !self.stop_registered {
            if self.manager.register(k).is_ok() {
                self.stop_registered = true;
            }
        } else if !active && self.stop_registered {
            let _ = self.manager.unregister(k);
            self.stop_registered = false;
        }
    }

    /// Start capturing a new key: release the current one so it can be picked again.
    pub fn begin_capture(&mut self) {
        if self.held.is_none() {
            self.held = self.talk.take();
            if let Some(k) = self.held {
                let _ = self.manager.unregister(k);
            }
        }
    }

    /// Cancel a capture: the old key works again.
    pub fn cancel_capture(&mut self) {
        if let Some(k) = self.held.take() {
            if self.manager.register(k).is_ok() {
                self.talk = Some(k);
            }
        }
    }

    /// Make `new` the talk key. On failure the old key is registered again and the error says so.
    pub fn commit_capture(&mut self, new: HotKey) -> Result<(), String> {
        let old = self.held.take().or(self.talk.take());
        match switch_talk(&mut self.manager, old, new) {
            Ok(()) => {
                self.talk = Some(new);
                Ok(())
            }
            Err(e) => {
                self.talk = old;
                Err(e)
            }
        }
    }

    pub fn poll(&self) -> Vec<HotkeyEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            if Some(ev.id) == self.talk.map(|k| k.id()) {
                out.push(match ev.state {
                    HotKeyState::Pressed => HotkeyEvent::TalkPressed,
                    HotKeyState::Released => HotkeyEvent::TalkReleased,
                });
            } else if Some(ev.id) == self.stop.map(|k| k.id()) && ev.state == HotKeyState::Pressed {
                out.push(HotkeyEvent::Stop);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_round_trips() {
        for d in key_table() {
            for mods in [Modifiers::empty(), Modifiers::CONTROL | Modifiers::SHIFT, Modifiers::ALT | Modifiers::META] {
                let k = HotKey::new(if mods.is_empty() { None } else { Some(mods) }, d.code);
                let s = format_hotkey(&k);
                let back = parse_hotkey(&s).unwrap_or_else(|e| panic!("{s}: {e}"));
                assert_eq!(back, k, "{s}");
                assert!(!display_hotkey(&s).is_empty());
            }
        }
        assert_eq!(display_hotkey("F9"), "F9");
        assert_eq!(display_hotkey("ctrl+numpad5"), "Ctrl+Numpad 5");
        assert_eq!(format_hotkey(&parse_hotkey("win+alt+pageup").unwrap()), "Alt+Win+pageup");
    }

    #[test]
    fn supported_keys_exist() {
        let names: Vec<&str> = key_table().iter().map(|k| k.name.as_str()).collect();
        for n in ["f1", "f24", "insert", "home", "end", "pageup", "pagedown", "pause", "scrolllock", "numpad0", "numpadadd", "a", "9", "space", "minus", "backquote"] {
            assert!(names.contains(&n), "{n}");
        }
        assert_eq!(vk_to_code(0x78), Some(Code::F9));
        assert_eq!(vk_to_code(0x1B), None, "Esc");
        assert_eq!(vk_to_code(0x10), None, "Shift alone");
        assert_eq!(vk_to_code(0x01), None, "mouse button");
    }

    #[test]
    fn rejects_and_warns() {
        assert!(reject_reason(&parse_hotkey("Escape").unwrap()).is_some());
        assert!(reject_reason(&parse_hotkey("Ctrl+Escape").unwrap()).is_some());
        assert!(reject_reason(&parse_hotkey("F9").unwrap()).is_none());
        assert!(parse_hotkey("Ctrl+").is_err());
        assert!(parse_hotkey("banana").is_err());
        for s in ["a", "5", "space", "enter", "tab", "backspace", "left", "shift+q"] {
            assert!(needs_warning(&parse_hotkey(s).unwrap()), "{s}");
        }
        for s in ["F9", "ctrl+a", "alt+space", "win+5", "insert", "pause", "numpad3", "ctrl+shift+left"] {
            assert!(!needs_warning(&parse_hotkey(s).unwrap()), "{s}");
        }
    }

    struct Fake {
        taken: Vec<HotKey>,
        busy: Vec<HotKey>,
    }
    impl Reg for Fake {
        fn reg(&mut self, k: HotKey) -> Result<(), String> {
            if self.busy.contains(&k) || self.taken.contains(&k) {
                return Err("in use".into());
            }
            self.taken.push(k);
            Ok(())
        }
        fn unreg(&mut self, k: HotKey) {
            self.taken.retain(|x| *x != k);
        }
    }

    #[test]
    fn failed_registration_keeps_the_old_key() {
        let (f9, f10, f11) = (parse_hotkey("F9").unwrap(), parse_hotkey("F10").unwrap(), parse_hotkey("F11").unwrap());
        let mut r = Fake { taken: vec![f9], busy: vec![f10] };
        let e = switch_talk(&mut r, Some(f9), f10).unwrap_err();
        assert!(e.contains("another app") && e.contains("F9"), "{e}");
        assert_eq!(r.taken, vec![f9], "old key still registered");
        assert!(switch_talk(&mut r, Some(f9), f11).is_ok());
        assert_eq!(r.taken, vec![f11]);
        // picking the same key again works because the old one is released first
        assert!(switch_talk(&mut r, Some(f11), f11).is_ok());
    }
}
