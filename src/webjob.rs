//! Decisions for jobs on web pages that need no window: which tab to open an address in, whether a page has drawn,
//! which field a search goes into, and whether the asked video or an ad is playing.

/// A tab with nothing in it (the title of its window).
pub fn blank_title(title: &str) -> bool {
    let l = title.trim().to_lowercase();
    l.is_empty() || l.starts_with("about:blank") || l.starts_with("new tab") || l == "google chrome"
}

/// Open the address in the working window itself: Brian opened that window in the named profile and its tab is blank.
pub fn nav_in_place(profile_job: bool, own: isize, working: isize, title: &str) -> bool {
    profile_job && own != 0 && own == working && blank_title(title)
}

/// A window Brian opened that the job left behind, still blank: it may be closed. Never one the job ended in.
pub fn leftover_blank(own: isize, ended_in: isize, title: &str) -> bool {
    own != 0 && own != ended_in && title.trim().to_lowercase().starts_with("about:blank")
}

/// The page area of a browser window: without the tab strip, the address bar and the site's own top bar.
pub fn content_region(r: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (w, h) = (r.2 - r.0, r.3 - r.1);
    (r.0 + w / 50, r.1 + h * 22 / 100, r.2 - w / 50, r.3 - h / 50)
}

/// Is there something on the page, and not only its background and faint placeholder boxes?
pub fn drawn(luma: &[u8]) -> bool {
    let mut v: Vec<u8> = luma.iter().step_by(7).copied().collect();
    if v.is_empty() {
        return false;
    }
    let n = v.len();
    let mid = *v.select_nth_unstable(n / 2).1;
    v.iter().filter(|p| p.abs_diff(mid) > 24).count() * 1000 >= n * 15
}

/// Nearly the same picture (a caret or a small spinner does not count).
pub fn still(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && !a.is_empty() && a.iter().zip(b).step_by(7).filter(|(x, y)| x.abs_diff(**y) > 24).count() * 100 < a.len().div_ceil(7)
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w))
}

/// Text that is meant for a search: it is to be submitted, or the command is one to search or play something.
pub fn meant_for_search(command: &str, text: &str) -> bool {
    text.ends_with('\n') || has_word(command, &["search", "find", "play", "look"])
}

/// The one search field among the listed controls (kind, name). None when there is none or more than one. The
/// browser's address bar is not one.
pub fn search_field(controls: &[(&str, &str)]) -> Option<usize> {
    let mut it = controls.iter().enumerate().filter(|(_, (kind, name))| {
        let n = name.to_lowercase();
        matches!(*kind, "Edit" | "ComboBox") && n.contains("search") && !n.contains("address")
    });
    let first = it.next()?.0;
    it.next().is_none().then_some(first)
}

pub const AD_FIRST: &str = "An ad is playing first; your video starts after it";

/// The command asks for something to be played, and says nothing about ads (then they are the model's business).
pub fn play_command(command: &str) -> bool {
    has_word(command, &["play"]) && !has_word(command, &["ad", "ads", "advert", "adverts", "skip"])
}

/// A control of the page: kind, name, and where its middle is, in percent of the window.
pub struct Shown<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub x: i32,
    pub y: i32,
}

fn pause_button(items: &[Shown]) -> bool {
    items.iter().any(|i| {
        let n = i.name.trim().to_lowercase();
        i.kind == "Button" && (n == "pause" || n.starts_with("pause (") || n.starts_with("pause keyboard"))
    })
}

/// An ad in the video player. "Sponsored" also marks cards beside and below a video, so it counts only inside the
/// player of a page whose player is running.
pub fn ad_showing(items: &[Shown]) -> bool {
    let playing = pause_button(items);
    items.iter().any(|i| {
        let n = i.name.trim().to_lowercase();
        let numbered = n.strip_prefix("ad ").and_then(|r| r.split_once(" of ")).is_some_and(|(a, _)| a.parse::<u32>().is_ok());
        let in_player = i.x < 68 && (20..90).contains(&i.y);
        n.starts_with("skip ad") || numbered || (playing && in_player && (n.starts_with("sponsored") || n == "my ad center" || n.starts_with("visit advertiser")))
    })
}

/// The player is there and stopped.
pub fn video_paused(items: &[Shown]) -> bool {
    !pause_button(items)
        && items.iter().any(|i| {
            let n = i.name.trim().to_lowercase();
            i.kind == "Button" && (n.starts_with("play (k)") || n.starts_with("play keyboard shortcut"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_goes_into_the_blank_window_brian_opened() {
        // the recorded run: the profile window showed about:blank, then open_url made a second window
        assert!(nav_in_place(true, 7, 7, "about:blank - Google Chrome"));
        assert!(!nav_in_place(true, 7, 7, "YouTube - Google Chrome"), "a page is kept");
        assert!(!nav_in_place(true, 7, 9, "about:blank - Google Chrome"), "not a window that was there before");
        assert!(!nav_in_place(false, 7, 7, "about:blank - Google Chrome"));
        assert!(leftover_blank(7, 9, "about:blank - Google Chrome"));
        assert!(!leftover_blank(7, 7, "about:blank - Google Chrome"), "the job ended in it");
        assert!(!leftover_blank(7, 9, "YouTube - Google Chrome"));
        assert!(!leftover_blank(0, 9, "about:blank - Google Chrome"));
    }

    /// A dark page: background, then blocks of one shade over part of it.
    fn page(share_pct: usize, shade: u8) -> Vec<u8> {
        (0..70_000).map(|i| if (i / 700) % 100 < share_pct { shade } else { 15 }).collect()
    }

    #[test]
    fn an_empty_or_placeholder_page_is_not_drawn() {
        assert!(!drawn(&page(0, 15)), "nothing yet");
        assert!(!drawn(&page(40, 39)), "faint placeholder boxes");
        assert!(drawn(&page(30, 140)), "pictures");
        assert!(drawn(&page(3, 240)), "a plain page with a little text");
        assert!(still(&page(30, 140), &page(30, 140)) && !still(&page(30, 140), &page(60, 140)));
        // the region leaves out the tabs, the address bar and the site's own bar
        assert_eq!(content_region((0, 0, 1000, 1000)), (20, 220, 980, 980));
    }

    #[test]
    fn a_search_goes_into_the_only_search_field() {
        let c = [("Edit", "Address and search bar"), ("ComboBox", "Search"), ("Button", "Search")];
        assert_eq!(search_field(&c), Some(1));
        assert_eq!(search_field(&[("ComboBox", "Search"), ("Edit", "Search in channel")]), None, "two");
        assert_eq!(search_field(&[("Edit", "Address and search bar"), ("Edit", "Comment")]), None);
        // the recorded step: "lofi hip hop radio" and Enter, with nothing selected
        assert!(meant_for_search("go to YouTube, search for a song and play it", "lofi hip hop radio\n"));
        assert!(!meant_for_search("write a note to the team", "hello"));
    }

    fn s<'a>(kind: &'a str, name: &'a str, x: i32, y: i32) -> Shown<'a> {
        Shown { kind, name, x, y }
    }

    #[test]
    fn an_ad_in_the_player_is_told_apart_from_one_beside_it() {
        // the recorded end of the run: a sponsored ad in the player, a sponsored card in the side column
        let during = [s("Button", "Pause (k)", 5, 90), s("Text", "Sponsored", 5, 84), s("Button", "My Ad Center", 8, 84), s("Text", "Sponsored", 77, 34)];
        assert!(ad_showing(&during));
        let after = [s("Button", "Pause (k)", 5, 90), s("Text", "Sponsored", 77, 34), s("Button", "My Ad Center", 80, 34)];
        assert!(!ad_showing(&after), "only the card beside the video");
        // search results: sponsored entries, no player
        assert!(!ad_showing(&[s("Text", "Sponsored", 22, 60)]));
        assert!(ad_showing(&[s("Button", "Skip ad", 60, 70)]) && ad_showing(&[s("Text", "Ad 1 of 2", 10, 85)]));
        assert!(video_paused(&[s("Button", "Play (k)", 5, 90)]) && !video_paused(&during));
        assert!(play_command("search for a song and play it") && play_command("press play"));
        assert!(!play_command("play it and skip the ads") && !play_command("open the playlist"));
    }
}
