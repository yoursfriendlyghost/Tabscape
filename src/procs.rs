//! Running programs (for "kill") and how busy the PC is (the System widget).

use std::path::PathBuf;

pub struct Proc {
    pub pid: u32,
    /// "Discord.exe"
    pub name: String,
    pub path: Option<PathBuf>,
    /// Working set, bytes
    pub memory: u64,
}

/// Never offered by "kill": Windows itself, and what keeps the desktop alive
const PROTECTED: &[&str] = &[
    "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe",
    "svchost.exe", "dwm.exe", "explorer.exe", "fontdrvhost.exe", "sihost.exe", "ctfmon.exe", "conhost.exe",
    "taskhostw.exe", "runtimebroker.exe", "searchhost.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe",
    "textinputhost.exe", "dllhost.exe", "securityhealthsystray.exe", "audiodg.exe", "lsaiso.exe", "memcompression",
    "msmpeng.exe", "nissrv.exe", "smartscreen.exe", "applicationframehost.exe", "systemsettingsbroker.exe",
    "usermode font driver host", "tabscape.exe", "wudfhost.exe", "spoolsv.exe", "secure system",
];

#[cfg(windows)]
pub fn list() -> Vec<Proc> {
    use windows::Win32::Foundation::{CloseHandle, MAX_PATH};
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::*;
    let me = std::process::id();
    let mut my_session = 0u32;
    let mut out = Vec::new();
    unsafe {
        let _ = ProcessIdToSessionId(me, &mut my_session);
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let pid = e.th32ProcessID;
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            ok = Process32NextW(snap, &mut e).is_ok();
            if pid <= 4 || pid == me || PROTECTED.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            // only your own programs (services run in session 0)
            let mut session = 0u32;
            if ProcessIdToSessionId(pid, &mut session).is_err() || session != my_session {
                continue;
            }
            let (mut path, mut memory) = (None, 0u64);
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buf = [0u16; MAX_PATH as usize * 2];
                let mut n = buf.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                    path = Some(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])));
                }
                let mut pmc = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok() {
                    memory = pmc.WorkingSetSize as u64;
                }
                let _ = CloseHandle(h);
            }
            out.push(Proc { pid, name, path, memory });
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// End these processes. Returns how many ended.
#[cfg(windows)]
pub fn kill(pids: &[u32]) -> usize {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::*;
    let mut n = 0;
    for &pid in pids {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                if TerminateProcess(h, 1).is_ok() {
                    n += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    n
}

// ---------- how busy the PC is ----------

#[derive(Clone, Copy, Default, Debug)]
pub struct Load {
    /// 0-100
    pub cpu: f32,
    pub ram_used: u64,
    pub ram_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    pub uptime_secs: u64,
}

/// CPU use is measured between two calls: keep the last reading here.
#[derive(Default)]
pub struct CpuMeter {
    last: Option<(u64, u64)>, // (idle, total)
}

#[cfg(windows)]
impl CpuMeter {
    pub fn read(&mut self) -> Load {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
        use windows::Win32::System::Threading::GetSystemTimes;
        let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        let mut load = Load::default();
        unsafe {
            let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                let (idle, total) = (ft(idle), ft(kernel) + ft(user)); // kernel time includes idle
                if let Some((li, lt)) = self.last {
                    let (di, dt) = (idle.saturating_sub(li), total.saturating_sub(lt));
                    if dt > 0 {
                        load.cpu = (100.0 * (1.0 - di as f32 / dt as f32)).clamp(0.0, 100.0);
                    }
                }
                self.last = Some((idle, total));
            }
            let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                load.ram_total = m.ullTotalPhys;
                load.ram_used = m.ullTotalPhys - m.ullAvailPhys;
            }
            let drive: Vec<u16> = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).encode_utf16().chain("\\".encode_utf16()).chain(Some(0)).collect();
            let (mut free, mut total) = (0u64, 0u64);
            if GetDiskFreeSpaceExW(windows::core::PCWSTR(drive.as_ptr()), None, Some(&mut total), Some(&mut free)).is_ok() {
                load.disk_total = total;
                load.disk_used = total.saturating_sub(free);
            }
            load.uptime_secs = GetTickCount64() / 1000;
        }
        load
    }
}

#[cfg(not(windows))]
pub fn list() -> Vec<Proc> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn kill(_: &[u32]) -> usize {
    0
}

#[cfg(not(windows))]
impl CpuMeter {
    pub fn read(&mut self) -> Load {
        Load::default()
    }
}
