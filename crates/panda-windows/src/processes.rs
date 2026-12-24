//! Processes: a program ended with everything it started (Unix's process
//! group is a job here), whether one has ended, a console's Ctrl-Break.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null;

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Console::{
    CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent, GetConsoleProcessList,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, OpenThread, PROCESS_SYNCHRONIZE, ResumeThread,
    THREAD_SUSPEND_RESUME, WaitForSingleObject,
};

use crate::{Handle, done};

/// A program and everything it started, and what they started: ended
/// together by [`Job::end`], when this is dropped, and by the system when
/// this process ends, however it ends.
pub struct Job(Handle);

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Job")
    }
}

impl Job {
    fn new() -> io::Result<Job> {
        // SAFETY: no name, the default access; the handle is `Handle`'s.
        #[allow(unsafe_code)]
        let h = unsafe { CreateJobObjectW(null(), null()) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Job(Handle(h));
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure that this kind of information is, and its size.
        #[allow(unsafe_code)]
        done(unsafe {
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        })?;
        Ok(job)
    }

    /// Ends every process of the job at once.
    pub fn end(&self) {
        // SAFETY: the job's own handle.
        #[allow(unsafe_code)]
        unsafe {
            TerminateJobObject(self.0.0, 1);
        }
    }
}

/// Starts `cmd` in a [`Job`] of its own, with no console window. It runs
/// only once it is in the job, so that nothing it starts is outside it.
pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Job)> {
    let job = Job::new()?;
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .spawn()?;
    // SAFETY: both handles are open.
    #[allow(unsafe_code)]
    let ready = done(unsafe { AssignProcessToJobObject(job.0.0, child.as_raw_handle()) })
        .and_then(|()| resume(child.id()));
    if let Err(e) = ready {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    Ok((child, job))
}

/// Lets a process made suspended run: its threads (its first alone, unless
/// another program put one there) resumed.
fn resume(pid: u32) -> io::Result<()> {
    // SAFETY: a list of the system's threads, closed by `Handle`.
    #[allow(unsafe_code)]
    let threads = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if threads == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let threads = Handle(threads);
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut resumed = false;
    // SAFETY: the list's handle, and an entry that says its size.
    #[allow(unsafe_code)]
    let mut more = unsafe { Thread32First(threads.0, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: a thread's number; the handle is checked before it is used.
            #[allow(unsafe_code)]
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                let thread = Handle(thread);
                // SAFETY: an open thread's handle.
                #[allow(unsafe_code)]
                let was = unsafe { ResumeThread(thread.0) };
                resumed |= was != u32::MAX;
            }
        }
        // SAFETY: as `Thread32First`.
        #[allow(unsafe_code)]
        {
            more = unsafe { Thread32Next(threads.0, &mut entry) } != 0;
        }
    }
    match resumed {
        true => Ok(()),
        false => Err(io::Error::other("a program started could not be let run")),
    }
}

/// Whether no process has the number `pid`, or the one that has it has
/// ended. When it cannot be known (another person's process), no.
pub fn has_ended(pid: u32) -> bool {
    // SAFETY: the handle is checked before it is used.
    #[allow(unsafe_code)]
    let h: HANDLE = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if h.is_null() {
        return io::Error::last_os_error().raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32);
    }
    let h = Handle(h);
    // (a process that ended is still there while somebody holds a handle)
    // SAFETY: an open process's handle.
    #[allow(unsafe_code)]
    let ended = unsafe { WaitForSingleObject(h.0, 0) } == WAIT_OBJECT_0;
    ended
}

/// Whether this process has a console to itself: the window was made for it
/// (a double click on the program) and goes when it ends.
pub fn own_console() -> bool {
    let mut list = [0u32; 2];
    // SAFETY: two numbers' room, as said.
    #[allow(unsafe_code)]
    let n = unsafe { GetConsoleProcessList(list.as_mut_ptr(), 2) };
    n == 1
}

/// Ctrl-Break for the process `pid`, started as a group of its own
/// (`CREATE_NEW_PROCESS_GROUP`) in this process's console: how the tests ask
/// a server to stop, as a person does with Ctrl-C. (For one that is no
/// group, Windows ends everything in the console, this process too.)
pub fn interrupt(pid: u32) -> io::Result<()> {
    // SAFETY: numbers only.
    #[allow(unsafe_code)]
    done(unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    /// A `cmd` that starts a `ping` of a minute and says when it has.
    fn parent() -> Command {
        let mut c = Command::new("cmd");
        c.raw_arg("/d /c \"start /b ping -n 60 127.0.0.1 >nul & echo started & ping -n 60 127.0.0.1 >nul\"")
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        c
    }

    #[test]
    fn a_program_is_ended_with_what_it_started() {
        for how in ["ended", "dropped"] {
            let (mut child, job) = spawn(&mut parent()).unwrap();
            let mut out = child.stdout.take().unwrap();
            let mut said = [0; 7];
            out.read_exact(&mut said).unwrap();
            assert_eq!(&said, b"started");
            assert!(!has_ended(child.id()));
            let at = Instant::now();
            match how {
                "ended" => job.end(),
                _ => drop(job),
            }
            child.wait().unwrap();
            assert!(has_ended(child.id()));
            // (the grandchild holds the output too: it closes when both have
            // ended)
            let mut rest = Vec::new();
            out.read_to_end(&mut rest).unwrap();
            assert!(at.elapsed() < Duration::from_secs(20), "{how}");
        }
    }

    #[test]
    fn a_program_that_is_not_there() {
        assert!(spawn(&mut Command::new(r"C:\nowhere\nothing.exe")).is_err());
        assert!(!has_ended(std::process::id()));
    }
}
