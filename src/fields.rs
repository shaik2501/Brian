//! Pure helpers for form fields: dates typed into native date inputs, and comparing what was typed with what the
//! field now holds. No UI calls here, so the rules are tested without a desktop.

/// Separates the part of an error that is safe to log from the part with the field's value (for the model only).
pub const PRIVATE: char = '\u{2}';

/// The loggable part of an error message.
pub fn public(e: &str) -> String {
    e.split(PRIVATE).next().unwrap_or("").to_string()
}

/// The whole message, for the model.
pub fn full(e: &str) -> String {
    e.replace(PRIVATE, "")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Month,
    Day,
    Year,
}

pub type Date = (i32, u32, u32);

pub fn seg_word(name: &str) -> Option<Seg> {
    let n = name.to_lowercase();
    if n.contains("month") {
        Some(Seg::Month)
    } else if n.contains("day") {
        Some(Seg::Day)
    } else if n.contains("year") {
        Some(Seg::Year)
    } else {
        None
    }
}

/// The order of the segments of a date field from the names of its children ("Month", "Day", "Year").
pub fn order_from_segments(names: &[String]) -> Option<Vec<Seg>> {
    let mut v: Vec<Seg> = Vec::new();
    for n in names {
        if let Some(s) = seg_word(n) {
            if !v.contains(&s) {
                v.push(s);
            }
        }
    }
    (v.len() == 3).then_some(v)
}

/// The order from a format such as "dd/mm/yyyy" (an empty date field often shows it).
pub fn order_from_format(fmt: &str) -> Option<Vec<Seg>> {
    let f = fmt.to_lowercase();
    let mut found: Vec<(usize, Seg)> = Vec::new();
    for (word, seg) in [("mm", Seg::Month), ("dd", Seg::Day), ("yy", Seg::Year)] {
        found.push((f.find(word)?, seg));
    }
    found.sort_by_key(|x| x.0);
    Some(found.into_iter().map(|x| x.1).collect())
}

fn days_in(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }
        }
    }
}

fn valid(y: i32, m: u32, d: u32) -> bool {
    (1900..=2200).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in(y, m)
}

fn month_of(tok: &str) -> Option<u32> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    if tok.len() < 3 {
        return None;
    }
    M.iter().position(|m| tok.starts_with(m)).map(|i| i as u32 + 1)
}

/// Every valid reading of a date text (an ambiguous one has two).
pub fn parse_dates(text: &str) -> Vec<Date> {
    let t = text.trim().to_lowercase();
    let toks: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
    let num = |s: &str| -> Option<u32> { if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) { s.parse().ok() } else { None } };
    let mut out: Vec<Date> = Vec::new();
    let mut push = |y: i32, m: u32, d: u32| {
        if valid(y, m, d) && !out.contains(&(y, m, d)) {
            out.push((y, m, d));
        }
    };
    if toks.len() == 1 {
        let s = toks[0];
        if s.len() == 8 && num(s).is_some() {
            let (a, b, c) = (num(&s[0..4]).unwrap_or(0), num(&s[4..6]).unwrap_or(0), num(&s[6..8]).unwrap_or(0));
            push(a as i32, b, c);
            let (d, m, y) = (num(&s[0..2]).unwrap_or(0), num(&s[2..4]).unwrap_or(0), num(&s[4..8]).unwrap_or(0));
            push(y as i32, m, d);
            push(y as i32, d, m);
        }
        return out;
    }
    if toks.len() == 3 {
        // a month name: "14 March 2027", "March 14, 2027"
        if let Some(mi) = toks.iter().position(|x| month_of(x).is_some() && num(x).is_none()) {
            let m = month_of(toks[mi]).unwrap_or(0);
            let others: Vec<u32> = toks.iter().enumerate().filter(|(i, _)| *i != mi).filter_map(|(_, x)| num(x)).collect();
            if others.len() == 2 {
                let (y, d) = if others[0] >= 1000 { (others[0], others[1]) } else { (others[1], others[0]) };
                push(y as i32, m, d);
            }
            return out;
        }
        let n: Vec<Option<u32>> = toks.iter().map(|x| num(x)).collect();
        if let [Some(a), Some(b), Some(c)] = n[..] {
            if toks[0].len() == 4 {
                push(a as i32, b, c);
            } else if toks[2].len() == 4 {
                push(c as i32, a, b);
                push(c as i32, b, a);
            }
        }
    }
    out
}

/// The one reading of a date text, or None when it is not a date or is ambiguous.
pub fn parse_date(text: &str) -> Option<Date> {
    let v = parse_dates(text);
    (v.len() == 1).then(|| v[0])
}

/// The digits to type into the segments, in the field's order (the segments advance by themselves).
pub fn date_keys(order: &[Seg], (y, m, d): Date) -> String {
    order
        .iter()
        .map(|s| match s {
            Seg::Month => format!("{m:02}"),
            Seg::Day => format!("{d:02}"),
            Seg::Year => format!("{y:04}"),
        })
        .collect()
}

/// Compare what was typed with what the field reads now. `Err` carries a message whose part after `PRIVATE` holds
/// the field's value. Unreadable or empty values pass (nothing to compare).
pub fn check_typed(typed: &str, replace: bool, actual: &str) -> Result<(), String> {
    let (t, a) = (typed.trim(), actual.trim());
    if a.is_empty() || t.is_empty() || t.contains('\n') || t.chars().count() > 200 {
        return Ok(());
    }
    let (td, ad) = (parse_dates(t), parse_dates(a));
    if !td.is_empty() && !ad.is_empty() {
        return if td.iter().any(|x| ad.contains(x)) {
            Ok(())
        } else {
            Err(format!("the date field does not hold the date that was typed{PRIVATE}: it reads \"{a}\". Correct it (pass the date as year-month-day)"))
        };
    }
    let norm = |s: &str| s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let (nt, na) = (norm(t), norm(a));
    if na.contains(&nt) || (!replace) {
        return Ok(());
    }
    Err(format!("the field does not hold what was typed{PRIVATE}: it reads \"{a}\". Correct it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_many_spellings() {
        assert_eq!(parse_date("2027-03-14"), Some((2027, 3, 14)));
        assert_eq!(parse_date("14 March 2027"), Some((2027, 3, 14)));
        assert_eq!(parse_date("March 14, 2027"), Some((2027, 3, 14)));
        assert_eq!(parse_date("14032027"), Some((2027, 3, 14)));
        assert_eq!(parse_date("03/14/2027"), Some((2027, 3, 14)));
        assert_eq!(parse_date("14/03/2027"), Some((2027, 3, 14)));
        assert_eq!(parse_date("03/04/2027"), None, "ambiguous");
        assert_eq!(parse_dates("03/04/2027").len(), 2);
        assert_eq!(parse_date("31/02/2027"), None);
        assert_eq!(parse_date("hello"), None);
    }

    #[test]
    fn month_first_and_day_first_fields() {
        let month_first = order_from_segments(&["Month".into(), "Day".into(), "Year".into()]).unwrap();
        let day_first = order_from_segments(&["Day".into(), "Month".into(), "Year, ".into()]).unwrap();
        let d = (2027, 3, 14);
        assert_eq!(date_keys(&month_first, d), "03142027");
        assert_eq!(date_keys(&day_first, d), "14032027");
        assert_eq!(order_from_format("dd/mm/yyyy"), Some(day_first.clone()));
        assert_eq!(order_from_format("mm/dd/yyyy"), Some(month_first));
        assert_eq!(order_from_format("hello"), None);
        assert_eq!(order_from_segments(&["Day".into(), "Month".into()]), None);
    }

    #[test]
    fn wrong_date_in_the_field_is_caught_and_the_value_stays_out_of_the_log() {
        // typed 14032027 into a month-first field: the field holds 12/03/2027
        let e = check_typed("2027-03-14", true, "12/03/2027").unwrap_err();
        assert!(!public(&e).contains("12/03"), "{e}");
        assert!(full(&e).contains("12/03/2027"));
        assert!(check_typed("2027-03-14", true, "03/14/2027").is_ok());
        assert!(check_typed("2027-03-14", true, "14/03/2027").is_ok());
        assert!(check_typed("14 March 2027", false, "14/03/2027").is_ok());
    }

    #[test]
    fn text_readback_only_complains_about_a_replace_that_did_not_take() {
        assert!(check_typed("hello", true, "hello").is_ok());
        assert!(check_typed("hello", true, "Hello  ").is_ok());
        assert!(check_typed("hello", true, "goodbye").is_err());
        assert!(check_typed("hello", false, "goodbye hello").is_ok());
        assert!(check_typed("hello", false, "something else").is_ok(), "an append cannot be judged from the value");
        assert!(check_typed("hello", true, "").is_ok(), "unreadable");
    }
}
