//! Windows.

use std::io::{self, Write};
use std::mem::zeroed;
use std::net::IpAddr;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_BUFFER_OVERFLOW, ERROR_INVALID_PARAMETER, FILETIME, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, NO_ERROR,
    SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::Win32::System::Console::{
    BACKGROUND_BLUE, BACKGROUND_GREEN, BACKGROUND_INTENSITY, BACKGROUND_RED, CONSOLE_SCREEN_BUFFER_INFO, CTRL_BREAK_EVENT, CTRL_C_EVENT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, FOREGROUND_BLUE, FOREGROUND_GREEN, FOREGROUND_RED, GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle,
    STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode, SetConsoleTextAttribute,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

use crate::paths::Paths;
use crate::win::text_in;

/// What copies text to the clipboard. It ships with Windows.
pub const CLIPBOARD: &str = "clip.exe";

/// Starts a program with no console window of its own. The daemon uses it for whatever it
/// starts: a program started without it by a daemon that has no window would open one.
pub const NO_WINDOW: u32 = CREATE_NO_WINDOW;

// MARK: Starting and stopping programs

/// Starts a program that outlives the one that started it, with no console window.
///
/// Some programs run everything they start inside a job that ends when they do. The
/// daemon asks to be left out of such a job, and is started inside it when that is refused.
pub fn start_detached(program: &Path, arguments: &[&str]) -> io::Result<()> {
    keep_standard_handles();
    let command = |flags: u32| {
        let mut command = Command::new(program);
        command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags);
        // A running program keeps its starting folder from being renamed or removed, so
        // the daemon is given a folder of Farloop's own and not the one the person was in.
        if let Ok(home) = Paths::directory_for_user()
            && home.is_dir()
        {
            command.current_dir(home);
        }
        command.spawn().map(|_| ())
    };
    command(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| command(CREATE_NO_WINDOW))
}

/// Marks what this program reads from and writes to as not to be handed on.
///
/// Windows gives a new program every handle of the one that starts it that is marked for
/// handing on, and the handles a program was itself started with are marked. A daemon
/// started by a command whose output someone reads would hold that output open, and the
/// reader would wait for the daemon to end. A program started later with this one's own
/// input and output still gets them: each is given a copy made for it.
fn keep_standard_handles() {
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: asking for a standard handle has no conditions, and the mark is changed
        // only on a handle that is there.
        unsafe {
            let handle = GetStdHandle(which);
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// Starts `farloop daemon` so that it outlives the command and the terminal.
pub fn start_daemon() -> io::Result<()> {
    start_detached(&std::env::current_exe()?, &["daemon"])
}

fn started(process: HANDLE) -> Option<u64> {
    let nothing = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (nothing, nothing, nothing, nothing);
    // SAFETY: the four outputs are writable, and the handle is open for the call.
    if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)).filter(|time| *time != 0)
}

/// When a process was started, as Windows counts time. `None` when it cannot be asked.
/// With its number, this says which process it is: a number is used again, a start time
/// with it is not.
pub fn started_at(process: &impl AsRawHandle) -> Option<u64> {
    started(process.as_raw_handle())
}

/// The process Windows records as having started this one.
fn parent_of(process: u32) -> Option<u32> {
    // SAFETY: a snapshot of the process list is taken, read and closed here.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry) != 0;
        while more {
            if entry.th32ProcessID == process {
                return Some(entry.th32ParentProcessID);
            }
            more = Process32NextW(snapshot.as_raw_handle(), &mut entry) != 0;
        }
        None
    }
}

/// The program that started this one.
pub struct Parent(Watched);

enum Watched {
    Running(OwnedHandle),
    Gone,
    /// It cannot be watched. The daemon then stays until it is stopped.
    Unknown,
}

impl Parent {
    pub fn current() -> Self {
        let Some(parent) = parent_of(std::process::id()) else { return Self(Watched::Unknown) };
        // SAFETY: the access rights and the process number are plain values.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, parent) };
        if handle.is_null() {
            // Windows answers "invalid parameter" for a number no process has any more.
            let gone = unsafe { GetLastError() } == ERROR_INVALID_PARAMETER;
            return Self(if gone { Watched::Gone } else { Watched::Unknown });
        }
        // SAFETY: the handle is valid and nothing else owns it.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        // A process number is used again once its process is gone. The real parent was
        // started before this process was; anything started later only has its number.
        // SAFETY: the pseudo handle of this process is always valid.
        let mine = started(unsafe { GetCurrentProcess() });
        match (started_at(&handle), mine) {
            (Some(theirs), Some(mine)) if theirs > mine => Self(Watched::Gone),
            _ => Self(Watched::Running(handle)),
        }
    }

    /// Returns once that program is gone.
    pub async fn gone(self) {
        match self.0 {
            Watched::Gone => {}
            Watched::Unknown => std::future::pending().await,
            Watched::Running(process) => {
                // SAFETY: the handle stays open for as long as `process` lives.
                while unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_OBJECT_0 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }
}

/// Returns when the system asks this program to stop: Ctrl-C, Ctrl-Break, the console
/// window closing, or the person signing out.
pub async fn stop_signal() {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
    let (Ok(mut interrupt), Ok(mut stop), Ok(mut close), Ok(mut logoff), Ok(mut shutdown)) =
        (ctrl_c(), ctrl_break(), ctrl_close(), ctrl_logoff(), ctrl_shutdown())
    else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = stop.recv() => {}
        _ = close.recv() => {}
        _ = logoff.recv() => {}
        _ = shutdown.recv() => {}
    }
}

/// A group of processes that Windows keeps track of together: a program and everything
/// it starts from then on.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: no attributes and no name. The handle cannot be inherited, so no other
        // program ever holds this job.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is valid and nothing else owns it.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(job) }))
    }

    /// A job that Windows ends when its last handle is closed. This program holds the only
    /// one, so the job's processes end when this value is dropped and also when this
    /// program ends in any way, killed outright included.
    pub fn ending_with_this_process() -> io::Result<Self> {
        let job = Self::new()?;
        // SAFETY: an all-zero block is a valid "no limits", and one flag is then set.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        // SAFETY: `limits` is `size` bytes long and lives through the call.
        if unsafe { SetInformationJobObject(job.0.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Puts a running process, and whatever it starts from now on, into the job.
    pub fn add(&self, process: &impl AsRawHandle) -> io::Result<()> {
        // SAFETY: both handles are open for the call.
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Ends every process in the job now.
    pub fn end_all(&self) {
        // SAFETY: the handle is open for as long as `self` lives.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

/// Stops a command that `farloop run` started, with the programs it started in turn. On
/// Windows a tool is often a small script that starts the real program, and stopping the
/// script alone would leave that program waiting.
#[derive(Clone)]
pub struct Stopper {
    job: Option<Arc<Job>>,
    process: u32,
}

impl Stopper {
    pub fn of(child: &Child) -> Self {
        let job = Job::new().ok().filter(|job| job.add(child).is_ok()).map(Arc::new);
        Self { job, process: child.id() }
    }

    pub fn stop(&self) {
        if let Some(job) = &self.job {
            return job.end_all();
        }
        // SAFETY: a handle is opened, used once and closed.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, self.process);
            if !process.is_null() {
                let process = OwnedHandle::from_raw_handle(process);
                TerminateProcess(process.as_raw_handle(), 1);
            }
        }
    }
}

/// Ctrl-C reaches every program in the console. The command decides what it means; this
/// program only waits for the command to end.
unsafe extern "system" fn leave_it_to_the_command(event: u32) -> i32 {
    i32::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
}

/// Runs the command in this program's place: it gets the terminal, and this program ends
/// with the command's own exit code. Windows cannot replace a running program with
/// another, so this one waits. Returns only when the command could not be run.
pub fn become_command(mut command: Command) -> io::Error {
    // SAFETY: the handler is a plain function that lives as long as the program.
    unsafe { SetConsoleCtrlHandler(Some(leave_it_to_the_command), 1) };
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    }
}

/// Opens a URL in the person's own browser, never in Farloop. `browser` is the one the
/// daemon named. Returns false when no browser could be started.
pub fn open_locally(url: &str, browser: Option<&str>) -> bool {
    crate::browser::windows::forward(url, browser).is_ok()
}

/// Makes `link` another name for the program at `target`: a second name for the same
/// file where the disk allows it, a copy where it does not.
pub fn install_alias(target: &Path, link: &Path) -> io::Result<()> {
    let stamp = |path: &Path| path.metadata().ok().map(|file| (file.len(), file.modified().ok()));
    if stamp(link).is_some() && stamp(link) == stamp(target) {
        return Ok(());
    }
    let _ = std::fs::remove_file(link);
    match std::fs::hard_link(target, link).or_else(|_| std::fs::copy(target, link).map(|_| ())) {
        // An older copy that is running right now cannot be replaced, and still works.
        Err(_) if link.is_file() => Ok(()),
        made => made,
    }
}

/// A program's file name on this system.
pub fn executable_name(name: &str) -> String {
    format!("{name}.exe")
}

/// The name a program was started under, without the folders before it or `.exe` after it.
pub fn program_name(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let cut = name.len().saturating_sub(4);
    if name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(".exe") { name[..cut].to_owned() } else { name.to_owned() }
}

/// This computer's name, for the phone to show.
pub fn computer_name() -> String {
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is `length` units long and writable.
    let named = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buffer.as_mut_ptr(), &mut length) } != 0;
    let name = text_in(&buffer);
    if named && !name.is_empty() { name } else { "a computer".to_owned() }
}

/// Finds a program the way a shell would, and also where installers put `cloudflared`.
/// A name with no ending is tried as a program, then as a script.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if Path::new(name).extension().is_some() { &[""] } else { &[".exe", ".cmd", ".bat"] };
    let named = |place: &Path| endings.iter().map(|ending| place.join(format!("{name}{ending}"))).find(|path| path.is_file());
    if name.contains(['\\', '/', ':']) {
        // Given as a path. It is handed on with `\` between its parts, whichever way it was written.
        return named(Path::new("")).map(|path| path.components().collect());
    }
    let folder = |variable: &str, inside: &str| std::env::var_os(variable).map(|base| PathBuf::from(base).join(inside));
    let mut places: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    places.extend(folder("ProgramFiles", "cloudflared"));
    places.extend(folder("ProgramFiles(x86)", "cloudflared"));
    places.extend(folder("LOCALAPPDATA", r"Microsoft\WinGet\Links"));
    places.iter().filter(|place| place.is_absolute()).find_map(|place| named(place))
}

// MARK: The terminal

/// Prints a drawing made of colour codes and block characters, such as the pairing code.
///
/// Windows Terminal reads colour codes as they are. The older console window reads them
/// once it is asked to, which is done here and undone afterwards. A console that cannot
/// (an old one, or one set to its "legacy" mode) gets the same drawing with the colours
/// set by a call for each line. Output that is not a console at all gets the text as is.
pub fn print_drawing(drawing: &str) {
    // SAFETY: plain calls on this program's own output handle.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        if GetConsoleMode(output, &mut mode) == 0 {
            return println!("{drawing}");
        }
        if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
            return println!("{drawing}");
        }
        if SetConsoleMode(output, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0 {
            println!("{drawing}");
            let _ = io::stdout().flush();
            SetConsoleMode(output, mode);
            return;
        }
        let mut console: CONSOLE_SCREEN_BUFFER_INFO = zeroed();
        let usual = if GetConsoleScreenBufferInfo(output, &mut console) != 0 {
            console.wAttributes
        } else {
            FOREGROUND_RED | FOREGROUND_GREEN | FOREGROUND_BLUE
        };
        let black_on_white = BACKGROUND_RED | BACKGROUND_GREEN | BACKGROUND_BLUE | BACKGROUND_INTENSITY;
        let mut out = io::stdout();
        for line in drawing.lines() {
            let cells = line.trim_start_matches("\x1b[30;47m").trim_end_matches("\x1b[0m");
            SetConsoleTextAttribute(output, black_on_white);
            let _ = write!(out, "{cells}").and_then(|()| out.flush());
            SetConsoleTextAttribute(output, usual);
            let _ = writeln!(out);
        }
        let _ = writeln!(out);
    }
}

// MARK: Name servers

/// The name servers this computer is set up to use, from the network adapters that are up.
pub fn dns_servers() -> Vec<IpAddr> {
    let flags = GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_FRIENDLY_NAME;
    // Windows suggests starting with 15 KB. The block holds pointers, so it is kept in
    // eight-byte units to be aligned for them.
    let mut size = 16 * 1024u32;
    let mut block: Vec<u64> = Vec::new();
    for _ in 0..3 {
        block = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the block is `size` bytes long and writable.
        match unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, null(), block.as_mut_ptr().cast(), &mut size) } {
            NO_ERROR => break,
            ERROR_BUFFER_OVERFLOW => block.clear(),
            _ => return Vec::new(),
        }
    }
    let mut servers = Vec::new();
    let mut adapter = if block.is_empty() { null_mut() } else { block.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>() };
    // SAFETY: Windows filled the block with a list of adapters, each pointing at the next
    // and at its own list of name servers, all inside the block, which is still alive.
    unsafe {
        while !adapter.is_null() {
            let mut server = if (*adapter).OperStatus == IfOperStatusUp { (*adapter).FirstDnsServerAddress } else { null_mut() };
            while !server.is_null() {
                let address = (*server).Address;
                if !address.lpSockaddr.is_null() && address.iSockaddrLength > 0 {
                    let bytes = std::slice::from_raw_parts(address.lpSockaddr.cast::<u8>(), address.iSockaddrLength as usize);
                    servers.extend(super::address_in_sockaddr(bytes).filter(|found| !servers.contains(found)));
                }
                server = (*server).Next;
            }
            adapter = (*adapter).Next;
        }
    }
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(process: u32) -> bool {
        // SAFETY: a handle is opened, asked once and closed.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
            if handle.is_null() {
                return false;
            }
            let handle = OwnedHandle::from_raw_handle(handle);
            WaitForSingleObject(handle.as_raw_handle(), 0) != WAIT_OBJECT_0
        }
    }

    /// The `ping` programs that `process` started and that still run. The name is asked
    /// for as well as the parent: Windows records only the parent's number, and gives the
    /// number of a program that ended to a new one, so a program left from before can be
    /// listed under a shell that never started it.
    fn pings_started_by(process: u32) -> Vec<u32> {
        let mut found = Vec::new();
        // SAFETY: as in `parent_of`.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            assert_ne!(snapshot, INVALID_HANDLE_VALUE);
            let snapshot = OwnedHandle::from_raw_handle(snapshot);
            let mut entry: PROCESSENTRY32W = zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry) != 0;
            while more {
                let length = entry.szExeFile.iter().position(|unit| *unit == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
                if entry.th32ParentProcessID == process && name.eq_ignore_ascii_case("ping.exe") && running(entry.th32ProcessID) {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot.as_raw_handle(), &mut entry) != 0;
            }
        }
        found
    }

    /// A command that starts a program of its own a second after it was started itself:
    /// the shell, which waits a little and then runs `ping` for half a minute. By then the
    /// test has done with the shell what it wanted to.
    fn a_command_that_starts_a_program_later() -> Child {
        let mut command = Command::new("cmd");
        command.args(["/d", "/c", "ping -n 2 127.0.0.1 >nul & ping -n 30 127.0.0.1 >nul"]);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap()
    }

    /// The program the shell started, once it has.
    fn its_later_program(shell: &Child) -> u32 {
        std::thread::sleep(Duration::from_millis(1500));
        for _ in 0..200 {
            if let Some(program) = pings_started_by(shell.id()).first() {
                return *program;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the shell did not start its program");
    }

    fn gone_within_five_seconds(process: u32) -> bool {
        (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(25));
            !running(process)
        })
    }

    #[test]
    fn what_is_in_a_job_ends_when_the_job_is_let_go() {
        // The tunnel program is held this way: in a job that ends with its last handle.
        let job = Job::ending_with_this_process().unwrap();
        let mut shell = a_command_that_starts_a_program_later();
        job.add(&shell).unwrap();
        // What the command starts afterwards is in the job without being put there.
        let program = its_later_program(&shell);
        assert!(running(shell.id()) && running(program));

        // Letting go of the job is all the daemon does when it stops, and all that
        // happens when it is killed.
        drop(job);
        assert!(gone_within_five_seconds(program), "the program the command started ended too");
        assert!(gone_within_five_seconds(shell.id()));
        let _ = shell.wait();
    }

    #[test]
    fn stopping_a_command_stops_what_it_started() {
        let mut shell = a_command_that_starts_a_program_later();
        let stopper = Stopper::of(&shell);
        assert!(stopper.job.is_some(), "the command is tracked together with what it starts");
        let program = its_later_program(&shell);
        assert!(running(shell.id()) && running(program));

        stopper.clone().stop();
        assert!(gone_within_five_seconds(program), "the program the command started was stopped too");
        assert!(gone_within_five_seconds(shell.id()));
        assert_eq!(shell.wait().unwrap().code(), Some(1), "it ends as a failure");
        // Stopping again, once it is gone, does nothing.
        stopper.stop();

        // Where a command cannot be tracked that way, at least the command itself is stopped.
        let mut alone = a_command_that_starts_a_program_later();
        Stopper { job: None, process: alone.id() }.stop();
        assert!(gone_within_five_seconds(alone.id()));
        let _ = alone.wait();
    }

    #[tokio::test]
    async fn the_program_that_started_this_one_is_watched() {
        let parent = Parent::current();
        assert!(matches!(parent.0, Watched::Running(_)), "the test's own parent is running");
        // It is still there, so the wait does not end.
        assert!(tokio::time::timeout(Duration::from_millis(1300), parent.gone()).await.is_err());
        // A parent that is gone is noticed at once; one that cannot be watched, never.
        tokio::time::timeout(Duration::from_secs(1), Parent(Watched::Gone).gone()).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(200), Parent(Watched::Unknown).gone()).await.is_err());
        assert!(parent_of(std::process::id()).is_some());
        // SAFETY: the pseudo handle of this process is always valid.
        assert!(started(unsafe { GetCurrentProcess() }).is_some());
    }

    #[tokio::test]
    async fn a_parent_that_ends_is_noticed() {
        let mut command = Command::new("cmd");
        let mut child = command.args(["/d", "/c", "ping -n 30 127.0.0.1"]).stdout(Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap();
        // Watched the way the daemon watches its parent: through a handle that still means
        // this process after its number has been given to another.
        // SAFETY: the access rights and the process number are plain values.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, child.id()) };
        assert!(!handle.is_null());
        // SAFETY: the handle is valid and nothing else owns it.
        let watched = Parent(Watched::Running(unsafe { OwnedHandle::from_raw_handle(handle) }));
        child.kill().unwrap();
        tokio::time::timeout(Duration::from_secs(5), watched.gone()).await.expect("its end is noticed");
        let _ = child.wait();
    }

    #[test]
    fn programs_are_found_and_named_the_windows_way() {
        assert_eq!(program_name(r"C:\Program Files\Farloop\farloop.exe"), "farloop");
        assert_eq!(program_name(r"C:\Users\Ada\AppData\Local\Farloop\bin\farloop-browser.EXE"), "farloop-browser");
        assert_eq!(program_name("C:/Tools/farloop.exe"), "farloop");
        assert_eq!(program_name("farloop"), "farloop");
        assert_eq!(program_name(".exe"), "");
        assert_eq!(program_name("é"), "é");
        assert_eq!(executable_name("farloop-browser"), "farloop-browser.exe");

        let shell = find_program("cmd").expect("the shell is on every Windows");
        assert!(shell.is_absolute() && shell.file_name().unwrap().eq_ignore_ascii_case("cmd.exe"), "{}", shell.display());
        assert_eq!(find_program("cmd.exe"), Some(shell.clone()));
        assert_eq!(find_program(shell.to_str().unwrap()), Some(shell.clone()));
        assert_eq!(find_program(&shell.with_extension("").to_string_lossy()), Some(shell), "a path with no ending");
        assert_eq!(find_program("farloop-no-such-program"), None);
        assert_eq!(find_program(r"C:\farloop-no-such-folder\cmd.exe"), None);
    }

    #[test]
    fn a_second_name_for_a_program_is_made_once() {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).unwrap();
        let folder = std::env::temp_dir().join(format!("fl-alias-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()));
        std::fs::create_dir_all(&folder).unwrap();
        let target = std::env::current_exe().unwrap();
        let link = folder.join(executable_name("farloop-browser"));

        install_alias(&target, &link).unwrap();
        assert_eq!(link.metadata().unwrap().len(), target.metadata().unwrap().len());
        // The program runs under its second name.
        assert_eq!(program_name(link.to_str().unwrap()), "farloop-browser");
        install_alias(&target, &link).unwrap();

        // Something else under that name is replaced.
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "not a program").unwrap();
        install_alias(&target, &link).unwrap();
        assert_eq!(link.metadata().unwrap().len(), target.metadata().unwrap().len());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_computer_says_its_name_and_its_name_servers() {
        let name = computer_name();
        assert!(!name.is_empty() && !name.contains('\0'), "{name:?}");
        // How many there are depends on the network. Reading them must not fail.
        for server in dns_servers() {
            assert!(!server.is_unspecified(), "{server}");
        }
        // Printing a drawing where the output is not a console passes the text through.
        print_drawing("\x1b[30;47m \u{2580}\u{2584}\u{2588} \x1b[0m");
    }

    #[test]
    fn the_daemon_is_started_without_a_window_and_outlives_the_command() {
        // Any program will do to see how it is started: the shell, told to wait a little.
        let shell = find_program("cmd").unwrap();
        start_detached(&shell, &["/d", "/c", "ping -n 3 127.0.0.1"]).unwrap();
        // It is not a child this test could wait for or that keeps this test alive.
        assert!(start_detached(Path::new(r"C:\farloop-no-such-folder\farloop.exe"), &["daemon"]).is_err());
    }
}
