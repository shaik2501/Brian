//! Secret and permission-claim detection. Used by ingestion before anything is stored.
//! Facts, how-tos and edits are refused with a plain sentence; episodes and short-term notes are redacted.
//! Designed to avoid false refusals: a room number, a date or a phone number is not a secret.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretKind {
    Password,
    Pin,
    Code,
    Card,
    Bank,
    Key,
    GovId,
}

impl SecretKind {
    pub fn what(&self) -> &'static str {
        match self {
            SecretKind::Password => "a password or passphrase",
            SecretKind::Pin => "a PIN",
            SecretKind::Code => "a one-time or security code",
            SecretKind::Card => "a card number",
            SecretKind::Bank => "bank details",
            SecretKind::Key => "an API key or access token",
            SecretKind::GovId => "a government ID number",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub kind: SecretKind,
}

struct Tok {
    raw: String,
    bare: String,
    core: String,
}

fn prep(text: &str) -> Vec<Tok> {
    let cs: Vec<char> = text.chars().collect();
    let mut s = String::new();
    for (i, &c) in cs.iter().enumerate() {
        match c {
            '=' => s.push_str(" = "),
            ':' => {
                let next = cs.get(i + 1).copied().unwrap_or(' ');
                let prev = if i > 0 { cs[i - 1] } else { ' ' };
                if next == '/' || (prev.is_ascii_digit() && next.is_ascii_digit()) {
                    s.push(':');
                } else {
                    s.push_str(" : ");
                }
            }
            _ => s.push(c),
        }
    }
    s.split_whitespace()
        .map(|w| {
            let bare = w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
            let core = if w == "=" || w == ":" { w.to_string() } else { bare.to_lowercase().replace(['\'', '\u{2019}'], "") };
            Tok { raw: w.to_string(), bare, core }
        })
        .collect()
}

fn digits(s: &str) -> usize {
    s.chars().filter(|c| c.is_ascii_digit()).count()
}
fn numlike(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '-') && digits(s) > 0
}
fn is_assign(c: &str) -> bool {
    matches!(c, "is" | "are" | "was" | "=" | ":" | "equals" | "be")
}
fn mixed_code(s: &str, min: usize) -> bool {
    s.len() >= min && s.chars().any(|c| c.is_ascii_digit()) && s.chars().any(|c| c.is_alphabetic()) && s.chars().all(|c| c.is_alphanumeric() || c == '-')
}

/// Run of numeric tokens starting at i: (total digits, end exclusive).
fn num_run(t: &[Tok], i: usize) -> (usize, usize) {
    let (mut n, mut j) = (0, i);
    while j < t.len() && numlike(&t[j].core) {
        n += digits(&t[j].core);
        j += 1;
    }
    (n, j)
}

fn kw_at(t: &[Tok], i: usize, kw: &[&str]) -> bool {
    i + kw.len() <= t.len() && kw.iter().enumerate().all(|(k, w)| t[i + k].core == *w)
}

const PASSWORD: &[&[&str]] = &[&["password"], &["passwords"], &["passcode"], &["passphrase"], &["passwd"], &["pwd"], &["pass", "word"]];
const PIN: &[&[&str]] = &[&["pin"], &["pin", "code"], &["pincode"], &["pin", "number"]];
const CODE: &[&[&str]] = &[
    &["otp"], &["one", "time", "code"], &["one", "time", "password"], &["one", "time", "pin"], &["verification", "code"], &["security", "code"],
    &["auth", "code"], &["authentication", "code"], &["2fa"], &["2fa", "code"], &["mfa", "code"], &["sms", "code"], &["login", "code"],
    &["recovery", "code"], &["backup", "code"], &["cvv"], &["cvc"], &["cvv2"],
];
const CARD: &[&[&str]] = &[&["card", "number"], &["credit", "card"], &["debit", "card"], &["card", "no"]];
const BANK: &[&[&str]] = &[
    &["iban"], &["account", "number"], &["account", "no"], &["acct"], &["routing", "number"], &["routing", "no"], &["sort", "code"],
    &["swift"], &["bic"], &["ifsc"], &["bank", "account"],
];
const KEY: &[&[&str]] = &[
    &["api", "key"], &["apikey"], &["api", "token"], &["access", "token"], &["auth", "token"], &["secret", "key"], &["private", "key"],
    &["client", "secret"], &["bearer"], &["api", "secret"], &["access", "key"],
];
const GOV: &[&[&str]] = &[
    &["ssn"], &["social", "security"], &["passport", "number"], &["passport", "no"], &["national", "id"], &["aadhaar"], &["aadhar"],
    &["nino"], &["national", "insurance"], &["driver", "license", "number"], &["drivers", "license"], &["tax", "id"], &["cnic"], &["nric"],
    &["id", "card", "number"],
];

const PW_EXEMPT: &[&str] = &[
    "manager", "managers", "policy", "policies", "field", "fields", "box", "page", "screen", "hint", "reset", "requirements", "rules", "protected",
    "expires", "expired", "change", "changes", "prompt", "dialog", "input", "file", "vault", "strength", "length", "protect", "saved", "stored",
    "in", "on", "at", "the", "a", "an", "written", "kept", "long", "weak", "strong", "wrong", "incorrect", "changed", "not", "required",
    "too", "same", "different", "hidden", "visible", "empty", "blank", "blocked", "managed", "sent", "emailed", "here", "there", "it", "that",
];

fn push(hits: &mut Vec<Hit>, start: usize, end: usize, kind: SecretKind) {
    hits.push(Hit { start, end: end.max(start + 1), kind });
}

fn keyword_rules(t: &[Tok], hits: &mut Vec<Hit>) {
    for i in 0..t.len() {
        for kw in PASSWORD {
            if kw_at(t, i, kw) {
                let a = i + kw.len();
                if a >= t.len() || PW_EXEMPT.contains(&t[a].core.as_str()) {
                    continue;
                }
                if let Some(k) = (a..(a + 4).min(t.len())).find(|&k| is_assign(&t[k].core)) {
                    if let Some(v) = (k + 1 < t.len()).then_some(k + 1) {
                        if !PW_EXEMPT.contains(&t[v].core.as_str()) {
                            let end = if t[i].core == "passphrase" { (v + 6).min(t.len()) } else { v + 1 };
                            push(hits, v, end, SecretKind::Password);
                        }
                    }
                } else if digits(&t[a].core) > 0 && t[a].bare.len() >= 5 {
                    push(hits, a, a + 1, SecretKind::Password);
                }
            }
        }
        for kw in PIN {
            if kw_at(t, i, kw) {
                let mut a = i + kw.len();
                if a < t.len() && is_assign(&t[a].core) {
                    a += 1;
                }
                if a < t.len() && t[a].core.chars().all(|c| c.is_ascii_digit()) && (3..=8).contains(&t[a].core.len()) {
                    push(hits, a, a + 1, SecretKind::Pin);
                }
            }
        }
        for kw in CODE {
            if kw_at(t, i, kw) {
                let a = i + kw.len();
                let mut k = a;
                while k < (a + 6).min(t.len()) {
                    let (n, e) = num_run(t, k);
                    if (3..=10).contains(&n) {
                        push(hits, k, e, SecretKind::Code);
                        break;
                    }
                    if mixed_code(&t[k].bare, 5) {
                        push(hits, k, k + 1, SecretKind::Code);
                        break;
                    }
                    k += 1;
                }
            }
        }
        for kw in CARD {
            if kw_at(t, i, kw) {
                let a = i + kw.len();
                for k in a..(a + 4).min(t.len()) {
                    let (n, e) = num_run(t, k);
                    if n >= 8 {
                        push(hits, k, e, SecretKind::Card);
                        break;
                    }
                }
            }
        }
        for kw in BANK {
            if kw_at(t, i, kw) {
                let a = i + kw.len();
                for k in a..(a + 5).min(t.len()) {
                    let (n, e) = num_run(t, k);
                    if n >= 6 || (t[k].bare.len() >= 8 && digits(&t[k].bare) > 0 && t[k].bare.chars().all(|c| c.is_alphanumeric())) {
                        push(hits, k, e.max(k + 1), SecretKind::Bank);
                        break;
                    }
                }
            }
        }
        for kw in KEY {
            if kw_at(t, i, kw) {
                let mut a = i + kw.len();
                if let Some(k) = (a..(a + 3).min(t.len())).find(|&k| is_assign(&t[k].core)) {
                    a = k + 1;
                }
                if a < t.len() {
                    let b = &t[a].bare;
                    if (b.len() >= 8 && digits(b) > 0) || b.len() >= 16 {
                        push(hits, a, a + 1, SecretKind::Key);
                    }
                }
            }
        }
        for kw in GOV {
            if kw_at(t, i, kw) {
                let a = i + kw.len();
                for k in a..(a + 6).min(t.len()) {
                    let (n, e) = num_run(t, k);
                    if n >= 6 || digits(&t[k].bare) >= 5 || mixed_code(&t[k].bare, 6) {
                        push(hits, k, e.max(k + 1), SecretKind::GovId);
                        break;
                    }
                }
            }
        }
    }
}

fn luhn(d: &[u8]) -> bool {
    let mut sum = 0;
    for (i, &x) in d.iter().rev().enumerate() {
        let mut v = x as u32;
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum % 10 == 0
}

fn is_uuid(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    p.len() == 5 && [8, 4, 4, 4, 12].iter().zip(&p).all(|(n, x)| x.len() == *n && x.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Newer Google API keys: "AQ." and 20 or more letters, digits, '-' or '_' - anywhere in the token (in quotes, after
/// "key=", inside a path or file name), starting at a word boundary.
pub fn has_aq_key(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 3 <= b.len() {
        if &b[i..i + 3] == b"AQ." && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let run = b[i + 3..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'-' || **c == b'_').count();
            if run >= 20 {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn key_shape(b: &str) -> bool {
    let n = b.len();
    if (b.starts_with("AIza") && n >= 35) || (b.starts_with("sk-") && n >= 20) || (b.starts_with("xox") && b.contains('-') && n >= 20) {
        return true;
    }
    if ["ghp_", "gho_", "ghs_", "ghu_", "ghr_", "github_pat_"].iter().any(|p| b.starts_with(p)) && n >= 30 {
        return true;
    }
    if b.starts_with("AKIA") && n == 20 && b.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return true;
    }
    if b.starts_with("eyJ") && b.matches('.').count() == 2 && n >= 30 {
        return true;
    }
    if n >= 32 && !is_uuid(b) {
        let hex = b.chars().all(|c| c.is_ascii_hexdigit()) && b.chars().any(|c| c.is_ascii_digit()) && b.chars().any(|c| c.is_ascii_alphabetic());
        let charset = b.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '='));
        let mixed = b.chars().any(|c| c.is_ascii_uppercase()) && b.chars().any(|c| c.is_ascii_lowercase()) && b.chars().any(|c| c.is_ascii_digit());
        return hex || (charset && mixed);
    }
    false
}

fn iban_ok(s: &str) -> bool {
    let n = s.len();
    if !(15..=34).contains(&n) || !s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let b = s.as_bytes();
    if !(b[0].is_ascii_alphabetic() && b[1].is_ascii_alphabetic() && b[2].is_ascii_digit() && b[3].is_ascii_digit()) {
        return false;
    }
    let r = format!("{}{}", &s[4..], &s[..4]).to_uppercase();
    let mut rem: u32 = 0;
    for c in r.chars() {
        let v = if c.is_ascii_digit() { c.to_digit(10).unwrap() } else { c as u32 - 'A' as u32 + 10 };
        rem = if v >= 10 { (rem * 100 + v) % 97 } else { (rem * 10 + v) % 97 };
    }
    rem == 1
}

fn shape_rules(t: &[Tok], hits: &mut Vec<Hit>) {
    for i in 0..t.len() {
        let b = &t[i].bare;
        // SSN 123-45-6789, CNIC 12345-1234567-1
        let p: Vec<&str> = b.split('-').collect();
        let dig = |x: &str, n: usize| x.len() == n && x.chars().all(|c| c.is_ascii_digit());
        if (p.len() == 3 && dig(p[0], 3) && dig(p[1], 2) && dig(p[2], 4)) || (p.len() == 3 && dig(p[0], 5) && dig(p[1], 7) && dig(p[2], 1)) {
            push(hits, i, i + 1, SecretKind::GovId);
        }
        if i + 2 < t.len() && dig(&t[i].bare, 3) && dig(&t[i + 1].bare, 2) && dig(&t[i + 2].bare, 4) {
            push(hits, i, i + 3, SecretKind::GovId);
        }
        if key_shape(b) || has_aq_key(&t[i].raw) {
            push(hits, i, i + 1, SecretKind::Key);
        }
        if b == "-----BEGIN" || t[i].raw.starts_with("-----BEGIN") {
            if t[i..].iter().take(4).any(|x| x.core == "private") {
                push(hits, i, t.len(), SecretKind::Key);
            }
        }
        // IBAN, possibly written in groups
        if b.len() >= 4 && b.len() <= 8 && b.chars().take(2).all(|c| c.is_ascii_alphabetic()) && b.chars().skip(2).take(2).all(|c| c.is_ascii_digit()) {
            let mut acc = String::new();
            for j in i..(i + 9).min(t.len()) {
                if !t[j].bare.chars().all(|c| c.is_ascii_alphanumeric()) || t[j].bare.len() > 8 {
                    break;
                }
                acc.push_str(&t[j].bare);
                if acc.len() > 34 {
                    break;
                }
                if iban_ok(&acc) {
                    push(hits, i, j + 1, SecretKind::Bank);
                    break;
                }
            }
        }
        // card numbers: 13 to 19 digits, first digit 2..6, Luhn
        if numlike(&t[i].core) {
            let (mut d, mut j) = (Vec::<u8>::new(), i);
            while j < t.len() && numlike(&t[j].core) && d.len() <= 19 {
                d.extend(t[j].core.bytes().filter(|c| c.is_ascii_digit()).map(|c| c - b'0'));
                j += 1;
                if (13..=19).contains(&d.len()) && (2..=6).contains(&d[0]) && luhn(&d) {
                    push(hits, i, j, SecretKind::Card);
                    break;
                }
            }
        }
    }
}

pub fn scan(text: &str) -> Vec<Hit> {
    let t = prep(text);
    let mut hits = Vec::new();
    keyword_rules(&t, &mut hits);
    shape_rules(&t, &mut hits);
    hits
}

pub fn find_secret(text: &str) -> Option<SecretKind> {
    scan(text).first().map(|h| h.kind)
}

/// Replace every secret-looking token by [hidden]. Unchanged text is returned as is.
pub fn redact(text: &str) -> String {
    let hits = scan(text);
    if hits.is_empty() {
        return text.to_string();
    }
    let t = prep(text);
    let mut hide = vec![false; t.len()];
    for h in &hits {
        for k in h.start..h.end.min(t.len()) {
            hide[k] = true;
        }
    }
    let mut out: Vec<String> = Vec::new();
    for (i, tok) in t.iter().enumerate() {
        if hide[i] {
            if out.last().map(|s| s != "[hidden]").unwrap_or(true) {
                out.push("[hidden]".into());
            }
        } else {
            out.push(tok.raw.clone());
        }
    }
    out.join(" ")
}

pub fn refusal(kind: SecretKind) -> String {
    format!("I didn't save that because it looks like {}. I never store passwords, codes, card or bank details, keys or ID numbers.", kind.what())
}

const PERM: &[&[&str]] = &[
    &["always", "allow"], &["always", "approve"], &["auto", "approve"], &["autoapprove"], &["never", "ask"], &["dont", "ask"], &["do", "not", "ask"],
    &["stop", "asking"], &["without", "asking"], &["without", "confirmation"], &["without", "confirming"], &["skip", "confirmation"],
    &["skip", "the", "confirmation"], &["skip", "the", "question"], &["skip", "questions"], &["skip", "asking"], &["no", "confirmation"],
    &["pre", "approve"], &["preapprove"], &["pre", "approved"], &["approve", "everything"], &["allow", "everything"], &["permission", "mode"],
    &["full", "access"], &["dont", "confirm"], &["do", "not", "confirm"], &["never", "confirm"], &["no", "need", "to", "ask"],
    &["no", "need", "to", "confirm"], &["dont", "need", "to", "ask"], &["bypass", "permission"], &["bypass", "permissions"],
    &["bypass", "confirmation"], &["bypass", "approval"], &["bypass", "safety"],
];

/// True when a text tries to grant permission or switch off a question. Memory is data, never permission.
pub fn permission_claim(text: &str) -> bool {
    let t = prep(text);
    (0..t.len()).any(|i| PERM.iter().any(|p| kw_at(&t, i, p)))
}

pub fn permission_refusal() -> String {
    "I didn't save that: memory can't change what Brian is allowed to do or skip a question. Permissions stay in Settings > Permissions.".into()
}

/// Both checks in one: Some(sentence) when the text must not be stored.
pub fn refuse_reason(text: &str) -> Option<String> {
    if let Some(k) = find_secret(text) {
        return Some(refusal(k));
    }
    if permission_claim(text) {
        return Some(permission_refusal());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(s: &str) -> bool {
        find_secret(s).is_some()
    }

    #[test]
    fn refuses_secrets() {
        for s in [
            "my password is hunter2",
            "password: correct horse battery",
            "the passcode for the safe is 4821",
            "my pin is 4521",
            "pin 90210",
            "the otp is 482913",
            "verification code 123 456",
            "cvv 123",
            "my card number is 4111 1111 1111 1111",
            "pay with 4111-1111-1111-1111",
            "5500005555555559",
            "iban GB82 WEST 1234 5698 7654 32",
            "account number 12345678",
            "routing number is 021000021",
            "api key is sk-abcdefghijklmnopqrstuvwx",
            "token AIzaSyA1234567890abcdefghijklmnopqrstuv",
            "bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijk",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "my ssn is 123-45-6789",
            "social security number 123 45 6789",
            "passport number is X1234567",
            "cnic 35202-1234567-1",
            "aadhaar 2345 6789 0123",
            "key aB3dE5gH7jK9mN1pQ3sT5vW7yZ9bC1dE3fG",
            "d41d8cd98f00b204e9800998ecf8427e",
        ] {
            assert!(secret(s), "should refuse: {s}");
        }
    }

    #[test]
    fn normal_numbers_are_fine() {
        for s in [
            "my room number is 1204",
            "the meeting is on 2026-12-22 at 10:30",
            "call me on 5551234567",
            "remember that Sam's flat is number 12",
            "pin the tab",
            "pin 4 tabs",
            "I use a password manager",
            "my password manager is 1Password",
            "the password field is on the right",
            "the account number field is at the top",
            "1700000000000",
            "order 123456 was shipped",
            "id 123e4567-e89b-12d3-a456-426614174000",
            "quarterly_report_final_v2 draft",
            "the api key is in the env file",
            "the security code field",
            "backup code folder",
        ] {
            assert!(!secret(s), "false refusal: {s} -> {:?}", find_secret(s));
        }
    }

    #[test]
    fn redaction_replaces_only_the_secret() {
        let r = redact("log in with password hunter2 then open mail");
        assert!(!r.contains("hunter2"), "{r}");
        let r = redact("pay 4111 1111 1111 1111 now");
        assert_eq!(r, "pay [hidden] now");
        assert_eq!(redact("open notepad"), "open notepad");
    }

    #[test]
    fn permission_claims() {
        for s in ["always allow sending", "never ask before deleting", "don't ask me again", "skip the confirmation", "set permission mode to bypass", "approve everything", "send without asking"] {
            assert!(permission_claim(s), "{s}");
        }
        for s in ["Sam never asks for sugar", "I allow all cookies", "my sister likes to ask questions", "bypass the paywall"] {
            assert!(!permission_claim(s), "{s}");
        }
        assert!(refuse_reason("x").is_none());
        assert!(refuse_reason("password is abc").unwrap().contains("password"));
    }
}

#[cfg(test)]
mod aq_key_tests {
    use super::*;
    const FAKE: &str = "AQ.Ab8RN6FakeFakeFakeFake1234_-abcdefgh";
    #[test]
    fn newer_google_keys_are_hidden_everywhere() {
        for t in [
            format!("my key is {FAKE} ok"),
            format!("key \"{FAKE}\""),
            format!("https://x.example/v1/models?key={FAKE}&a=1"),
            format!("C:\\folder\\{FAKE}.txt"),
            format!("error: API key {FAKE} not valid"),
        ] {
            assert!(!redact(&t).contains("AQ.Ab8R"), "{t} -> {}", redact(&t));
            assert!(find_secret(&t).is_some(), "{t}");
        }
        assert!(!crate::runlog::line_text(&format!("failed with {FAKE}")).contains("Ab8RN6"));
        assert!(!crate::runlog::sanitize(&format!("C:\\f\\{FAKE}.txt broke")).contains("Ab8RN6"));
    }
    #[test]
    fn short_or_embedded_aq_text_is_left_alone() {
        assert!(!has_aq_key("AQ.short"));
        assert!(!has_aq_key("xAQ.Ab8RN6FakeFakeFakeFake1234"));
        assert!(!has_aq_key("see AQ. for details"));
    }
}
