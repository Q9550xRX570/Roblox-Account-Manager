//! What Windows knows about running programs.

use std::ffi::c_void;
use std::path::Path;

use windows::Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{CloseHandle, HANDLE, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetFileVersionInfoSizeW, GetFileVersionInfoW, OPEN_EXISTING, VerQueryValueW,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess,
};
use windows::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION;
use windows::core::{HSTRING, PWSTR, Result, w};

use crate::platform::process::{Identity, Running, ends_with_client};

/// A handle that is closed when it is dropped.
pub(super) struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle belongs to this object and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(super) fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Result<Handle> {
    // SAFETY: has no requirements, a wrong ID is an error.
    unsafe { OpenProcess(rights, false, pid) }.map(Handle)
}

struct Entry {
    running: Running,
    name: String,
    parent: u32,
}

/// All programs, read with one call.
fn snapshot() -> Vec<Entry> {
    let mut buffer: Vec<u64> = vec![0; 128 * 1024];
    loop {
        let mut needed = 0;
        let size = size_of_val(buffer.as_slice()) as u32;
        // SAFETY: the buffer is as large as the call is told.
        let status = unsafe {
            NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), size, &mut needed)
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            buffer.resize(needed as usize / 8 + 16 * 1024, 0);
            continue;
        }
        if status.is_err() {
            return Vec::new();
        }
        break;
    }
    let mut entries = Vec::new();
    let mut offset = 0;
    loop {
        // SAFETY: Windows filled the buffer with a list of these records. Each one tells
        // where the next one starts, and its name lies in the same buffer.
        let (record, name) = unsafe {
            let record = buffer.as_ptr().byte_add(offset).cast::<SYSTEM_PROCESS_INFORMATION>().read_unaligned();
            (record, text(&record.ImageName))
        };
        let number = |at: usize| {
            let bytes: [u8; 8] = record.Reserved1[at..at + 8].try_into().expect("eight bytes");
            u64::from_le_bytes(bytes)
        };
        entries.push(Entry {
            running: Running {
                identity: Identity { pid: record.UniqueProcessId.0 as usize as u32, created: number(24) },
                memory: record.WorkingSetSize as u64,
                time: number(32) + number(40),
            },
            name,
            parent: record.Reserved2 as usize as u32,
        });
        if record.NextEntryOffset == 0 {
            return entries;
        }
        offset += record.NextEntryOffset as usize;
    }
}

/// # Safety
/// The text must point to memory that can be read.
unsafe fn text(value: &UNICODE_STRING) -> String {
    if value.Buffer.is_null() {
        return String::new();
    }
    // SAFETY: promised by the caller, the length is in bytes.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(value.Buffer.0, value.Length as usize / 2) })
}

/// Running programs with one of these file names.
pub fn processes(names: &[&str]) -> Vec<Running> {
    let mut found = snapshot();
    found.retain(|entry| names.iter().any(|name| entry.name.eq_ignore_ascii_case(name)));
    found.into_iter().map(|entry| entry.running).collect()
}

/// Ends a client and the parts of Roblox it has started.
pub fn kill_process(pid: u32) -> std::result::Result<(), String> {
    let all = snapshot();
    let mut family: Vec<&Entry> = all.iter().filter(|entry| entry.running.identity.pid == pid).collect();
    let mut index = 0;
    while let Some(parent) = family.get(index).map(|entry| entry.running.identity) {
        // An ID can be used again, so a child has to be younger than its parent.
        family.extend(all.iter().filter(|entry| {
            let child = entry.running.identity;
            entry.parent == parent.pid
                && child.pid != parent.pid
                && child.created >= parent.created
                && ends_with_client(&entry.name)
        }));
        index += 1;
    }
    let mut result = Err(format!("The process {pid} was not found."));
    for (index, entry) in family.iter().enumerate() {
        let ended = open(entry.running.identity.pid, PROCESS_TERMINATE).and_then(|process| {
            // SAFETY: the handle is open.
            unsafe { TerminateProcess(process.0, 1) }
        });
        if index == 0 {
            result = ended.map_err(|error| error.message());
        }
    }
    result
}

/// How the program was started.
pub fn command_line(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buffer: Vec<u64> = vec![0; 1024];
    for _ in 0..3 {
        let mut needed = 0;
        let size = size_of_val(buffer.as_slice()) as u32;
        // SAFETY: the buffer is as large as the call is told.
        let status = unsafe {
            let target = buffer.as_mut_ptr().cast::<c_void>();
            NtQueryInformationProcess(process.0, ProcessCommandLineInformation, target, size, &mut needed)
        };
        if status.is_ok() {
            // SAFETY: Windows wrote a text whose letters are in the same buffer.
            return Some(unsafe { text(&buffer.as_ptr().cast::<UNICODE_STRING>().read()) });
        }
        if needed as usize <= size as usize {
            return None;
        }
        buffer.resize(needed as usize / 8 + 1, 0);
    }
    None
}

fn executable(pid: u32) -> Option<HSTRING> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is as long as the call is told.
    unsafe {
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length).ok()?;
    }
    Some(HSTRING::from_wide(&buffer[..length as usize]))
}

/// The description in the program file.
pub fn description(pid: u32) -> Option<String> {
    let path = executable(pid)?;
    // SAFETY: every pointer leads into `data`, which lives until the end.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let mut value: *mut c_void = std::ptr::null_mut();
        let mut length = 0;
        let block = data.as_ptr().cast();
        if !VerQueryValueW(block, w!("\\VarFileInfo\\Translation"), &mut value, &mut length).as_bool() || length < 4 {
            return None;
        }
        let [language, code_page] = value.cast::<[u16; 2]>().read_unaligned();
        let key = format!("\\StringFileInfo\\{language:04X}{code_page:04X}\\FileDescription");
        if !VerQueryValueW(block, &HSTRING::from(key), &mut value, &mut length).as_bool() || length == 0 {
            return None;
        }
        let letters = std::slice::from_raw_parts(value.cast::<u16>(), length as usize);
        Some(String::from_utf16_lossy(letters).trim_end_matches('\0').to_owned())
    }
}

/// The programs that have a file open, this one included when it reads the file.
pub fn file_users(path: &Path) -> Vec<u32> {
    let rights = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: the path lives until the call returns.
    let file = unsafe {
        let (path, reading) = (HSTRING::from(path), FILE_READ_ATTRIBUTES.0);
        CreateFileW(&path, reading, rights, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None)
    };
    let Ok(file) = file.map(Handle) else { return Vec::new() };
    let mut buffer = [0usize; 256];
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the buffer is as large as the call is told.
    let result = unsafe {
        let (target, size) = (buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32);
        NtQueryInformationFile(file.0, &mut status, target, size, FileProcessIdsUsingFileInformation)
    };
    if result.is_err() {
        return Vec::new();
    }
    // The number of the IDs is in front of them.
    let count = buffer[0] as u32 as usize;
    buffer[1..].iter().take(count).map(|pid| *pid as u32).collect()
}

/// Hands memory the program does not need right now back to Windows.
pub fn trim_memory(pid: u32) -> bool {
    let rights = PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA;
    // SAFETY: the handle is open.
    open(pid, rights).is_ok_and(|process| unsafe { EmptyWorkingSet(process.0) }.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn programs_of_the_user_outlive_the_client_that_has_started_them() {
        // The command prompt is the client, and what it starts could be a browser.
        let mut parent =
            Command::new("cmd").args(["/c", "ping -n 60 127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let child = || {
            let all = snapshot();
            let found =
                all.iter().find(|entry| entry.parent == parent.id() && entry.name.eq_ignore_ascii_case("ping.exe"));
            found.map(|entry| entry.running.identity)
        };
        let start = Instant::now();
        let child = loop {
            if let Some(child) = child() {
                break child;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        };
        kill_process(parent.id()).unwrap();
        parent.wait().unwrap();
        let is_running = || snapshot().iter().any(|entry| entry.running.identity == child);
        assert!(is_running());
        kill_process(child.pid).unwrap();
        while is_running() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
