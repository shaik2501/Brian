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
    let pts = [(0, 0), (500, 0)];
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
fn only_the_free_visible_part_of_a_large_canvas_is_used() {
    // dark theme, 1920 x 1032, the canvas larger than the view, sliders floating over its left edge
    let dark = image::Rgb([32, 32, 32]);
    let mut w = RgbImage::from_pixel(1920, 1032, dark);
    let fill = |w: &mut RgbImage, x0: u32, x1: u32, y0: u32, y1: u32, c: image::Rgb<u8>| {
        for y in y0..y1 {
            for x in x0..x1 {
                w.put_pixel(x, y, c);
            }
        }
    };
    fill(&mut w, 0, 1905, 175, 966, image::Rgb([255, 255, 255]));
    fill(&mut w, 12, 52, 244, 604, dark);
    fill(&mut w, 12, 52, 612, 966, dark);
    let c = canvas_in(&w, 1.0).unwrap();
    assert!(c.x >= 70 && c.x < 90 && c.y >= 175 && c.y < 190 && c.x + c.w < 1900 && c.x + c.w > 1870 && c.y + c.h < 966 && c.y + c.h > 940, "{c:?}");
    // an opened picture or a full drawing leaves no large white part
    for i in 0..6 {
        draw::paint_line(&mut w, &[(100, 220 + i * 140), (1880, 260 + i * 140)], 30, [20, 20, 200]);
    }
    assert!(canvas_in(&w, 1.0).is_err());
}

#[test]
fn a_dialogs_blue_button_is_seen_and_the_canvas_takes_the_pictures_shape() {
    let before = RgbImage::from_pixel(1000, 800, image::Rgb([32, 32, 32]));
    let mut open = before.clone();
    let mut fill = |x0: u32, x1: u32, y0: u32, y1: u32, c: [u8; 3]| {
        for y in y0..y1 {
            for x in x0..x1 {
                open.put_pixel(x, y, image::Rgb(c));
            }
        }
    };
    // a colour square (too large), the OK button with its letters, a grey Cancel
    fill(200, 460, 100, 360, [40, 60, 250]);
    fill(200, 494, 660, 692, [76, 194, 255]);
    fill(335, 360, 668, 684, [0, 0, 0]);
    fill(506, 800, 660, 692, [60, 60, 60]);
    let p = accent_button(&before, &open, 1.0).unwrap();
    assert!((p.0 - 346).abs() <= 3 && (p.1 - 676).abs() <= 3, "{p:?}");
    assert!(accent_button(&before, &before, 1.0).is_none());
    let view = Rect { x: 76, y: 181, w: 1823, h: 841 };
    assert_eq!(wanted_size((300, 440), view, 1.0), (570, 840));
    let wide = wanted_size((1600, 600), view, 1.0);
    assert!(wide.0 == 1700 && wide.1 == 630, "{wide:?}");
}

#[test]
fn a_clean_canvas_of_a_sensible_size_is_drawn_on_when_the_resize_fails() {
    let white = |w, h| Rect { x: 0, y: 0, w, h };
    assert!(usable_as_it_is(white(639, 839), 1.0));
    assert!(!usable_as_it_is(white(1900, 850), 1.0), "a huge canvas makes Paint lag");
    assert!(!usable_as_it_is(white(250, 250), 1.0));
}

#[test]
fn the_brush_is_the_radio_button_not_the_group_of_the_same_name() {
    let e = |kind, name: &str, id: &str| Seen { kind, name: name.into(), id: id.into() };
    let seen = [e(50026, "Brushes", ""), e(RADIO, "Brushes", "BrushesSplitButton"), e(BUTTON, "Pencil", "PencilTool"), e(SLIDER, "Opacity", ""), e(SLIDER, "Zoom", ""), e(SLIDER, "Size", ""), e(BUTTON, "Edit colors", ""), e(RADIO, "Color 1: Black", ""), e(BUTTON, "Undo (Ctrl+Z)", "")];
    assert_eq!(pick(&seen), Picked { edit: Some(6), color1: Some(7), brush: Some(1), pencil: Some(2), size: Some(5), undo: Some(8) });
    // without ids: by kind and name, still not the group
    let seen = [e(50026, "Brushes", ""), e(RADIO, "Brushes", ""), e(BUTTON, "Pencil", "")];
    assert_eq!((pick(&seen).brush, pick(&seen).pencil), (Some(1), Some(2)));
}

#[test]
fn the_parked_pointers_brush_preview_does_not_spoil_the_canvas() {
    for (cw, ch) in [(640u32, 850u32), (1850, 850)] {
        let mut w = RgbImage::from_pixel(1920, 1032, image::Rgb([32, 32, 32]));
        let (x0, y0) = ((1920 - cw) / 2, 140);
        for y in y0..y0 + ch {
            for x in x0..x0 + cw {
                w.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
        }
        let clean = shown_canvas(&w, 1.0).unwrap();
        let canvas = Rect { x: x0 as i32, y: y0 as i32, w: cw as i32, h: ch as i32 };
        // before the canvas is known, and after
        for known in [None, Some(canvas)] {
            let p = park_point((0, 0, 1920, 1032), known, 1.0);
            let mut shot = w.clone();
            draw::paint_line(&mut shot, &[p], 30, [0, 0, 0]);
            assert_eq!(shown_canvas(&shot, 1.0), Some(clean), "{known:?} {p:?}");
        }
    }
}

#[test]
fn paints_brush_sizes_follow_what_was_measured() {
    for (units, px) in [(4, 5.0), (8, 9.0), (12, 13.0), (20, 21.0), (30, 38.0)] {
        assert_eq!(brush_thickness(units), px);
    }
    assert_eq!(brush_thickness(10), 11.0);
    assert_eq!((brush_thickness(0), brush_thickness(50)), (2.0, 55.0));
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
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MAXIMIZE};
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
    // ended by its own process id, so that no save question opens; only when no other Paint window shares it
    let pid = |h: isize| {
        let mut p = 0u32;
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(HWND(h as *mut _), Some(&mut p)) };
        p
    };
    struct Close(Option<u32>);
    impl Drop for Close {
        fn drop(&mut self) {
            match self.0 {
                Some(p) => {
                    let _ = std::process::Command::new("taskkill").args(["/PID", &p.to_string(), "/F"]).output();
                }
                None => println!("the test's Paint window shares its process: close it without saving"),
            }
        }
    }
    let mine = pid(hwnd);
    let _close = Close((mine != 0 && !before.iter().any(|h| pid(*h) == mine)).then_some(mine));
    let mons = screen::monitors().unwrap();
    let m = &mons[screen::primary_index(&mons)];
    winlist::move_to_monitor(hwnd, (m.x, m.y, m.x + m.w as i32, m.y + m.h as i32), true);
    unsafe {
        let _ = ShowWindow(HWND(hwnd as *mut _), SW_MAXIMIZE);
    }
    apps::activate_quiet(HWND(hwnd as *mut _));
    sleep(Duration::from_millis(2500));
    let picture = crate::draw::tests::portrait(300, 440);
    let report = draw_in(hwnd, &picture, Style::Colour, None, draw::BUDGET_MS, &|| false, &mut || Ok(()), &mut |p| println!("Drawing: {p}%")).expect("a canvas");
    println!("{}\nredone {}", report.words(), report.redone);
    assert_eq!(report.halt, None);
    assert!(report.score.ssim > 0.6, "ssim {}", report.score.ssim);
}
