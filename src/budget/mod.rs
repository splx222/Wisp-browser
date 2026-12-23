//! Measuring and enforcing the RAM budget.

pub mod policy;

use crate::web::ProcessInfo;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// One process and its private memory.
#[derive(Clone, Debug)]
pub struct Measured {
    pub info: ProcessInfo,
    pub kb: u64,
}

/// "Wisp memory": every WebView2 process plus Wisp's own.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub web: Vec<Measured>,
    pub own_kb: u64,
}

impl Sample {
    pub fn take(list: Vec<ProcessInfo>) -> Sample {
        let web = list.into_iter().filter_map(|info| Some(Measured { kb: private_kb(info.pid)?, info })).collect();
        // SAFETY: takes nothing.
        let own_kb = private_kb(unsafe { GetCurrentProcessId() }).unwrap_or(0);
        Sample { web, own_kb }
    }
    pub fn total_mb(&self) -> u32 {
        ((self.own_kb + self.web.iter().map(|p| p.kb).sum::<u64>()) / 1024) as u32
    }
    /// Memory of the renderers that serve a page, and whether another page shares them.
    pub fn page_mb(&self, frame: u32) -> Option<(u32, bool)> {
        let mine: Vec<_> = self.web.iter().filter(|p| p.info.kind == "Renderer" && p.info.frames.contains(&frame)).collect();
        let kb: u64 = mine.iter().map(|p| p.kb).sum();
        (!mine.is_empty()).then(|| ((kb / 1024) as u32, mine.iter().any(|p| p.info.frames.len() > 1)))
    }
}

/// `PrivateUsage` of a process, in KB. `None` once it's gone.
fn private_kb(pid: u32) -> Option<u64> {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the EX structure starts with the plain one and `size` says which it is; the handle
    // is closed here.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = GetProcessMemoryInfo(h, (&raw mut m).cast(), size);
        let _ = CloseHandle(h);
        r.ok()?;
    }
    Some(m.PrivateUsage as u64 / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_itself() {
        assert!(Sample::take(Vec::new()).own_kb > 500);
    }

    #[test]
    fn page_memory_follows_frames() {
        let p = |kind, frames: &[u32], mb: u64| Measured { info: ProcessInfo { pid: 1, kind, frames: frames.to_vec() }, kb: mb * 1024 };
        let s = Sample { web: vec![p("Browser", &[], 80), p("Renderer", &[1], 50), p("Renderer", &[1, 2], 30)], own_kb: 10 * 1024 };
        assert_eq!(s.total_mb(), 170);
        assert_eq!(s.page_mb(1), Some((80, true)));
        assert_eq!(s.page_mb(2), Some((30, true)));
        assert_eq!(s.page_mb(3), None);
    }
}
