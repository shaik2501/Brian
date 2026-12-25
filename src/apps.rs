//! Window / app helpers: foreground info, open_url, launch_app, focus_window.
use anyhow::{anyhow, Result};
use std::{collections::HashMap, path::{Path, PathBuf}, thread::sleep, time::{Duration, Instant}};
use windows::core::PCWSTR;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    // never sends WM_GETTEXT: a window of our own process whose thread doesn't pump (wgpu's) would block for ever
    let n = unsafe { InternalGetWindowText(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn exe_of(h: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; MAX_PATH as usize * 2];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_FORMAT(0), windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
    }
}

pub fn is_frame_host(exe: &str) -> bool {
    exe.eq_ignore_ascii_case("ApplicationFrameHost.exe")
}

/// The app's name for display and for finding it ("calculator.exe" for a Store app's window): taken from the title,
/// so it is never used to grant anything. Decisions use `perms::place_of`, which uses the package identity.
pub fn exe_display(h: HWND) -> String {
    let e = exe_of(h);
    if is_frame_host(&e) {
        let first = title_of(h).split(" - ").next().unwrap_or("").trim().to_lowercase();
        if !first.is_empty() {
            return format!("{first}.exe");
        }
    }
    e
}

fn family_of_pid(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::WIN32_ERROR;
    use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut len = 0u32;
        let _ = GetPackageFamilyName(p, &mut len, None);
        let mut out = None;
        if len > 1 {
            let mut buf = vec![0u16; len as usize];
            let r = GetPackageFamilyName(p, &mut len, Some(windows::core::PWSTR(buf.as_mut_ptr())));
            if r == WIN32_ERROR(0) {
                out = Some(String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]).to_lowercase());
            }
        }
        let _ = CloseHandle(p);
        out.filter(|s| !s.is_empty())
    }
}

/// The package family name of a window's app: the same for a Store app's frame window and for its inner CoreWindow
/// (the frame is hosted by ApplicationFrameHost; the app's own process owns the CoreWindow child). None for an
/// ordinary program, or when it cannot be read.
pub fn package_family(h: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut cands = vec![pid];
        if is_frame_host(&exe_of(h)) {
            struct Ctx(Vec<u32>, u32);
            unsafe extern "system" fn cb(c: HWND, lp: LPARAM) -> BOOL {
                unsafe {
                    let ctx = &mut *(lp.0 as *mut Ctx);
                    let mut p = 0u32;
                    GetWindowThreadProcessId(c, Some(&mut p));
                    if p != 0 && p != ctx.1 && !ctx.0.contains(&p) {
                        ctx.0.push(p);
                    }
                }
                true.into()
            }
            let mut ctx = Ctx(Vec::new(), pid);
            let _ = EnumChildWindows(Some(h), Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
            cands = ctx.0;
        }
        cands.into_iter().filter(|p| *p != 0).find_map(family_of_pid)
    }
}

pub fn fg() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// (title, exe) of the foreground window.
pub fn foreground_info() -> (String, String) {
    let h = fg();
    (title_of(h), exe_of(h))
}

pub fn foreground_line() -> String {
    let h = effective_fg();
    let (t, e) = (title_of(h), exe_of(h));
    format!("Foreground: '{t}' ({})", if e.is_empty() { "unknown" } else { &e })
}

fn is_normal_window(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        if GetWindow(h, GW_OWNER).map(|o| !o.is_invalid()).unwrap_or(false) {
            return false;
        }
        !title_of(h).trim().is_empty()
    }
}

/// Visible top-level windows in z-order (top first).
pub fn windows_list() -> Vec<(HWND, String)> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let v = &mut *(l.0 as *mut Vec<HWND>);
        v.push(h);
        BOOL(1)
    }
    let mut hs: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut hs as *mut Vec<HWND> as isize));
    }
    hs.into_iter().filter(|h| is_normal_window(*h)).map(|h| (h, title_of(h))).collect()
}

/// Bring a window to the front. Never sends a key: a synthetic key would land in whichever window has the focus.
pub fn force_foreground(h: HWND) -> bool {
    activate_quiet(h)
}

pub fn focus_window(title_contains: &str) -> Result<String> {
    let needle = title_contains.trim().to_lowercase();
    if needle.is_empty() {
        return Err(anyhow!("empty title_contains"));
    }
    let all = windows_list();
    let pick = |l: &[(HWND, String)]| l.iter().find(|(_, t)| t.to_lowercase().contains(&needle)).or_else(|| l.iter().find(|(h, _)| exe_of(*h).to_lowercase().contains(&needle))).cloned();
    let list: Vec<(HWND, String)> = all.iter().filter(|(h, _)| crate::screenlock::allows_window(h.0 as isize)).cloned().collect();
    let found = pick(&list);
    if found.is_none() && pick(&all).is_some() {
        return Err(crate::screenlock::refusal(&format!("not focused: that window {}", crate::screenlock::ELSEWHERE)));
    }
    match found {
        Some((h, t)) => {
            let ok = force_foreground(h);
            let (ft, fe) = foreground_info();
            if ok {
                Ok(format!("focused '{t}'; foreground now '{ft}' ({fe})"))
            } else {
                Err(anyhow!("could not bring '{t}' to the foreground; foreground is '{ft}' ({fe})"))
            }
        }
        None => Err(anyhow!("no visible window with title containing '{title_contains}'")),
    }
}

pub fn shell_open(target: &str) -> Result<()> {
    let t = wide(target);
    let r = unsafe { ShellExecuteW(None, windows::core::w!("open"), PCWSTR(t.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as isize <= 32 {
        return Err(anyhow!("ShellExecute failed (code {}) for '{target}'", r.0 as isize));
    }
    Ok(())
}

/// Set while a job that works apart from the user launches something: the new window is never pulled to the front.
static KEEP_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn set_keep_focus(on: bool) {
    KEEP_FOCUS.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Launch then make sure the new/changed window is in front. Returns final foreground description.
fn open_and_wait(target: &str, hint: &str) -> Result<String> {
    let before: HashMap<isize, String> = windows_list().into_iter().map(|(h, t)| (h.0 as isize, t)).collect();
    let fg0 = fg();
    let fg_title0 = title_of(fg0);
    let asked = Instant::now();
    shell_open(target)?;
    let opened_ms = asked.elapsed().as_millis();
    let start = Instant::now();
    let hint_l = hint.to_lowercase();
    let mut candidate: Option<HWND> = None;
    while start.elapsed() < Duration::from_secs(5) {
        sleep(Duration::from_millis(100));
        let cur = fg();
        if cur != fg0 || title_of(cur) != fg_title0 {
            if exe_of(cur) != "brian.exe" {
                candidate = Some(cur);
                break;
            }
        }
        for (h, t) in windows_list() {
            let k = h.0 as isize;
            if before.get(&k).map_or(true, |old| *old != t) {
                candidate = Some(h);
                break;
            }
        }
        if candidate.is_some() {
            break;
        }
        if start.elapsed() > Duration::from_millis(2000) && !hint_l.is_empty() {
            if let Some((h, _)) = windows_list().into_iter().find(|(h, t)| t.to_lowercase().contains(&hint_l) || exe_of(*h).to_lowercase().contains(&hint_l)) {
                candidate = Some(h);
                break;
            }
        }
    }
    if let Some(h) = candidate {
        let new = !before.contains_key(&(h.0 as isize));
        if fg() != h && !(new && KEEP_FOCUS.load(std::sync::atomic::Ordering::SeqCst)) {
            force_foreground(h);
        }
    }
    crate::runlog::line(&format!("launch: Windows took {opened_ms} ms to start it, the window came {} ms later", start.elapsed().as_millis()));
    let (t, e) = foreground_info();
    let note = if candidate.is_none() { " (no new window detected)" } else { "" };
    Ok(format!("foreground now '{t}' ({e}){note}"))
}

fn alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "calculator" | "calc" => "calc.exe",
        "notepad" => "notepad.exe",
        "paint" | "mspaint" => "mspaint.exe",
        "file explorer" | "explorer" | "files" => "explorer.exe",
        "task manager" | "taskmgr" => "taskmgr.exe",
        "cmd" | "command prompt" => "cmd.exe",
        "settings" => "ms-settings:",
        "snipping tool" => "snippingtool.exe",
        _ => return None,
    })
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let cands: Vec<String> = if name.contains('.') { vec![name.to_string()] } else { vec![format!("{name}.exe"), format!("{name}.com")] };
    for dir in std::env::split_paths(&path) {
        for c in &cands {
            let p = dir.join(c);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn reg_default(root: HKEY, sub: &str) -> Option<String> {
    let s = wide(sub);
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(root, PCWSTR(s.as_ptr()), PCWSTR::null(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
    };
    if r.0 != 0 {
        return None;
    }
    let n = (size as usize / 2).saturating_sub(1);
    let v = String::from_utf16_lossy(&buf[..n]).trim_matches('"').to_string();
    if v.is_empty() { None } else { Some(v) }
}

/// Where Windows says an app's program is.
pub fn program_path(name: &str) -> Option<String> {
    app_paths(name)
}

fn app_paths(name: &str) -> Option<String> {
    let exe = if name.to_lowercase().ends_with(".exe") { name.to_string() } else { format!("{name}.exe") };
    let sub = format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}");
    reg_default(HKEY_LOCAL_MACHINE, &sub).or_else(|| reg_default(HKEY_CURRENT_USER, &sub))
}

fn collect_lnks(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_lnks(&p, depth + 1, out);
        } else if p.extension().map_or(false, |x| x.eq_ignore_ascii_case("lnk")) {
            out.push(p);
        }
    }
}

fn start_menu_match(name: &str) -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(p) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(p) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut all = Vec::new();
    for r in roots {
        collect_lnks(&r, 0, &mut all);
    }
    let q = name.to_lowercase();
    let mut best: Option<(u32, usize, PathBuf)> = None;
    for p in all {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if stem.contains("uninstall") {
            continue;
        }
        let score = if stem == q { 0 } else if stem.starts_with(&q) { 1 } else if stem.contains(&q) { 2 } else if q.contains(&stem) && stem.len() > 3 { 3 } else { continue };
        let cand = (score, stem.len(), p);
        if best.as_ref().map_or(true, |b| (cand.0, cand.1) < (b.0, b.1)) {
            best = Some(cand);
        }
    }
    best.map(|b| b.2)
}

// ---- Store / packaged apps (Get-StartApps), matched by name ----

/// (display name, AppID) pairs of the Start menu apps, cached for ten minutes.
static START_APPS: std::sync::Mutex<Option<(Instant, Vec<(String, String)>)>> = std::sync::Mutex::new(None);

fn parse_start_apps(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter_map(|l| {
            let (n, id) = l.rsplit_once('\t')?;
            let (n, id) = (n.trim(), id.trim());
            (!n.is_empty() && !id.is_empty()).then(|| (n.to_string(), id.to_string()))
        })
        .collect()
}

fn fetch_start_apps() -> Vec<(String, String)> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Get-StartApps | ForEach-Object { $_.Name + \"`t\" + $_.AppID }"])
        .creation_flags(0x0800_0000)
        .output();
    match out {
        Ok(o) => parse_start_apps(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => Vec::new(),
    }
}

fn start_apps(refresh: bool) -> Vec<(String, String)> {
    let mut g = START_APPS.lock().unwrap();
    if !refresh {
        if let Some((t, v)) = g.as_ref() {
            if t.elapsed() < Duration::from_secs(600) && !v.is_empty() {
                return v.clone();
            }
        }
    }
    let v = fetch_start_apps();
    *g = Some((Instant::now(), v.clone()));
    v
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase().replace('+', " plus ").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Names people use that differ from the installed app's name. Only used when the target is installed.
const STORE_ALIASES: &[(&str, &str)] = &[
    ("hotstar", "disney"),
    ("jiohotstar", "disney"),
    ("disney hotstar", "disney"),
    ("prime video", "prime video"),
    ("amazon prime", "prime video"),
    ("whatsapp", "whatsapp"),
    ("spotify", "spotify"),
    ("netflix", "netflix"),
];

/// Pick an installed app for a spoken name: exact, case-insensitive, then token overlap (punctuation stripped,
/// "+" read as "plus"). The bool says the match was fuzzy (Brian says what it opened).
fn match_app<'a>(want: &str, apps: &'a [(String, String)]) -> Option<(&'a (String, String), bool)> {
    if let Some(a) = apps.iter().find(|a| a.0 == want) {
        return Some((a, false));
    }
    let wl = want.to_lowercase();
    if let Some(a) = apps.iter().find(|a| a.0.to_lowercase() == wl) {
        return Some((a, false));
    }
    let wt = tokens(want);
    if wt.is_empty() {
        return None;
    }
    let mut q = vec![wt.clone()];
    for (k, v) in STORE_ALIASES {
        if wl == *k || wl.contains(k) {
            q.push(tokens(v));
        }
    }
    for want_t in q {
        let mut best: Option<(&(String, String), usize)> = None;
        for a in apps {
            let at = tokens(&a.0);
            let hits = want_t.iter().filter(|w| at.contains(w)).count();
            // every token of the app name must be among the wanted ones, or the other way round
            let covered = hits == at.len().min(want_t.len()) && hits > 0;
            if covered && best.map_or(true, |b| hits > b.1 || (hits == b.1 && a.0.len() < b.0 .0.len())) {
                best = Some((a, hits));
            }
        }
        if let Some((a, _)) = best {
            return Some((a, true));
        }
    }
    None
}

// ---- one matcher for a spoken app name: "is it known", "which window is it" and "launch it" ----

/// A spoken or installed name with case, spaces, hyphens and punctuation removed.
pub fn norm(s: &str) -> String {
    s.to_lowercase().trim_end_matches(".exe").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The app's name without the words said around it.
pub fn clean_app_name(s: &str) -> String {
    let mut n = format!(" {} ", s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" "));
    for f in ["in my laptop", "on my laptop", "in my computer", "on my computer", "in my pc", "on my pc", "for me", "please"] {
        n = n.replace(&format!(" {f} "), " ");
    }
    let mut w: Vec<&str> = n.split_whitespace().map(|w| w.trim_matches(|c: char| c == ',' || c == '.' || c == '?' || c == '!')).filter(|w| !w.is_empty()).collect();
    if w.first() == Some(&"the") {
        w.remove(0);
    }
    while w.len() > 1 && matches!(w.last(), Some(&("app" | "application" | "program"))) {
        w.pop();
    }
    w.join(" ")
}

fn edits(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (diag + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// The names that fit best: exact, else those starting with the whole spoken name, else the closest spelling
/// (1 edit for 5 to 8 letters, 2 for longer names). Several different names = the user has to say which.
pub fn match_names(want: &str, names: &[&str]) -> Vec<usize> {
    let w = norm(&clean_app_name(want));
    if w.is_empty() {
        return Vec::new();
    }
    let n: Vec<String> = names.iter().map(|x| norm(x)).collect();
    let pick = |f: &dyn Fn(&str) -> bool| -> Vec<usize> { (0..n.len()).filter(|i| f(&n[*i])).collect() };
    let exact = pick(&|x| x == w);
    if !exact.is_empty() {
        return exact;
    }
    let len = w.chars().count();
    let start = pick(&|x| len >= 4 && x.starts_with(&w));
    if !start.is_empty() {
        return start;
    }
    let max = match len {
        0..=4 => return Vec::new(),
        5..=8 => 1,
        _ => 2,
    };
    let best = n.iter().map(|x| edits(&w, x)).min().unwrap_or(usize::MAX);
    if best > max { Vec::new() } else { pick(&|x| edits(&w, x) == best) }
}

/// The different app names among the matches (copies of one name count once).
pub fn distinct(names: &[&str], hits: &[usize]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for i in hits {
        if !v.iter().any(|x| norm(x) == norm(names[*i])) {
            v.push(names[*i].to_string());
        }
    }
    v
}

/// The installed Start apps that fit, the list read again when nothing does.
fn installed_matches(want: &str) -> (Vec<(String, String)>, Vec<usize>) {
    let mut apps = start_apps(false);
    let find = |a: &[(String, String)]| match_names(want, &a.iter().map(|x| x.0.as_str()).collect::<Vec<_>>());
    let mut hits = find(&apps);
    if hits.is_empty() {
        apps = start_apps(true);
        hits = find(&apps);
    }
    (apps, hits)
}

/// Of several entries with one name: the one already running, else the program updated or used most recently.
fn choose_copy(ids: &[&str]) -> usize {
    use std::os::windows::process::CommandExt;
    let script = "(New-Object -ComObject Shell.Application).NameSpace('shell:AppsFolder').Items() | ForEach-Object { $_.Path + \"`t\" + $_.ExtendedProperty('System.Link.TargetParsingPath') }";
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(0x0800_0000).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let targets: Vec<String> = ids.iter().map(|id| text.lines().filter_map(|l| l.split_once('\t')).find(|(i, _)| i.trim() == *id).map(|(_, t)| t.trim().to_lowercase()).unwrap_or_default()).collect();
    let running: Vec<String> = windows_list().into_iter().map(|(h, _)| exe_of(h).to_lowercase()).collect();
    if let Some(i) = targets.iter().position(|t| !t.is_empty() && running.contains(t)) {
        return i;
    }
    let time = |t: &String| std::fs::metadata(t).and_then(|m| Ok(m.accessed().ok().max(m.modified().ok()))).ok();
    (0..ids.len()).max_by_key(|i| (time(&targets[*i]), std::cmp::Reverse(*i))).unwrap_or(0)
}

/// What a spoken name resolves to on this PC, without opening it (test report).
#[cfg(test)]
pub fn resolve_for_report(want: &str) -> Vec<String> {
    let (apps, hits) = installed_matches(want);
    let ids: Vec<&str> = hits.iter().map(|i| apps[*i].1.as_str()).collect();
    let chosen = if ids.len() > 1 { choose_copy(&ids) } else { 0 };
    hits.get(chosen).map(|i| format!("{} [{}] of {}", apps[*i].0, apps[*i].1, hits.len())).into_iter().collect()
}

/// Open the installed app the spoken name means; Ok(None) when nothing installed fits.
fn launch_installed(want: &str) -> Result<Option<String>> {
    let (apps, hits) = installed_matches(want);
    let names: Vec<&str> = apps.iter().map(|x| x.0.as_str()).collect();
    let d = distinct(&names, &hits);
    if d.len() > 1 {
        return Err(anyhow!("Several apps fit \"{want}\": {}. Ask the user which one (ask_user).", d.join(", ")));
    }
    let Some(&first) = hits.first() else { return Ok(None) };
    let ids: Vec<&str> = hits.iter().map(|i| apps[*i].1.as_str()).collect();
    let i = if ids.len() > 1 { hits[choose_copy(&ids)] } else { first };
    let (name, id) = &apps[i];
    if ids.len() > 1 {
        crate::runlog::line(&format!("Two apps are called {name}: opening {id}"));
    }
    let r = open_and_wait(&format!(r"shell:AppsFolder\{id}"), &name.to_lowercase())?;
    Ok(Some(if norm(name) == norm(want) { r } else { format!("Opening {name}; {r}") }))
}

fn launch_store_app(n: &str) -> Result<Option<String>> {
    let mut apps = start_apps(false);
    let mut m = match_app(n, &apps).map(|(a, f)| (a.clone(), f));
    if m.is_none() {
        apps = start_apps(true); // refreshed once on a miss
        m = match_app(n, &apps).map(|(a, f)| (a.clone(), f));
    }
    let Some(((name, id), fuzzy)) = m else { return Ok(None) };
    let r = open_and_wait(&format!(r"shell:AppsFolder\{id}"), &name.to_lowercase())?;
    Ok(Some(if fuzzy { format!("Opening {name}; {r}") } else { r }))
}

#[derive(Debug, PartialEq)]
enum StartHit {
    App,
    Web,
    Other,
}

/// What a Start-menu search result is, from its accessible name. Only an installed-app entry may be opened.
fn start_hit_kind(name: &str) -> StartHit {
    let l = name.to_lowercase();
    if l.contains("web") || l.contains("bing") || l.contains("search for") || l.contains("see more") || l.starts_with("http") {
        return StartHit::Web;
    }
    let words: Vec<&str> = l.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.last() == Some(&"app") || words.contains(&"apps") {
        StartHit::App
    } else {
        StartHit::Other
    }
}

/// The literal Start search runs only when neither the Start-apps list nor the alias table knew the name.
fn start_search_allowed(store_hit: bool, alias_hit: bool) -> bool {
    !store_hit && !alias_hit
}

/// Last resort: Win key, type the name, open the top result only if it is an installed app (never a web search).
fn start_search_launch(n: &str) -> Result<Option<String>> {
    let before: HashMap<isize, String> = windows_list().into_iter().map(|(h, t)| (h.0 as isize, t)).collect();
    crate::input::press_keys("win")?;
    sleep(Duration::from_millis(700));
    crate::input::type_text(n, 15)?;
    sleep(Duration::from_millis(1300));
    let wanted = tokens(n);
    let top = crate::uia::collect_in(fg(), (-32000, -32000, 64000, 64000), 40, Duration::from_millis(600)).unwrap_or_default();
    let first = top.iter().find(|e| e.ctype == "ListItem" && !e.name.trim().is_empty());
    let ok = first.is_some_and(|e| start_hit_kind(&e.name) == StartHit::App && tokens(&e.name).iter().any(|t| wanted.contains(t)));
    if !ok {
        crate::input::press_keys("escape")?;
        return Ok(None);
    }
    let found = first.map(|e| e.name.clone()).unwrap_or_default();
    crate::input::press_keys("enter")?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(6) {
        sleep(Duration::from_millis(200));
        if windows_list().into_iter().any(|(h, t)| before.get(&(h.0 as isize)).map_or(true, |o| *o != t)) {
            return Ok(Some(format!("Opening {found} (found by searching Start)")));
        }
    }
    Err(anyhow!("{found} was opened from Start but no window appeared"))
}

pub fn launch_app(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(anyhow!("empty app name"));
    }
    let l = n.to_lowercase();
    let hint = l.trim_end_matches(".exe").to_string();
    let early = find_on_path(&l).map(|p| p.to_string_lossy().to_string()).or_else(|| app_paths(&l));
    if early.is_none() && alias(&l).is_none() {
        if let Some(r) = launch_installed(n)? {
            return Ok(r);
        }
    }
    let target: String = if let Some(p) = early {
        p
    } else if let Some(p) = start_menu_match(&l) {
        p.to_string_lossy().to_string()
    } else if let Some(a) = alias(&l) {
        a.to_string()
    } else {
        return match launch_store_app(n).unwrap_or(None) {
            Some(r) => Ok(r),
            None if start_search_allowed(false, false) && start_search_launch(n).unwrap_or(None).is_some() => Ok(format!("Opening {n} (found by searching Start)")),
            None => Err(anyhow!("I can't find an app called {n}. Open it in the browser instead? (ask the user; do not guess another app)")),
        };
    };
    let hint = if hint == "calculator" { "calc".to_string() } else { hint };
    open_and_wait(&target, &hint)
}

/// Center of the foreground window's rect, unless it is Brian itself, the desktop or the taskbar.
pub fn foreground_center() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::RECT;
    let h = fg();
    if h.is_invalid() {
        return None;
    }
    if exe_of(h).eq_ignore_ascii_case("brian.exe") {
        return None;
    }
    let mut cls = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut cls) };
    let class = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
    if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        return None;
    }
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.ok()?;
    if r.left <= -30000 || r.right <= r.left {
        return None;
    }
    Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
}

// ---- tab tracking: which browser tab did Brian open/navigate in this task ----
static TRACKED_TAB: std::sync::Mutex<Option<(isize, String)>> = std::sync::Mutex::new(None);

pub fn reset_tab_tracking() {
    *TRACKED_TAB.lock().unwrap() = None;
}

/// Brian's tab may retitle itself while loading; adopt the new title while its window is still in front.
pub fn refresh_tab_tracking() {
    let mut g = TRACKED_TAB.lock().unwrap();
    if let Some((h, t)) = g.as_mut() {
        let cur = fg();
        if cur.0 as isize == *h {
            *t = title_of(cur);
        }
    }
}

pub fn clear_tab_tracking() {
    reset_tab_tracking();
}

fn track_now() {
    let h = fg();
    *TRACKED_TAB.lock().unwrap() = Some((h.0 as isize, title_of(h)));
}

fn is_blank_tab(title: &str) -> bool {
    let l = title.trim().to_lowercase();
    l.is_empty() || l.starts_with("new tab") || l.starts_with("about:blank") || l == "google chrome" || l == "microsoft edge" || l == "mozilla firefox"
}

fn wait_title_change(t0: &str) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        sleep(Duration::from_millis(100));
        if start.elapsed() > Duration::from_millis(400) && title_of(fg()) != t0 {
            break;
        }
    }
}

pub fn open_url(url: &str, new_tab: Option<bool>) -> Result<String> {
    let u = url.trim();
    let l = u.to_lowercase();
    if !(l.starts_with("http://") || l.starts_with("https://")) || u.contains(char::is_whitespace) {
        return Err(anyhow!("open_url only accepts http/https URLs without spaces"));
    }
    let (title, exe) = foreground_info();
    let browsers = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"];
    if browsers.iter().any(|b| exe.eq_ignore_ascii_case(b)) {
        let h = fg();
        let mine = TRACKED_TAB.lock().unwrap().as_ref().map_or(false, |(th, tt)| *th == h.0 as isize && *tt == title);
        let reuse = match new_tab {
            Some(nt) => !nt,
            None => is_blank_tab(&title) || mine,
        };
        let t0 = title.clone();
        if !reuse {
            crate::input::press_keys("ctrl+t")?;
            sleep(Duration::from_millis(250));
        }
        crate::input::press_keys("ctrl+l")?;
        sleep(Duration::from_millis(80));
        crate::input::type_text(u, 0)?;
        crate::input::press_keys("enter")?;
        wait_title_change(&t0);
        track_now();
        let (t, e) = foreground_info();
        return Ok(format!("{} ; foreground now '{t}' ({e})", if reuse { "navigated current tab" } else { "opened in a new tab" }));
    }
    let r = open_and_wait(u, "");
    track_now();
    r
}

/// True only for a confident match of an installed app: exe on PATH, App Paths entry, a known alias,
/// or a Start Menu shortcut named exactly like `name`.
pub fn app_exact(name: &str) -> bool {
    let l = name.trim().to_lowercase();
    if l.is_empty() {
        return false;
    }
    find_on_path(&l).is_some()
        || (START_APPS.lock().unwrap().as_ref().is_some_and(|(_, v)| match_app(&l, v).is_some_and(|m| !m.1)))
        || app_paths(&l).is_some()
        || alias(&l).is_some()
        || start_menu_match(&l).is_some_and(|p| p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == l))
}

/// Exe name of the top-level window under a screen point ("" if none).
pub fn exe_at_point(x: i32, y: i32) -> String {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        if h.is_invalid() {
            return String::new();
        }
        let r = GetAncestor(h, GA_ROOT);
        exe_of(if r.is_invalid() { h } else { r })
    }
}

// ---- the window the user was in before Brian ----

static LAST_EXT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n.min(b.len())])
}

/// A window the user could have been working in: not Brian itself (bubble, cursor, call bar included) and not the shell.
pub fn eligible_external(exe: &str, class: &str) -> bool {
    if exe.is_empty() || exe.eq_ignore_ascii_case("brian.exe") {
        return false;
    }
    !matches!(
        class,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland" | "XamlExplorerHostIslandWindow"
    )
}

/// Most recent eligible entry of a foreground history (oldest first).
pub fn pick_last_external(history: &[(isize, String, String)]) -> Option<isize> {
    history.iter().rev().find(|(_, exe, class)| eligible_external(exe, class)).map(|(h, _, _)| *h)
}

/// Poll the foreground window and remember the last eligible one.
pub fn start_foreground_tracker() {
    let _ = std::thread::Builder::new().name("brian-fg-track".into()).spawn(|| loop {
        let h = fg();
        if !h.is_invalid() && eligible_external(&exe_of(h), &class_of(h)) && is_normal_window(h) {
            LAST_EXT.store(h.0 as isize, std::sync::atomic::Ordering::Relaxed);
        }
        sleep(Duration::from_millis(150));
    });
}

pub fn last_external() -> Option<HWND> {
    let v = LAST_EXT.load(std::sync::atomic::Ordering::Relaxed);
    if v == 0 {
        return None;
    }
    let h = HWND(v as *mut _);
    unsafe { IsWindow(Some(h)).as_bool().then_some(h) }
}

/// Make sure a non-Brian window is in front: the current foreground if it already is one, else the last
/// external window (focused and confirmed). Err when there is none.
pub fn restore_external() -> Result<HWND> {
    let cur = fg();
    if !cur.is_invalid() && eligible_external(&exe_of(cur), &class_of(cur)) {
        return Ok(cur);
    }
    let h = last_external().ok_or_else(|| anyhow!("no previous window to return to"))?;
    force_foreground(h);
    for _ in 0..8 {
        if fg() == h {
            return Ok(h);
        }
        sleep(Duration::from_millis(75));
    }
    Err(anyhow!("could not bring the previous window to the front"))
}

// ---- where an action lands ----

/// One top-level window for place resolution, listed front to back.
#[derive(Clone, Debug)]
pub struct Win {
    pub h: isize,
    pub exe: String,
    pub own: bool,
    pub rect: (i32, i32, i32, i32),
}

/// The frontmost window that contains the point and is not one of Brian's own (any brian.exe window counts as Brian's).
pub fn pick_at(wins: &[Win], x: i32, y: i32) -> Option<&Win> {
    wins.iter().find(|w| !w.own && !w.exe.eq_ignore_ascii_case("brian.exe") && !w.exe.is_empty() && x >= w.rect.0 && x < w.rect.2 && y >= w.rect.1 && y < w.rect.3)
}

/// Visible top-level windows front to back (minimized, cloaked-by-size and zero-sized windows left out).
pub fn windows_front_to_back() -> Vec<Win> {
    use windows::Win32::Foundation::RECT;
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<Win>);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        // click-through overlays (Brian's cursor, other tools) never receive input
        if ex & WS_EX_TRANSPARENT.0 != 0 && ex & WS_EX_LAYERED.0 != 0 {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() || r.right <= r.left || r.bottom <= r.top {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        v.push(Win { h: h.0 as isize, exe: exe_of(h), own: pid == GetCurrentProcessId(), rect: (r.left, r.top, r.right, r.bottom) });
        BOOL(1)
    }
    let mut v: Vec<Win> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut Vec<Win> as isize));
    }
    v
}

/// The top-level window an action at this screen point would land in, never one of Brian's.
pub fn window_at_point(x: i32, y: i32) -> Option<HWND> {
    let w = windows_front_to_back();
    pick_at(&w, x, y).map(|w| HWND(w.h as *mut _))
}

/// The window that will receive keys or typing: the foreground one, or when that is Brian, the last real app
/// (brought forward first so a key press can never go to Brian). None when there is no such window.
pub fn input_window() -> Option<HWND> {
    let cur = fg();
    if !cur.is_invalid() && eligible_external(&exe_of(cur), &class_of(cur)) {
        return Some(cur);
    }
    restore_external().ok()
}

static WORK_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The window the running task works in (0 = none): element lists and addresses are read from it even when the
/// user's own window is in front.
pub fn set_work_window(h: isize) {
    WORK_WINDOW.store(h, std::sync::atomic::Ordering::SeqCst);
}

/// The foreground window, or the last real app when Brian itself is in front (for what Gemini is told).
pub fn effective_fg() -> HWND {
    let w = WORK_WINDOW.load(std::sync::atomic::Ordering::SeqCst);
    if w != 0 && unsafe { IsWindow(Some(HWND(w as *mut _))).as_bool() } {
        return HWND(w as *mut _);
    }
    let cur = fg();
    if !cur.is_invalid() && !exe_of(cur).eq_ignore_ascii_case("brian.exe") {
        return cur;
    }
    // a minimised window is not in front of anything
    last_external().filter(|h| !unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(*h) }.as_bool()).unwrap_or(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(h: isize, exe: &str, class: &str) -> (isize, String, String) {
        (h, exe.into(), class.into())
    }
    fn w(h: isize, exe: &str, own: bool, rect: (i32, i32, i32, i32)) -> Win {
        Win { h, exe: exe.into(), own, rect }
    }
    #[test]
    fn place_resolution_skips_brians_windows() {
        // front to back: Brian's cursor overlay, speech box, main window, then Chrome behind them all
        let wins = vec![
            w(1, "brian.exe", true, (0, 0, 1920, 1080)),
            w(2, "brian.exe", true, (50, 300, 400, 420)),
            w(3, "Brian.exe", false, (0, 0, 560, 720)),
            w(4, "chrome.exe", false, (0, 0, 1920, 1080)),
            w(5, "notepad.exe", false, (600, 0, 900, 300)),
        ];
        assert_eq!(pick_at(&wins, 84, 346).map(|x| x.h), Some(4));
        assert_eq!(pick_at(&wins, 700, 100).map(|x| x.h), Some(4)); // chrome is in front of notepad here
        let wins2 = vec![w(5, "notepad.exe", false, (600, 0, 900, 300)), w(4, "chrome.exe", false, (0, 0, 1920, 1080))];
        assert_eq!(pick_at(&wins2, 700, 100).map(|x| x.h), Some(5));
        // only Brian under the point: no place at all
        let only = vec![w(1, "brian.exe", true, (0, 0, 100, 100))];
        assert!(pick_at(&only, 10, 10).is_none());
        // outside every window
        assert!(pick_at(&wins, 5000, 5000).is_none());
    }
    #[test]
    fn eligibility() {
        assert!(eligible_external("chrome.exe", "Chrome_WidgetWin_1"));
        assert!(eligible_external("explorer.exe", "CabinetWClass"));
        assert!(!eligible_external("brian.exe", "BrianBubble"));
        assert!(!eligible_external("Brian.exe", "Window"));
        assert!(!eligible_external("explorer.exe", "Shell_TrayWnd"));
        assert!(!eligible_external("explorer.exe", "Progman"));
        assert!(!eligible_external("", "x"));
    }
    #[test]
    fn picks_last_external_skipping_brian_and_shell() {
        let h = vec![e(1, "notepad.exe", "Notepad"), e(2, "chrome.exe", "Chrome_WidgetWin_1"), e(3, "explorer.exe", "Shell_TrayWnd"), e(4, "brian.exe", "x")];
        assert_eq!(pick_last_external(&h), Some(2));
        assert_eq!(pick_last_external(&[e(4, "brian.exe", "x")]), None);
        assert_eq!(pick_last_external(&[]), None);
    }
}

// ---- "is this URL already open?" helpers ----

/// Normalised page key: no scheme, no www., no fragment, no trailing slash, lowercase.
pub fn url_key(u: &str) -> String {
    let u = u.trim();
    let u = u.split_once("://").map_or(u, |x| x.1);
    let u = u.split('#').next().unwrap_or(u);
    let u = u.trim_start_matches("www.").trim_end_matches('/');
    u.to_lowercase()
}

/// For a site-root URL (https://www.youtube.com/), the site's label ("youtube"); None for deeper paths.
pub fn root_site_label(u: &str) -> Option<String> {
    let k = url_key(u);
    if k.contains('/') || k.contains('?') {
        return None;
    }
    let parts: Vec<&str> = k.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    let l = parts[parts.len() - 2];
    (l.len() >= 3).then(|| l.to_string())
}

/// If `url` is already open: Some(message) when the current tab is exactly it, or the tab to select when
/// exactly one open tab title matches a site-root URL.
pub enum Existing {
    Current,
    Tab(String),
}

pub fn existing_page(url: &str, current_url: Option<&str>, tab_titles: &[String]) -> Option<Existing> {
    if current_url.is_some_and(|c| url_key(c) == url_key(url)) {
        return Some(Existing::Current);
    }
    let label = root_site_label(url)?;
    let m: Vec<&String> = tab_titles.iter().filter(|t| t.to_lowercase().contains(&label)).collect();
    if m.len() == 1 { Some(Existing::Tab(m[0].clone())) } else { None }
}

#[cfg(test)]
mod url_tests {
    use super::*;
    #[test]
    fn keys() {
        assert_eq!(url_key("https://www.YouTube.com/"), "youtube.com");
        assert_eq!(url_key("youtube.com/shorts#x"), "youtube.com/shorts");
        assert_eq!(root_site_label("https://www.youtube.com/").as_deref(), Some("youtube"));
        assert_eq!(root_site_label("https://www.youtube.com/results?q=a"), None);
    }
    #[test]
    fn existing() {
        let tabs = vec!["Inbox - Gmail".to_string(), "Cats - YouTube".to_string()];
        assert!(matches!(existing_page("https://youtube.com", Some("https://www.youtube.com/"), &tabs), Some(Existing::Current)));
        assert!(matches!(existing_page("https://www.youtube.com/", Some("https://mail.google.com"), &tabs), Some(Existing::Tab(t)) if t == "Cats - YouTube"));
        assert!(existing_page("https://www.youtube.com/watch?v=1", Some("https://mail.google.com"), &tabs).is_none());
        let two = vec!["A - YouTube".to_string(), "B - YouTube".to_string()];
        assert!(existing_page("https://www.youtube.com/", None, &two).is_none());
    }
}

// ---------------------------------------------------------------- direct controls (typed, allow-listed)

/// Settings pages Brian may open by name (never an arbitrary ms-settings: address).
pub fn settings_page_uri(name: &str) -> Option<&'static str> {
    let n = name.trim().to_lowercase();
    Some(match n.as_str() {
        "display" | "screen" => "ms-settings:display",
        "sound" | "audio" | "volume" => "ms-settings:sound",
        "bluetooth" | "devices" => "ms-settings:bluetooth",
        "wifi" | "wi-fi" | "wireless" => "ms-settings:network-wifi",
        "network" | "internet" => "ms-settings:network-status",
        "apps" | "installed apps" => "ms-settings:appsfeatures",
        "default apps" => "ms-settings:defaultapps",
        "privacy" => "ms-settings:privacy",
        "update" | "windows update" => "ms-settings:windowsupdate",
        "personalization" | "background" | "themes" => "ms-settings:personalization",
        "notifications" => "ms-settings:notifications",
        "battery" | "power" => "ms-settings:batterysaver",
        "storage" => "ms-settings:storagesense",
        "about" => "ms-settings:about",
        "mouse" => "ms-settings:mousetouchpad",
        "keyboard" => "ms-settings:easeofaccess-keyboard",
        "language" | "region" => "ms-settings:regionlanguage",
        "date" | "time" | "date and time" => "ms-settings:dateandtime",
        "accounts" | "your info" => "ms-settings:yourinfo",
        _ => return None,
    })
}

/// Files that would run a program when opened: never opened by this tool.
pub fn is_runnable(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "exe" | "bat" | "cmd" | "ps1" | "psm1" | "msi" | "msix" | "lnk" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "jar" | "scr" | "com" | "hta" | "reg" | "cpl" | "dll" | "appx" | "url" | "application" | "gadget" | "pif")
}

/// Open a folder or a document with its normal app, or a Settings page by name. `path_ok` is the files tool's check.
pub fn open_item(path: Option<std::path::PathBuf>, settings: Option<&str>) -> Result<String> {
    if let Some(s) = settings {
        let uri = settings_page_uri(s).ok_or_else(|| anyhow!("I only open these Settings pages: display, sound, bluetooth, wifi, network, apps, default apps, privacy, update, personalization, notifications, battery, storage, about, mouse, keyboard, language, date and time, accounts"))?;
        shell_open(uri)?;
        return Ok(format!("opened the {s} settings"));
    }
    let p = path.ok_or_else(|| anyhow!("say which folder, file or settings page"))?;
    if !p.exists() {
        return Err(anyhow!("it does not exist"));
    }
    if p.is_file() && is_runnable(&p) {
        return Err(anyhow!("I do not open programs or scripts from here"));
    }
    shell_open(&p.to_string_lossy())?;
    Ok(format!("opened {}", p.display()))
}

#[cfg(test)]
mod direct_tests {
    use super::*;
    #[test]
    fn only_named_settings_pages_and_never_programs() {
        assert_eq!(settings_page_uri("Wi-Fi"), Some("ms-settings:network-wifi"));
        assert_eq!(settings_page_uri("ms-settings:privacy-location; calc"), None);
        assert!(is_runnable(std::path::Path::new(r"D:\x\setup.EXE")) && is_runnable(std::path::Path::new("a.ps1")) && !is_runnable(std::path::Path::new("report.pdf")));
        assert!(open_item(Some(std::path::PathBuf::from(r"D:\definitely\missing")), None).is_err());
        assert!(open_item(None, Some("hack")).is_err());
    }
}

#[cfg(test)]
mod store_tests {
    use super::*;
    fn apps() -> Vec<(String, String)> {
        parse_start_apps("Disney+\tDisney.37853FC22B2CE_6rarf9sa4v8jt!App\nSpotify\tSpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify\nWhatsApp\t5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App\nCalculator\tMicrosoft.WindowsCalculator_8wekyb3d8bbwe!App\n")
    }
    #[test]
    fn exact_and_case() {
        let a = apps();
        let (m, f) = match_app("Spotify", &a).unwrap();
        assert!(m.1.contains("Spotify") && !f);
        let (m, f) = match_app("whatsapp", &a).unwrap();
        assert!(m.0 == "WhatsApp" && !f);
    }
    #[test]
    fn fuzzy_disney_hotstar() {
        let a = apps();
        for q in ["Disney Hotstar", "disney plus", "hotstar", "JioHotstar", "Disney+"] {
            let (m, _) = match_app(q, &a).unwrap_or_else(|| panic!("{q}"));
            assert_eq!(m.0, "Disney+", "{q}");
        }
        assert!(match_app("Disney Hotstar", &a).unwrap().1, "fuzzy is announced");
    }
    #[test]
    fn miss_and_no_alias_for_missing_apps() {
        let a = apps();
        assert!(match_app("Photoshop", &a).is_none());
        assert!(match_app("", &a).is_none());
        // netflix and prime video are aliases, but neither is installed here
        assert!(match_app("netflix", &a).is_none());
        assert!(match_app("prime video", &a).is_none());
    }
}

/// Full path of a browser exe from the App Paths registry (for Brian's own CDP browser).
pub fn app_path_of(exe: &str) -> Option<String> {
    app_paths(&exe.to_lowercase())
}

#[cfg(test)]
mod start_search_tests {
    use super::*;
    #[test]
    fn only_an_app_entry_may_be_opened() {
        assert_eq!(start_hit_kind("Disney+ App"), StartHit::App);
        assert_eq!(start_hit_kind("Disney+, Apps"), StartHit::App);
        assert_eq!(start_hit_kind("Search the web for disney hotstar"), StartHit::Web);
        assert_eq!(start_hit_kind("disney hotstar - See web results"), StartHit::Web);
        assert_eq!(start_hit_kind("Disney hotstar.docx Document"), StartHit::Other);
    }
    #[test]
    fn the_search_runs_only_after_the_direct_routes_miss() {
        assert!(start_search_allowed(false, false));
        assert!(!start_search_allowed(true, false));
        assert!(!start_search_allowed(false, true));
    }
}

/// True when the name resolves to something `launch_app` can start (looked up only, nothing is opened). Packaged
/// (Store) apps are covered by the installed-app list the caller checks as well.
pub fn app_known(name: &str) -> bool {
    let l = name.trim().to_lowercase();
    if l.is_empty() {
        return false;
    }
    let l = l.trim_end_matches(".exe").to_string();
    if find_on_path(&l).is_some() || app_paths(&l).is_some() || start_menu_match(&l).is_some() || alias(&l).is_some() {
        return true;
    }
    // the same matching launch_app uses for Store apps: the Start-apps list and the name table ("hotstar" = "Disney+")
    !installed_matches(name).1.is_empty() || match_app(name.trim(), &start_apps(false)).is_some()
}

/// A well-known Windows place named by the user ("downloads", "my documents folder", "the recycle bin", "this pc").
pub fn place_target(name: &str) -> Option<&'static str> {
    let mut l = name.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
    for pre in ["the ", "my ", "your "] {
        l = l.strip_prefix(pre).unwrap_or(&l).to_string();
    }
    let l = l.strip_suffix(" folder").unwrap_or(&l).trim().to_string();
    Some(match l.as_str() {
        "downloads" | "download" => "downloads",
        "documents" | "document" => "documents",
        "desktop" => "desktop",
        "pictures" | "picture" => "pictures",
        "music" => "music",
        "videos" | "video" => "videos",
        "recycle bin" | "recycling bin" | "bin" | "trash" => "recycle bin",
        "this pc" | "this computer" | "computer" | "my computer" | "pc" => "this pc",
        _ => return None,
    })
}

/// Open one of those places in File Explorer (looked up through the Windows known-folder API).
pub fn open_place(key: &str) -> Result<String> {
    match key {
        "recycle bin" => shell_open("shell:RecycleBinFolder")?,
        "this pc" => shell_open("shell:MyComputerFolder")?,
        k => {
            let p = crate::files::known_folder(k).ok_or_else(|| anyhow!("I can't find your {k} folder"))?;
            open_item(Some(p), None)?;
        }
    }
    Ok(format!("opened {key}"))
}

/// The AppUserModelID of a window (Store apps, and web apps installed through Edge or Chrome, have one).
pub fn window_aumid(h: HWND) -> Option<String> {
    use windows::core::GUID;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    // System.AppUserModel.ID
    let key = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = store.GetValue(&key).ok()?;
        let s = format!("{v}").trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

/// Pure: the title of the window whose AppUserModelID is the app's id. `wins` = (title, aumid, is_brian).
pub fn pick_by_aumid(app_id: &str, wins: &[(String, Option<String>, bool)]) -> Option<String> {
    let id = app_id.trim().to_lowercase();
    if id.is_empty() {
        return None;
    }
    wins.iter().find(|(t, a, b)| !*b && !t.trim().is_empty() && a.as_deref().map_or(false, |a| a.trim().to_lowercase() == id)).map(|(t, _, _)| t.clone())
}

/// An app that is already open, found by its AppUserModelID against the id Get-StartApps gives for the name:
/// covers a Store app whose window belongs to msedge.exe or another host and has a different title.
pub fn open_window_by_aumid(name: &str) -> Option<String> {
    let apps = start_apps(false);
    let ((_, id), _) = match_app(name.trim(), &apps)?;
    let wins: Vec<(String, Option<String>, bool)> = windows_list()
        .into_iter()
        .map(|(h, t)| {
            let brian = exe_of(h).eq_ignore_ascii_case("brian.exe");
            let a = if brian { None } else { window_aumid(h) };
            (t, a, brian)
        })
        .collect();
    pick_by_aumid(id, &wins)
}

#[cfg(test)]
mod aumid_tests {
    use super::*;
    #[test]
    fn a_web_app_window_is_found_by_its_app_id_not_its_exe_or_title() {
        let wins = vec![
            ("Inbox - Mail".to_string(), Some("microsoft.windowscommunicationsapps_8wekyb3d8bbwe!microsoft.windowslive.mail".to_string()), false),
            ("JioHotstar".to_string(), Some("Microsoft.Edge.Hotstar_ABC!App".to_string()), false),
            ("Brian".to_string(), Some("Microsoft.Edge.Hotstar_ABC!App".to_string()), true),
        ];
        assert_eq!(pick_by_aumid("microsoft.edge.hotstar_abc!app", &wins).as_deref(), Some("JioHotstar"));
        assert_eq!(pick_by_aumid("something.else", &wins), None);
        assert_eq!(pick_by_aumid("", &wins), None);
        // Brian's own window never counts
        assert_eq!(pick_by_aumid("Microsoft.Edge.Hotstar_ABC!App", &wins[2..]), None);
    }
}

/// Bring a window forward without any synthetic key: nothing may be sent to the window that has the focus now
/// (the user's film or document). False when the window did not take the focus.
pub fn activate_quiet(h: HWND) -> bool {
    crate::screenlock::allows_window(h.0 as isize) && activate_unchecked(h)
}

/// Only for handing the focus back to the window the user was in.
pub fn activate_unchecked(h: HWND) -> bool {
    if crate::screenlock::dry_run() {
        crate::runlog::line("dry run: a focus change was not sent");
        return false;
    }
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if fg() == h {
            return true;
        }
        // one empty mouse event (no movement, no button) lets this process change the front window; retry for ~300 ms
        let t0 = Instant::now();
        loop {
            crate::input::empty_mouse_event();
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            sleep(Duration::from_millis(30));
            if fg() == h {
                return true;
            }
            // second way: share the input queue of the window that has the focus for the moment of the call (no key is sent)
            let cur = GetCurrentThreadId();
            let fg_tid = GetWindowThreadProcessId(fg(), None);
            let attached = fg_tid != 0 && fg_tid != cur && AttachThreadInput(cur, fg_tid, true).as_bool();
            let _ = SetForegroundWindow(h);
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow(h);
            if attached {
                let _ = AttachThreadInput(cur, fg_tid, false);
            }
            sleep(Duration::from_millis(30));
            if fg() == h {
                return true;
            }
            SwitchToThisWindow(h, true);
            sleep(Duration::from_millis(30));
            if fg() == h {
                return true;
            }
            if t0.elapsed() > Duration::from_millis(300) {
                return false;
            }
            sleep(Duration::from_millis(30));
        }
    }
}

/// The top-level window under a screen point (0 if none): what a click there would land in.
pub fn root_at_point(x: i32, y: i32) -> isize {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        if h.is_invalid() {
            return 0;
        }
        let r = GetAncestor(h, GA_ROOT);
        (if r.is_invalid() { h } else { r }).0 as isize
    }
}
