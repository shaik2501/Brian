//! "Save a screenshot": Brian takes the picture itself (no snipping keys), saves a PNG, opens it again to check it,
//! and shows a card with a small preview. The picture stays on this computer; the log holds size and file name only.
use anyhow::{anyhow, Result};
use image::RgbaImage;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// left, top, right, bottom in virtual-desktop pixels (negative on screens left of or above the primary one)
pub type Rect = (i32, i32, i32, i32);

pub const PREVIEW_W: u32 = 260;
pub const PREVIEW_H: u32 = 140;

#[derive(Debug, PartialEq)]
pub struct Preview {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub preview: Arc<Preview>,
}

impl Saved {
    pub fn line(&self) -> String {
        format!("Screenshot saved: {} ({}x{})", self.name, self.w, self.h)
    }
}

/// The card not yet shown, and the last one shown (its buttons open that file).
static CARD: Mutex<Option<Saved>> = Mutex::new(None);
static LAST: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn take_card() -> Option<Saved> {
    CARD.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Tests only (BRIAN_TEST_INSTANCE with BRIAN_TEST_SHOOT_SELF): the main window stays capturable and save_screenshot
/// takes nothing but it, so a test in the running app never pictures the user's windows.
pub fn test_self_only() -> bool {
    std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some() && std::env::var_os("BRIAN_TEST_SHOOT_SELF").is_some()
}

/// The main window's handle, kept for that test mode only.
pub static TEST_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// What a card button starts: Some(arguments) for Explorer ("Show in folder"), None to open the file itself.
fn folder_args(path: &Path, in_folder: bool) -> Option<String> {
    in_folder.then(|| format!("/select,{}", path.display()))
}

/// "Open" or "Show in folder" on the card.
pub fn open_last(in_folder: bool) {
    let Some(p) = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let r = match folder_args(&p, in_folder) {
        Some(a) => std::process::Command::new("explorer.exe").arg(a).spawn().map(|_| ()).map_err(anyhow::Error::from),
        None => crate::apps::shell_open(&p.to_string_lossy()),
    };
    if let Err(e) = r {
        crate::runlog::line(&format!("screenshot card: could not open ({e})"));
    }
}

// ---------------------------------------------------------------- choosing the area (pure)

fn area(r: Rect) -> i64 {
    (r.2 - r.0).max(0) as i64 * (r.3 - r.1).max(0) as i64
}

pub fn intersect(a: Rect, b: Rect) -> Rect {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2).max(a.0.max(b.0)), a.3.min(b.3).max(a.1.max(b.1)))
}

/// A box in 0-1000 coordinates of the captured screen, in pixels of the desktop.
pub fn box_px(b: [i64; 4], screen: (i32, i32, u32, u32)) -> Rect {
    let p = |x: i64, y: i64| crate::input::to_px(x.clamp(0, 1000), y.clamp(0, 1000), screen.0, screen.1, screen.2, screen.3);
    let (ax, ay) = p(b[0].min(b[2]), b[1].min(b[3]));
    let (bx, by) = p(b[0].max(b[2]), b[1].max(b[3]));
    (ax, ay, bx, by)
}

/// The image element the box clearly means: at least half of the union is shared. Else the box as given.
pub fn snap(b: Rect, images: &[Rect]) -> Rect {
    let score = |i: &Rect| {
        let n = area(intersect(b, *i));
        n as f64 / (area(b) + area(*i) - n).max(1) as f64
    };
    images.iter().map(|i| (score(i), *i)).filter(|(s, _)| *s >= 0.5).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(b, |x| x.1)
}

/// The part of `want` that is on a screen (the screen it overlaps most), and whether something was left off.
pub fn on_screen(want: Rect, screens: &[Rect]) -> Option<(Rect, bool)> {
    let best = screens.iter().map(|s| intersect(want, *s)).max_by_key(|r| area(*r))?;
    if best.2 - best.0 < 8 || best.3 - best.1 < 8 {
        return None;
    }
    Some((best, best != want))
}

const PLAIN_WORDS: &[&str] = &["the", "this", "that", "a", "an", "photo", "picture", "image", "pic", "of", "on", "page", "screenshot"];

/// Which listed name the words mean: all the telling words are in it. With no telling words ("this photo") the
/// largest picture is meant. `items` are (name, rect, is an image).
pub fn pick_named(words: &str, items: &[(String, Rect, bool)]) -> Option<usize> {
    let want: Vec<String> = words.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !PLAIN_WORDS.contains(w)).map(String::from).collect();
    let largest = |test: &dyn Fn(&(String, Rect, bool)) -> bool| items.iter().enumerate().filter(|(_, i)| test(i)).max_by_key(|(_, i)| area(i.1)).map(|(n, _)| n);
    if want.is_empty() {
        return largest(&|i| i.2);
    }
    let has = |i: &(String, Rect, bool)| {
        let n = i.0.to_lowercase();
        want.iter().all(|w| n.contains(w.as_str()))
    };
    largest(&|i| i.2 && has(i)).or_else(|| largest(&has))
}

// ---------------------------------------------------------------- files

/// "Brian 2026-12-23 14-05-12.png", then "... (2).png" and on: an existing file is never written over.
pub fn file_name(stamp: &str, n: u32) -> String {
    if n < 2 { format!("Brian {stamp}.png") } else { format!("Brian {stamp} ({n}).png") }
}

/// Every pixel (all but) the same colour: nothing was captured.
pub fn blank_colour(rgba: &[u8]) -> Option<[u8; 3]> {
    let first = rgba.get(..3)?;
    rgba.chunks_exact(4).all(|p| (0..3).all(|i| p[i].abs_diff(first[i]) <= 3)).then(|| [first[0], first[1], first[2]])
}

fn blank_reason(c: [u8; 3]) -> &'static str {
    if c.iter().all(|v| *v <= 6) {
        "the picture came out black: the app blocks screenshots of this content"
    } else {
        "the picture is one single colour, so there is nothing in it (the app may still be loading, or it blocks screenshots)"
    }
}

/// Write the PNG under a new name, open it again and check it is a real picture.
pub fn save_checked(dir: &Path, stamp: &str, img: &RgbaImage) -> Result<Saved> {
    if let Some(c) = blank_colour(img.as_raw()) {
        return Err(anyhow!(blank_reason(c)));
    }
    std::fs::create_dir_all(dir).map_err(|e| anyhow!("the folder could not be made: {e}"))?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(img.clone()).to_rgb8().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    let mut n = 1;
    let (path, name) = loop {
        let name = file_name(stamp, n);
        let path = dir.join(&name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                std::io::Write::write_all(&mut f, &png).map_err(|e| anyhow!("the file could not be written: {e}"))?;
                break (path, name);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(anyhow!("the file could not be made: {e}")),
        }
    };
    let back = image::load_from_memory(&std::fs::read(&path)?).map_err(|e| anyhow!("the saved file does not open as a picture: {e}"))?;
    if (back.width(), back.height()) != img.dimensions() {
        return Err(anyhow!("the saved file has the wrong size"));
    }
    let small = back.thumbnail(PREVIEW_W, PREVIEW_H).to_rgba8();
    let preview = Arc::new(Preview { w: small.width(), h: small.height(), rgba: small.into_raw() });
    Ok(Saved { path, name, w: img.width(), h: img.height(), preview })
}

/// Record the result: the card for the text box and the line for the activity log.
pub fn announce(s: &Saved) {
    crate::runlog::line(&s.line());
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.path.clone());
    *CARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
}

/// The Windows Screenshots folder (it may live in OneDrive), else Pictures. BRIAN_SCREENSHOT_DIR for test runs.
pub fn default_dir() -> Result<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Screenshots, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    if let Some(d) = std::env::var_os("BRIAN_SCREENSHOT_DIR") {
        return Ok(PathBuf::from(d));
    }
    for id in [FOLDERID_Screenshots, FOLDERID_Pictures] {
        unsafe {
            if let Ok(p) = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) {
                let s = p.to_string();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                if let Ok(s) = s {
                    return Ok(PathBuf::from(s));
                }
            }
        }
    }
    Err(anyhow!("Windows did not give a Screenshots or Pictures folder"))
}

pub fn now_stamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Put the picture on the clipboard (only when the user asked to copy it).
pub fn copy_to_clipboard(img: &RgbaImage) -> Result<()> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let dib = dib_bytes(img);
    unsafe {
        let mem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, dib.len())?;
        let p = GlobalLock(mem) as *mut u8;
        if p.is_null() {
            return Err(anyhow!("no memory for the clipboard"));
        }
        std::ptr::copy_nonoverlapping(dib.as_ptr(), p, dib.len());
        let _ = GlobalUnlock(mem);
        OpenClipboard(None).map_err(|e| anyhow!("the clipboard is busy: {e}"))?;
        let r = EmptyClipboard().and_then(|_| SetClipboardData(8 /* CF_DIB */, Some(HANDLE(mem.0))).map(|_| ()));
        let _ = CloseClipboard();
        r.map_err(|e| anyhow!("the clipboard did not take the picture: {e}"))
    }
}

/// A device-independent bitmap: 40-byte header, then BGRA rows from the bottom up.
fn dib_bytes(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let mut v = Vec::with_capacity(40 + (w * h * 4) as usize);
    for x in [40u32, w, h] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            v.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    v
}

// ---------------------------------------------------------------- no model needed

/// "Take a screenshot" or "screenshot this screen" with nothing else: the screen under the cursor, at once.
pub fn plain_request(cmd: &str) -> bool {
    let l = cmd.trim().trim_end_matches(['.', '!', '?']).to_lowercase().replace(',', " ").replace("screen shot", "screenshot");
    let mut s = l.split_whitespace().collect::<Vec<_>>().join(" ");
    for pre in ["hey brian ", "okay brian ", "ok brian ", "brian ", "please ", "can you ", "could you ", "just "] {
        s = s.strip_prefix(pre).unwrap_or(&s).to_string();
    }
    for suf in [" please", " for me", " now"] {
        s = s.strip_suffix(suf).unwrap_or(&s).to_string();
    }
    let rest = ["take a ", "take ", "capture a ", "capture ", "grab a ", "save a ", "get a "].iter().find_map(|v| s.strip_prefix(v)).unwrap_or(&s);
    let of = |x: &str| ["", " of this screen", " of the screen", " of my screen"].iter().any(|t| rest == format!("{x}{t}"));
    of("screenshot") || matches!(s.as_str(), "screenshot this screen" | "screenshot the screen" | "screenshot my screen" | "capture this screen" | "capture the screen" | "capture my screen")
}

/// The snipping keys and tool are never used: Brian has its own tool.
pub fn is_snipping(keys_or_app: &str) -> bool {
    let k = keys_or_app.to_lowercase().replace(' ', "");
    let parts: Vec<&str> = k.split('+').collect();
    let win = parts.iter().any(|p| matches!(*p, "win" | "windows" | "meta" | "super"));
    let shot = parts.iter().any(|p| matches!(*p, "printscreen" | "prtsc" | "prtscn" | "prntscrn" | "snapshot"));
    shot || (win && parts.contains(&"shift") && parts.contains(&"s")) || k.starts_with("snippingtool") || k == "snip&sketch"
}

pub const SNIPPING_REFUSAL: &str = "not done: never use the Windows snipping keys or the Snipping Tool. Call save_screenshot: it saves the picture and checks it";

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 7) as u8, (y * 5) as u8, 90, 255]))
    }

    fn test_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brian-shot-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn show_in_folder_selects_the_file_and_open_opens_it() {
        let p = Path::new("C:\\shots\\Brian 1.png");
        assert_eq!(folder_args(p, true).as_deref(), Some("/select,C:\\shots\\Brian 1.png"));
        assert_eq!(folder_args(p, false), None);
    }

    #[test]
    fn boxes_scale_on_any_screen() {
        // a screen left of and above the primary one, and one with more pixels for the same 0-1000 box
        assert_eq!(box_px([0, 0, 1000, 1000], (-2560, -2, 2560, 1440)).0, -2560);
        let small = box_px([250, 250, 750, 750], (-1920, -100, 1920, 1080));
        assert!((small.0 - -1440).abs() <= 1 && (small.2 - -480).abs() <= 1 && (small.1 - 170).abs() <= 1, "{small:?}");
        let big = box_px([750, 750, 250, 250], (0, 0, 3840, 2160));
        assert!((big.2 - big.0 - 1920).abs() <= 2 && (big.3 - big.1 - 1080).abs() <= 2, "{big:?}");
    }

    #[test]
    fn a_box_snaps_to_the_image_it_overlaps() {
        let images = [(100, 100, 500, 400), (600, 100, 700, 200)];
        assert_eq!(snap((110, 90, 520, 390), &images), (100, 100, 500, 400));
        assert_eq!(snap((0, 0, 1000, 1000), &images), (0, 0, 1000, 1000));
    }

    #[test]
    fn only_what_is_on_a_screen_is_taken() {
        let screens = [(-2560, 0, 0, 1440), (0, 0, 1920, 1080)];
        assert_eq!(on_screen((-500, 100, -100, 300), &screens), Some(((-500, 100, -100, 300), false)));
        assert_eq!(on_screen((100, 900, 500, 1400), &screens), Some(((100, 900, 500, 1080), true)));
        assert_eq!(on_screen((100, 2000, 500, 2400), &screens), None);
    }

    #[test]
    fn the_named_picture_is_chosen() {
        let items = vec![("Logo".to_string(), (0, 0, 40, 40), true), ("A ship at sea".to_string(), (0, 0, 800, 600), true), ("Harbour cat".to_string(), (0, 0, 300, 300), true), ("Ship news".to_string(), (0, 0, 900, 900), false)];
        assert_eq!(pick_named("the ship picture", &items), Some(1));
        assert_eq!(pick_named("this photo", &items), Some(1));
        assert_eq!(pick_named("cat", &items), Some(2));
        assert_eq!(pick_named("news", &items), Some(3));
        assert_eq!(pick_named("giraffe", &items), None);
    }

    #[test]
    fn a_file_is_saved_checked_and_never_overwritten() {
        let d = test_dir("save");
        let img = picture(120, 80);
        let a = save_checked(&d, "2026-12-23 14-05-12", &img).unwrap();
        let b = save_checked(&d, "2026-12-23 14-05-12", &img).unwrap();
        assert_eq!(a.name, "Brian 2026-12-23 14-05-12.png");
        assert_eq!(b.name, "Brian 2026-12-23 14-05-12 (2).png");
        assert!(a.path.is_file() && b.path.is_file());
        assert!(a.preview.w <= PREVIEW_W && a.preview.h <= PREVIEW_H);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn blank_pictures_are_refused_and_nothing_is_written() {
        let d = test_dir("blank");
        let black = RgbaImage::from_pixel(50, 50, image::Rgba([0, 0, 0, 255]));
        let white = RgbaImage::from_pixel(50, 50, image::Rgba([255, 255, 255, 255]));
        assert!(save_checked(&d, "x", &black).unwrap_err().to_string().contains("blocks screenshots"));
        assert!(save_checked(&d, "x", &white).unwrap_err().to_string().contains("single colour"));
        assert!(!d.exists());
        assert_eq!(blank_colour(picture(10, 10).as_raw()), None);
    }

    #[test]
    fn phrases_that_need_no_model() {
        for s in ["Take a screenshot.", "screenshot this screen", "please take a screenshot of my screen", "Brian, capture the screen now", "take a screen shot", "screenshot"] {
            assert!(plain_request(s), "{s}");
        }
        for s in ["take a screenshot of the photo", "screenshot the ship picture", "take a screenshot and copy it", "take a screenshot on the second screen", "open the screenshot", "delete the screenshot", "take a screenshot then email it"] {
            assert!(!plain_request(s), "{s}");
        }
    }

    #[test]
    fn snipping_is_recognised_and_the_bitmap_is_right_way_up() {
        for k in ["win+shift+s", "Windows + Shift + S", "printscreen", "win+PrtSc", "Snipping Tool"] {
            assert!(is_snipping(k), "{k}");
        }
        for k in ["ctrl+shift+s", "win+s", "ctrl+c", "paint"] {
            assert!(!is_snipping(k), "{k}");
        }
        let img = picture(3, 2);
        let d = dib_bytes(&img);
        assert_eq!(d.len(), 40 + 3 * 2 * 4);
        let p = img.get_pixel(0, 1).0;
        assert_eq!(&d[40..43], &[p[2], p[1], p[0]]);
    }
}
