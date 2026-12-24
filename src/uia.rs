//! UI Automation helpers. All calls must happen on the agent thread (COM MTA).
use anyhow::{anyhow, Result};
use std::cell::RefCell;
use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;

thread_local! {
    static UIA: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}

pub(crate) fn auto() -> Result<IUIAutomation> {
    UIA.with(|c| {
        if let Some(a) = c.borrow().as_ref() {
            return Ok(a.clone());
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED); // ignore "already initialized"
            let a: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|e| anyhow!("UIA init: {e}"))?;
            *c.borrow_mut() = Some(a.clone());
            Ok(a)
        }
    })
}

fn name_of(el: &IUIAutomationElement) -> String {
    unsafe { el.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default() }
}

pub fn control_type_name(id: i32) -> String {
    match id {
        50000 => "Button", 50002 => "CheckBox", 50003 => "ComboBox", 50004 => "Edit", 50005 => "Hyperlink",
        50006 => "Image", 50007 => "ListItem", 50008 => "List", 50009 => "Menu", 50010 => "MenuBar",
        50011 => "MenuItem", 50013 => "RadioButton", 50018 => "Tab", 50019 => "TabItem", 50020 => "Text",
        50023 => "TreeItem", 50025 => "Custom", 50026 => "Group", 50030 => "Document", 50032 => "Window",
        50033 => "Pane",
        n => return format!("ControlType {n}"),
    }
    .to_string()
}

/// Reject containers: must contain the point, be <= 15% of the monitor, and not be Window/Pane/Document.
fn acceptable(el: &IUIAutomationElement, x: i32, y: i32, mon_area: f64, in_doc: bool) -> bool {
    unsafe {
        let Ok(ct) = el.CurrentControlType() else { return false };
        if ct == UIA_WindowControlTypeId || ct == UIA_PaneControlTypeId || ct == UIA_DocumentControlTypeId {
            return false;
        }
        if in_doc {
            // inside web content only named, genuinely interactive controls (Group/Custom/Text/Image/Pane invokes are no-ops)
            let ok_type = ct == UIA_HyperlinkControlTypeId || ct == UIA_ButtonControlTypeId || ct == UIA_TabItemControlTypeId || ct == UIA_CheckBoxControlTypeId
                || ct == UIA_RadioButtonControlTypeId || ct == UIA_ComboBoxControlTypeId || ct == UIA_MenuItemControlTypeId || ct == UIA_ListItemControlTypeId;
            if !ok_type || name_of(el).trim().is_empty() {
                return false;
            }
        }
        let Ok(r) = el.CurrentBoundingRectangle() else { return false };
        if x < r.left || x > r.right || y < r.top || y > r.bottom {
            return false;
        }
        let area = (r.right - r.left).max(0) as f64 * (r.bottom - r.top).max(0) as f64;
        area > 0.0 && area <= 0.15 * mon_area
    }
}

/// Invoke/Select/Toggle/Expand the element at the point (or one of its first 3 ancestors).
pub fn click_at(x: i32, y: i32) -> Result<String> {
    crate::screenlock::check_point(x, y)?;
    crate::input::log_click(x, y);
    let a = auto()?;
    unsafe {
        let mut el = a.ElementFromPoint(POINT { x, y }).map_err(|e| anyhow!("ElementFromPoint: {e}"))?;
        let mon_area = crate::screen::monitors()
            .ok()
            .and_then(|m| crate::screen::monitor_at(&m, x, y).map(|i| (m[i].w as f64) * (m[i].h as f64)))
            .unwrap_or(1920.0 * 1080.0);
        let walker = a.ControlViewWalker().map_err(|e| anyhow!("walker: {e}"))?;
        let in_doc = inside_document(&a, &el);
        for depth in 0..=3 {
            let name = name_of(&el);
            if !acceptable(&el, x, y, mon_area, in_doc) {
                if depth == 3 {
                    break;
                }
                el = match walker.GetParentElement(&el) { Ok(p) => p, Err(_) => break };
                continue;
            }
            let ctn = control_type_name(el.CurrentControlType().map(|c| c.0).unwrap_or(0));
            if let Some(r) = select_item(&el, &ctn, &name) {
                return Ok(r);
            }
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                if p.Invoke().is_ok() {
                    return Ok(format!("Invoke [{ctn}] '{name}'{}", state_suffix(&el)));
                }
            }
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                if p.Select().is_ok() {
                    return Ok(format!("Select [{ctn}] '{name}'{}", state_suffix(&el)));
                }
            }
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                if p.Toggle().is_ok() {
                    return Ok(format!("Toggle [{ctn}] '{name}'{}", state_suffix(&el)));
                }
            }
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                let r = match p.CurrentExpandCollapseState() {
                    Ok(st) if st == ExpandCollapseState_Collapsed => p.Expand(),
                    Ok(_) => p.Collapse(),
                    Err(e) => Err(e),
                };
                if r.is_ok() {
                    return Ok(format!("ExpandCollapse [{ctn}] '{name}'{}", state_suffix(&el)));
                }
            }
            if depth == 3 {
                break;
            }
            el = walker.GetParentElement(&el).map_err(|_| anyhow!("no pattern found"))?;
        }
    }
    Err(anyhow!("no supported UIA pattern near the point"))
}

/// SetValue on the focused element if it has a writable ValuePattern.
pub fn set_value_focused(text: &str) -> Result<()> {
    let a = auto()?;
    unsafe {
        let el = a.GetFocusedElement().map_err(|e| anyhow!("no focused element: {e}"))?;
        let p = el
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .map_err(|_| anyhow!("focused element has no ValuePattern"))?;
        if p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true) {
            return Err(anyhow!("focused element is read-only"));
        }
        p.SetValue(&BSTR::from(text)).map_err(|e| anyhow!("SetValue: {e}"))?;
    }
    Ok(())
}

/// Whether this element takes a value through UI Automation.
pub fn value_writable(el: &IUIAutomationElement) -> Option<bool> {
    unsafe {
        let p = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?;
        p.CurrentIsReadOnly().ok().map(|b| !b.as_bool())
    }
}

/// Set this element's value, without giving it (or its window) the focus. False when it cannot be done.
pub fn set_value(el: &IUIAutomationElement, text: &str) -> bool {
    if value_writable(el) != Some(true) {
        return false;
    }
    unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).is_ok_and(|p| p.SetValue(&BSTR::from(text)).is_ok()) }
}

/// Center of the focused element's bounding rect (physical virtual-desktop px).
pub fn focused_center() -> Option<(i32, i32)> {
    let a = auto().ok()?;
    unsafe {
        let el = a.GetFocusedElement().ok()?;
        let r = el.CurrentBoundingRectangle().ok()?;
        if r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }
}

fn tabs_in(a: &IUIAutomation, hwnd: HWND) -> Result<Vec<IUIAutomationElement>> {
    unsafe {
        let root = a.ElementFromHandle(hwnd).map_err(|e| anyhow!("ElementFromHandle: {e}"))?;
        let cond = a
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0))
            .map_err(|e| anyhow!("condition: {e}"))?;
        let arr = root.FindAll(TreeScope_Descendants, &cond).map_err(|e| anyhow!("FindAll: {e}"))?;
        let n = arr.Length().unwrap_or(0);
        let mut v = Vec::new();
        for i in 0..n {
            if let Ok(e) = arr.GetElement(i) {
                v.push(e);
            }
        }
        Ok(v)
    }
}

fn inside_document(a: &IUIAutomation, el: &IUIAutomationElement) -> bool {
    unsafe {
        let Ok(w) = a.ControlViewWalker() else { return false };
        let mut cur = el.clone();
        for _ in 0..30 {
            let Ok(p) = w.GetParentElement(&cur) else { return false };
            if p.CurrentControlType().map_or(false, |c| c == UIA_DocumentControlTypeId) {
                return true;
            }
            cur = p;
        }
        false
    }
}

/// Tabs in a browser window's tab strip. None: the strip cannot be read.
pub fn tab_count(hwnd: HWND) -> Option<usize> {
    let a = auto().ok()?;
    let n = tabs_in(&a, hwnd).ok()?.iter().filter(|t| !inside_document(&a, t)).count();
    (n > 0).then_some(n)
}

/// What a browser window's address bar holds, where it can be read.
pub fn address_of(hwnd: HWND) -> Option<String> {
    let a = auto().ok()?;
    unsafe {
        let root = a.ElementFromHandle(hwnd).ok()?;
        let cond = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_EditControlTypeId.0)).ok()?;
        let arr = root.FindAll(TreeScope_Descendants, &cond).ok()?;
        (0..arr.Length().ok()?).filter_map(|i| arr.GetElement(i).ok()).find(|e| name_of(e).to_lowercase().contains("address") && !inside_document(&a, e)).and_then(|e| value_of(&e))
    }
}

/// Centre of the tab select_tab would choose (screen px), without selecting it.
pub fn tab_center(title_contains: &str) -> Option<(i32, i32)> {
    let s = select_impl(title_contains, true, false).ok()?;
    let (x, y) = s.strip_prefix('@')?.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

pub fn select_tab(title_contains: &str) -> Result<String> {
    select_impl(title_contains, false, false)
}

/// Titles of all tabs in the tab strip of the foreground or a browser window (at most `max`).
pub fn all_tab_names(max: usize) -> Vec<String> {
    let Ok(a) = auto() else { return Vec::new() };
    let browsers = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"];
    let mut cands: Vec<HWND> = Vec::new();
    let fgw = crate::apps::fg();
    if !fgw.is_invalid() && !crate::apps::exe_of(fgw).eq_ignore_ascii_case("brian.exe") {
        cands.push(fgw);
    }
    if let Some((h, _)) = crate::apps::windows_list().into_iter().find(|(h, _)| browsers.iter().any(|b| crate::apps::exe_of(*h).eq_ignore_ascii_case(b))) {
        if !cands.contains(&h) {
            cands.push(h);
        }
    }
    for h in cands {
        let Ok(all) = tabs_in(&a, h) else { continue };
        let strip: Vec<_> = all.iter().filter(|t| !inside_document(&a, t)).cloned().collect();
        let tabs = if strip.is_empty() { all } else { strip };
        if !tabs.is_empty() {
            return tabs.iter().map(name_of).filter(|n| !n.is_empty()).take(max).collect();
        }
    }
    Vec::new()
}

/// Names of the tabs (tab strip of the foreground or a browser window) whose title contains `title_contains`.
pub fn tab_names(title_contains: &str) -> Vec<String> {
    match select_impl(title_contains, false, true) {
        Ok(s) => s.split('\u{1}').filter(|x| !x.is_empty()).map(String::from).collect(),
        Err(_) => Vec::new(),
    }
}

fn select_impl(title_contains: &str, dry: bool, names_only: bool) -> Result<String> {
    let a = auto()?;
    let needle = title_contains.trim().to_lowercase();
    let browsers = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"];
    let fgw = crate::apps::fg();
    let mut cands: Vec<HWND> = Vec::new();
    if !fgw.is_invalid() && !crate::apps::exe_of(fgw).eq_ignore_ascii_case("brian.exe") {
        cands.push(fgw);
    }
    if let Some((h, _)) = crate::apps::windows_list().into_iter().find(|(h, _)| browsers.iter().any(|b| crate::apps::exe_of(*h).eq_ignore_ascii_case(b))) {
        if !cands.contains(&h) {
            cands.push(h);
        }
    }
    let mut seen_names: Vec<String> = Vec::new();
    let mut matches: Vec<String> = Vec::new();
    for h in cands {
        let all_tabs = tabs_in(&a, h)?;
        let strip: Vec<IUIAutomationElement> = all_tabs.iter().filter(|t| !inside_document(&a, t)).cloned().collect();
        let tabs = if strip.is_empty() { all_tabs } else { strip };
        if tabs.is_empty() {
            continue;
        }
        for t in &tabs {
            let name = name_of(t);
            if !needle.is_empty() && name.to_lowercase().contains(&needle) {
                if names_only {
                    matches.push(name);
                    continue;
                }
                if dry {
                    let r = unsafe { t.CurrentBoundingRectangle() }.map_err(|e| anyhow!("rect: {e}"))?;
                    return Ok(format!("@{},{}", (r.left + r.right) / 2, (r.top + r.bottom) / 2));
                }
                if !crate::screenlock::allows_window(h.0 as isize) {
                    return Err(crate::screenlock::refusal("tab not selected"));
                }
                unsafe {
                    let sel = t
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                        .ok()
                        .and_then(|p| p.Select().ok());
                    if sel.is_none() {
                        let p = t
                            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                            .map_err(|_| anyhow!("tab '{name}' supports neither Select nor Invoke"))?;
                        p.Invoke().map_err(|e| anyhow!("Invoke: {e}"))?;
                    }
                }
                if crate::apps::fg() != h {
                    crate::apps::force_foreground(h);
                }
                crate::apps::clear_tab_tracking();
                return Ok(format!("selected tab '{name}'"));
            }
            seen_names.push(name);
        }
        break;
    }
    if names_only {
        return Ok(matches.join("\u{1}"));
    }
    if seen_names.is_empty() {
        Err(anyhow!("no tab controls found in the foreground or browser window"))
    } else {
        seen_names.truncate(30);
        Err(anyhow!("no tab matches '{title_contains}'. Tabs: {}", seen_names.join(" | ")))
    }
}

// ---- accessibility element list ----
pub struct Elem {
    pub id: usize,
    pub ctype: &'static str,
    pub name: String,
    pub cx: i32,
    pub cy: i32,
    /// bounding rectangle: left, top, right, bottom
    pub rect: (i32, i32, i32, i32),
    pub el: IUIAutomationElement,
    /// inside an open dialog or pop-up (listed first)
    pub dialog: bool,
    /// an option of a dropdown that closed when the focus went back: `el` is the dropdown itself
    pub synthetic: bool,
}

/// Put the elements of an open dialog first and number them again from 1.
/// New order of items by their dialog flag: dialog items first, page order kept inside each group.
pub fn dialog_order(flags: &[bool]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..flags.len()).collect();
    idx.sort_by_key(|&i| !flags[i]);
    idx
}

#[cfg(test)]
mod dialog_tests {
    #[test]
    fn notepads_text_area_is_a_field_and_a_web_page_is_not() {
        assert!(document_editor(50030, "RichEditD2DPT"));
        assert!(document_editor(50030, "RICHEDIT50W"));
        assert!(!document_editor(50030, "Chrome_RenderWidgetHostHWND"));
        assert!(!document_editor(50030, ""));
        assert!(!document_editor(50000, "RichEditD2DPT"));
        assert_eq!((pace_for(5, true), pace_for(40, true), pace_for(5, false)), (20, 40, 5));
    }

    #[test]
    fn dialog_elements_come_first_in_page_order() {
        assert_eq!(super::dialog_order(&[false, false, true, false, true]), vec![2, 4, 0, 1, 3]);
        assert_eq!(super::dialog_order(&[false, false]), vec![0, 1]);
    }
}

pub fn dialog_first(mut v: Vec<Elem>) -> Vec<Elem> {
    if v.iter().any(|e| e.dialog) {
        v.sort_by_key(|e| !e.dialog); // stable: the page order is kept inside each group
        for (i, e) in v.iter_mut().enumerate() {
            e.id = i + 1;
        }
    }
    v
}

struct SendBox(Vec<Elem>);
/// The elements a running walk has found, shared with the caller.
struct Found(Vec<Elem>);
// UI Automation elements are free-threaded in this apartment, as for SendBox
unsafe impl Send for Found {}
// Elements come from MTA threads of this process; they are only used on the agent thread afterwards.
unsafe impl Send for SendBox {}

static COLLECT_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn type_label(id: i32) -> Option<&'static str> {
    Some(match id {
        50000 => "Button",
        50005 => "Link",
        50004 => "Edit",
        50003 => "ComboBox",
        50002 => "CheckBox",
        50013 => "Radio",
        50011 => "MenuItem",
        50019 => "Tab",
        50007 => "ListItem",
        50024 => "TreeItem",
        50020 => "Text",
        _ => return None,
    })
}

/// Cut a name to `limit` characters and say so: the model must never mistake a cut text for the whole text.
pub fn clip_name(name: &str, limit: usize) -> String {
    let total = name.chars().count();
    if total <= limit {
        return name.to_string();
    }
    format!("{}\u{2026}[cut: first {limit} of {total} characters]", name.chars().take(limit).collect::<String>())
}

#[cfg(test)]
mod clip_tests {
    use super::clip_name;
    #[test]
    fn clipped_text_is_marked_and_short_text_is_whole() {
        assert_eq!(clip_name("short", 10), "short");
        let long = "x".repeat(130);
        let c = clip_name(&long, 120);
        assert!(c.contains("[cut: first 120 of 130 characters]") && c.starts_with(&"x".repeat(120)));
    }
}

fn collect_inner(hwnd: HWND, mon: (i32, i32, u32, u32), max: usize, found: &std::sync::Mutex<Found>) -> Result<Vec<Elem>> {
    let a = auto()?;
    unsafe {
        let root = a.ElementFromHandle(hwnd).map_err(|e| anyhow!("ElementFromHandle: {e}"))?;
        let cache = a.CreateCacheRequest().map_err(|e| anyhow!("cache: {e}"))?;
        for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_AutomationIdPropertyId] {
            let _ = cache.AddProperty(p);
        }
        let mut types: Option<IUIAutomationCondition> = None;
        for t in [50000, 50005, 50004, 50003, 50002, 50013, 50011, 50019, 50007, 50024, 50020] {
            let c = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(t)).map_err(|e| anyhow!("cond: {e}"))?;
            types = Some(match types {
                None => c,
                Some(prev) => a.CreateOrCondition(&prev, &c).map_err(|e| anyhow!("or: {e}"))?,
            });
        }
        let off = a.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false)).map_err(|e| anyhow!("cond: {e}"))?;
        let cond = a.CreateAndCondition(&off, &types.unwrap()).map_err(|e| anyhow!("and: {e}"))?;
        let arr = root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache).map_err(|e| anyhow!("FindAll: {e}"))?;
        let n = arr.Length().unwrap_or(0);
        let (mx, my, mw, mh) = mon;
        // open dialogs / pop-ups (ARIA role dialog or alertdialog): the elements inside them are marked and listed first
        let mut dialogs: Vec<(i32, i32, i32, i32)> = Vec::new();
        // one cached walk for both roles (two live walks cost 20 to 100 ms a step)
        let c1 = a.CreatePropertyCondition(UIA_AriaRolePropertyId, &VARIANT::from(BSTR::from("dialog")));
        let c2 = a.CreatePropertyCondition(UIA_AriaRolePropertyId, &VARIANT::from(BSTR::from("alertdialog")));
        if let (Ok(c1), Ok(c2)) = (c1, c2) {
            if let Ok(either) = a.CreateOrCondition(&c1, &c2) {
                let dcond = a.CreateAndCondition(&off, &either).unwrap_or(either);
                let dcache = a.CreateCacheRequest().ok();
                if let Some(dc) = &dcache {
                    let _ = dc.AddProperty(UIA_BoundingRectanglePropertyId);
                }
                let found = match &dcache {
                    Some(dc) => root.FindAllBuildCache(TreeScope_Descendants, &dcond, dc),
                    None => root.FindAll(TreeScope_Descendants, &dcond),
                };
                if let Ok(found) = found {
                    for k in 0..found.Length().unwrap_or(0) {
                        if let Ok(d) = found.GetElement(k) {
                            let r = if dcache.is_some() { d.CachedBoundingRectangle() } else { d.CurrentBoundingRectangle() };
                            if let Ok(r) = r {
                                if r.right > r.left && r.bottom > r.top {
                                    dialogs.push((r.left, r.top, r.right, r.bottom));
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        let mut texts = 0usize;
        for i in 0..n {
            let Ok(e) = arr.GetElement(i) else { continue };
            let Ok(r) = e.CachedBoundingRectangle() else { continue };
            if r.right <= r.left || r.bottom <= r.top {
                continue;
            }
            let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            if cx < mx || cx >= mx + mw as i32 || cy < my || cy >= my + mh as i32 {
                continue;
            }
            let mut name = e.CachedName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
            if name.trim().is_empty() {
                name = e.CachedAutomationId().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
            }
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() {
                continue;
            }
            let ct = e.CachedControlType().map(|c| c.0).unwrap_or(0);
            let Some(label) = type_label(ct) else { continue };
            // readable text (a sentence on the page) is listed so it can be copied exactly; short labels are not
            let name = if label == "Text" {
                if name.chars().count() < 30 || texts >= 6 {
                    continue;
                }
                texts += 1;
                clip_name(&name, 400)
            } else {
                clip_name(&name, 120)
            };
            let dialog = dialogs.iter().any(|d| cx >= d.0 && cx <= d.2 && cy >= d.1 && cy <= d.3);
            out.push(Elem { id: out.len() + 1, ctype: label, name, cx, cy, rect: (r.left, r.top, r.right, r.bottom), el: e, dialog, synthetic: false });
            if let Some(last) = out.last() {
                found.lock().unwrap_or_else(|e| e.into_inner()).0.push(Elem { id: last.id, ctype: last.ctype, name: last.name.clone(), cx: last.cx, cy: last.cy, rect: last.rect, el: last.el.clone(), dialog: last.dialog, synthetic: false });
            }
            if out.len() >= max {
                break;
            }
        }
        Ok(dialog_first(out))
    }
}

/// Interactive elements of the foreground window on the given monitor rect. Returns None if over budget/busy.
pub fn collect(mon: (i32, i32, u32, u32), max: usize, budget: std::time::Duration) -> Result<Vec<Elem>> {
    collect_in(crate::apps::effective_fg(), mon, max, budget)
}

/// Like `collect`, for a given top-level window (the one an action lands in).
pub fn collect_in(hwnd: HWND, mon: (i32, i32, u32, u32), max: usize, budget: std::time::Duration) -> Result<Vec<Elem>> {
    use std::sync::atomic::Ordering;
    if hwnd.is_invalid() || crate::apps::exe_of(hwnd).eq_ignore_ascii_case("brian.exe") {
        return Ok(Vec::new());
    }
    if COLLECT_BUSY.swap(true, Ordering::SeqCst) {
        return Err(anyhow!("previous element scan still running"));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let h = hwnd.0 as isize;
    // what the walk has found so far, used when it runs over its budget
    let found = std::sync::Arc::new(std::sync::Mutex::new(Found(Vec::new())));
    let sink = found.clone();
    std::thread::spawn(move || {
        let r = collect_inner(HWND(h as *mut _), mon, max, &sink).map(SendBox);
        COLLECT_BUSY.store(false, Ordering::SeqCst);
        let _ = tx.send(r);
    });
    match rx.recv_timeout(budget) {
        Ok(r) => r.map(|b| add_dropdown_options(b.0)),
        Err(_) => {
            let part = std::mem::take(&mut found.lock().unwrap_or_else(|e| e.into_inner()).0);
            if part.is_empty() {
                Err(anyhow!("element scan over {} ms budget", budget.as_millis()))
            } else {
                crate::runlog::line(&format!("element scan over {} ms: using the {} elements found so far", budget.as_millis(), part.len()));
                Ok(add_dropdown_options(dialog_first(part)))
            }
        }
    }
}

/// The pictures of a window, also ones scrolled out of view. Empty when the window does not answer within 2 s.
pub fn images(hwnd: HWND) -> Vec<Elem> {
    let (tx, rx) = std::sync::mpsc::channel();
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        let run = || -> Result<Vec<Elem>> {
            let a = auto()?;
            let mut out = Vec::new();
            unsafe {
                let root = a.ElementFromHandle(HWND(h as *mut _))?;
                let cond = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(50006))?;
                let arr = root.FindAll(TreeScope_Descendants, &cond)?;
                for i in 0..arr.Length()?.min(200) {
                    let e = arr.GetElement(i)?;
                    let r = e.CurrentBoundingRectangle()?;
                    if r.right - r.left < 32 || r.bottom - r.top < 32 {
                        continue;
                    }
                    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    out.push(Elem { id: out.len() + 1, ctype: "Image", name: name_of(&e), cx, cy, rect: (r.left, r.top, r.right, r.bottom), el: e, dialog: false, synthetic: false });
                }
            }
            Ok(out)
        };
        let _ = tx.send(SendBox(run().unwrap_or_default()));
    });
    rx.recv_timeout(std::time::Duration::from_secs(2)).map(|b| b.0).unwrap_or_default()
}

/// The options of the dropdown Brian opened last, read while it was open.
struct DropDown {
    name: String,
    combo: IUIAutomationElement,
    options: Vec<String>,
}
unsafe impl Send for DropDown {}
static DROPDOWN: std::sync::Mutex<Option<DropDown>> = std::sync::Mutex::new(None);

pub fn forget_dropdown() {
    *DROPDOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Read the options of an open dropdown right away and remember them with it. Returns their names.
pub fn remember_dropdown(combo: &Elem, hwnd: HWND) -> Vec<String> {
    let names = dropdown_options(&combo.el, hwnd);
    if names.is_empty() {
        forget_dropdown();
    } else {
        *DROPDOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(DropDown { name: combo.name.clone(), combo: combo.el.clone(), options: names.clone() });
    }
    names
}

/// Options missing from the element list (the list closed when the focus went back) are added as ListItem entries of
/// their dropdown; when the real ones are there, the memory is dropped.
fn add_dropdown_options(mut v: Vec<Elem>) -> Vec<Elem> {
    let mut g = DROPDOWN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(d) = g.as_ref() else { return v };
    if v.iter().any(|e| e.ctype == "ListItem" && !e.synthetic && d.options.iter().any(|o| o.eq_ignore_ascii_case(&e.name))) {
        *g = None;
        return v;
    }
    let Ok(r) = (unsafe { d.combo.CurrentBoundingRectangle() }) else { return v };
    if r.right <= r.left || r.bottom <= r.top {
        return v;
    }
    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    // only while the dropdown itself is still in the list
    if !v.iter().any(|e| e.ctype == "ComboBox" && e.name == d.name) {
        return v;
    }
    for o in &d.options {
        let id = v.len() + 1;
        v.push(Elem { id, ctype: "ListItem", name: o.clone(), cx, cy, rect: (r.left, r.top, r.right, r.bottom), el: d.combo.clone(), dialog: false, synthetic: true });
    }
    v
}

/// Names of the list items shown under (or at) an open dropdown.
fn dropdown_options(combo: &IUIAutomationElement, hwnd: HWND) -> Vec<String> {
    let Ok(a) = auto() else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    unsafe {
        let Ok(cr) = combo.CurrentBoundingRectangle() else { return out };
        let Ok(root) = a.ElementFromHandle(hwnd) else { return out };
        let Ok(cond) = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(50007)) else { return out };
        let Ok(arr) = root.FindAll(TreeScope_Descendants, &cond) else { return out };
        for i in 0..arr.Length().unwrap_or(0) {
            let Ok(e) = arr.GetElement(i) else { continue };
            let Ok(r) = e.CurrentBoundingRectangle() else { continue };
            if r.right <= r.left || r.bottom <= r.top || e.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false) {
                continue;
            }
            if r.left < cr.left - 80 || r.left > cr.right + 80 || r.top < cr.top - 5 || r.top > cr.bottom + 700 {
                continue;
            }
            let n = e.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            if !n.is_empty() && !out.contains(&n) {
                out.push(n);
            }
            if out.len() >= 30 {
                break;
            }
        }
    }
    out
}

/// Choose an option of a dropdown in one action: open it, select the option by name, check the dropdown's new value.
/// The working window has to be in front already.
pub fn choose_option(combo: &IUIAutomationElement, hwnd: HWND, option: &str) -> Result<String> {
    if !crate::screenlock::allows_window(hwnd.0 as isize) {
        return Err(crate::screenlock::refusal("not chosen"));
    }
    let a = auto()?;
    unsafe {
        let cname = name_of(combo);
        let expanded = |c: &IUIAutomationElement| c.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).ok().and_then(|p| p.CurrentExpandCollapseState().ok()).map(|s| s == ExpandCollapseState_Expanded);
        if expanded(combo) != Some(true) {
            match combo.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                Ok(p) => {
                    let _ = p.Expand();
                }
                Err(_) => {
                    let _ = combo.SetFocus();
                    let r = combo.CurrentBoundingRectangle().map_err(|e| anyhow!("{e}"))?;
                    crate::input::with_restore(|| crate::input::click_fast((r.left + r.right) / 2, (r.top + r.bottom) / 2, "left", 1))?;
                }
            }
        }
        let root = a.ElementFromHandle(hwnd).map_err(|e| anyhow!("{e}"))?;
        let cond = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(50007)).map_err(|e| anyhow!("{e}"))?;
        let mut item: Option<IUIAutomationElement> = None;
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if let Ok(arr) = root.FindAll(TreeScope_Descendants, &cond) {
                for i in 0..arr.Length().unwrap_or(0) {
                    if let Ok(e) = arr.GetElement(i) {
                        if name_of(&e).split_whitespace().collect::<Vec<_>>().join(" ").eq_ignore_ascii_case(option) {
                            item = Some(e);
                            break;
                        }
                    }
                }
            }
            if item.is_some() {
                break;
            }
        }
        let Some(item) = item else { return Err(anyhow!("the dropdown '{cname}' did not show the option '{option}'")) };
        let mut done = false;
        if let Ok(p) = item.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            done = p.Select().is_ok();
        }
        if !done {
            if let Ok(p) = item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                done = p.Invoke().is_ok();
            }
        }
        if !done {
            let r = item.CurrentBoundingRectangle().map_err(|e| anyhow!("{e}"))?;
            crate::input::with_restore(|| crate::input::click_fast((r.left + r.right) / 2, (r.top + r.bottom) / 2, "left", 1))?;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
        let value = combo.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok().and_then(|p| p.CurrentValue().ok()).map(|v| String::from_utf16_lossy(&v)).unwrap_or_default();
        let shown = if value.trim().is_empty() { name_of(combo) } else { value };
        if expanded(combo) == Some(true) {
            if let Ok(p) = combo.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                let _ = p.Collapse();
            }
        }
        if shown.to_lowercase().contains(&option.to_lowercase()) {
            Ok(format!("chose '{option}' in '{cname}'; the dropdown now shows '{shown}'"))
        } else {
            Err(anyhow!("selected '{option}' in '{cname}', but the dropdown shows '{shown}' instead"))
        }
    }
}

/// Invoke/Select/Toggle/Expand the listed element itself.
/// State of the element after a UIA action, so the model can tell whether it worked.
fn state_suffix(el: &IUIAutomationElement) -> String {
    std::thread::sleep(std::time::Duration::from_millis(60));
    unsafe {
        let mut parts: Vec<String> = Vec::new();
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            if let Ok(v) = p.CurrentIsSelected() {
                parts.push(format!("IsSelected={}", v.as_bool()));
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            if let Ok(v) = p.CurrentToggleState() {
                let s = if v == ToggleState_On { "On" } else if v == ToggleState_Off { "Off" } else { "Indeterminate" };
                parts.push(format!("toggle={s}"));
            }
        }
        if parts.is_empty() { String::new() } else { format!(" (state now: {})", parts.join(", ")) }
    }
}

pub fn click_element(e: &Elem) -> Result<String> {
    let (x, y) = element_center(&e.el).unwrap_or((e.cx, e.cy));
    crate::screenlock::check_point(x, y)?;
    crate::input::log_click(x, y);
    unsafe {
        let el = &e.el;
        if let Some(r) = select_item(el, e.ctype, &e.name) {
            return Ok(r);
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            if p.Invoke().is_ok() {
                return Ok(format!("Invoke [{}] '{}'{}", e.ctype, e.name, state_suffix(el)));
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            if p.Select().is_ok() {
                return Ok(format!("Select [{}] '{}'{}", e.ctype, e.name, state_suffix(el)));
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            if p.Toggle().is_ok() {
                return Ok(format!("Toggle [{}] '{}'{}", e.ctype, e.name, state_suffix(el)));
            }
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
            let r = match p.CurrentExpandCollapseState() {
                Ok(st) if st == ExpandCollapseState_Collapsed => p.Expand(),
                Ok(_) => p.Collapse(),
                Err(er) => Err(er),
            };
            if r.is_ok() {
                return Ok(format!("ExpandCollapse [{}] '{}'{}", e.ctype, e.name, state_suffix(el)));
            }
        }
    }
    Err(anyhow!("element supports no click pattern"))
}

pub type Probe = (i32, String, (i32, i32, i32, i32));

/// Identity of the element under a point: (ControlType, Name, bounding rect).
pub fn probe_point(x: i32, y: i32) -> Option<Probe> {
    let a = auto().ok()?;
    unsafe {
        let el = a.ElementFromPoint(POINT { x, y }).ok()?;
        let ct = el.CurrentControlType().ok()?.0;
        let r = el.CurrentBoundingRectangle().ok()?;
        Some((ct, name_of(&el), (r.left, r.top, r.right, r.bottom)))
    }
}

pub fn same_probe(a: &Probe, b: &Probe) -> bool {
    a.0 == b.0
        && a.1 == b.1
        && (a.2 .0 - b.2 .0).abs() <= 4
        && (a.2 .1 - b.2 .1).abs() <= 4
        && (a.2 .2 - b.2 .2).abs() <= 4
        && (a.2 .3 - b.2 .3).abs() <= 4
}

/// Address-bar text of a browser window (Chrome/Edge/Brave/Firefox), if readable.
pub fn browser_url(hwnd: HWND) -> Option<String> {
    let a = auto().ok()?;
    unsafe {
        let root = a.ElementFromHandle(hwnd).ok()?;
        let cond = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_EditControlTypeId.0)).ok()?;
        let arr = root.FindAll(TreeScope_Descendants, &cond).ok()?;
        for i in 0..arr.Length().unwrap_or(0) {
            let Ok(e) = arr.GetElement(i) else { continue };
            let name = name_of(&e).to_lowercase();
            let aid = e.CurrentAutomationId().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
            if name.contains("address") || aid == "urlbar-input" || name.contains("search or enter") {
                if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                    if let Ok(v) = p.CurrentValue() {
                        let s = String::from_utf16_lossy(&v);
                        if !s.trim().is_empty() {
                            return Some(s);
                        }
                    }
                }
            }
        }
    }
    None
}

fn clickable_ct(ct: i32) -> bool {
    // Button, Hyperlink, CheckBox, ComboBox, Edit, RadioButton, MenuItem, TabItem, ListItem, TreeItem, SplitButton
    matches!(ct, 50000 | 50005 | 50002 | 50003 | 50004 | 50013 | 50011 | 50019 | 50007 | 50024 | 50031)
}

/// The real control under a point: the element there, or its nearest clickable ancestor when the element is a
/// Document, Pane, Group, Window, Image or Text. None when there is no clickable control (a canvas, an unexposed page).
pub fn probe_clickable(x: i32, y: i32) -> Option<Probe> {
    let a = auto().ok()?;
    unsafe {
        let mut el = a.ElementFromPoint(POINT { x, y }).ok()?;
        let w = a.ControlViewWalker().ok()?;
        for _ in 0..6 {
            let ct = el.CurrentControlType().ok()?.0;
            if clickable_ct(ct) {
                let r = el.CurrentBoundingRectangle().ok()?;
                return Some((ct, name_of(&el), (r.left, r.top, r.right, r.bottom)));
            }
            el = w.GetParentElement(&el).ok()?;
        }
        None
    }
}

/// The focused element as (control type, name, rect), for judging Enter and for the recheck after Allow.
pub fn focused_probe() -> Option<Probe> {
    let a = auto().ok()?;
    unsafe {
        let el = a.GetFocusedElement().ok()?;
        let ct = el.CurrentControlType().ok()?.0;
        let r = el.CurrentBoundingRectangle().ok()?;
        Some((ct, name_of(&el), (r.left, r.top, r.right, r.bottom)))
    }
}

/// The text in the focused field (what Enter would send), if it can be read.
pub fn focused_text() -> Option<String> {
    let a = auto().ok()?;
    unsafe {
        let el = a.GetFocusedElement().ok()?;
        let p = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?;
        let v = p.CurrentValue().ok()?;
        Some(String::from_utf16_lossy(&v))
    }
}

/// Texts of the headings in a window ("heading" controls: h1..h6 on web pages), shortest list first. Empty when
/// none can be read.
pub fn headings(hwnd: HWND) -> Vec<String> {
    let Ok(a) = auto() else { return vec![] };
    unsafe {
        let Ok(root) = a.ElementFromHandle(hwnd) else { return vec![] };
        let Ok(cond) = a.CreatePropertyCondition(UIA_LocalizedControlTypePropertyId, &VARIANT::from(BSTR::from("heading"))) else { return vec![] };
        let Ok(arr) = root.FindAll(TreeScope_Descendants, &cond) else { return vec![] };
        let mut v = Vec::new();
        for i in 0..arr.Length().unwrap_or(0).min(20) {
            if let Ok(e) = arr.GetElement(i) {
                let n = name_of(&e);
                if !n.trim().is_empty() {
                    v.push(n);
                }
            }
        }
        v
    }
}

/// Put the keyboard focus back on a field that had it before its window lost the focus.
pub fn refocus(name: &str, el: &IUIAutomationElement) {
    let cur = focused_probe().map(|p| p.1).unwrap_or_default();
    if name.is_empty() || cur != name {
        unsafe {
            let _ = el.SetFocus();
        }
    }
}

/// The focused field when it is editable (an Edit or ComboBox), by name, to focus it again later.
pub fn focused_edit() -> Option<(String, IUIAutomationElement)> {
    let a = auto().ok()?;
    unsafe {
        let el = a.GetFocusedElement().ok()?;
        let ct = el.CurrentControlType().ok()?.0;
        if ct == 50004 || ct == 50003 || is_document_editor(&el) {
            return Some((name_of(&el), el));
        }
        None
    }
}

/// A text area that calls itself a document (Notepad, WordPad): a RichEdit control. A web page is a document too, but
/// never a RichEdit.
fn is_document_editor(el: &IUIAutomationElement) -> bool {
    unsafe {
        let ct = el.CurrentControlType().map(|c| c.0).unwrap_or(0);
        let class = el.CurrentClassName().map(|c| c.to_string()).unwrap_or_default();
        document_editor(ct, &class)
    }
}

/// The pause between typed letters. The newest Notepad repeats or drops letters that come faster than it reads them.
pub fn typing_pace(delay_ms: u64) -> u64 {
    let slow = auto().ok().and_then(|a| unsafe { a.GetFocusedElement().ok() }).is_some_and(|e| is_document_editor(&e));
    pace_for(delay_ms, slow)
}

pub(crate) fn pace_for(delay_ms: u64, document_editor: bool) -> u64 {
    if document_editor { delay_ms.max(20) } else { delay_ms }
}

pub(crate) fn document_editor(ctype: i32, class: &str) -> bool {
    ctype == 50030 && class.to_ascii_lowercase().starts_with("richedit")
}

/// What the focused field holds and how a date field is built (its segment names in order).
pub struct FieldRead {
    pub value: String,
    pub segments: Vec<String>,
    /// the name of the focused element (the segment being edited in a date field)
    pub own_name: String,
    pub password: bool,
}

fn read_value(el: &IUIAutomationElement) -> String {
    unsafe {
        el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()
            .and_then(|p| p.CurrentValue().ok())
            .map(|v| String::from_utf16_lossy(&v))
            .unwrap_or_default()
    }
}

fn children_names(w: &IUIAutomationTreeWalker, el: &IUIAutomationElement) -> Vec<String> {
    let mut v = Vec::new();
    unsafe {
        let mut c = w.GetFirstChildElement(el).ok();
        while let Some(e) = c {
            v.push(name_of(&e));
            if v.len() > 10 {
                break;
            }
            c = w.GetNextSiblingElement(&e).ok();
        }
    }
    v
}

/// Read the focused field back (value, date segments). Local and cheap.
pub fn focused_field() -> Option<FieldRead> {
    let a = auto().ok()?;
    unsafe {
        let el = a.GetFocusedElement().ok()?;
        let password = el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false);
        let walker = a.ControlViewWalker().ok()?;
        let mut value = read_value(&el);
        let mut segments = children_names(&walker, &el);
        if let Ok(p) = walker.GetParentElement(&el) {
            let kids = children_names(&walker, &p);
            if kids.iter().any(|n| crate::fields::seg_word(n).is_some()) {
                segments = kids;
                let pv = read_value(&p);
                if !pv.is_empty() {
                    value = pv;
                }
            }
        }
        Some(FieldRead { value, segments, own_name: name_of(&el), password })
    }
}

/// Select a list option (never toggle it): already selected -> say so; then close the combo box it belongs to.
fn select_item(el: &IUIAutomationElement, ctn: &str, name: &str) -> Option<String> {
    if ctn != "ListItem" {
        return None;
    }
    unsafe {
        let p = el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).ok()?;
        if p.CurrentIsSelected().map(|b| b.as_bool()).unwrap_or(false) {
            collapse_parent_combo(el);
            return Some(format!("already selected [ListItem] '{name}'; nothing changed"));
        }
        p.Select().ok()?;
        let st = state_suffix(el);
        collapse_parent_combo(el);
        Some(format!("Select [ListItem] '{name}'{st}"))
    }
}

fn collapse_parent_combo(el: &IUIAutomationElement) {
    let Ok(a) = auto() else { return };
    unsafe {
        let Ok(w) = a.ControlViewWalker() else { return };
        let mut cur = el.clone();
        for _ in 0..4 {
            let Ok(p) = w.GetParentElement(&cur) else { return };
            if let Ok(ec) = p.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                if ec.CurrentExpandCollapseState().map(|s| s != ExpandCollapseState_Collapsed).unwrap_or(false) {
                    let _ = ec.Collapse();
                }
                return;
            }
            cur = p;
        }
    }
}

/// The visible text of a chat window (text elements, in order) and whether a stop/busy control is shown.
/// The text is data for local watching; it is never logged.
pub fn chat_snapshot(hwnd: HWND) -> (String, bool) {
    let Ok(a) = auto() else { return (String::new(), false) };
    unsafe {
        let Ok(root) = a.ElementFromHandle(hwnd) else { return (String::new(), false) };
        let Ok(cond) = a.CreateTrueCondition() else { return (String::new(), false) };
        let Ok(arr) = root.FindAll(TreeScope_Descendants, &cond) else { return (String::new(), false) };
        let (mut text, mut busy) = (String::new(), false);
        for i in 0..arr.Length().unwrap_or(0).min(1500) {
            let Ok(e) = arr.GetElement(i) else { continue };
            let ct = e.CurrentControlType().map(|c| c.0).unwrap_or(0);
            let n = name_of(&e);
            if ct == 50000 && crate::chatjob::is_busy_name(&n) {
                busy = true;
            }
            if ct == 50020 && !n.trim().is_empty() {
                text.push_str(&n);
                text.push('\n');
            }
        }
        (text, busy)
    }
}

/// The toggle state of a listed element, when it is a switch or check box (Some(true) = on).
pub fn toggle_of(e: &Elem) -> Option<bool> {
    unsafe {
        let p = e.el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).ok()?;
        let v = p.CurrentToggleState().ok()?;
        if v == ToggleState_On { Some(true) } else if v == ToggleState_Off { Some(false) } else { None }
    }
}

/// Something other than a listed element (or its child or parent) is on top at the element's centre: what covers
/// it, as the text for the model. UIA Invoke works even under a pop-up, so this runs before every press.
pub fn cover_of(e: &Elem) -> Option<String> {
    // items of a closed dropdown or menu have no real place on the screen: nothing can be "on top" of them
    if matches!(e.ctype, "ListItem" | "MenuItem" | "DataItem" | "TreeItem" | "ComboBox") {
        return None;
    }
    let a = auto().ok()?;
    unsafe {
        if e.el.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false) {
            return None;
        }
        let top = a.ElementFromPoint(POINT { x: e.cx, y: e.cy }).ok()?;
        let same = |x: &IUIAutomationElement, y: &IUIAutomationElement| a.CompareElements(x, y).map(|b| b.as_bool()).unwrap_or(false);
        if same(&top, &e.el) {
            return None;
        }
        let walker = a.ControlViewWalker().ok()?;
        // the element on top is a child of the target
        let mut cur = top.clone();
        for _ in 0..12 {
            match walker.GetParentElement(&cur) {
                Ok(p) => {
                    if same(&p, &e.el) {
                        return None;
                    }
                    cur = p;
                }
                Err(_) => break,
            }
        }
        // the element on top is a parent of the target (the page, a list, a group around it)
        let mut cur = e.el.clone();
        for _ in 0..30 {
            match walker.GetParentElement(&cur) {
                Ok(p) => {
                    if same(&p, &top) {
                        return None;
                    }
                    cur = p;
                }
                Err(_) => break,
            }
        }
        let name = name_of(&top);
        let ct = control_type_name(top.CurrentControlType().map(|c| c.0).unwrap_or(0));
        Some(crate::clickguard::cover_text(&e.name, &name, &ct))
    }
}

/// The focused element's value pattern says it can be written (Some(true)), is read-only (Some(false)), or has none (None).
pub fn focused_value_writable() -> Option<bool> {
    let a = auto().ok()?;
    unsafe {
        let el = a.GetFocusedElement().ok()?;
        let p = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?;
        p.CurrentIsReadOnly().ok().map(|b| !b.as_bool())
    }
}

/// The control type's name ("Button", "Edit", ...) for messages.
pub fn control_type_label(id: i32) -> String {
    control_type_name(id)
}

/// The centre of an element's rectangle (screen pixels), if it has one.
pub fn element_center(e: &IUIAutomationElement) -> Option<(i32, i32)> {
    unsafe {
        let r = e.CurrentBoundingRectangle().ok()?;
        if r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }
}

/// The content of a text box or document: through TextPattern (all lines), else ValuePattern. None when the control
/// exposes neither or holds nothing.
pub fn content_of(e: &Elem) -> Option<String> {
    unsafe {
        if let Ok(p) = e.el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            if let Ok(r) = p.DocumentRange() {
                if let Ok(t) = r.GetText(20_000) {
                    let t = String::from_utf16_lossy(&t);
                    if !t.trim().is_empty() {
                        return Some(t);
                    }
                }
            }
        }
        if let Ok(p) = e.el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
            if let Ok(v) = p.CurrentValue() {
                let v = String::from_utf16_lossy(&v);
                if !v.trim().is_empty() {
                    return Some(v);
                }
            }
        }
        None
    }
}

/// The content of every text box and document of a window whose centre lies in a screen rectangle (l, t, r, b), top to
/// bottom, whatever their names are (a box with no name is not in the normal element list).
pub fn box_contents(hwnd: HWND, region: (i32, i32, i32, i32)) -> Vec<String> {
    let Ok(a) = auto() else { return Vec::new() };
    let mut found: Vec<(i32, i32, String)> = Vec::new();
    unsafe {
        let Ok(root) = a.ElementFromHandle(hwnd) else { return Vec::new() };
        let mut cond: Option<IUIAutomationCondition> = None;
        for t in [50004, 50030, 50033, 50020] {
            let Ok(c) = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(t)) else { continue };
            cond = Some(match cond {
                None => c,
                Some(p) => a.CreateOrCondition(&p, &c).unwrap_or(p),
            });
        }
        let Some(cond) = cond else { return Vec::new() };
        let arr = match root.FindAll(TreeScope_Descendants, &cond) {
            Ok(a) => a,
            Err(e) => {
                crate::runlog::line(&format!("read_text: FindAll failed: {e}"));
                return Vec::new();
            }
        };
        crate::runlog::line(&format!("read_text: {} text-like controls in the window", arr.Length().unwrap_or(-1)));
        for i in 0..arr.Length().unwrap_or(0) {
            let Ok(e) = arr.GetElement(i) else { continue };
            let Ok(r) = e.CurrentBoundingRectangle() else { continue };
            crate::runlog::line(&format!("read_text: control {} type {:?} rect {},{},{},{} name {} chars", i, e.CurrentControlType().map(|c| c.0), r.left, r.top, r.right, r.bottom, e.CurrentName().map(|n| n.len()).unwrap_or(0)));
            if r.right <= r.left || r.bottom <= r.top || e.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false) {
                continue;
            }
            let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            if cx < region.0 || cx > region.2 || cy < region.1 || cy > region.3 {
                continue;
            }
            let mut text = None;
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                if let Ok(rg) = p.DocumentRange() {
                    if let Ok(t) = rg.GetText(20_000) {
                        text = Some(String::from_utf16_lossy(&t));
                    }
                }
            }
            if text.as_deref().map_or(true, |t| t.trim().is_empty()) {
                if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                    if let Ok(v) = p.CurrentValue() {
                        text = Some(String::from_utf16_lossy(&v));
                    }
                }
            }
            // a text box some toolkits report as a plain pane or text: its name is the content
            if text.as_deref().map_or(true, |t| t.trim().is_empty()) {
                if let Ok(n) = e.CurrentName() {
                    text = Some(String::from_utf16_lossy(&n));
                }
            }
            if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
                found.push((r.top, r.left, t.replace("\r\n", "\n").trim_end().to_string()));
            }
        }
    }
    found.sort();
    let mut out: Vec<String> = Vec::new();
    for (_, _, t) in found {
        // the same words seen twice (a pane and the text in it) are given once
        if out.iter().any(|o| o.contains(&t)) {
            continue;
        }
        out.retain(|o| !t.contains(o.as_str()));
        out.push(t);
    }
    out
}

/// Scroll an element into view (ScrollItemPattern). True when the pattern worked.
pub fn scroll_into_view(e: &IUIAutomationElement) -> bool {
    unsafe {
        match e.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId) {
            Ok(p) => p.ScrollIntoView().is_ok(),
            Err(_) => false,
        }
    }
}

/// The current rectangle of an element: left, top, right, bottom.
pub fn element_rect(e: &IUIAutomationElement) -> Option<(i32, i32, i32, i32)> {
    unsafe { e.CurrentBoundingRectangle().ok().map(|r| (r.left, r.top, r.right, r.bottom)) }
}

/// The text field under a screen point, looked for in the element there and its first parents. Returns its name and
/// element. Used to remember a field that was clicked by position.
pub fn edit_at_point(x: i32, y: i32) -> (Option<(String, IUIAutomationElement)>, Option<i32>) {
    let Ok(a) = auto() else { return (None, None) };
    unsafe {
        let Ok(mut cur) = a.ElementFromPoint(POINT { x, y }) else { return (None, None) };
        let first = cur.CurrentControlType().ok().map(|c| c.0);
        let Ok(walker) = a.ControlViewWalker() else { return (None, first) };
        let mut chain: Vec<(i32, String, IUIAutomationElement)> = Vec::new();
        for _ in 0..5 {
            let ct = cur.CurrentControlType().map(|c| c.0).unwrap_or(0);
            chain.push((ct, name_of(&cur), cur.clone()));
            match walker.GetParentElement(&cur) {
                Ok(p) => cur = p,
                Err(_) => break,
            }
        }
        let keyed: Vec<(i32, String)> = chain.iter().map(|c| (c.0, c.1.clone())).collect();
        let doc = || chain.iter().position(|c| is_document_editor(&c.2));
        let Some(i) = crate::clickguard::field_in_chain(&keyed).or_else(doc) else { return (None, first) };
        let (_, n, el) = chain.swap_remove(i);
        (Some((n, el)), first)
    }
}

/// The value of a text field element (ValuePattern, else TextPattern).
pub fn value_of(e: &IUIAutomationElement) -> Option<String> {
    unsafe {
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
            if let Ok(v) = p.CurrentValue() {
                return Some(String::from_utf16_lossy(&v));
            }
        }
        let p = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
        let t = p.DocumentRange().ok()?.GetText(2000).ok()?;
        Some(String::from_utf16_lossy(&t))
    }
}
