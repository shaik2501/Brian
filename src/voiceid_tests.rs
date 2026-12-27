use super::*;

#[test]
fn the_fft_agrees_with_the_plain_sum() {
    let x: Vec<f64> = (0..64).map(|i| (i as f64 * 0.7).sin() + 0.25 * (i % 5) as f64).collect();
    let (mut re, mut im) = (x.clone(), vec![0.0; 64]);
    fft(&mut re, &mut im);
    for k in 0..64 {
        let (mut a, mut b) = (0.0, 0.0);
        for (n, v) in x.iter().enumerate() {
            let w = -2.0 * std::f64::consts::PI * (k * n) as f64 / 64.0;
            a += v * w.cos();
            b += v * w.sin();
        }
        assert!((re[k] - a).abs() < 1e-9 && (im[k] - b).abs() < 1e-9, "bin {k}");
    }
}

/// A chirp and a tone. The expected numbers are from the Python script the model was tried with.
#[test]
fn the_filter_bank_agrees_with_python() {
    let s: Vec<f32> = (0..8000)
        .map(|i| {
            let t = i as f64 / 16000.0;
            (0.3 * (2.0 * std::f64::consts::PI * (200.0 * t + 1500.0 * t * t)).sin() + 0.05 * (2.0 * std::f64::consts::PI * 3100.0 * t).sin()) as f32
        })
        .collect();
    let (frames, f) = fbank(&s);
    assert_eq!((frames, f.len()), (48, 48 * 80));
    for (frame, bin, want) in [(0, 0, -0.77838f32), (0, 40, -2.1465), (10, 20, 0.15168), (25, 60, 0.41821), (40, 10, -2.40084), (47, 79, 1.56854)] {
        let got = f[frame * 80 + bin];
        assert!((got - want).abs() < 0.002, "{frame},{bin}: {got} not {want}");
    }
    assert_eq!(fbank(&s[..399]).0, 0);
    assert!(fbank(&[0.0; 4000]).1.iter().all(|x| x.is_finite()));
}

fn tone(secs: f32, level: f32) -> Vec<f32> {
    (0..(secs * 16000.0) as usize).map(|i| level * (i as f32 * 0.2).sin()).collect()
}

#[test]
fn a_take_must_be_loud_enough_clean_and_long_enough() {
    assert_eq!(take_ok(&tone(2.0, 0.3)), Ok(()));
    assert!(take_ok(&[]).unwrap_err().contains("quiet"));
    assert!(take_ok(&tone(2.0, 0.005)).unwrap_err().contains("quiet"));
    assert!(take_ok(&tone(0.8, 0.3)).unwrap_err().contains("short"));
    let mut padded = vec![0.0; 16000];
    padded.extend(tone(0.8, 0.3));
    padded.extend(vec![0.0; 16000]);
    assert!(take_ok(&padded).unwrap_err().contains("short"), "the quiet ends do not count");
    let clipped: Vec<f32> = tone(2.0, 3.0).iter().map(|x| x.clamp(-1.0, 1.0)).collect();
    assert!(take_ok(&clipped).unwrap_err().contains("loud"));
}

/// 256 numbers: mostly the shared direction, `own` of direction `i + 1`.
fn take(i: usize, own: f32) -> Vec<f32> {
    let mut v = vec![0.0; 256];
    v[0] = 1.0;
    v[i + 1] = own;
    unit(v).unwrap()
}

fn other(i: usize) -> Vec<f32> {
    let mut v = vec![0.0; 256];
    v[100 + i] = 1.0;
    v
}

#[test]
fn the_odd_take_is_picked_out() {
    let mut takes: Vec<_> = (0..5).map(|i| take(i, 0.5)).collect();
    let good = Print::from_takes(takes.clone()).unwrap();
    assert!((cosine(&good.mean(), &good.mean()) - 1.0).abs() < 1e-5);
    assert!(good.self_score() > 0.8);
    takes[3] = other(0);
    assert_eq!(Print::from_takes(takes.clone()), Err(3));
    takes[3] = vec![f32::NAN; 256];
    assert!(Print::from_takes(takes).is_err());
    assert_eq!(Print::from_takes(vec![take(0, 0.1), take(1, 0.1)]), Err(2));
}

#[test]
fn the_bar_follows_the_users_own_takes_within_limits() {
    let alike = Print { takes: vec![take(0, 0.0); 5] };
    assert!((bar(&alike, "normal") - 0.50).abs() < 1e-6, "never above");
    assert!((bar(&alike, "relaxed") - 0.43).abs() < 1e-6);
    assert!((bar(&alike, "strict") - 0.57).abs() < 1e-6);
    assert!((bar(&alike, "?") - 0.50).abs() < 1e-6);
    let unlike = Print { takes: (0..3).map(other).collect() };
    assert!((bar(&unlike, "normal") - 0.35).abs() < 1e-6, "never below");
    let between = Print { takes: (0..5).map(|i| take(i, 1.0)).collect() };
    let want = between.self_score() - 0.25;
    assert!(want > 0.35 && want < 0.50 && (bar(&between, "normal") - want).abs() < 1e-6, "{want}");
}

#[test]
fn judging_at_the_edges() {
    assert_eq!(judge(0.5, 2.0, 0.5), Who::Me);
    assert_eq!(judge(0.499, 2.0, 0.5), Who::Unsure);
    assert_eq!(judge(0.381, 2.0, 0.5), Who::Unsure);
    assert_eq!(judge(0.379, 2.0, 0.5), Who::NotMe);
    assert_eq!(judge(0.451, 0.9, 0.5), Who::Me, "short speech");
    assert_eq!(judge(0.451, 1.0, 0.5), Who::Unsure);
    assert_eq!(judge(0.331, 0.9, 0.5), Who::Unsure);
    assert_eq!(judge(0.329, 0.9, 0.5), Who::NotMe);
    assert_eq!(judge(f32::NAN, 2.0, 0.5), Who::NotMe);
    assert!(sure(0.551, 0.5));
    assert!(!sure(0.549, 0.5) && !sure(0.5, 0.5) && !sure(f32::NAN, 0.5));
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("brian-voice-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_saved_voice_comes_back_and_damaged_files_are_refused() {
    let d = folder("store");
    let p = d.join("my_voice.dat");
    let print = Print::from_takes((0..5).map(|i| take(i, 0.5)).collect()).unwrap();
    Print::forget_at(&p).unwrap();
    assert!(Print::load_at(&p).is_err());
    print.save_at(&p).unwrap();
    print.save_at(&p).unwrap();
    assert_eq!(Print::load_at(&p).unwrap(), print);
    let raw = std::fs::read(&p).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("takes"), "protected");

    let write = |json: String| std::fs::write(&p, crate::mcp::vault::protect(json.as_bytes()).unwrap()).unwrap();
    let stored = |version: u32, model: &str, takes: Vec<Vec<f32>>| serde_json::to_string(&Stored { version, model: model.into(), takes }).unwrap();
    for bad in [
        stored(2, MODEL_ID, print.takes.clone()),
        stored(1, "another", print.takes.clone()),
        stored(1, MODEL_ID, print.takes[..2].to_vec()),
        stored(1, MODEL_ID, vec![vec![1.0; 255]; 3]),
        stored(1, MODEL_ID, vec![vec![0.0; 256]; 3]),
        stored(1, MODEL_ID, vec![vec![f32::NAN; 256]; 3]),
        stored(1, MODEL_ID, vec![vec![1.0; 256]; 3]).replace("1.0", "1e39"),
        "{}".into(),
    ] {
        write(bad);
        assert!(Print::load_at(&p).is_err());
    }
    for bad in [Vec::new(), b"not a voice".to_vec(), raw[..raw.len() / 2].to_vec()] {
        std::fs::write(&p, bad).unwrap();
        assert!(Print::load_at(&p).is_err());
    }
    Print::forget_at(&p).unwrap();
    assert!(!p.exists());
    Print::forget_at(&p).unwrap();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_change_is_noticed() {
    let before = generation();
    changed();
    assert!(generation() > before);
}

// ---------------------------------------------------------------- with the real model

pub(crate) const MODEL: &str = r"D:\Brian\tools\speaker\voxceleb_resnet34.onnx";
pub(crate) const WAVS: &str = r"E:\tmp\brian-voiceid\wav";
const VOICES: [&str; 9] = ["onyx", "adam", "liam", "michael", "daniel", "george", "heart", "bella", "emma"];

fn floats(p: &str) -> Vec<f32> {
    std::fs::read(p).unwrap().chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
}

/// Needs the .f32 (sound) and .emb (Python's numbers) files made next to the wavs.
#[test]
#[ignore]
fn real_model_agrees_with_python() {
    let mut m = VoiceId::load_from(Path::new(MODEL)).unwrap();
    assert!(m.embed(&[0.0; 16000]).is_err() && m.embed(&[0.1; 399]).is_err() && m.embed(&[f32::NAN; 800]).is_err());
    let mut worst = 1.0f32;
    for v in VOICES {
        for i in 0..9 {
            let at = format!(r"E:\tmp\brian-voiceid\py\{v}-{i}");
            let got = m.embed(&floats(&format!("{at}.f32"))).unwrap();
            worst = worst.min(cosine(&got, &floats(&format!("{at}.emb"))));
        }
    }
    println!("worst likeness to Python's numbers: {worst:.6}");
    assert!(worst > 0.999);
}

/// The same path as listening: finish (trim, level), then from_wav. Run in release for the times.
#[test]
#[ignore]
fn real_model_table() {
    let mut m = VoiceId::load_from(Path::new(MODEL)).unwrap();
    let mut heard = |v: &str, i: usize| {
        let s = wav_samples(&std::fs::read(format!(r"{WAVS}\{v}-{i}.wav")).unwrap()).unwrap();
        let wav = crate::audio::Recorder::finish(s).unwrap();
        let t = std::time::Instant::now();
        let samples = wav_samples(&wav).unwrap();
        let secs = speech_secs(&samples);
        let e = m.from_wav(&wav).unwrap();
        (e, secs, t.elapsed().as_secs_f64() * 1000.0, take_ok(&samples))
    };
    let mut prints = Vec::new();
    for v in VOICES {
        let takes: Vec<_> = (0..5).map(|i| heard(v, i)).collect();
        takes.iter().for_each(|t| assert_eq!(t.3, Ok(()), "{v}"));
        let p = Print::from_takes(takes.into_iter().map(|t| t.0).collect()).unwrap();
        prints.push(p);
    }
    let tests: Vec<Vec<_>> = VOICES.iter().map(|v| (5..9).map(|i| heard(v, i)).collect()).collect();
    for strictness in ["relaxed", "normal", "strict"] {
        let (mut mine, mut mine_total, mut mine_sure, mut theirs, mut theirs_unsure, mut theirs_total) = (0, 0, 0, 0, 0, 0);
        println!("== {strictness}");
        for (o, p) in prints.iter().enumerate() {
            let (mean, b) = (p.mean(), bar(p, strictness));
            let (mut same, mut other) = (Vec::new(), (-1.0f32, "", 0));
            for (s, said) in tests.iter().enumerate() {
                for (j, (e, secs, _, _)) in said.iter().enumerate() {
                    let score = cosine(e, &mean);
                    let who = judge(score, *secs, b);
                    if s == o {
                        same.push(score);
                        mine_total += 1;
                        mine += (who == Who::Me) as u32;
                        mine_sure += sure(score, b) as u32;
                        if who != Who::Me {
                            println!("  own sentence refused: {} #{} {score:.2} {secs:.1} s {who:?}", VOICES[o], j + 5);
                        }
                    } else {
                        theirs_total += 1;
                        theirs_unsure += (who == Who::Unsure) as u32;
                        if who == Who::Me {
                            theirs += 1;
                            println!("  OTHER VOICE PASSES: {} as {} #{} {score:.2} (bar {:.2}, sure {})", VOICES[s], VOICES[o], j + 5, bar_for(*secs, b), sure(score, b));
                        }
                        if score > other.0 {
                            other = (score, VOICES[s], j + 5);
                        }
                    }
                }
            }
            let min = same.iter().cloned().fold(1.0f32, f32::min);
            println!("{:8} self {:.2} bar {b:.2} | own min {min:.2} mean {:.2} | best other {:.2} ({} #{})", VOICES[o], p.self_score(), same.iter().sum::<f32>() / same.len() as f32, other.0, other.1, other.2);
        }
        println!("own accepted {mine}/{mine_total} (sure {mine_sure}); others accepted {theirs}/{theirs_total}, unsure {theirs_unsure}");
    }
    let mut ms: Vec<(f64, f32)> = tests.iter().flatten().map(|t| (t.2, t.1)).collect();
    ms.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lens = (ms.iter().map(|x| x.1).fold(99.0f32, f32::min), ms.iter().map(|x| x.1).fold(0.0f32, f32::max));
    println!("ms per check: median {:.0}, min {:.0}, max {:.0}; speech {:.1} to {:.1} s", ms[ms.len() / 2].0, ms[0].0, ms[ms.len() - 1].0, lens.0, lens.1);
}
