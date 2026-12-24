//! Which apps are playing sound right now (Windows audio sessions). A window whose app is playing is something
//! the user is watching or listening to: Brian never covers it without asking.
use windows::core::Interface;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{eConsole, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION};

/// Loudness above which a session counts as playing (silence and idle sessions read 0).
const PEAK: f32 = 0.001;

/// Exe stems (lower case, no ".exe") of every app with an active audio session that is making sound.
pub fn playing_apps() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else { return out };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return out };
        let Ok(list) = mgr.GetSessionEnumerator() else { return out };
        let n = list.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(ctl) = list.GetSession(i) else { continue };
            if ctl.GetState().map_or(true, |s| s != AudioSessionStateActive) {
                continue;
            }
            let loud = ctl.cast::<IAudioMeterInformation>().ok().and_then(|m| m.GetPeakValue().ok()).map_or(false, |p| p > PEAK);
            if !loud {
                continue;
            }
            let Ok(c2) = ctl.cast::<IAudioSessionControl2>() else { continue };
            let pid = c2.GetProcessId().unwrap_or(0);
            if let Some(stem) = exe_stem(pid) {
                if !out.contains(&stem) {
                    out.push(stem);
                }
            }
        }
    }
    out
}

/// The other app that has a microphone open (a call, a recording), by its exe name ("" when that cannot be read);
/// None when no other app has one. Read only.
pub fn mic_user() -> Option<String> {
    use windows::Win32::Media::Audio::{eCapture, eCommunications};
    let own = std::process::id();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return None };
        [eConsole, eCommunications].into_iter().find_map(|role| {
            let dev = en.GetDefaultAudioEndpoint(eCapture, role).ok()?;
            let mgr = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).ok()?;
            let list = mgr.GetSessionEnumerator().ok()?;
            (0..list.GetCount().unwrap_or(0)).find_map(|i| {
                let ctl = list.GetSession(i).ok()?;
                if ctl.GetState().map_or(true, |s| s != AudioSessionStateActive) {
                    return None;
                }
                let pid = ctl.cast::<IAudioSessionControl2>().ok().and_then(|c| c.GetProcessId().ok()).unwrap_or(0);
                (pid != 0 && pid != own).then(|| exe_stem(pid).unwrap_or_default())
            })
        })
    }
}

fn exe_stem(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_FORMAT(0), windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(p);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let name = path.rsplit(['\\', '/']).next()?.trim_end_matches(".exe").to_string();
        if name.is_empty() { None } else { Some(name) }
    }
}

/// The real app behind a Store-app frame window (ApplicationFrameHost): the process of its child CoreWindow, as an
/// exe stem. None for a window that is not a frame or whose app cannot be found. Read only.
pub fn hosted_exe(hwnd: isize) -> Option<String> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW, GetWindowThreadProcessId};
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lp.0 as *mut Option<u32>) };
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
        if String::from_utf16_lossy(&buf[..n.min(64)]) == "Windows.UI.Core.CoreWindow" {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid != 0 {
                *out = Some(pid);
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut pid: Option<u32> = None;
    unsafe {
        let _ = EnumChildWindows(Some(HWND(hwnd as *mut _)), Some(cb), LPARAM(&mut pid as *mut Option<u32> as isize));
    }
    exe_stem(pid?)
}

/// Is this window's app one of the playing ones? `hosted` is the real app behind each frame window; a frame
/// window whose app is unknown counts as playing when some playing app has no window of its own.
pub fn window_is_playing(stem: &str, id: isize, hosted: &[(isize, String)], playing: &[String], other_stems: &[String]) -> bool {
    if playing.is_empty() {
        return false;
    }
    if stem == "applicationframehost" {
        return match hosted.iter().find(|(h, _)| *h == id) {
            Some((_, real)) => playing.iter().any(|p| p == real),
            None => playing.iter().any(|p| !other_stems.iter().any(|o| o == p)),
        };
    }
    !stem.is_empty() && playing.iter().any(|p| p == stem)
}

/// What the model is told when the page's video (or the ad before it) is already running. From the listed controls
/// and whether the browser is making sound.
pub fn video_note(elems: &[(&str, &str)], sound: bool) -> Option<String> {
    let button = |test: &dyn Fn(&str) -> bool| elems.iter().any(|(t, n)| *t == "Button" && test(n.trim().to_lowercase().as_str()));
    let skip = button(&|n| n == "skip" || n.starts_with("skip ad"));
    let pause = button(&|n| n == "pause" || n.starts_with("pause (") || n.starts_with("pause keyboard shortcut"));
    if !(skip || pause || sound) {
        return None;
    }
    let state = if pause { "The video on this page is playing." } else { "This browser is making sound (most likely this page's video or an ad before it)." };
    let ad = if skip { "An ad is running: press Skip only if the user asked for that, never the ad itself." } else { "If an ad is running, do not wait for it and never click it." };
    Some(format!("\n(Video: {state} A playing video, or an ad before it, counts as playing: do not press Play (that would pause it). {ad} If the video the user asked for is the one open, call done now (Brian tells the user when an ad plays first).)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn a_frame_window_matches_through_its_real_app() {
        let hosted = vec![(7isize, "microsoft.media.player".to_string()), (8, "calculatorapp".to_string())];
        let playing = v(&["microsoft.media.player"]);
        assert!(window_is_playing("applicationframehost", 7, &hosted, &playing, &v(&["chrome"])));
        assert!(!window_is_playing("applicationframehost", 8, &hosted, &playing, &v(&["chrome"])), "another Store app stays silent");
    }
    #[test]
    fn an_unknown_frame_is_protected_when_a_store_app_plays() {
        let playing = v(&["microsoft.media.player"]);
        assert!(window_is_playing("applicationframehost", 9, &[], &playing, &v(&["chrome"])));
        // the sound belongs to a visible app of its own: the frame is not blamed
        assert!(!window_is_playing("applicationframehost", 9, &[], &v(&["chrome"]), &v(&["chrome"])));
        assert!(!window_is_playing("applicationframehost", 9, &[], &[], &[]));
    }
    #[test]
    fn plain_windows_match_by_exe() {
        assert!(window_is_playing("vlc", 1, &[], &v(&["vlc"]), &v(&["vlc"])));
        assert!(!window_is_playing("code", 1, &[], &v(&["vlc"]), &v(&["vlc"])));
    }
    /// Read only: lists the Store frame windows that are open now with the app behind each. Run with
    /// `cargo test hosted_probe -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn hosted_probe() {
        let s = crate::winlist::scene();
        println!("playing: {:?}", s.playing);
        for w in &s.wins {
            println!("win '{}' exe={} frame_app={:?}", w.title.chars().take(40).collect::<String>(), w.exe.rsplit('\\').next().unwrap_or(""), hosted_exe(w.id));
        }
        for w in s.wins.iter().filter(|w| w.exe.to_lowercase().ends_with("applicationframehost.exe")) {
            println!("frame '{}' -> {:?} protected={}", w.title, hosted_exe(w.id), crate::target::is_playing(&s, w));
        }
    }
}

#[cfg(test)]
mod video_tests {
    use super::video_note;

    #[test]
    fn a_running_video_or_ad_counts_as_playing() {
        let playing = video_note(&[("Button", "Pause (k)")], false).unwrap();
        assert!(playing.contains("is playing") && playing.contains("do not press Play") && playing.contains("call done"));
        let ad = video_note(&[("Button", "Skip Ads"), ("Button", "Pause keyboard shortcut k")], true).unwrap();
        assert!(ad.contains("Skip only if the user asked") && ad.contains("never the ad itself"));
        assert!(video_note(&[("Button", "Play")], true).unwrap().contains("making sound"));
        assert_eq!(video_note(&[("Button", "Play"), ("Hyperlink", "Pause your membership")], false), None);
    }
}
