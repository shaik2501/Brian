//! Saving the activity list as Text, Markdown, Word or PDF. All four are built from the same list of lines.
//! Nothing here overwrites a file: a taken name gets " (2)", " (3)" and so on. Call `save_in_background` from the
//! UI: a PDF goes through Windows' "Microsoft Print to PDF" printer and takes a moment.
use crate::history::{when, Entry};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Text,
    Word,
    Markdown,
}

impl Kind {
    /// In the order of the Export list.
    pub const ALL: [Kind; 4] = [Kind::Pdf, Kind::Text, Kind::Word, Kind::Markdown];
    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF (.pdf)",
            Kind::Text => "Text (.txt)",
            Kind::Word => "Word (.docx)",
            Kind::Markdown => "Markdown (.md)",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Pdf => "pdf",
            Kind::Text => "txt",
            Kind::Word => "docx",
            Kind::Markdown => "md",
        }
    }
}

pub const PDF_UNAVAILABLE: &str = "PDF isn't available on this computer. Choose Word or text instead.";
const PDF_PRINTER: &str = "Microsoft Print to PDF";
const PDF_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Title,
    Sub,
    Day,
    Job,
    Meta,
    Step,
}

fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .collect()
}

fn duration(secs: u32) -> String {
    match (secs / 60, secs % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// `now` is the export time (unix seconds); `entries` are written in the order given (the page gives newest first).
fn lines(entries: &[&Entry], now: i64, tz: i32) -> Vec<(Style, String)> {
    let mut v = vec![(Style::Title, "Brian activity".to_string()), (Style::Sub, format!("Exported {}", when(now, tz)))];
    let mut day = String::new();
    for e in entries {
        let w = when(e.ts, tz);
        let (d, time) = w.split_once(' ').unwrap_or((w.as_str(), ""));
        if d != day {
            day = d.to_string();
            v.push((Style::Day, day.clone()));
        }
        v.push((Style::Job, one_line(&e.command)));
        let app = if e.app.trim().is_empty() { "no app".to_string() } else { one_line(&crate::plain::app_name(&e.app)) };
        v.push((Style::Meta, format!("{}, {time}, {app}, {}", one_line(&e.outcome), duration(e.secs))));
        for (i, a) in e.actions.iter().enumerate() {
            v.push((Style::Step, format!("{}. {}", i + 1, one_line(a))));
        }
    }
    if entries.is_empty() {
        v.push((Style::Meta, "Nothing to show.".into()));
    }
    v
}

fn text(l: &[(Style, String)]) -> String {
    let mut s = String::new();
    for (style, t) in l {
        match style {
            Style::Title | Style::Sub => s.push_str(&format!("{t}\n")),
            Style::Day => s.push_str(&format!("\n{t}\n")),
            Style::Job => s.push_str(&format!("\n{t}\n")),
            Style::Meta => s.push_str(&format!("  {t}\n")),
            Style::Step => s.push_str(&format!("    {t}\n")),
        }
    }
    s
}

fn markdown(l: &[(Style, String)]) -> String {
    let mut s = String::new();
    let mut steps = false;
    for (style, t) in l {
        if steps && *style != Style::Step {
            s.push('\n');
        }
        steps = *style == Style::Step;
        match style {
            Style::Title => s.push_str(&format!("# {t}\n\n")),
            Style::Sub => s.push_str(&format!("{t}\n\n")),
            Style::Day => s.push_str(&format!("## {t}\n\n")),
            Style::Job => s.push_str(&format!("### {t}\n\n")),
            Style::Meta => s.push_str(&format!("{t}\n\n")),
            Style::Step => s.push_str(&format!("{t}\n")),
        }
    }
    s
}

// ---------------------------------------------------------------- Word

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn style_id(s: Style) -> &'static str {
    match s {
        Style::Title => "Title",
        Style::Sub => "Subtitle",
        Style::Day => "Heading1",
        Style::Job => "Heading2",
        Style::Meta => "Meta",
        Style::Step => "Step",
    }
}

fn styles_xml() -> String {
    let mut s = format!("{XML_HEAD}<w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Segoe UI\" w:hAnsi=\"Segoe UI\"/><w:sz w:val=\"20\"/></w:rPr></w:rPrDefault></w:docDefaults>");
    for (id, name, half_points, bold, indent, before) in [("Title", "Title", 36, true, 0, 0), ("Subtitle", "Subtitle", 18, false, 0, 0), ("Heading1", "heading 1", 28, true, 0, 280), ("Heading2", "heading 2", 22, true, 0, 160), ("Meta", "Meta", 18, false, 0, 0), ("Step", "Step", 20, false, 360, 0)] {
        let b = if bold { "<w:b/>" } else { "" };
        s.push_str(&format!("<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:pPr><w:spacing w:before=\"{before}\" w:after=\"40\"/><w:ind w:left=\"{indent}\"/></w:pPr><w:rPr>{b}<w:sz w:val=\"{half_points}\"/></w:rPr></w:style>"));
    }
    s.push_str("</w:styles>");
    s
}

fn docx_parts(l: &[(Style, String)]) -> Vec<(&'static str, String)> {
    let types = format!("{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>");
    let rels = |list: &[(&str, &str)]| {
        let inner: String = list.iter().enumerate().map(|(i, (kind, target))| format!("<Relationship Id=\"rId{}\" Type=\"{R_NS}/{kind}\" Target=\"{target}\"/>", i + 1)).collect();
        format!("{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{inner}</Relationships>")
    };
    let mut doc = format!("{XML_HEAD}<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\"><w:body>");
    let footer = format!("{XML_HEAD}<w:ftr xmlns:w=\"{W_NS}\"><w:p><w:pPr><w:pStyle w:val=\"Meta\"/><w:jc w:val=\"center\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Page </w:t></w:r><w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>");
    for (i, (style, t)) in l.iter().enumerate() {
        // headings, the details line and all steps but the last stay with what follows
        let keep = match style {
            Style::Meta | Style::Step => l.get(i + 1).is_some_and(|n| n.0 == Style::Step),
            _ => true,
        };
        let keep = if keep { "<w:keepNext/><w:keepLines/>" } else { "<w:keepLines/>" };
        doc.push_str(&format!("<w:p><w:pPr><w:pStyle w:val=\"{}\"/>{keep}</w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", style_id(*style), xml(t)));
    }
    doc.push_str("<w:sectPr><w:footerReference w:type=\"default\" r:id=\"rId2\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\"/></w:sectPr></w:body></w:document>");
    vec![
        ("[Content_Types].xml", types),
        ("_rels/.rels", rels(&[("officeDocument", "word/document.xml")])),
        ("word/document.xml", doc),
        ("word/_rels/document.xml.rels", rels(&[("styles", "styles.xml"), ("footer", "footer1.xml")])),
        ("word/styles.xml", styles_xml()),
        ("word/footer1.xml", footer),
    ]
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}

/// A zip file with stored (not compressed) entries.
fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    let p16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let p32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, body) in parts {
        let (at, data) = (out.len() as u32, body.as_bytes());
        let (crc, len) = (crc32(data), data.len() as u32);
        // version, flags (names are UTF-8), stored, time, date (1980-01-01), crc, sizes, name and extra length
        let common = |v: &mut Vec<u8>| {
            for x in [20, 0x0800, 0, 0, 0x21] {
                p16(v, x);
            }
            for x in [crc, len, len] {
                p32(v, x);
            }
            p16(v, name.len() as u16);
            p16(v, 0);
        };
        p32(&mut out, 0x0403_4b50);
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        p32(&mut dir, 0x0201_4b50);
        p16(&mut dir, 20);
        common(&mut dir);
        // comment length, disk, internal and external attributes
        for x in [0, 0, 0] {
            p16(&mut dir, x);
        }
        p32(&mut dir, 0);
        p32(&mut dir, at);
        dir.extend_from_slice(name.as_bytes());
    }
    let (start, size) = (out.len() as u32, dir.len() as u32);
    out.extend_from_slice(&dir);
    p32(&mut out, 0x0605_4b50);
    for x in [0, 0, parts.len() as u16, parts.len() as u16] {
        p16(&mut out, x);
    }
    p32(&mut out, size);
    p32(&mut out, start);
    p16(&mut out, 0);
    out
}

// ---------------------------------------------------------------- PDF

mod print {
    use super::Style;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    unsafe fn width(dc: HDC, s: &str) -> i32 {
        let w: Vec<u16> = s.encode_utf16().collect();
        let mut size = SIZE::default();
        let _ = unsafe { GetTextExtentPoint32W(dc, &w, &mut size) };
        size.cx
    }

    /// Break a line at spaces (inside a word only when the word alone is too wide).
    unsafe fn wrap(dc: HDC, s: &str, max: i32) -> Vec<String> {
        let mut out = Vec::new();
        let mut line = String::new();
        for word in s.split(' ') {
            let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if unsafe { width(dc, &next) } <= max {
                line = next;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                line.push(c);
                if unsafe { width(dc, &line) } > max && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::replace(&mut line, c.to_string()));
                }
            }
        }
        out.push(line);
        out
    }

    /// Draw the lines into a PDF at `output`. No dialog is shown; the default printer is not looked at or changed.
    pub(super) fn to_file(printer: &str, output: &std::path::Path, lines: &[(Style, String)]) -> Result<(), ()> {
        let (driver, printer, out, title) = (wide("WINSPOOL"), wide(printer), wide(&output.to_string_lossy()), wide("Brian activity"));
        unsafe {
            // A4 for this document only; the printer's own settings are left alone
            let mut paper = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, dmSpecVersion: DM_SPECVERSION.0 as u16, dmFields: DM_PAPERSIZE | DM_ORIENTATION, ..Default::default() };
            paper.Anonymous1.Anonymous1.dmPaperSize = DMPAPER_A4 as i16;
            paper.Anonymous1.Anonymous1.dmOrientation = DMORIENT_PORTRAIT as i16;
            let dc = CreateDCW(PCWSTR(driver.as_ptr()), PCWSTR(printer.as_ptr()), PCWSTR::null(), Some(&paper));
            if dc.is_invalid() {
                return Err(());
            }
            let info = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(title.as_ptr()), lpszOutput: PCWSTR(out.as_ptr()), ..Default::default() };
            if StartDocW(dc, &info) <= 0 {
                let _ = DeleteDC(dc);
                return Err(());
            }
            let r = pages(dc, lines);
            let ok = match r {
                Ok(()) => EndDoc(dc) > 0,
                Err(()) => {
                    AbortDoc(dc);
                    false
                }
            };
            let _ = DeleteDC(dc);
            ok.then_some(()).ok_or(())
        }
    }

    struct Line {
        style: Style,
        font: usize,
        gap: i32,
        step: i32,
        indent: i32,
        parts: Vec<String>,
    }

    impl Line {
        fn height(&self) -> i32 {
            self.gap + self.step * self.parts.len() as i32
        }
    }

    /// The height from line `i` to the end of its job (a day heading goes with the job under it).
    fn block_height(all: &[Line], i: usize) -> i32 {
        let mut h = all[i].height();
        let mut job = all[i].style == Style::Job;
        for l in &all[i + 1..] {
            match l.style {
                Style::Day => break,
                Style::Job if job => break,
                Style::Job => job = true,
                _ => {}
            }
            h += l.height();
        }
        h
    }

    unsafe fn pages(dc: HDC, lines: &[(Style, String)]) -> Result<(), ()> {
        unsafe {
            let dpi = GetDeviceCaps(Some(dc), LOGPIXELSY).max(72);
            let (w, h) = (GetDeviceCaps(Some(dc), HORZRES), GetDeviceCaps(Some(dc), VERTRES));
            let margin = dpi * 3 / 4;
            // the page number sits under the text, inside the bottom margin
            let bottom = h - margin - dpi / 8;
            let face = wide("Segoe UI");
            let font = |points: i32, bold: bool| CreateFontW(-(points * dpi / 72), 0, 0, 0, if bold { 600 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, PCWSTR(face.as_ptr()));
            let fonts = [font(18, true), font(9, false), font(13, true), font(11, true), font(9, false), font(10, false)];
            let old = SelectObject(dc, fonts[1].into());
            let all: Vec<Line> = lines
                .iter()
                .map(|(style, text)| {
                    let (i, points, gap, indent) = match style {
                        Style::Title => (0, 18, 0, 0),
                        Style::Sub => (1, 9, 0, 0),
                        Style::Day => (2, 13, 14, 0),
                        Style::Job => (3, 11, 8, 0),
                        Style::Meta => (4, 9, 0, 0),
                        Style::Step => (5, 10, 0, dpi / 4),
                    };
                    SelectObject(dc, fonts[i].into());
                    Line { style: *style, font: i, gap: gap * dpi / 72, step: points * dpi / 72 * 3 / 2, indent, parts: wrap(dc, text, w - 2 * margin - indent) }
                })
                .collect();
            // a new page forgets the choices made on the last one, so they are made for every line
            let put = |i: usize, x: i32, y: i32, text: &str| {
                SelectObject(dc, fonts[i].into());
                SetBkMode(dc, TRANSPARENT);
                let u: Vec<u16> = text.encode_utf16().collect();
                let _ = TextOutW(dc, x, y, &u);
            };
            let number = |n: u32| {
                let t = format!("Page {n}");
                SelectObject(dc, fonts[1].into());
                put(1, (w - width(dc, &t)) / 2, h - margin * 2 / 3, &t);
            };
            if StartPage(dc) <= 0 {
                return Err(());
            }
            let (mut y, mut page) = (margin, 1);
            let mut after_day = false;
            for (n, line) in all.iter().enumerate() {
                // a job (with its day heading) that fits on a page is not cut in two
                let starts = line.style == Style::Day || (line.style == Style::Job && !after_day);
                after_day = line.style == Style::Day;
                if starts && y > margin {
                    let need = block_height(&all, n);
                    if y + need > bottom && need - line.gap <= bottom - margin {
                        number(page);
                        if EndPage(dc) <= 0 || StartPage(dc) <= 0 {
                            return Err(());
                        }
                        (y, page) = (margin, page + 1);
                    }
                }
                if y > margin {
                    y += line.gap;
                }
                for part in &line.parts {
                    if y + line.step > bottom {
                        number(page);
                        if EndPage(dc) <= 0 || StartPage(dc) <= 0 {
                            return Err(());
                        }
                        (y, page) = (margin, page + 1);
                    }
                    put(line.font, margin + line.indent, y, part);
                    y += line.step;
                }
            }
            number(page);
            let ended = EndPage(dc) > 0;
            SelectObject(dc, old);
            for f in fonts {
                let _ = DeleteObject(f.into());
            }
            ended.then_some(()).ok_or(())
        }
    }
}

fn finished_pdf(p: &Path) -> Option<Vec<u8>> {
    let b = std::fs::read(p).ok()?;
    let tail = &b[b.len().saturating_sub(32)..];
    (b.starts_with(b"%PDF") && tail.windows(5).any(|w| w == b"%%EOF")).then_some(b)
}

/// Print to a file of our own in the temp folder, so a failure never leaves half a file in the user's folder.
fn pdf_bytes(printer: &str, lines: Vec<(Style, String)>, limit: Duration) -> Option<Vec<u8>> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let tmp = std::env::temp_dir().join(format!("brian-export-{}-{}.pdf", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_file(&tmp);
    let (tx, rx) = mpsc::channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let (flag, path, printer) = (given_up.clone(), tmp.clone(), printer.to_string());
    std::thread::spawn(move || {
        // two documents printed at the same moment can stall the printer: they take turns
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        if flag.load(Ordering::SeqCst) {
            return;
        }
        let end = Instant::now() + limit;
        let mut got = None;
        if print::to_file(&printer, &path, &lines).is_ok() {
            // the printer may finish the file a moment after the document ends
            while got.is_none() && Instant::now() < end && !flag.load(Ordering::SeqCst) {
                got = finished_pdf(&path);
                if got.is_none() {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        let _ = std::fs::remove_file(&path);
        let _ = tx.send(got);
    });
    let got = rx.recv_timeout(limit).ok().flatten();
    given_up.store(true, Ordering::SeqCst);
    got
}

// ---------------------------------------------------------------- writing

/// Write to a new file, "name.ext", "name (2).ext", ... and never over an existing one.
fn write_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    for n in 1..1000 {
        let p = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(bytes).and_then(|_| f.flush()) {
                    drop(f);
                    let _ = std::fs::remove_file(&p);
                    return Err(e);
                }
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "too many files with this name"))
}

fn save_with(printer: &str, kind: Kind, entries: &[&Entry], dir: &Path, now: i64, tz: i32) -> Result<PathBuf, String> {
    let l = lines(entries, now, tz);
    let bytes = match kind {
        // a byte order mark, so that Windows editors read the text as UTF-8
        Kind::Text => format!("\u{feff}{}", text(&l)).replace('\n', "\r\n").into_bytes(),
        Kind::Markdown => markdown(&l).into_bytes(),
        Kind::Word => zip(&docx_parts(&l)),
        Kind::Pdf => pdf_bytes(printer, l, PDF_LIMIT).ok_or_else(|| PDF_UNAVAILABLE.to_string())?,
    };
    let stem = format!("Brian-activity-{}", crate::usage::day_key(now, tz));
    write_new(dir, &stem, kind.ext(), &bytes).map_err(|e| format!("Could not save: {e}"))
}

/// Save the entries (newest first, as `history::filter` gives them) into `dir`; returns the new file's path, or a
/// line to show the user. `tz` is minutes east of UTC. Blocks: a PDF can take some seconds.
pub fn save(kind: Kind, entries: &[&Entry], dir: &Path, tz: i32) -> Result<PathBuf, String> {
    save_with(PDF_PRINTER, kind, entries, dir, crate::memory::Now::system().unix, tz)
}

/// The same off the UI thread. Poll the receiver with `try_recv` (and ask for a repaint while waiting).
pub fn save_in_background(kind: Kind, entries: Vec<Entry>, dir: PathBuf, tz: i32) -> mpsc::Receiver<Result<PathBuf, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let refs: Vec<&Entry> = entries.iter().collect();
        let _ = tx.send(save(kind, &refs, &dir, tz));
    });
    rx
}

/// The user's Documents folder.
pub fn documents_dir() -> PathBuf {
    crate::files::known_folder("Documents").unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
