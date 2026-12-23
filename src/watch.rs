//! The hybrid's watcher: Desktop Duplication of one screen. It keeps, in memory only, the latest frame, what changed
//! and when. It works on whichever graphics card drives the screen; when it cannot run, callers capture as before.
//! It runs only with the setting on: during a job, while listening without the key, and for 60 s after a job.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// left, top, right, bottom in virtual-desktop pixels
pub type Rect = (i32, i32, i32, i32);

pub const AFTER_JOB: Duration = Duration::from_secs(60);
const KEEP: usize = 512;
/// A place that changed this often in the last two seconds is running video or a spinner.
const NOISY_HITS: usize = 6;
const NOISY_SPAN: Duration = Duration::from_millis(800);
const NOISY_WINDOW: Duration = Duration::from_secs(2);

pub fn should_run(enabled: bool, job: bool, listening: bool, since_job: Option<Duration>) -> bool {
    enabled && (job || listening || since_job.is_some_and(|d| d < AFTER_JOB))
}

pub fn overlaps(a: Rect, b: Rect) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

fn same_place(a: Rect, b: Rect) -> bool {
    let area = |r: Rect| (r.2 - r.0).max(0) as i64 * (r.3 - r.1).max(0) as i64;
    let i = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    let inter = area(i);
    inter > 0 && inter * 5 >= (area(a) + area(b) - inter) * 4
}

#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub seq: u64,
    pub at: Instant,
    pub rect: Rect,
    /// part of running video or a spinner: it never counts against "the screen is still"
    pub noisy: bool,
}

#[derive(Default)]
pub struct Log {
    seq: u64,
    /// changes up to this number are no longer remembered
    lost: u64,
    changes: VecDeque<Change>,
}

impl Log {
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// A new duplication: the numbering goes on, and everything before counts as forgotten.
    pub fn restart(&mut self) {
        self.seq += 1;
        self.lost = self.seq;
        self.changes.clear();
    }

    pub fn push(&mut self, rect: Rect, at: Instant) {
        // a thin line a few pixels wide is the text caret
        if rect.2 - rect.0 <= 3 || rect.3 - rect.1 <= 0 {
            return;
        }
        let (mut hits, mut first) = (1usize, at);
        for c in self.changes.iter().rev().take_while(|c| at.saturating_duration_since(c.at) < NOISY_WINDOW) {
            if same_place(c.rect, rect) {
                hits += 1;
                first = c.at;
            }
        }
        self.seq += 1;
        let noisy = hits >= NOISY_HITS && at.saturating_duration_since(first) >= NOISY_SPAN;
        self.changes.push_back(Change { seq: self.seq, at, rect, noisy });
        while self.changes.len() > KEEP {
            if let Some(c) = self.changes.pop_front() {
                self.lost = c.seq;
            }
        }
    }

    /// The changes after `mark`. None: some were forgotten, so anything may have changed.
    pub fn since(&self, mark: u64) -> Option<Vec<Change>> {
        (mark >= self.lost).then(|| self.changes.iter().filter(|c| c.seq > mark).copied().collect())
    }

    /// Nothing but video and spinners has changed for `quiet`.
    pub fn still(&self, now: Instant, quiet: Duration) -> bool {
        self.changes.iter().rev().find(|c| !c.noisy).map_or(true, |c| now.saturating_duration_since(c.at) >= quiet)
    }

    /// Share (0..1, overlaps counted twice) of `area` pixels that changed after `mark`, video and spinners left out.
    pub fn changed_share(&self, mark: u64, area: u64) -> f32 {
        let Some(v) = self.since(mark) else { return 1.0 };
        let px: u64 = v.iter().filter(|c| !c.noisy).map(|c| (c.rect.2 - c.rect.0).max(0) as u64 * (c.rect.3 - c.rect.1).max(0) as u64).sum();
        (px as f32 / area.max(1) as f32).min(1.0)
    }
}

/// The screen among all graphics cards' screens that is the wanted one. `screens` are (card, its rectangle).
pub fn pick_output(screens: &[(u32, u32, Rect)], want: Rect) -> Option<(u32, u32)> {
    screens.iter().find(|s| s.2 == want).map(|s| (s.0, s.1))
}

struct Picture {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

struct Running {
    rect: Rect,
    grab: Sender<Sender<Option<Picture>>>,
    quit: std::sync::Arc<AtomicBool>,
}

static LOG: std::sync::LazyLock<Mutex<Log>> = std::sync::LazyLock::new(|| Mutex::new(Log::default()));
static RUN: Mutex<Option<Running>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);
static JOB: AtomicBool = AtomicBool::new(false);
static LISTENING: AtomicBool = AtomicBool::new(false);
static JOB_END: Mutex<Option<Instant>> = Mutex::new(None);
/// how many duplications failed in a row, and when the last one did
static FAILED: Mutex<Option<Instant>> = Mutex::new(None);
static MARK: AtomicIsize = AtomicIsize::new(-1);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
    if !on {
        stop();
    }
}

pub fn set_listening(on: bool) {
    LISTENING.store(on, Ordering::SeqCst);
}

pub fn job_running() -> bool {
    JOB.load(Ordering::SeqCst)
}

pub fn set_job(on: bool) {
    JOB.store(on, Ordering::SeqCst);
    if !on {
        *lock(&JOB_END) = Some(Instant::now());
        MARK.store(-1, Ordering::SeqCst);
    }
}

pub fn wanted() -> bool {
    should_run(enabled(), job_running(), LISTENING.load(Ordering::SeqCst), lock(&JOB_END).map(|t| t.elapsed()))
}

/// The screen being watched, when the watcher runs.
pub fn watching() -> Option<Rect> {
    lock(&RUN).as_ref().filter(|r| !r.quit.load(Ordering::SeqCst)).map(|r| r.rect)
}

pub fn stop() {
    if let Some(r) = lock(&RUN).take() {
        r.quit.store(true, Ordering::SeqCst);
    }
}

/// Watch the screen at `rect` if the hybrid wants to run. A failed start is tried again after 10 s.
pub fn ensure(rect: Rect) {
    if !wanted() || watching() == Some(rect) || lock(&FAILED).is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
        return;
    }
    stop();
    let (tx, rx) = std::sync::mpsc::channel();
    let quit = std::sync::Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    lock(&LOG).restart();
    *lock(&RUN) = Some(Running { rect, grab: tx, quit });
    let _ = std::thread::Builder::new().name("brian-watch".into()).spawn(move || {
        if let Err(e) = dup::run(rect, &rx, &q) {
            crate::runlog::line(&format!("watcher stopped, capturing as before: {e}"));
            *lock(&FAILED) = Some(Instant::now());
        }
        q.store(true, Ordering::SeqCst);
    });
}

/// Where the change log stands now.
pub fn seq() -> Option<u64> {
    watching()?;
    Some(lock(&LOG).seq())
}

/// Remember this moment: the settle after an action counts changes from here.
pub fn mark() {
    MARK.store(seq().map_or(-1, |s| s as isize), Ordering::SeqCst);
}

pub fn marked() -> Option<u64> {
    watching()?;
    u64::try_from(MARK.load(Ordering::SeqCst)).ok()
}

pub fn with_log<T>(f: impl FnOnce(&Log) -> T) -> Option<T> {
    watching()?;
    Some(f(&lock(&LOG)))
}

/// The latest frame of the watched screen as (width, height, RGBA). None: capture as before.
pub fn latest(rect: Rect) -> Option<(u32, u32, Vec<u8>)> {
    let tx = {
        let g = lock(&RUN);
        let r = g.as_ref().filter(|r| r.rect == rect && !r.quit.load(Ordering::SeqCst))?;
        r.grab.clone()
    };
    let (rtx, rrx) = std::sync::mpsc::channel();
    tx.send(rtx).ok()?;
    rrx.recv_timeout(Duration::from_millis(250)).ok().flatten().map(|p| (p.w, p.h, p.rgba))
}

mod dup {
    use super::*;
    use anyhow::{anyhow, Result};
    use windows::core::Interface;
    use windows::Win32::Foundation::{HMODULE, RECT};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::*;

    fn find(want: Rect) -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut all = Vec::new();
            let mut a = 0;
            while let Ok(ad) = f.EnumAdapters1(a) {
                let mut o = 0;
                while let Ok(out) = ad.EnumOutputs(o) {
                    if let Ok(d) = out.GetDesc() {
                        let r = d.DesktopCoordinates;
                        if d.Rotation == DXGI_MODE_ROTATION_IDENTITY || d.Rotation == DXGI_MODE_ROTATION_UNSPECIFIED {
                            all.push((a, o, (r.left, r.top, r.right, r.bottom)));
                        }
                    }
                    o += 1;
                }
                a += 1;
            }
            let (a, o) = pick_output(&all, want).ok_or_else(|| anyhow!("no graphics card shows that screen upright"))?;
            let ad = f.EnumAdapters1(a)?;
            let out: IDXGIOutput1 = ad.EnumOutputs(o)?.cast()?;
            Ok((ad, out))
        }
    }

    pub(super) fn run(rect: Rect, grabs: &Receiver<Sender<Option<Picture>>>, quit: &AtomicBool) -> Result<()> {
        let (adapter, output) = find(rect)?;
        let (w, h) = ((rect.2 - rect.0) as u32, (rect.3 - rect.1) as u32);
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(&adapter.cast::<IDXGIAdapter>()?, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.ok_or_else(|| anyhow!("no device"))?, ctx.ok_or_else(|| anyhow!("no context"))?);
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut kept = None;
            dev.CreateTexture2D(&desc, None, Some(&mut kept))?;
            let kept: ID3D11Texture2D = kept.ok_or_else(|| anyhow!("no texture"))?;
            let mut dup = output.DuplicateOutput(&dev)?;
            // the first frame is the whole desktop
            let mut whole = true;
            let mut have = false;
            let mut meta: Vec<u8> = Vec::new();
            while !quit.load(Ordering::SeqCst) && wanted() {
                let busy = job_running();
                let asked: Vec<Sender<Option<Picture>>> = grabs.try_iter().collect();
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res: Option<IDXGIResource> = None;
                // a waiting request takes what is there at once; else wait for the next change
                let timeout = if !asked.is_empty() { 0 } else if busy { 30 } else { 200 };
                match dup.AcquireNextFrame(timeout, &mut info, &mut res) {
                    Ok(()) => {
                        if info.LastPresentTime != 0 || whole {
                            if let Some(res) = res.as_ref() {
                                let tex: ID3D11Texture2D = res.cast()?;
                                let now = Instant::now();
                                let rects = if whole { None } else { changed_rects(&dup, info.TotalMetadataBufferSize, &mut meta) };
                                match rects {
                                    None => {
                                        ctx.CopyResource(&kept, &tex);
                                        if !whole {
                                            lock(&LOG).push(rect, now);
                                        }
                                    }
                                    Some(rs) => {
                                        let mut log = lock(&LOG);
                                        for r in rs {
                                            let b = D3D11_BOX { left: r.left.clamp(0, w as i32) as u32, top: r.top.clamp(0, h as i32) as u32, front: 0, right: r.right.clamp(0, w as i32) as u32, bottom: r.bottom.clamp(0, h as i32) as u32, back: 1 };
                                            if b.right > b.left && b.bottom > b.top {
                                                ctx.CopySubresourceRegion(&kept, 0, b.left, b.top, 0, &tex, 0, Some(&b));
                                                log.push((rect.0 + r.left, rect.1 + r.top, rect.0 + r.right, rect.1 + r.bottom), now);
                                            }
                                        }
                                    }
                                }
                                whole = false;
                                have = true;
                            }
                        }
                        let _ = dup.ReleaseFrame();
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                    Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                        // a full-screen program, the lock screen or a mode change: start the duplication again
                        std::thread::sleep(Duration::from_millis(200));
                        dup = output.DuplicateOutput(&dev)?;
                        whole = true;
                        have = false;
                        lock(&LOG).restart();
                    }
                    Err(e) => return Err(e.into()),
                }
                if asked.is_empty() {
                    std::thread::sleep(Duration::from_millis(if busy { 15 } else { 100 }));
                } else {
                    for a in asked {
                        let _ = a.send(if have { read(&ctx, &kept, w, h) } else { None });
                    }
                }
            }
        }
        Ok(())
    }

    /// The parts of the desktop that changed (dirty and moved-to rectangles). None: not known, take it all.
    unsafe fn changed_rects(dup: &IDXGIOutputDuplication, size: u32, meta: &mut Vec<u8>) -> Option<Vec<RECT>> {
        if size == 0 {
            return None;
        }
        // room for the rectangles, aligned as i32
        meta.resize(size as usize + 8, 0);
        let mut words = vec![0i32; size as usize / 4 + 4];
        let cap = (words.len() * 4) as u32;
        let mut used = 0u32;
        dup.GetFrameMoveRects(cap, words.as_mut_ptr() as *mut DXGI_OUTDUPL_MOVE_RECT, &mut used).ok()?;
        let n = used as usize / std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>();
        let mut out: Vec<RECT> = std::slice::from_raw_parts(words.as_ptr() as *const DXGI_OUTDUPL_MOVE_RECT, n).iter().map(|m| m.DestinationRect).collect();
        dup.GetFrameDirtyRects(cap, words.as_mut_ptr() as *mut RECT, &mut used).ok()?;
        let n = used as usize / std::mem::size_of::<RECT>();
        out.extend_from_slice(std::slice::from_raw_parts(words.as_ptr() as *const RECT, n));
        Some(out)
    }

    unsafe fn read(ctx: &ID3D11DeviceContext, tex: &ID3D11Texture2D, w: u32, h: u32) -> Option<Picture> {
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(tex, 0, D3D11_MAP_READ, 0, Some(&mut m)).ok()?;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            let src = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w as usize * 4);
            for (d, s) in rgba[y * w as usize * 4..(y + 1) * w as usize * 4].chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                d.copy_from_slice(&[s[2], s[1], s[0], 255]);
            }
        }
        ctx.Unmap(tex, 0);
        Some(Picture { w, h, rgba })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn off_means_off_and_it_stops_a_minute_after_a_job() {
        assert!(!should_run(false, true, true, Some(MS)));
        assert!(should_run(true, true, false, None));
        assert!(should_run(true, false, true, None));
        assert!(should_run(true, false, false, Some(Duration::from_secs(59))));
        assert!(!should_run(true, false, false, Some(Duration::from_secs(61))));
        assert!(!should_run(true, false, false, None));
        assert!(!enabled() && watching().is_none() && latest((0, 0, 8, 8)).is_none() && seq().is_none());
    }

    #[test]
    fn video_and_spinners_do_not_keep_the_screen_busy() {
        for place in [(100, 100, 900, 550), (500, 500, 532, 532)] {
            let mut log = Log::default();
            let t = Instant::now();
            for i in 0..60u32 {
                log.push(place, t + MS * (i * 33));
            }
            let now = t + MS * (60 * 33);
            assert!(log.still(now, MS * 200), "{place:?}");
            let mark = log.seq();
            log.push(place, now);
            assert_eq!(log.changed_share(mark, 1920 * 1080), 0.0);
            // something else changing is noticed
            log.push((1000, 0, 1900, 600), now);
            assert!(!log.still(now, MS * 200) && log.changed_share(mark, 1920 * 1080) > 0.2);
        }
    }

    #[test]
    fn a_page_drawing_in_is_not_noise_and_a_caret_is_nothing() {
        let mut log = Log::default();
        let t = Instant::now();
        for i in 0..8i32 {
            log.push((0, i * 100, 1000, i * 100 + 100), t + MS * (i as u32 * 150));
        }
        assert!(!log.still(t + MS * 1100, MS * 200));
        let mark = log.seq();
        log.push((10, 10, 12, 30), t + MS * 1200);
        assert_eq!(log.seq(), mark);
    }

    /// Processor and memory of the watcher on this computer. The screen is captured into memory only: nothing is
    /// saved or looked at. Run alone: `cargo test --release measure_the_watcher -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn measure_the_watcher() {
        fn process() -> (f64, f64) {
            let c = format!("$p=Get-Process -Id {}; \"$($p.TotalProcessorTime.TotalMilliseconds) $($p.PrivateMemorySize64)\"", std::process::id());
            let o = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &c]).output().unwrap();
            let t = String::from_utf8_lossy(&o.stdout).replace(',', ".");
            let mut v = t.split_whitespace().map(|x| x.parse::<f64>().unwrap());
            (v.next().unwrap(), v.next().unwrap() / 1048576.0)
        }
        let m = crate::screen::monitors().unwrap();
        let m = &m[crate::screen::primary_index(&m)];
        let mon = (m.x, m.y, m.x + m.w as i32, m.y + m.h as i32);
        let base = process().1;
        set_enabled(true);
        for (label, job) in [("between jobs", false), ("during a job", true)] {
            set_job(job);
            if !job {
                set_listening(true);
            }
            ensure(mon);
            std::thread::sleep(Duration::from_secs(2));
            let (cpu0, mark, t) = (process().0, seq().unwrap_or(0), Instant::now());
            std::thread::sleep(Duration::from_secs(30));
            let (cpu1, mem) = process();
            let changes = with_log(|l| l.since(mark).map_or(KEEP, |v| v.len())).unwrap_or(0);
            println!("{label}: {:.2}% of one core, +{:.0} MB, {changes} changes in 30 s, watching={}", (cpu1 - cpu0) / t.elapsed().as_millis() as f64 * 100.0, mem - base, watching().is_some());
            set_listening(false);
        }
        for _ in 0..3 {
            let t = Instant::now();
            let got = latest(mon);
            let a = t.elapsed();
            let t2 = Instant::now();
            let gdi = crate::screen::region(mon).map(|i| i.into_raw());
            let b = t2.elapsed();
            if let (Some((w, h, rgba)), Ok(_)) = (got, gdi) {
                let t3 = Instant::now();
                let _ = crate::screen::encode(0, 0, w, h, rgba, 1280, 70);
                println!("{w}x{h}: frame from the watcher {a:?}, today's grab {b:?}, resize and JPEG {:?}", t3.elapsed());
            }
        }
        set_enabled(false);
    }

    #[test]
    fn forgotten_changes_count_as_everything_changed() {
        let mut log = Log::default();
        let t = Instant::now();
        for i in 0..(KEEP as i32 + 10) {
            log.push((i * 10, 0, i * 10 + 8, 8), t);
        }
        assert!(log.since(0).is_none());
        assert_eq!(log.changed_share(0, 100), 1.0);
        let old = log.seq();
        log.restart();
        assert!(log.since(old).is_none(), "nothing from before a restart can look unchanged");
    }

    #[test]
    fn the_screen_is_taken_from_whichever_card_drives_it() {
        let amd_and_nvidia = [(0, 0, (0, 0, 1920, 1080)), (1, 0, (-2560, 0, 0, 1440))];
        assert_eq!(pick_output(&amd_and_nvidia, (-2560, 0, 0, 1440)), Some((1, 0)));
        // the NVIDIA card is off: its screen is gone, the AMD one still works
        let amd_only = [(0, 0, (0, 0, 1920, 1080))];
        assert_eq!(pick_output(&amd_only, (0, 0, 1920, 1080)), Some((0, 0)));
        assert_eq!(pick_output(&amd_only, (-2560, 0, 0, 1440)), None);
    }
}
