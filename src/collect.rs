//! macOS sampling. Kernel counters are kept here, off the rendering thread.
use std::{
    borrow::Cow,
    collections::HashMap,
    ffi::{CStr, c_void},
    io,
    mem::{MaybeUninit, offset_of, size_of},
    ptr, slice,
    time::Instant,
};

const PROC_ALL_PIDS: u32 = 1;
const TASK_VM_INFO: libc::task_flavor_t = 22;
const PROC_FLAG_SYSTEM: u32 = 1;
const PROC_FLAG_LP64: u32 = 0x10;

unsafe extern "C" {
    fn host_page_size(host: libc::host_t, size: *mut libc::vm_size_t) -> libc::kern_return_t;
    fn task_name_for_pid(
        target: libc::mach_port_t,
        pid: libc::pid_t,
        port: *mut libc::mach_port_t,
    ) -> libc::kern_return_t;
    fn mach_port_deallocate(
        target: libc::mach_port_t,
        port: libc::mach_port_t,
    ) -> libc::kern_return_t;
}

// mach/task_info.h uses 4-byte packing. Request just the REV1 prefix so
// newer fields appended by XNU cannot affect the required count or offset.
#[repr(C, packed(4))]
struct TaskVmInfoRev1 {
    virtual_size: u64,
    region_count: i32,
    page_size: i32,
    resident_through_compressed_lifetime: [u64; 16],
    phys_footprint: u64,
}

const TASK_VM_INFO_REV1_COUNT: u32 = (size_of::<TaskVmInfoRev1>() / size_of::<i32>()) as u32;
const _: () = {
    assert!(offset_of!(TaskVmInfoRev1, phys_footprint) == 144);
    assert!(TASK_VM_INFO_REV1_COUNT == 38);
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Identity {
    pub pid: i32,
    pub started: (u64, u64),
}

impl Identity {
    fn from_bsd(info: &libc::proc_bsdinfo) -> Self {
        Self {
            pid: info.pbi_pid as i32,
            started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
        }
    }

    #[cfg(test)]
    pub(crate) fn test(pid: i32, started: u64) -> Self {
        Self {
            pid,
            started: (started, 0),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProcessStatus {
    Starting,
    Runnable,
    Sleeping,
    Stopped,
    Unknown,
}

impl ProcessStatus {
    fn from_sample(bsd_status: u32, runnable_threads: i32) -> Self {
        match bsd_status {
            libc::SIDL => Self::Starting,
            // Darwin can report SRUN for processes whose threads are all waiting.
            libc::SRUN if runnable_threads == 0 => Self::Sleeping,
            libc::SRUN => Self::Runnable,
            libc::SSLEEP => Self::Sleeping,
            libc::SSTOP => Self::Stopped,
            _ => Self::Unknown,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Starting => "STARTING",
            Self::Runnable => "RUNNABLE",
            Self::Sleeping => "SLEEPING",
            Self::Stopped => "STOPPED",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Clone, Default)]
pub struct Metrics {
    pub uid: u32,
    pub runnable: i32,
    pub times: Option<[f64; 2]>,
    pub valid: bool,
    pub cores: usize,
    pub hot: bool,
    pub percent: Option<f64>,
    pub elapsed: Option<u64>,
    pub parent: Option<String>,
}

impl Metrics {
    pub fn time(&self) -> Option<f64> {
        self.times.map(|[u, s]| u + s)
    }
}

#[derive(Default)]
pub struct System {
    pub split: Option<[f64; 3]>,
    pub ram: Option<[u64; 3]>,
    pub uptime: Option<u64>,
    pub now: Option<u64>,
    pub swap_total: Option<u64>,
    pub at: Option<Instant>,
}

#[derive(Clone)]
pub struct Process {
    pub metrics: Metrics,
    pub id: Identity,
    pub parent_pid: u32,
    pub name: String,
    pub cpu: f64,
    pub mem: Option<u64>,
    pub threads: i32,
    pub user: String,
    pub command: Option<String>,
    pub status: ProcessStatus,
}

impl Process {
    pub fn display_command(&self) -> Cow<'_, str> {
        match &self.command {
            Some(command) => Cow::Borrowed(command),
            None => Cow::Owned(format!("[{}]", self.name)),
        }
    }
}

pub struct Snapshot {
    pub system: System,
    pub cpu: Option<f64>,
    pub logical_cpus: usize,
    pub mem: Option<(u64, u64)>,
    pub swap: Option<u64>,
    pub load: Option<[f64; 3]>,
    pub processes: Option<Vec<Process>>,
}

struct Port(libc::mach_port_t);

impl Drop for Port {
    fn drop(&mut self) {
        unsafe { mach_port_deallocate(self_port(), self.0) };
    }
}

#[allow(deprecated)]
fn self_port() -> libc::mach_port_t {
    unsafe { libc::mach_task_self() }
}

struct MachBuffer {
    data: *mut i32,
    words: u32,
}

impl Drop for MachBuffer {
    fn drop(&mut self) {
        unsafe {
            libc::vm_deallocate(
                self_port(),
                self.data as libc::vm_address_t,
                self.words as libc::vm_size_t * size_of::<i32>() as libc::vm_size_t,
            )
        };
    }
}

type CpuTicks = [u32; libc::CPU_STATE_MAX as usize];

fn cpu_ticks(host: &Port) -> Option<Vec<CpuTicks>> {
    let (mut cores, mut words, mut data) = (0, 0, ptr::null_mut());
    let result = unsafe {
        libc::host_processor_info(
            host.0,
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut cores,
            &mut data,
            &mut words,
        )
    };
    if result != 0 || data.is_null() {
        return None;
    }
    let buffer = MachBuffer { data, words };
    if cores == 0 || words as usize != cores as usize * size_of::<CpuTicks>() / size_of::<u32>() {
        return None;
    }
    Some(unsafe { slice::from_raw_parts(buffer.data.cast::<CpuTicks>(), cores as usize) }.to_vec())
}

fn cpu_percent(previous: &[CpuTicks], current: &[CpuTicks]) -> Option<[f64; 3]> {
    if previous.len() != current.len() {
        return None;
    }
    let mut deltas = [0u64; libc::CPU_STATE_MAX as usize];
    for (before, after) in previous.iter().zip(current) {
        // XNU exports 32-bit ticks per CPU. Subtract before summing to handle wrap.
        for ((delta, before), after) in deltas.iter_mut().zip(before).zip(after) {
            *delta += u64::from(after.wrapping_sub(*before));
        }
    }
    let total: u64 = deltas.iter().sum();
    let ticks = |state: i32| deltas[state as usize];
    (total > 0).then(|| {
        [
            ticks(libc::CPU_STATE_USER) + ticks(libc::CPU_STATE_NICE),
            ticks(libc::CPU_STATE_SYSTEM),
            ticks(libc::CPU_STATE_IDLE),
        ]
        .map(|v| 100. * v as f64 / total as f64)
    })
}

fn memory_used(host: &Port, page_size: u64) -> Option<[u64; 3]> {
    let mut vm = MaybeUninit::<libc::vm_statistics64>::zeroed();
    // The required fields are all in HOST_VM_INFO64 REV1, before swapped_count.
    let mut count = (offset_of!(libc::vm_statistics64, swapped_count) / size_of::<i32>()) as u32;
    let result = unsafe {
        libc::host_statistics64(
            host.0,
            libc::HOST_VM_INFO64,
            vm.as_mut_ptr().cast(),
            &mut count,
        )
    };
    let required = offset_of!(libc::vm_statistics64, internal_page_count) + size_of::<u32>();
    if result != 0 || count as usize * size_of::<i32>() < required || page_size == 0 {
        return None;
    }
    let vm = unsafe { vm.assume_init() };
    // The compressor's physical pages are what vm_stat reports as
    // "Pages occupied by compressor". Use those to account for RAM in use.
    let app = vm.internal_page_count.saturating_sub(vm.purgeable_count);
    Some([app, vm.wire_count, vm.compressor_page_count].map(|v| u64::from(v) * page_size))
}

fn sysctl_value<T: Copy>(name: &CStr) -> io::Result<T> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut bytes = size_of::<T>();
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut bytes,
            ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if bytes != size_of::<T>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unexpected sysctl value size",
        ));
    }
    // Only kernel ABI types with valid integer bit patterns are used here.
    Ok(unsafe { value.assume_init() })
}

fn pids() -> Option<Vec<i32>> {
    let bytes = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, ptr::null_mut(), 0) };
    if bytes <= 0 {
        return None;
    }
    let mut entries = bytes as usize / size_of::<i32>() + 128;
    loop {
        let mut pids = vec![0; entries];
        let capacity = i32::try_from(entries.checked_mul(size_of::<i32>())?).ok()?;
        let bytes =
            unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, pids.as_mut_ptr().cast(), capacity) };
        if bytes <= 0 || bytes > capacity {
            return None;
        }
        if bytes < capacity {
            pids.truncate(bytes as usize / size_of::<i32>());
            pids.retain(|&pid| pid > 0);
            return Some(pids);
        }
        entries = entries.checked_mul(2)?;
    }
}

fn pid_info<T: Copy>(pid: i32, flavor: i32) -> Option<T> {
    let mut data = MaybeUninit::<T>::zeroed();
    let bytes = unsafe {
        libc::proc_pidinfo(
            pid,
            flavor,
            0,
            data.as_mut_ptr().cast(),
            size_of::<T>() as i32,
        )
    };
    (bytes == size_of::<T>() as i32).then(|| unsafe { data.assume_init() })
}

fn bsd_info(pid: i32) -> Option<libc::proc_bsdinfo> {
    let info: libc::proc_bsdinfo = pid_info(pid, libc::PROC_PIDTBSDINFO)?;
    (info.pbi_pid == pid as u32 && info.pbi_status != libc::SZOMB).then_some(info)
}

fn footprint(pid: i32) -> Option<u64> {
    fn read(port: libc::mach_port_t) -> Option<u64> {
        let mut vm = MaybeUninit::<TaskVmInfoRev1>::zeroed();
        let mut count = TASK_VM_INFO_REV1_COUNT;
        let result =
            unsafe { libc::task_info(port, TASK_VM_INFO, vm.as_mut_ptr().cast(), &mut count) };
        (result == 0 && count >= TASK_VM_INFO_REV1_COUNT)
            .then(|| unsafe { vm.assume_init().phys_footprint })
    }

    if pid == std::process::id() as i32 {
        return read(self_port());
    }
    let mut port = 0;
    if unsafe { task_name_for_pid(self_port(), pid, &mut port) } == 0 && port != 0 {
        let port = Port(port);
        if let Some(bytes) = read(port.0) {
            return Some(bytes);
        }
    }
    // Some tasks require a stronger port. macOS can deny it, including as root.
    if unsafe { libc::task_for_pid(self_port(), pid, &mut port) } == 0 && port != 0 {
        return read(Port(port).0);
    }
    None
}

// Display kernel-supplied strings on a single terminal row.
fn clean(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|ch| if ch.is_control() { '�' } else { ch })
        .collect()
}

fn process_name(pid: i32, info: &libc::proc_bsdinfo) -> String {
    let mut name = [0u8; 256];
    let bytes = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    if bytes > 0 && name[0] != 0 {
        return clean(name.split(|&b| b == 0).next().unwrap_or_default());
    }
    let name: Vec<_> = info
        .pbi_comm
        .iter()
        .map(|&ch| ch as u8)
        .take_while(|&b| b != 0)
        .collect();
    if name.is_empty() {
        pid.to_string()
    } else {
        clean(&name)
    }
}

fn command(pid: i32, bsd: &libc::proc_bsdinfo, buffer: &mut [u8]) -> Option<String> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let result = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    if result <= 0 || path[0] == 0 {
        return None;
    }
    let path = clean(path.split(|&b| b == 0).next()?);

    // Darwin exposes argv via KERN_PROCARGS2. Its payload starts with argc,
    // the executable path and NUL padding, then exactly argc strings.
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut bytes = buffer.len();
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
            ptr::null_mut::<c_void>(),
            0,
        )
    };
    if result != 0 {
        return None;
    }
    let pointer_width = if bsd.pbi_flags & PROC_FLAG_LP64 != 0 {
        8
    } else {
        4
    };
    format_command(&path, buffer.get(..bytes)?, pointer_width)
}

fn format_command(path: &str, payload: &[u8], pointer_width: usize) -> Option<String> {
    let (argc, strings) = payload.split_first_chunk::<4>()?;
    let argc = usize::try_from(i32::from_ne_bytes(*argc)).ok()?;
    if argc == 0 || argc > strings.len() {
        return None;
    }

    // XNU pads the saved executable path to the target process's pointer
    // width. Skip only that padding so an empty argv[0] cannot shift the
    // argument count into the environment strings after argv.
    let path_end = strings.iter().position(|&byte| byte == 0)? + 1;
    let argv_start = path_end.next_multiple_of(pointer_width);
    if strings
        .get(path_end..argv_start)?
        .iter()
        .any(|&byte| byte != 0)
    {
        return None;
    }
    let mut args = strings
        .get(argv_start..)?
        .split_inclusive(|&byte| byte == 0);
    args.next()?.strip_suffix(&[0])?;
    let mut result = display_arg(path);
    for _ in 1..argc {
        let arg = clean(args.next()?.strip_suffix(&[0])?);
        result.push(' ');
        result.push_str(&display_arg(&arg));
    }
    Some(result)
}

fn display_arg(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|ch| ch.is_whitespace() || ch == '"' || ch == '\\')
    {
        format!("{arg:?}")
    } else {
        arg.to_owned()
    }
}

fn username(uid: libc::uid_t) -> String {
    let mut entry = MaybeUninit::<libc::passwd>::zeroed();
    let mut found = ptr::null_mut();
    let mut buf = vec![0; 16_384];
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            entry.as_mut_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut found,
        )
    };
    if status == 0 && !found.is_null() {
        let name = unsafe { (*found).pw_name };
        if !name.is_null() {
            return clean(unsafe { CStr::from_ptr(name) }.to_bytes());
        }
    }
    uid.to_string()
}

#[cfg(target_arch = "x86_64")]
fn host_tick_rate() -> Option<u32> {
    let mut mib = [libc::CTL_HW, libc::HW_TB_FREQ];
    let mut rate = 0u32;
    let mut size = size_of::<u32>();
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            (&mut rate as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    (result == 0 && size == size_of::<u32>() && rate > 0).then_some(rate)
}

#[allow(deprecated)]
fn nanos_per_tick() -> Option<f64> {
    // Under Rosetta, mach_timebase_info reflects the translated clock,
    // whereas libproc counters still use the host kernel's tick frequency.
    #[cfg(target_arch = "x86_64")]
    match sysctl_value::<i32>(c"sysctl.proc_translated") {
        Ok(0) => {}
        Err(error) if error.raw_os_error() == Some(libc::ENOENT) => {}
        _ => return host_tick_rate().map(|hz| 1e9 / f64::from(hz)),
    }

    let mut timebase = MaybeUninit::<libc::mach_timebase_info_data_t>::zeroed();
    if unsafe { libc::mach_timebase_info(timebase.as_mut_ptr()) } != 0 {
        return None;
    }
    let timebase = unsafe { timebase.assume_init() };
    (timebase.numer > 0 && timebase.denom > 0)
        .then(|| f64::from(timebase.numer) / f64::from(timebase.denom))
}

pub struct Collector {
    host: Port,
    page_size: u64,
    total_memory: Option<u64>,
    cores: usize,
    nanos_per_tick: Option<f64>,
    previous_ticks: Option<Vec<CpuTicks>>,
    previous_times: HashMap<Identity, (Instant, u64)>,
    users: HashMap<libc::uid_t, String>,
    args: Vec<u8>,
}

impl Collector {
    #[allow(deprecated)]
    pub fn new() -> Self {
        let host = Port(unsafe { libc::mach_host_self() });
        // VM counters count host pages. The page size seen by an x86 process
        // under Rosetta can instead be 4 KiB.
        let mut page_size = 0;
        if unsafe { host_page_size(host.0, &mut page_size) } != 0 {
            page_size = 0;
        }
        Self {
            host,
            page_size: page_size as u64,
            total_memory: sysctl_value(c"hw.memsize").ok(),
            cores: std::thread::available_parallelism().map_or(1, usize::from),
            nanos_per_tick: nanos_per_tick(),
            previous_ticks: None,
            previous_times: HashMap::new(),
            users: HashMap::new(),
            args: vec![
                0;
                sysctl_value::<i32>(c"kern.argmax")
                    .ok()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n >= 4)
                    .unwrap_or(256 * 1024)
            ],
        }
    }

    pub fn reset_cpu(&mut self) {
        self.previous_ticks = None;
        self.previous_times.clear();
    }

    pub fn sample(&mut self) -> Snapshot {
        let ticks = cpu_ticks(&self.host);
        let at = Instant::now();
        let split = match (&self.previous_ticks, &ticks) {
            (Some(before), Some(after)) => cpu_percent(before, after),
            _ => None,
        };
        if let Some(ticks) = &ticks
            && ticks.len() != self.cores
        {
            self.previous_times.clear();
            self.cores = ticks.len();
        }
        self.previous_ticks = ticks;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs());
        let uptime = sysctl_value::<libc::timeval>(c"kern.boottime")
            .ok()
            .and_then(|t| now?.checked_sub(t.tv_sec as u64));
        let ram = memory_used(&self.host, self.page_size);
        let mem = ram
            .map(|v| v.iter().sum::<u64>())
            .zip(self.total_memory.filter(|&total| total > 0));
        let swap_info = sysctl_value::<libc::xsw_usage>(c"vm.swapusage").ok();
        let swap = swap_info.map(|v| v.xsu_used);
        let mut load = [0.0; 3];
        let load = (unsafe { libc::getloadavg(load.as_mut_ptr(), 3) } == 3).then_some(load);
        let mut times = HashMap::new();
        let processes = pids().map(|pids| {
            let mut list: Vec<_> = pids
                .into_iter()
                .filter_map(|pid| self.process(pid, &mut times))
                .collect();
            let parents: HashMap<_, _> = list
                .iter()
                .enumerate()
                .map(|(i, p)| (p.id.pid, i))
                .collect();
            for i in 0..list.len() {
                let p = &list[i];
                let parent = parents
                    .get(&(p.parent_pid as i32))
                    .map(|&idx| &list[idx])
                    .filter(|q| q.id.started <= p.id.started)
                    .map(|q| q.name.clone());
                list[i].metrics.parent = parent;
                list[i].metrics.elapsed = now.and_then(|t| t.checked_sub(list[i].id.started.0));
            }
            list
        });
        self.previous_times = times;
        Snapshot {
            system: System {
                split,
                ram,
                uptime,
                now,
                swap_total: swap_info.map(|v| v.xsu_total),
                at: Some(at),
            },
            cpu: split.map(|[u, s, _]| u + s),
            logical_cpus: self.cores,
            mem,
            swap,
            load,
            processes,
        }
    }

    fn process(
        &mut self,
        pid: i32,
        times: &mut HashMap<Identity, (Instant, u64)>,
    ) -> Option<Process> {
        let bsd = bsd_info(pid)?;
        let id = Identity::from_bsd(&bsd);
        let task: libc::proc_taskinfo = pid_info(pid, libc::PROC_PIDTASKINFO)?;
        let runtime = task.pti_total_user.saturating_add(task.pti_total_system);
        let now = Instant::now();
        // Subtract integer counters for this process incarnation first, then
        // convert the delta to seconds and normalize to logical CPU capacity.
        let cpu = self.nanos_per_tick.and_then(|nanos_per_tick| {
            let &(before, last) = self.previous_times.get(&id)?;
            let elapsed = now.duration_since(before).as_secs_f64();
            let delta = runtime.checked_sub(last)?;
            (elapsed > 0.0).then(|| {
                let seconds = delta as f64 * nanos_per_tick / 1e9;
                (100.0 * seconds / elapsed / self.cores as f64).min(100.0)
            })
        });
        let name = process_name(pid, &bsd);
        let mem = footprint(pid);
        let command = command(pid, &bsd, &mut self.args);
        let latest = bsd_info(pid)?;
        if Identity::from_bsd(&latest) != id {
            return None;
        }
        let user = self
            .users
            .entry(bsd.pbi_uid)
            .or_insert_with(|| username(bsd.pbi_uid))
            .clone();
        times.insert(id, (now, runtime));
        Some(Process {
            metrics: Metrics {
                uid: bsd.pbi_uid,
                runnable: task.pti_numrunning,
                valid: cpu.is_some(),
                cores: self.cores,
                times: self.nanos_per_tick.map(|k| {
                    [task.pti_total_user, task.pti_total_system].map(|t| t as f64 * k / 1e9)
                }),
                percent: mem
                    .zip(self.total_memory.filter(|&t| t > 0))
                    .map(|(m, t)| 100. * m as f64 / t as f64),
                ..Default::default()
            },
            id,
            parent_pid: bsd.pbi_ppid,
            name,
            cpu: cpu.unwrap_or_default(),
            mem,
            threads: task.pti_threadnum,
            user,
            command,
            status: ProcessStatus::from_sample(latest.pbi_status, task.pti_numrunning),
        })
    }
}

pub fn send_signal(id: Identity, signal: i32) -> io::Result<()> {
    if id.pid <= 1 || id.pid == std::process::id() as i32 {
        return Err(io::Error::other("This process is protected"));
    }
    let info = bsd_info(id.pid)
        .filter(|info| Identity::from_bsd(info) == id)
        .ok_or_else(|| io::Error::other("The selected process has exited or changed"))?;
    if info.pbi_flags & PROC_FLAG_SYSTEM != 0 {
        return Err(io::Error::other("This system process is protected"));
    }
    if unsafe { libc::kill(id.pid, signal) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn local_timestamp(seconds: u64) -> String {
    let Ok(t) = libc::time_t::try_from(seconds) else {
        return "-".into();
    };
    let mut tm = MaybeUninit::uninit();
    // localtime_r initializes caller-owned storage on success.
    if unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) }.is_null() {
        return "-".into();
    }
    let d = unsafe { tm.assume_init() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        d.tm_year + 1900,
        d.tm_mon + 1,
        d.tm_mday,
        d.tm_hour,
        d.tm_min,
        d.tm_sec
    )
}
#[cfg(test)]
mod tests {
    #[test]
    fn cpu_split_includes_nice_and_handles_wrap() {
        let before = [0; libc::CPU_STATE_MAX as usize];
        let mut after = before;
        after[libc::CPU_STATE_USER as usize] = 15;
        after[libc::CPU_STATE_NICE as usize] = 5;
        after[libc::CPU_STATE_SYSTEM as usize] = 10;
        after[libc::CPU_STATE_IDLE as usize] = 70;
        assert_eq!(
            super::cpu_percent(&[before], &[after]),
            Some([20., 10., 70.])
        );
        assert!(super::cpu_percent(&[after], &[after]).is_none());
        let mut wrapped = before;
        wrapped[0] = u32::MAX;
        assert_eq!(
            super::cpu_percent(&[wrapped], &[before]),
            Some([100., 0., 0.])
        );
    }

    use super::format_command;

    #[test]
    fn command_keeps_empty_arguments_and_stops_at_argc() {
        let path = "/bin/sleep";
        let path_end = path.len() + 1;
        for pointer_width in [4, 8] {
            for argv0 in [b"".as_slice(), b"sleep".as_slice()] {
                let mut payload = 3i32.to_ne_bytes().to_vec();
                payload.extend(path.as_bytes());
                payload.resize(4 + path_end.next_multiple_of(pointer_width), 0);
                payload.extend(argv0);
                payload.extend(b"\0\0arg with space\0AMTOP_TEST=fixture\0");
                assert_eq!(
                    format_command(path, &payload, pointer_width).as_deref(),
                    Some(r#"/bin/sleep "" "arg with space""#)
                );

                // Malformed alignment must not make the parser scan ahead.
                payload[4 + path_end] = b'x';
                assert_eq!(format_command(path, &payload, pointer_width), None);
            }
        }
    }
}
