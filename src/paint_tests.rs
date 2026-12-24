//! The mouse's release, finding the canvas, and one live test (ignored).
use super::*;

#[derive(Default)]
struct Log {
    events: Vec<&'static str>,
}

impl Mouse for Log {
    fn to(&mut self, _x: i32, _y: i32) -> Result<(), String> {
        self.events.push("move");
        Ok(())
    }
    fn button(&mut self, down: bool) -> Result<(), String> {
        self.events.push(if down { "down" } else { "up" });
        Ok(())
    }
}

#[test]
fn the_button_is_released_on_stop_interruption_error_and_panic() {
    let pts = [(0, 0), (100, 0)];
    let cases: [fn(usize) -> Result<bool, Halt>; 4] = [|n| Ok(n < 100), |n| if n < 3 { Ok(true) } else { Err(Halt::Stopped) }, |n| Ok(n < 3), |n| if n < 3 { Ok(true) } else { panic!("boom") }];
    for (i, case) in cases.into_iter().enumerate() {
        let mut m = Log::default();
        let mut n = 0;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drag_path(&mut m, &pts, &mut || {
                n += 1;
                case(n)
            })
        }));
        assert_eq!(m.events.last(), Some(&"up"), "case {i}: {:?}", m.events);
        assert_eq!(m.events.iter().filter(|e| **e == "down").count(), 1);
        match i {
            0 => assert_eq!(r.unwrap(), Ok(true)),
            1 => assert_eq!(r.unwrap(), Err(Halt::Stopped)),
            2 => assert_eq!(r.unwrap(), Ok(false)),
            _ => assert!(r.is_err()),
        }
    }
    let mut m = Log::default();
    assert_eq!(drag_path(&mut m, &pts, &mut || Err(Halt::Stopped)), Err(Halt::Stopped));
    assert!(m.events.is_empty(), "nothing is pressed after a stop");
}

#[test]
fn the_canvas_of_a_window_picture_is_found_and_a_drawing_is_refused() {
    let mut w = RgbImage::from_pixel(1000, 800, image::Rgb([232, 234, 240]));
    for y in 200..700 {
        for x in 150..850 {
            w.put_pixel(x, y, image::Rgb([255, 255, 255]));
        }
    }
    let c = canvas_in(&w, None).unwrap();
    assert!((c.x - 152).abs() <= 2 && (c.y - 202).abs() <= 2 && c.w > 690 && c.w <= 696 && c.h > 490 && c.h <= 496, "{c:?}");
    draw::paint_line(&mut w, &[(200, 250), (800, 650)], 8, [20, 20, 200]);
    assert!(canvas_in(&w, None).is_err());
}

#[test]
fn palette_names_match_both_spellings() {
    assert_eq!(plain_name("Gray-50%"), plain_name("Grey 50%"));
    assert_eq!(nearest_palette([10, 5, 5]).0, "Black");
    assert_eq!(nearest_palette([250, 250, 250]).0, "White");
}

/// Opens a NEW Paint window on the main screen, draws a small picture, checks the pixels and closes only that
/// window without saving. Run only when nobody uses the computer.
#[test]
#[ignore]
fn live_paint() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, ShowWindow, SW_MAXIMIZE, WM_CLOSE};
    if std::env::var("BRIAN_LIVE_PAINT").as_deref() != Ok("1") {
        println!("not run: set BRIAN_LIVE_PAINT=1");
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    userinput::start();
    let paints = || winlist::scene().wins.iter().filter(|w| w.exe.to_lowercase().ends_with("mspaint.exe")).map(|w| w.id).collect::<Vec<_>>();
    let before = paints();
    std::process::Command::new("mspaint.exe").spawn().expect("Paint starts");
    let t = Instant::now();
    let hwnd = loop {
        sleep(Duration::from_millis(300));
        if let Some(h) = paints().into_iter().find(|h| !before.contains(h)) {
            break h;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no new Paint window");
    };
    struct Close(isize);
    impl Drop for Close {
        fn drop(&mut self) {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.0 as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            for _ in 0..20 {
                sleep(Duration::from_millis(250));
                if !winlist::exists(self.0) {
                    return;
                }
                if let Some(b) = button(self.0, &|n| n.starts_with("don") && n.ends_with("save")) {
                    press(&b);
                }
            }
            println!("the test's Paint window is still open: close it without saving");
        }
    }
    let _close = Close(hwnd);
    let mons = screen::monitors().unwrap();
    let m = &mons[screen::primary_index(&mons)];
    winlist::move_to_monitor(hwnd, (m.x, m.y, m.x + m.w as i32, m.y + m.h as i32), true);
    unsafe {
        let _ = ShowWindow(HWND(hwnd as *mut _), SW_MAXIMIZE);
    }
    apps::activate_quiet(HWND(hwnd as *mut _));
    sleep(Duration::from_millis(2500));
    let picture = crate::draw::tests::portrait(300, 440);
    let report = draw_in(hwnd, &picture, Style::Colour, None, &|| false, &mut || Ok(()), &mut |p| println!("Drawing: {p}%")).expect("a canvas");
    println!("{}\nredone {}", report.words(), report.redone);
    assert_eq!(report.halt, None);
    assert!(report.score.ssim > 0.6, "ssim {}", report.score.ssim);
}
