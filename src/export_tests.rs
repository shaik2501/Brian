use super::*;

fn entry(ts: i64, command: &str) -> Entry {
    Entry { id: 1, ts, command: command.into(), app: "chrome.exe".into(), window: "w".into(), outcome: "Done".into(), steps: 2, secs: 75, engine: "Gemini".into(), tokens: 1, actions: vec!["Opened <Chrome> & typed \"x\"".into(), "Pressed 'Enter' \u{1F600} \u{0928}\u{092E}\u{0938}\u{094D}\u{0924}\u{0947}\u{0007}".into()], device: String::new() }
}

fn list() -> Vec<Entry> {
    vec![entry(1_766_500_000, "a < b & c > \"d\"\n\u{1F680} \u{0928}\u{092E}\u{0938}\u{094D}\u{0924}\u{0947}\u{0001}"), entry(1_766_400_000, "second")]
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("brian-export-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const NOW: i64 = 1_766_600_000;

fn saved(kind: Kind, d: &Path) -> PathBuf {
    let v = list();
    save_with(PDF_PRINTER, kind, &v.iter().collect::<Vec<_>>(), d, NOW, 0).unwrap()
}

#[test]
fn text_and_markdown_have_days_jobs_and_numbered_steps() {
    let d = dir("text");
    let t = std::fs::read_to_string(saved(Kind::Text, &d)).unwrap();
    for want in ["Brian activity", "Exported 2025-12-24", "2025-12-23", "2025-12-22", "Done, ", "chrome.exe, 1 min 15 s", "1. Opened <Chrome>", "2. Pressed"] {
        assert!(t.contains(want), "{want}: {t}");
    }
    let m = std::fs::read_to_string(saved(Kind::Markdown, &d)).unwrap();
    assert!(m.starts_with("# Brian activity") && m.contains("## 2025-12-23") && m.contains("### second") && m.contains("\n1. Opened"), "{m}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_taken_name_is_never_overwritten() {
    let d = dir("names");
    let first = saved(Kind::Text, &d);
    std::fs::write(&first, "mine").unwrap();
    let second = saved(Kind::Text, &d);
    let third = saved(Kind::Text, &d);
    assert!(second.to_string_lossy().ends_with(" (2).txt") && third.to_string_lossy().ends_with(" (3).txt"), "{second:?}");
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "mine");
    let _ = std::fs::remove_dir_all(&d);
}

/// (name, body) of every stored entry, read through the central directory, CRCs checked.
fn unzip(b: &[u8]) -> Vec<(String, String)> {
    let u16at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let u32at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let end = b.len() - 22;
    assert_eq!(u32at(end), 0x0605_4b50);
    let mut at = u32at(end + 16) as usize;
    let mut out = Vec::new();
    for _ in 0..u16at(end + 10) {
        assert_eq!(u32at(at), 0x0201_4b50);
        let (crc, len, n) = (u32at(at + 16), u32at(at + 24) as usize, u16at(at + 28));
        let local = u32at(at + 42) as usize;
        assert_eq!(u32at(local), 0x0403_4b50);
        assert_eq!(u32at(local + 14), crc);
        let start = local + 30 + u16at(local + 26) + u16at(local + 28);
        let data = &b[start..start + len];
        assert_eq!(crc32(data), crc);
        out.push((String::from_utf8(b[at + 46..at + 46 + n].to_vec()).unwrap(), String::from_utf8(data.to_vec()).unwrap()));
        at += 46 + n + u16at(at + 30) + u16at(at + 32);
    }
    out
}

/// Tags nest and close, attributes are quoted, text has no bare '<', '>' or '&', no control characters.
fn well_formed(s: &str) {
    assert!(!s.chars().any(|c| c.is_control() && c != '\n'), "control character");
    let escapes_ok = |t: &str| t.split('&').skip(1).all(|x| ["amp;", "lt;", "gt;", "quot;", "apos;"].iter().any(|e| x.starts_with(e)));
    assert!(escapes_ok(s), "bare &: {s}");
    let body = s.split_once("?>").unwrap().1;
    let mut stack: Vec<&str> = Vec::new();
    let mut roots = 0;
    for (i, piece) in body.split('<').enumerate() {
        if i == 0 {
            assert!(piece.trim().is_empty());
            continue;
        }
        let (tag, after) = piece.split_once('>').expect("a tag is closed");
        assert!(!after.contains('>'), "bare > in text");
        assert_eq!(tag.matches('"').count() % 2, 0);
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(stack.pop(), Some(name));
        } else {
            if stack.is_empty() {
                roots += 1;
            }
            if !tag.ends_with('/') {
                stack.push(tag.split(' ').next().unwrap());
            }
        }
    }
    assert!(stack.is_empty() && roots == 1);
}

#[test]
fn the_word_file_is_a_valid_zip_of_well_formed_xml() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    let d = dir("docx");
    let parts = unzip(&std::fs::read(saved(Kind::Word, &d)).unwrap());
    let names: Vec<&str> = parts.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, ["[Content_Types].xml", "_rels/.rels", "word/document.xml", "word/_rels/document.xml.rels", "word/styles.xml"]);
    for (_, body) in &parts {
        well_formed(body);
    }
    let doc = &parts[2].1;
    assert!(doc.contains("a &lt; b &amp; c &gt; &quot;d&quot;") && doc.contains("\u{1F680} \u{0928}\u{092E}") && doc.contains("&apos;Enter&apos;"), "{doc}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_missing_printer_gives_the_plain_line_and_no_file() {
    let d = dir("noprinter");
    let v = list();
    let got = save_with("Brian test: no such printer", Kind::Pdf, &v.iter().collect::<Vec<_>>(), &d, NOW, 0);
    assert_eq!(got, Err(PDF_UNAVAILABLE.to_string()));
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&d);
}

/// Prints to a file in the temp folder through "Microsoft Print to PDF" (never to paper).
#[test]
fn the_pdf_has_a_header_and_pages() {
    let d = dir("pdf");
    let pages = |p: &Path| {
        let b = std::fs::read(p).unwrap();
        assert!(b.starts_with(b"%PDF"));
        let t = String::from_utf8_lossy(&b).replace("/Type /", "/Type/");
        t.matches("/Type/Page").count() - t.matches("/Type/Pages").count()
    };
    let v = list();
    match save_with(PDF_PRINTER, Kind::Pdf, &v.iter().collect::<Vec<_>>(), &d, NOW, 0) {
        // a computer without the printer: the plain line is the whole behaviour
        Err(e) => {
            assert_eq!(e, PDF_UNAVAILABLE);
            println!("PDF NOT CHECKED: the printer is not available here");
        }
        Ok(p) => {
            assert_eq!(pages(&p), 1);
            let many: Vec<Entry> = (0..60).map(|i| entry(NOW - i * 100, "a long list")).collect();
            let p2 = save_with(PDF_PRINTER, Kind::Pdf, &many.iter().collect::<Vec<_>>(), &d, NOW, 0).unwrap();
            assert_ne!(p, p2);
            assert!(pages(&p2) > 1);
            println!("PDF checked: {} and {} pages", pages(&p), pages(&p2));
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}
