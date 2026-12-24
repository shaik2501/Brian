//! Made-up names spoken by the voice on this computer (to memory, never to the speakers), heard by the real speech
//! server with and without the names in its prompt. Run with --ignored --nocapture.
use super::*;

const PROFILES: &[&str] = &["Orvin", "Devlin", "marlow finch", "Marlow Finch", "ivyplayers finch"];
const SCREEN: &[&str] = &["Karim Hadi", "Priya Sharma", "Tomas Verrin", "Fahim Qureshi", "Search", "New chat"];
const WINDOWS: &[&str] = &["Quarterly Report - Excel", "Antigravity"];
const APPS: &[&str] = &["whatsapp", "spotify", "visual studio code", "telegram", "obsidian", "discord", "notepad"];

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// (what is said, the name meant or "", it answers a question about the profiles)
const SAID: &[(&str, &str, bool)] = &[
    ("Marlow Finch, all small.", "marlow finch", true),
    ("Marlow Finch.", "marlow finch", true),
    ("Devlin.", "Devlin", true),
    ("Orvin please.", "Orvin", true),
    ("Ivy players finch.", "ivyplayers finch", true),
    ("The second one.", "Devlin", true),
    ("Open Chrome and choose the Marlow Finch profile with all small.", "marlow finch", false),
    ("Open the chat with Karim Hadi.", "Karim Hadi", false),
    ("Message Priya Sharma that I am running late.", "Priya Sharma", false),
    ("Call Tomas Verrin.", "Tomas Verrin", false),
    ("Open Fahim Qureshi.", "Fahim Qureshi", false),
    ("Open WhatsApp.", "whatsapp", false),
    ("Play some music on Spotify.", "spotify", false),
    ("Open Visual Studio Code.", "visual studio code", false),
    ("Switch to Antigravity.", "Antigravity", false),
    ("Open Obsidian and make a new note.", "obsidian", false),
    ("Open Telegram.", "telegram", false),
    ("Show me the quarterly report.", "Quarterly Report", false),
    ("Choose the Devlin profile.", "Devlin", false),
    // sentences with no name: none may appear
    ("What is the weather like tomorrow?", "", false),
    ("Scroll down a little and click the first link.", "", false),
    ("I think we should leave before the traffic gets bad.", "", false),
    ("Close this window.", "", false),
    ("Type hello and press enter.", "", false),
];

async fn ask(port: u16, wav: &[u8], prompt: &str) -> String {
    let part = reqwest::multipart::Part::bytes(wav.to_vec()).file_name("a.wav").mime_str("audio/wav").unwrap();
    let mut form = reqwest::multipart::Form::new().part("file", part).text("response_format", "json").text("temperature", "0.0").text("temperature_inc", "0.0").text("language", "en").text("prompt", prompt.to_string());
    if ON_CPU.load(Ordering::SeqCst) || !CARD_HERE.load(Ordering::SeqCst) {
        form = form.text("audio_ctx", audio_ctx(wav.len()).to_string()).text("beam_size", "1").text("best_of", "1");
    }
    let body = http().post(format!("http://127.0.0.1:{port}/inference")).multipart(form).timeout(Duration::from_secs(120)).send().await.unwrap().text().await.unwrap();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let t = v["text"].as_str().unwrap_or("").replace('\n', " ");
    clean(&t.split_whitespace().collect::<Vec<_>>().join(" "), wav_levels(wav).1)
}

/// What the answer matching did before: whole words, else close spelling of a short answer.
fn before_answer(heard: &str) -> String {
    let w = crate::soundlike::words(heard).join(" ");
    let mut hit: Vec<&str> = PROFILES.iter().copied().filter(|c| format!(" {w} ").contains(&format!(" {} ", c.to_lowercase()))).collect();
    if hit.len() > 1 {
        return "asks again".into();
    }
    if let Some(h) = hit.pop() {
        return h.into();
    }
    "to the model".into()
}

fn after_answer(heard: &str) -> String {
    match crate::choice::classify(heard, &s(PROFILES)) {
        crate::choice::Reply::Choice(i) => PROFILES[i].into(),
        crate::choice::Reply::Unsure(v) => format!("asks: {}", v.iter().map(|i| PROFILES[*i]).collect::<Vec<_>>().join(" / ")),
        _ => "to the model".into(),
    }
}

fn command(heard: &str) -> (String, String) {
    let screen: Vec<(usize, &str)> = SCREEN.iter().chain(PROFILES).enumerate().map(|(i, n)| (i + 1, *n)).collect();
    let all = crate::hearing::seen(&[], &screen, &[], &s(WINDOWS), &s(APPS));
    let w = format!(" {} ", crate::soundlike::words(heard).join(" "));
    let exact: Vec<&str> = all.iter().filter(|x| w.contains(&format!(" {} ", crate::soundlike::words(&x.name).join(" ")))).map(|x| x.name.as_str()).collect();
    let (_, guessed) = crate::hearing::hints(heard, &all, &[]);
    let before = if exact.is_empty() { "-".to_string() } else { exact.join(", ") };
    let mut after: Vec<String> = exact.iter().map(|x| x.to_string()).collect();
    after.extend(guessed.iter().map(|(h, r)| format!("'{h}' = {r}")));
    (before, if after.is_empty() { "-".into() } else { after.join(", ") })
}

#[test]
#[ignore]
fn made_up_names_through_the_real_speech_server() {
    let _g = tests::STATE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let lines: Vec<&str> = SAID.iter().map(|x| x.0).collect();
    let mut wavs = crate::tts::wavs_for_test(&lines);
    wavs.push(silence_wav(3.0));
    wavs.push(silence_wav(8.0));
    let names = crate::hearing::pick_names(&s(PROFILES), &s(SCREEN), &s(WINDOWS), &s(APPS));
    println!("names in the prompt ({}): {names:?}", names.len());
    let set = Settings::default();
    let t = Instant::now();
    start(&set);
    let port = crate::blocking::block_on(wait_ready()).unwrap();
    println!("server ready in {} ms, on the card: {}", t.elapsed().as_millis(), card_now());
    crate::blocking::block_on(async {
        for (i, wav) in wavs.iter().enumerate() {
            let (said, meant, answer) = SAID.get(i).copied().unwrap_or(("(silence)", "", false));
            let hint = if answer { s(PROFILES) } else { Vec::new() };
            let t = Instant::now();
            let before = ask(port, wav, &build_prompt(&hint, &[])).await;
            let t1 = t.elapsed().as_millis();
            let t = Instant::now();
            let after = ask(port, wav, &build_prompt(&hint, &names)).await;
            let t2 = t.elapsed().as_millis();
            let (pb, pa) = if answer { (before_answer(&before), after_answer(&after)) } else { let (b, _) = command(&before); (b, command(&after).1) };
            println!("| {said} | {meant} | {before} | {after} | {pb} | {pa} | {t1}/{t2} ms |");
        }
    });
    child_slot().lock().unwrap().take();
    *state().lock().unwrap() = State::NotStarted;
}
