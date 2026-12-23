#[cfg(target_os = "linux")]
use portable_pty::Child;
use std::io;

#[cfg(windows)]
pub struct ProcessScope(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl ProcessScope {
    pub fn create() -> io::Result<Self> {
        use std::os::windows::io::FromRawHandle;
        use std::ptr::null;
        use windows_sys::Win32::System::JobObjects::*;
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let owned = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(job) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        if configured == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(owned))
    }

    pub fn handle(&self) -> windows_sys::Win32::Foundation::HANDLE {
        use std::os::windows::io::AsRawHandle;
        self.0.as_raw_handle()
    }

    pub fn stop(&self) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
use std::collections::{hash_map::Entry, HashMap};

#[cfg(target_os = "linux")]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

#[cfg(target_os = "linux")]
pub struct ProcessScope {
    session: i32,
    leader: OwnedFd,
}

#[cfg(target_os = "linux")]
impl ProcessScope {
    pub fn attach(child: &dyn Child) -> io::Result<Self> {
        let session = child
            .process_id()
            .ok_or_else(|| io::Error::other("Missing PTY session ID"))?
            as i32;
        Ok(Self {
            session,
            leader: open_pid(session)?,
        })
    }

    pub fn finished(&self) -> io::Result<bool> {
        process_finished(&self.leader)
    }

    pub fn stop(&self) -> io::Result<()> {
        // Keep the session leader unreaped while discovering members so the kernel
        // cannot reuse its session ID. Pin member identities with pidfds and
        // freeze every member before the final inventory to close the fork race.
        send_signal(&self.leader, libc::SIGSTOP)?;
        let mut members = HashMap::new();
        let collected = self.freeze_members(&mut members);
        let mut first_signal_error = None;
        for member in members.values().chain(std::iter::once(&self.leader)) {
            if let Err(error) = send_signal(member, libc::SIGKILL) {
                first_signal_error.get_or_insert(error);
            }
        }
        collected?;
        first_signal_error.map_or(Ok(()), Err)
    }

    fn freeze_members(&self, members: &mut HashMap<i32, OwnedFd>) -> io::Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            self.discover_members(members)?;
            if process_quiet(self.session)
                && members.iter().all(|(pid, member)| {
                    process_finished(member).unwrap_or(false) || process_quiet(*pid)
                })
                && !self.discover_members(members)?
            {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Could not quiesce all PTY session processes",
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn discover_members(&self, members: &mut HashMap<i32, OwnedFd>) -> io::Result<bool> {
        let mut changed = false;
        for entry in std::fs::read_dir("/proc")?.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<i32>().ok())
            else {
                continue;
            };
            if pid == self.session || unsafe { libc::getsid(pid) } != self.session {
                continue;
            }
            if let Some(member) = members.get(&pid) {
                if process_finished(member)? && !process_quiet(pid) {
                    members.remove(&pid);
                }
            }
            if let Entry::Vacant(entry) = members.entry(pid) {
                let member = match open_pid(pid) {
                    Ok(member) => member,
                    Err(error) if error.raw_os_error() == Some(libc::ESRCH) => continue,
                    Err(error) => return Err(error),
                };
                if unsafe { libc::getsid(pid) } == self.session {
                    send_signal(&member, libc::SIGSTOP)?;
                    entry.insert(member);
                    changed = true;
                }
            }
        }
        Ok(changed)
    }
}

#[cfg(target_os = "linux")]
fn open_pid(pid: i32) -> io::Result<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

#[cfg(target_os = "linux")]
fn send_signal(process: &OwnedFd, signal: i32) -> io::Result<()> {
    let result = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            process.as_raw_fd(),
            signal,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        )
    };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn process_quiet(pid: i32) -> bool {
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit_once(") ")
                .and_then(|(_, rest)| rest.chars().next())
        });
    matches!(state, None | Some('T' | 't' | 'Z' | 'X'))
}

#[cfg(target_os = "linux")]
fn process_finished(process: &OwnedFd) -> io::Result<bool> {
    let mut descriptor = libc::pollfd {
        fd: process.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    if unsafe { libc::poll(&mut descriptor, 1, 0) } == -1 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error);
    }
    Ok(descriptor.revents & libc::POLLIN != 0)
}
