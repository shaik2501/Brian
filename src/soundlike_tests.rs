//! All names here are made up, or well-known apps and sites.
use super::*;

/// (heard, the name that was meant)
const SAME: &[(&str, &str)] = &[
    ("mallow pinch", "marlow finch"),
    ("mellow finch", "marlow finch"),
    ("mar low finch", "marlow finch"),
    ("marlo finsh", "marlow finch"),
    ("disney hot star", "Disney+ Hotstar"),
    ("what's up", "WhatsApp"),
    ("whats app", "WhatsApp"),
    ("note pad", "Notepad"),
    ("you tube", "YouTube"),
    ("vs coat", "VS Code"),
    ("spot if I", "Spotify"),
    ("spot a fly", "Spotify"),
    ("tele gram", "Telegram"),
    ("insta gram", "Instagram"),
    ("face book", "Facebook"),
    ("linked in", "LinkedIn"),
    ("get hub", "GitHub"),
    ("git hub", "GitHub"),
    ("net flicks", "Netflix"),
    ("ex cell", "Excel"),
    ("power point", "PowerPoint"),
    ("out look", "Outlook"),
    ("one note", "OneNote"),
    ("calculate her", "Calculator"),
    ("photo shop", "Photoshop"),
    ("dis cord", "Discord"),
    ("fire fox", "Firefox"),
    ("zoomm", "Zoom"),
    ("snap chat", "Snapchat"),
    ("pin interest", "Pinterest"),
    ("read it", "Reddit"),
    ("wiki pedia", "Wikipedia"),
    ("flip cart", "Flipkart"),
    ("swiggie", "Swiggy"),
    ("zo mato", "Zomato"),
    ("anti gravity", "Antigravity"),
    ("chat gbt", "ChatGPT"),
    ("can va", "Canva"),
    ("fig ma", "Figma"),
    ("ob sidian", "Obsidian"),
    ("black ender", "Blender"),
    ("audacity", "Audacity"),
    ("very lynn", "Verilyn"),
    ("devlyn", "Devlin"),
    ("or vin", "Orvin"),
    ("kareem hardy", "Karim Hadi"),
    ("kerim haadi", "Karim Hadi"),
    ("mohammad irfaan", "Mohammed Irfan"),
    ("abdur raheem", "Abdul Rahim"),
    ("pria sharma", "Priya Sharma"),
    ("lakshmi narayan", "Laxmi Narayan"),
    ("venkat ish", "Venkatesh"),
    ("sid heart", "Siddharth"),
    ("anan ya", "Ananya"),
    ("faheem khureshi", "Fahim Qureshi"),
    ("aisha siddiqui", "Ayesha Siddiqui"),
    ("yusuf al harbi", "Youssef Al Harbi"),
    ("jon ethan brooks", "Jonathan Brooks"),
    ("katherine wells", "Catherine Wells"),
    ("steven gale", "Stephen Gale"),
    ("meera kapur", "Mira Kapoor"),
    ("tomas verin", "Tomas Verrin"),
    ("ivy players fin ch", "ivyplayers finch"),
    ("quarterly re port", "Quarterly Report"),
    ("down loads", "Downloads"),
    ("Tom\u{e1}s V\u{e9}ren", "Tomas Verrin"),
];

/// Pairs that must never be taken for one another.
const DIFFERENT: &[(&str, &str)] = &[
    ("open", "Opera"),
    ("mail", "Maps"),
    ("mail", "Gmail"),
    ("play", "Plex"),
    ("search", "Settings"),
    ("send", "Sand"),
    ("close", "Claude"),
    ("click", "Slack"),
    ("delete", "Delight"),
    ("message", "Messenger"),
    ("call", "Calendar"),
    ("word", "World"),
    ("note", "Notion"),
    ("page", "Paint"),
    ("file", "Figma"),
    ("video", "Vimeo"),
    ("music", "Mosaic"),
    ("window", "Windsurf"),
    ("table", "Tableau"),
    ("team", "Teams Admin Center"),
    ("home", "Chrome"),
    ("edit", "Edge"),
    ("save", "Safari"),
    ("new tab", "Notepad"),
    ("go back", "GoBank"),
    ("scroll down", "Discord"),
    ("type hello", "Telegram"),
    ("the report", "Reddit"),
    ("first one", "Firefox"),
    ("next page", "Netflix"),
    ("write a note", "Wordpad"),
    ("whatever", "WhatsApp"),
    ("watch this", "WhatsApp"),
    ("you too", "Yahoo"),
    ("inbox", "Xbox"),
    ("camera", "Canva"),
    ("contacts", "Contracts Folder"),
    ("photos", "Phone Link"),
    ("mallow pinch", "Devlin"),
    ("mallow pinch", "Orvin"),
    ("mallow pinch", "Karim Hadi"),
    ("mallow pinch", "school.example"),
    ("marlow finch", "Karim Hadi"),
    ("devlin", "Orvin"),
    ("karim hadi", "Karina Hale"),
    ("priya sharma", "Riya Varma"),
    ("mira kapoor", "Kabir Anand"),
    ("irfan", "Imran"),
    ("amit", "Ankit"),
    ("rahul", "Rohan"),
    ("sana", "Sara Ahmed"),
    ("john smith", "Joan Smythe-Rowland"),
    ("excel", "Outlook"),
    ("zoom", "Room"),
    ("maps", "Mail"),
    ("paint", "Print"),
    ("steam", "Teams"),
    ("spotify", "Shopify Admin"),
    ("chrome", "Chess"),
    ("gmail", "Gemini"),
    ("slack", "Snapchat"),
    ("good morning", "Google Meet"),
    ("search for dune", "Surfshark"),
    ("turn it off", "Terminal"),
];

fn pool() -> Vec<&'static str> {
    let mut v: Vec<&str> = SAME.iter().map(|p| p.1).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn heard_names_find_the_one_meant_and_no_other() {
    let names = pool();
    let mut missed = Vec::new();
    let mut wrong = Vec::new();
    for (heard, meant) in SAME {
        match best(heard, &names, CLEAR) {
            Best::Clear(i) if names[i] == *meant => {}
            Best::Clear(i) => wrong.push(format!("{heard} -> {} not {meant}", names[i])),
            r => missed.push(format!("{heard} -> {meant} ({:.2}) {r:?}", score(heard, meant))),
        }
    }
    println!("same: {} of {} found, missed {missed:?}, wrong {wrong:?}", SAME.len() - missed.len() - wrong.len(), SAME.len());
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(missed.len() * 20 <= SAME.len(), "{missed:?}");
}

#[test]
fn different_words_are_never_taken_for_a_name() {
    let hits: Vec<String> = DIFFERENT.iter().filter(|(a, b)| matches!(best(a, &[b], CLEAR), Best::Clear(_))).map(|(a, b)| format!("{a}/{b} {:.2}", score(a, b))).collect();
    println!("different: {} false hits of {}: {hits:?}", hits.len(), DIFFERENT.len());
    assert!(hits.is_empty(), "{hits:?}");
}

const SCREEN: &[&str] = &["Orvin", "Devlin", "school.example", "Karim Hadi", "marlow finch", "Marlow Finch", "ivyplayers finch"];

#[test]
fn the_three_real_mishearings_pick_the_small_one_or_ask_between_the_two() {
    for heard in ["mellow finch", "mallow pinch", "marley vinge"] {
        let plain = best(heard, SCREEN, ANSWER);
        println!("{heard}: {:?} {:?}", plain, &ranked(heard, SCREEN)[..3]);
        assert_eq!(plain, Best::Close(vec![4, 5]), "{heard}");
        assert_eq!(by_case(&format!("{heard} with all small"), SCREEN, &[4, 5]), Some(4));
        assert_eq!(by_case(&format!("{heard} capital"), SCREEN, &[4, 5]), Some(5));
    }
    assert_eq!(without_case_words("mellow finch with all small"), "mellow finch");
    assert_eq!(without_case_words("marlow finch small m"), "marlow finch");
    assert_eq!(case_word("the lower case one"), Some(true));
    assert_eq!(case_word("big letters"), Some(false));
    assert_eq!(case_word("marlow"), None);
    assert_eq!(told_apart(&["marlow finch".into(), "Marlow Finch".into(), "Devlin".into()]), vec!["marlow finch (small letters)", "Marlow Finch (capital M)", "Devlin"]);
}

#[test]
fn a_command_gets_hints_only_for_names_it_got_wrong() {
    let h = scan("open chrome and choose the mallow pinch profile with all small", SCREEN, 3);
    assert_eq!((h[0].heard.as_str(), h[0].names.clone()), ("mallow pinch", vec![4]), "{h:?}");
    let h = scan("choose mellow finch", SCREEN, 3);
    assert_eq!(h[0].names, vec![4, 5], "{h:?}");
    let apps = ["WhatsApp", "Spotify", "VS Code", "Notepad", "Opera", "Maps", "Mail", "Settings", "Paint", "Chrome"];
    let h = scan("open what's up and then spot if I", &apps, 3);
    assert_eq!(h.iter().map(|h| apps[h.names[0]]).collect::<std::collections::BTreeSet<_>>(), ["Spotify", "WhatsApp"].into(), "{h:?}");
    for plain in ["open the mail and search for the new file", "open Notepad and type see you at the station tomorrow", "scroll down a little and click the first link", "what is the time now", "open settings", "send a message to the team saying I will be late"] {
        let h = scan(plain, &apps, 3);
        assert!(h.is_empty(), "{plain}: {h:?}");
    }
    assert!(scan("mail it to devlin at school dot example", &["devlin@school.example", "https://www.devlin.example"], 3).is_empty(), "addresses are never guessed");
}

#[test]
fn four_hundred_names_cost_little() {
    let first = ["Aar", "Bel", "Cor", "Dav", "Eli", "Far", "Gwen", "Har", "Ish", "Jun"];
    let last = ["ton", "mira", "vik", "shan", "lee", "dor", "nash", "quin", "raj", "sol"];
    let names: Vec<String> = (0..400).map(|i| format!("{}{} {}{}", first[i % 10], last[i / 10 % 10], first[i / 100 % 10], last[i % 7])).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let t = std::time::Instant::now();
    for _ in 0..10 {
        std::hint::black_box(scan("please open the chat with kareem hardy and tell him I am running late", &refs, 3));
    }
    println!("scan of 400 names, 14 words: {:.2} ms", t.elapsed().as_secs_f64() * 100.0);
}
