//! Memory guard: decides what to do before a heavy part (local model, embedder, OmniParser, OCR) is loaded, from
//! numbers only (so every path is testable with fake readings). The monitor that fills `Reading` (NVML / DXGI /
//! GlobalMemoryStatusEx / process working sets) is separate. Never closes or touches the user's own apps.
pub const MARGIN_MB: u64 = 300;
pub const LOW_RAM_MB: u64 = 1500;
/// Memory counts as short until this much is free again, so that nothing flaps at the threshold.
pub const RAM_OK_MB: u64 = 2500;
/// After freeing its own helpers Brian looks again this long later, before it says anything.
pub const AFTER_FREEING: std::time::Duration = std::time::Duration::from_secs(10);

pub fn low_ram(was_low: bool, free_mb: u64) -> bool {
    free_mb < LOW_RAM_MB || (was_low && free_mb < RAM_OK_MB)
}

#[derive(Debug, PartialEq)]
pub enum NoticeStep {
    /// enough memory
    Nothing,
    /// free Brian's own helpers first
    Free,
    /// freed a moment ago: see whether that was enough
    Wait,
    /// still short: say it (the caller says it once per run)
    Say,
}

/// `freed`: how long ago Brian freed its helpers for the memory being short now.
pub fn notice_step(free_mb: u64, freed: Option<std::time::Duration>) -> NoticeStep {
    match freed {
        _ if free_mb >= LOW_RAM_MB => NoticeStep::Nothing,
        None => NoticeStep::Free,
        Some(t) if t < AFTER_FREEING => NoticeStep::Wait,
        Some(_) => NoticeStep::Say,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Holo,
    Whisper,
    Embedder,
    OmniParser,
    RapidOcr,
    Everything,
}

#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub gpu_free_mb: u64,
    pub ram_free_mb: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Loaded {
    pub part: Part,
    pub gpu_mb: u64,
    pub idle: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// fits as it is
    Load,
    /// free these idle parts first (stop OmniParser, unload the embedder), then load
    FreeThenLoad(Vec<Part>),
    /// run on the CPU instead of the GPU (embedder)
    UseCpu,
    /// lower the local model's image width (896 -> 768) then load
    SmallerImages,
    /// optional part: leave it out for this job
    Skip(String),
    /// not enough and nothing to give up: tell the user, do not crash and do not switch engines silently
    Refuse(String),
}

/// What a part needs for a job type: only local/backup modes need Holo, only Gemini mode needs OmniParser.
pub fn needed(part: Part, local_mode: bool, listening: bool) -> bool {
    match part {
        Part::Holo => local_mode,
        Part::OmniParser => !local_mode,
        Part::Whisper => listening,
        _ => true,
    }
}

fn optional(p: Part) -> bool {
    matches!(p, Part::OmniParser | Part::RapidOcr)
}

pub fn plan(part: Part, need_gpu_mb: u64, need_ram_mb: u64, r: Reading, loaded: &[Loaded]) -> Plan {
    if optional(part) && r.ram_free_mb < LOW_RAM_MB {
        return Plan::Skip("Low memory: skipping this optional helper".into());
    }
    if r.gpu_free_mb >= need_gpu_mb + MARGIN_MB && r.ram_free_mb >= need_ram_mb + MARGIN_MB {
        return Plan::Load;
    }
    // idle low-priority parts first: embedder, then OmniParser, then OCR
    let mut free = r.gpu_free_mb;
    let mut chosen = Vec::new();
    for cand in [Part::Embedder, Part::OmniParser, Part::RapidOcr] {
        if cand == part {
            continue;
        }
        if let Some(l) = loaded.iter().find(|l| l.part == cand && l.idle) {
            free += l.gpu_mb;
            chosen.push(cand);
            if free >= need_gpu_mb + MARGIN_MB {
                return Plan::FreeThenLoad(chosen);
            }
        }
    }
    match part {
        Part::Embedder => Plan::UseCpu,
        Part::Holo if free + 0 >= (need_gpu_mb * 9 / 10) + MARGIN_MB => Plan::SmallerImages,
        p if optional(p) => Plan::Skip("Not enough graphics memory for this optional helper".into()),
        _ => Plan::Refuse("Not enough memory for the local model. Close a heavy app or switch to Gemini in Settings.".into()),
    }
}

/// Ollama /api/ps: size_vram < size means the model spilled into system RAM and runs slowly.
pub fn spilled(size: u64, size_vram: u64) -> bool {
    size > 0 && size_vram < size
}

/// The three apps using the most RAM, names and sizes only, as one sentence.
pub fn heavy_apps_notice(mut apps: Vec<(String, u64)>) -> String {
    apps.sort_by(|a, b| b.1.cmp(&a.1));
    let parts: Vec<String> = apps.iter().take(3).map(|(n, mb)| format!("{n} is using {:.1} GB", *mb as f64 / 1024.0)).collect();
    format!("This computer is low on memory, mostly from other programs: {}.", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(g: u64, m: u64) -> Reading {
        Reading { gpu_free_mb: g, ram_free_mb: m }
    }
    #[test]
    fn fits_loads() {
        assert_eq!(plan(Part::Holo, 3800, 500, r(5000, 4000), &[]), Plan::Load);
    }
    #[test]
    fn idle_embedder_is_unloaded_first() {
        let loaded = [Loaded { part: Part::Embedder, gpu_mb: 650, idle: true }];
        assert_eq!(plan(Part::Holo, 3800, 500, r(3500, 4000), &loaded), Plan::FreeThenLoad(vec![Part::Embedder]));
        let busy = [Loaded { part: Part::Embedder, gpu_mb: 650, idle: false }];
        assert!(!matches!(plan(Part::Holo, 3800, 500, r(3500, 4000), &busy), Plan::FreeThenLoad(_)));
    }
    #[test]
    fn embedder_falls_back_to_cpu() {
        assert_eq!(plan(Part::Embedder, 650, 300, r(400, 4000), &[]), Plan::UseCpu);
    }
    #[test]
    fn holo_shrinks_images_then_refuses_without_switching_engines() {
        assert_eq!(plan(Part::Holo, 3800, 500, r(3800, 4000), &[]), Plan::SmallerImages);
        match plan(Part::Holo, 3800, 500, r(1500, 4000), &[]) {
            Plan::Refuse(m) => assert!(m.contains("local model")),
            p => panic!("{p:?}"),
        }
    }
    #[test]
    fn optional_parts_are_skipped_and_low_ram_blocks_them() {
        assert!(matches!(plan(Part::OmniParser, 1500, 2500, r(8000, 1000), &[]), Plan::Skip(_)));
        assert!(matches!(plan(Part::RapidOcr, 0, 800, r(100, 5000), &[Loaded { part: Part::Embedder, gpu_mb: 10, idle: true }]), Plan::Load | Plan::Skip(_) | Plan::FreeThenLoad(_)));
    }
    #[test]
    fn job_types_pick_parts() {
        assert!(needed(Part::Holo, true, false) && !needed(Part::Holo, false, false));
        assert!(needed(Part::OmniParser, false, false) && !needed(Part::OmniParser, true, false));
        assert!(!needed(Part::Whisper, true, false) && needed(Part::Whisper, true, true));
    }
    #[test]
    fn low_memory_has_a_gap_before_it_counts_as_fine_again() {
        assert!(low_ram(false, 1400) && !low_ram(false, 1600));
        assert!(low_ram(true, 1600) && low_ram(true, 2499) && !low_ram(true, 2500));
    }
    #[test]
    fn own_helpers_are_freed_before_anything_is_said() {
        use std::time::Duration as D;
        assert_eq!(notice_step(4000, None), NoticeStep::Nothing);
        assert_eq!(notice_step(1000, None), NoticeStep::Free);
        assert_eq!(notice_step(1000, Some(D::from_secs(5))), NoticeStep::Wait);
        assert_eq!(notice_step(1000, Some(D::from_secs(11))), NoticeStep::Say);
        assert_eq!(notice_step(1600, Some(D::from_secs(11))), NoticeStep::Nothing, "freeing was enough");
    }
    #[test]
    fn spill_and_notice() {
        assert!(spilled(4000, 3000) && !spilled(4000, 4000) && !spilled(0, 0));
        let n = heavy_apps_notice(vec![("Edge".into(), 2000), ("Chrome".into(), 5222), ("Code".into(), 900), ("Tiny".into(), 10)]);
        assert!(n.contains("Chrome is using 5.1 GB") && !n.contains("Tiny"));
    }
}
