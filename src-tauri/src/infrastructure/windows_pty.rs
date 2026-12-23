use super::process_scope::ProcessScope;
use portable_pty::{CommandBuilder, ExitStatus, PtySize};
use std::ffi::{c_void, OsStr};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{
    ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::*;

pub struct Master(HPCON);

impl Master {
    pub fn resize(&self, size: PtySize) -> io::Result<()> {
        check_hresult(unsafe { ResizePseudoConsole(self.0, console_size(size)) })
    }
}

impl Drop for Master {
    fn drop(&mut self) {
        unsafe { ClosePseudoConsole(self.0) };
    }
}

pub struct Child(OwnedHandle);

impl Child {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.wait_for(0)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.wait_for(INFINITE)?
            .ok_or_else(|| io::Error::other("Unexpected process wait timeout"))
    }

    fn wait_for(&self, timeout: u32) -> io::Result<Option<ExitStatus>> {
        let handle = self.0.as_raw_handle();
        match unsafe { WaitForSingleObject(handle, timeout) } {
            WAIT_TIMEOUT => return Ok(None),
            WAIT_OBJECT_0 => {}
            _ => return Err(io::Error::last_os_error()),
        }
        let mut code = 0;
        check_win32(unsafe { GetExitCodeProcess(handle, &mut code) })?;
        Ok(Some(ExitStatus::with_exit_code(code)))
    }
}

pub fn open(
    command: &CommandBuilder,
    directory: &Path,
    size: PtySize,
) -> io::Result<(Master, Child, File, File, ProcessScope)> {
    let scope = ProcessScope::create()?;
    let (host_input, terminal_input) = pipe()?;
    let (terminal_output, host_output) = pipe()?;
    let mut pseudoconsole = 0;
    check_hresult(unsafe {
        CreatePseudoConsole(
            console_size(size),
            host_input.as_raw_handle(),
            host_output.as_raw_handle(),
            0,
            &mut pseudoconsole,
        )
    })?;
    let master = Master(pseudoconsole);
    let child = spawn(command, directory, &master, &scope)?;
    Ok((
        master,
        child,
        terminal_input.into(),
        terminal_output.into(),
        scope,
    ))
}

fn spawn(
    command: &CommandBuilder,
    directory: &Path,
    master: &Master,
    scope: &ProcessScope,
) -> io::Result<Child> {
    // The process joins its job during CreateProcessW, before any user code runs.
    // Attribute values and their backing list live until CreateProcessW returns.
    let mut jobs = [scope.handle()];
    let mut attributes = AttributeList::new(2)?;
    check_win32(unsafe {
        UpdateProcThreadAttribute(
            attributes.ptr(),
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            jobs.as_mut_ptr().cast(),
            std::mem::size_of_val(&jobs),
            null_mut(),
            null_mut(),
        )
    })?;
    check_win32(unsafe {
        UpdateProcThreadAttribute(
            attributes.ptr(),
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            master.0 as *mut c_void,
            std::mem::size_of::<HPCON>(),
            null_mut(),
            null_mut(),
        )
    })?;
    let start = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: INVALID_HANDLE_VALUE,
            hStdOutput: INVALID_HANDLE_VALUE,
            hStdError: INVALID_HANDLE_VALUE,
            ..Default::default()
        },
        lpAttributeList: attributes.ptr(),
    };
    let mut process: PROCESS_INFORMATION = Default::default();
    let mut command_line = Vec::new();
    for arg in command.get_argv() {
        if !command_line.is_empty() {
            command_line.push(b' ' as u16);
        }
        append_argument(&mut command_line, arg)?;
    }
    command_line.push(0);
    let directory = nul_terminated(directory.as_os_str())?;
    let mut environment = Vec::new();
    for (key, value) in command.iter_full_env_as_str() {
        environment.extend(nul_terminated(OsStr::new(&format!("{key}={value}")))?);
    }
    environment.extend([0, 0]);

    check_win32(unsafe {
        CreateProcessW(
            null(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            directory.as_ptr(),
            &start.StartupInfo,
            &mut process,
        )
    })?;
    let _main_thread = unsafe { OwnedHandle::from_raw_handle(process.hThread) };
    Ok(Child(unsafe {
        OwnedHandle::from_raw_handle(process.hProcess)
    }))
}

struct AttributeList(Vec<usize>);

impl AttributeList {
    fn new(count: u32) -> io::Result<Self> {
        let mut length = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut length) };
        let mut storage = vec![0usize; length.div_ceil(std::mem::size_of::<usize>())];
        check_win32(unsafe {
            InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), count, 0, &mut length)
        })?;
        Ok(Self(storage))
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.ptr()) };
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    check_win32(unsafe { CreatePipe(&mut read, &mut write, null(), 0) })?;
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

fn console_size(size: PtySize) -> COORD {
    COORD {
        X: size.cols as i16,
        Y: size.rows as i16,
    }
}

fn check_win32(success: i32) -> io::Result<()> {
    if success != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn check_hresult(result: i32) -> io::Result<()> {
    if result >= 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result))
    }
}

fn nul_terminated(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = value.encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Embedded NUL in process argument",
        ));
    }
    units.push(0);
    Ok(units)
}

fn append_argument(output: &mut Vec<u16>, value: &OsStr) -> io::Result<()> {
    let mut units = nul_terminated(value)?;
    units.pop();
    let quote = b'"' as u16;
    let slash = b'\\' as u16;
    if !units.is_empty()
        && !units
            .iter()
            .any(|unit| matches!(*unit, 9 | 10 | 11 | 32 | 34))
    {
        output.extend(units);
        return Ok(());
    }
    output.push(quote);
    let mut slashes = 0;
    for unit in units {
        if unit == slash {
            slashes += 1;
            continue;
        }
        let count = if unit == quote {
            slashes * 2 + 1
        } else {
            slashes
        };
        output.extend(std::iter::repeat_n(slash, count));
        output.push(unit);
        slashes = 0;
    }
    output.extend(std::iter::repeat_n(slash, slashes * 2));
    output.push(quote);
    Ok(())
}
