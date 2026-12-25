//! The helper programs Brian starts (Ollama, whisper-server, ...): they end with Brian, also after a crash or a kill,
//! because each sits in a kill-on-close job object; and they are written down, so that one left over anyway is ended at
//! the next start. A program Brian did not start is never touched.
use serde::{Deserialize, Serialize};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::*;

/// A job object whose processes (and theirs) are killed when the last handle closes, so also when Brian dies.
pub struct Job(isize);

impl Job {
    pub fn new() -> Option<Job> {
        Job::with(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
    }
    /// Holds only the processes added to it: what they start is outside, and lives on.
    fn alone() -> Option<Job> {
        Job::with(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK)
    }
    fn with(limits: JOB_OBJECT_LIMIT) -> Option<Job> {
        unsafe {
            let j = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = limits;
            let job = Job(j.0 as isize);
            SetInformationJobObject(j, JobObjectExtendedLimitInformation, &info as *const _ as *const std::ffi::c_void, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32).ok()?;
            Some(job)
        }
    }
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }
    pub fn add(&self, child: &Child) -> bool {
        unsafe { AssignProcessToJobObject(self.handle(), HANDLE(child.as_raw_handle() as *mut _)).is_ok() }
    }
    fn terminate(&self) {
        let _ = unsafe { TerminateJobObject(self.handle(), 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle()) };
    }
}

/// One helper with a job of its own: stopping it also stops what it started (Ollama's llama-server).
pub struct Helper {
    child: Child,
    job: Option<Job>,
}

impl Helper {
    pub fn adopt(child: Child, exe: &str) -> Helper {
        let job = Job::new().filter(|j| j.add(&child));
        if job.is_none() {
            crate::runlog::line("a helper could not be tied to Brian");
        }
        record(&record_path(), child.id(), exe);
        Helper { child, job }
    }
    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub fn id(&self) -> u32 {
        self.child.id()
    }
    /// End the helper and everything it started.
    pub fn stop(&mut self) {
        if let Some(j) = &self.job {
            j.terminate();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// For a helper whose `Child` is kept elsewhere: it ends when Brian ends.
pub fn tie(child: &Child, exe: &str) {
    static SHARED: OnceLock<Option<Job>> = OnceLock::new();
    if let Some(j) = SHARED.get_or_init(Job::new) {
        j.add(child);
    }
    record(&record_path(), child.id(), exe);
}

/// For a program that may open the user's programs (an MCP connector): it ends when Brian ends, what it started does
/// not, and it is not written down, so the clean-up never looks at it.
pub fn tie_alone(child: &Child) {
    static ALONE: OnceLock<Option<Job>> = OnceLock::new();
    if let Some(j) = ALONE.get_or_init(Job::alone) {
        j.add(child);
    }
}

// ---------------------------------------------------------------- what was started, and what is left over

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    pub pid: u32,
    /// process creation time (FILETIME), so a reused process number is never mistaken for the helper
    pub start: u64,
    pub exe: String,
    pub owner_pid: u32,
    pub owner_start: u64,
}

/// A running process as the clean-up sees it. `start` is 0 and `exe` empty when Windows does not let us look.
#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub start: u64,
    pub exe: String,
    pub connected: bool,
}

fn same_exe(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Which processes are leftovers of an earlier Brian. `ollama_dir` is the folder of Brian's configured Ollama, for
/// versions that wrote no record.
pub fn leftovers(records: &[Record], procs: &[Proc], ollama_dir: Option<&str>) -> Vec<u32> {
    let find = |pid: u32| procs.iter().find(|p| p.pid == pid);
    let mut out: Vec<u32> = records
        .iter()
        .filter(|r| {
            let is_it = find(r.pid).is_some_and(|p| p.start == r.start && same_exe(&p.exe, &r.exe));
            // an owner we may not look at counts as alive
            let owner_alive = find(r.owner_pid).is_some_and(|o| o.start == r.owner_start || o.start == 0);
            is_it && !owner_alive
        })
        .map(|r| r.pid)
        .collect();
    if let Some(dir) = ollama_dir {
        let dir = format!("{}\\", dir.trim_end_matches(['\\', '/']).to_lowercase());
        for p in procs {
            let exe = p.exe.to_lowercase();
            // a parent that started after the child is another process with the same number
            let parent_gone = find(p.parent).is_none_or(|x| x.start > p.start);
            if exe.starts_with(&dir) && exe.ends_with("\\llama-server.exe") && parent_gone && !p.connected {
                out.push(p.pid);
            }
        }
    }
    // and what those started from their own folder (Ollama's llama-server): never another program
    let mut i = 0;
    while i < out.len() {
        if let Some(top) = find(out[i]) {
            let folder = top.exe.rfind('\\').map(|n| top.exe[..=n].to_lowercase());
            let own = |c: &&Proc| folder.as_deref().is_some_and(|f| c.exe.to_lowercase().starts_with(f));
            for c in procs.iter().filter(|c| c.parent == top.pid && c.start >= top.start && c.pid != top.pid).filter(own) {
                if !out.contains(&c.pid) {
                    out.push(c.pid);
                }
            }
        }
        i += 1;
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn record_path() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("brian-helpers-test-{}.json", std::process::id()))
    }
    #[cfg(not(test))]
    {
        crate::settings::Settings::path().with_file_name("helpers.json")
    }
}

static FILE: Mutex<()> = Mutex::new(());

fn load(path: &Path) -> Vec<Record> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(path: &Path, records: &[Record]) {
    let _ = std::fs::write(path, serde_json::to_vec(records).unwrap_or_default());
}

fn record(path: &Path, pid: u32, exe: &str) {
    let me = std::process::id();
    let (Some((start, full)), Some((owner_start, _))) = (identity(pid), identity(me)) else { return };
    let exe = if full.is_empty() { exe.to_string() } else { full };
    let _g = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = load(path);
    v.retain(|r| identity(r.pid).is_some_and(|i| i.0 == r.start) && r.pid != pid);
    v.push(Record { pid, start, exe, owner_pid: me, owner_start });
    save(path, &v);
}

/// Creation time and program path of a running process.
pub fn identity(pid: u32) -> Option<(u64, String)> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = identity_of(h);
        let _ = CloseHandle(h);
        r
    }
}

unsafe fn identity_of(h: HANDLE) -> Option<(u64, String)> {
    let mut code = 0u32;
    GetExitCodeProcess(h, &mut code).ok()?;
    if code != 259 {
        return None; // it has ended (259 = still active)
    }
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let exe = match QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len) {
        Ok(()) => String::from_utf16_lossy(&buf[..len as usize]),
        Err(_) => String::new(),
    };
    Some((((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64, exe))
}

/// Process numbers with an open (established) TCP connection over IPv4; None when Windows would not say.
fn connected_pids() -> Option<Vec<u32>> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    let mut size = 0u32;
    unsafe { GetExtendedTcpTable(None, &mut size, false, 2, TCP_TABLE_OWNER_PID_ALL, 0) };
    // room for connections made in between; u32 keeps the alignment the table needs
    let mut buf = vec![0u32; size as usize / 4 + 1024];
    size = (buf.len() * 4) as u32;
    if unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr().cast()), &mut size, false, 2, TCP_TABLE_OWNER_PID_ALL, 0) } != 0 {
        return None;
    }
    let table = buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
    let rows = unsafe { std::slice::from_raw_parts(std::ptr::addr_of!((*table).table).cast::<MIB_TCPROW_OWNER_PID>(), (*table).dwNumEntries as usize) };
    Some(rows.iter().filter(|r| r.dwState == 5).map(|r| r.dwOwningPid).collect())
}

/// Every running process.
pub fn processes() -> Vec<Proc> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let connected = connected_pids();
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let pid = e.th32ProcessID;
            let (start, exe) = identity(pid).unwrap_or_default();
            out.push(Proc { pid, parent: e.th32ParentProcessID, start, exe, connected: connected.as_ref().is_none_or(|c| c.contains(&pid)) });
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// End one process, only if it is still the one that was looked at.
fn end(p: &Proc) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) else { return false };
        let ok = identity_of(h).is_some_and(|i| i.0 == p.start) && TerminateProcess(h, 1).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

/// At start: end what an earlier Brian left running. Returns how many were ended.
pub fn clean_up(path: &Path, procs: &[Proc], ollama_dir: Option<&str>) -> usize {
    let _g = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let records = load(path);
    let gone = leftovers(&records, procs, ollama_dir);
    let n = gone.iter().filter(|pid| procs.iter().find(|p| p.pid == **pid).is_some_and(end)).count();
    let keep: Vec<Record> = records.into_iter().filter(|r| !gone.contains(&r.pid) && procs.iter().any(|p| p.pid == r.pid && p.start == r.start)).collect();
    if path.is_file() {
        save(path, &keep);
    }
    n
}

pub fn clean_up_at_start(s: &crate::settings::Settings) {
    let named = crate::setup::ollama_exe(s);
    let exe = Path::new(&named);
    let dir = exe.is_file().then(|| exe.parent()).flatten().and_then(|d| d.to_str());
    let n = clean_up(&record_path(), &processes(), dir);
    if n > 0 {
        crate::runlog::line(&format!("ended {n} helper process(es) left over from an earlier run"));
    }
}

#[cfg(test)]
#[path = "helpers_tests.rs"]
mod tests;
