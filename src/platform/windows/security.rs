//! Administrator rights, signatures of programs and locks other programs respect.

use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GENERIC_READ, GetLastError, HANDLE, HLOCAL, HWND,
    INVALID_HANDLE_VALUE, LocalFree, SetLastError,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::Cryptography::{
    CERT_NAME_ATTR_TYPE, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CertGetNameStringW, CryptProtectData,
    CryptUnprotectData,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
    WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
    WTD_UI_NONE, WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_NAME_NORMALIZED, FILE_SHARE_READ, GetFinalPathNameByHandleW,
};
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use super::{CREATE_NO_WINDOW, kill_process};

/// Runs a function of Windows that turns some bytes into others.
fn convert(
    bytes: &[u8],
    work: impl FnOnce(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    work(&input, &mut output)?;
    // SAFETY: Windows has given this memory to the program, it is copied before it is freed.
    unsafe {
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}

/// Encrypts something so only this Windows account can read it.
pub fn protect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    // SAFETY: the input is only read and lives until the call returns.
    convert(bytes, |input, output| unsafe {
        CryptProtectData(input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

pub fn unprotect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    // SAFETY: the input is only read and lives until the call returns.
    convert(bytes, |input, output| unsafe {
        CryptUnprotectData(input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

pub fn is_admin() -> bool {
    // SAFETY: has no requirements.
    unsafe { IsUserAnAdmin() }.as_bool()
}

/// Puts an argument into a command line so the program gets it unchanged.
fn quote(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut result = String::from('"');
    let mut backslashes = 0;
    for letter in argument.chars() {
        if letter == '\\' {
            backslashes += 1;
            continue;
        }
        // Backslashes only mean something else in front of a quotation mark.
        let count = if letter == '"' { backslashes * 2 + 1 } else { backslashes };
        result.extend(std::iter::repeat_n('\\', count));
        result.push(letter);
        backslashes = 0;
    }
    result.extend(std::iter::repeat_n('\\', backslashes * 2));
    result.push('"');
    result
}

/// Starts this program again with administrator rights, Windows asks the user first.
pub fn restart_as_admin(owner: isize, arguments: &[String]) -> io::Result<()> {
    let program = HSTRING::from(std::env::current_exe()?.as_path());
    let line = HSTRING::from(arguments.iter().map(|argument| quote(argument)).collect::<Vec<_>>().join(" "));
    let folder = HSTRING::from(std::env::current_dir()?.as_path());
    let owner = (owner != 0).then_some(HWND(owner as *mut _));
    // SAFETY: the texts live until the call returns.
    let result = unsafe { ShellExecuteW(owner, w!("runas"), &program, &line, &folder, SW_SHOWNORMAL) };
    // Values up to 32 are errors.
    let code = result.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(io::Error::other(format!("Windows did not start the elevated app (code {code}).")))
    }
}

/// A name in the system that only one program can own.
pub struct NamedMutex {
    handle: HANDLE,
    /// Whether nobody had it before.
    pub owned: bool,
}

// SAFETY: the handle can be used and closed by every thread.
unsafe impl Send for NamedMutex {}

impl NamedMutex {
    pub fn create(name: &str) -> io::Result<Self> {
        let name = HSTRING::from(name);
        // SAFETY: the name lives until the call returns.
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let handle = CreateMutexW(None, true, &name)?;
            Ok(Self { handle, owned: GetLastError() != ERROR_ALREADY_EXISTS })
        }
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        // SAFETY: the handle is valid until here. Only the thread that created it can
        // give it back, for others this is an error without consequences.
        unsafe {
            if self.owned {
                let _ = ReleaseMutex(self.handle);
            }
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Keeps every other program from opening a file.
pub struct FileLock {
    _file: File,
}

impl FileLock {
    /// Creates the file when it is missing, never changes what is in it.
    pub fn new(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Creating needs `write`, but only reading is asked for. So files that are
        // protected against changes work as well.
        let mut options = File::options();
        options.write(true).create(true).truncate(false).access_mode(GENERIC_READ.0).share_mode(0);
        Ok(Self { _file: options.open(path)? })
    }
}

/// Opens a program so nobody can change or replace it meanwhile.
fn open_unchanged(path: &Path) -> io::Result<File> {
    File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path)
}

/// The organization that signed a file, when Windows trusts the signature.
fn signer(file: &File) -> Option<String> {
    let handle = HANDLE(file.as_raw_handle());
    let mut path = [0u16; 1024];
    // SAFETY: the file is open and the buffer knows its length.
    let length = unsafe { GetFinalPathNameByHandleW(handle, &mut path, FILE_NAME_NORMALIZED) } as usize;
    if length == 0 || length >= path.len() {
        return None;
    }
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: handle,
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let nobody = HWND(INVALID_HANDLE_VALUE.0);
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `info`, `path` and `data` live until the state is closed again, and the
    // pointers into the state are only used before that.
    unsafe {
        let status = WinVerifyTrust(nobody, &mut action, (&raw mut data).cast());
        let name = (status == 0).then(|| signer_name(data.hWVTStateData)).flatten();
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(nobody, &mut action, (&raw mut data).cast());
        name
    }
}

/// # Safety
///
/// `state` has to come from a successful check that is not closed yet.
unsafe fn signer_name(state: HANDLE) -> Option<String> {
    // SAFETY: every pointer is checked before it is used.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let certificate = WTHelperGetProvCertFromChain(signer, 0);
        if certificate.is_null() || (*certificate).pCert.is_null() {
            return None;
        }
        let organization = c"2.5.4.10".as_ptr().cast();
        let mut name = [0u16; 256];
        let length =
            CertGetNameStringW((*certificate).pCert, CERT_NAME_ATTR_TYPE, 0, Some(organization), Some(&mut name));
        // The end mark is counted.
        (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
    }
}

pub fn signer_of(path: &Path) -> Option<String> {
    signer(&open_unchanged(path).ok()?)
}

fn folder(read: impl Fn(&mut [u16]) -> u32) -> PathBuf {
    let mut buffer = [0u16; 260];
    let length = read(&mut buffer) as usize;
    String::from_utf16_lossy(&buffer[..length.min(buffer.len())]).into()
}

/// The folders Windows itself is in, first the one with the programs.
fn system_folders() -> [PathBuf; 2] {
    // SAFETY: both only write to the buffer.
    unsafe {
        [
            folder(|buffer| GetSystemDirectoryW(Some(buffer))),
            folder(|buffer| GetWindowsDirectoryW(Some(buffer))),
        ]
    }
}

/// Creates a folder only administrators can change.
fn protected_folder() -> io::Result<PathBuf> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    // Nobody else can change the Windows folder, so the way to the new one is safe too.
    let path = system_folders()[1].join("Temp").join(format!("ram-h64-{name}"));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the descriptor is valid until it is freed at the end.
    unsafe {
        // Full access for the system and administrators, nothing inherited from above.
        let rights = w!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
        ConvertStringSecurityDescriptorToSecurityDescriptorW(rights, SDDL_REVISION_1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let result = CreateDirectoryW(&HSTRING::from(path.as_path()), Some(&attributes));
        LocalFree(Some(HLOCAL(descriptor.0)));
        result?;
    }
    Ok(path)
}

/// A copy of a program that is signed by a known organization. Programs without
/// administrator rights cannot change it.
pub struct TrustedProgram {
    folder: PathBuf,
    path: PathBuf,
    /// Keeps the copy from being changed or deleted as long as it is used.
    lock: Option<File>,
}

impl TrustedProgram {
    pub fn copy(source: &Path, organization: &str) -> io::Result<Self> {
        let untrusted = || io::Error::other(format!("{} is not signed by {organization}.", source.display()));
        // The file cannot change while it is open, so what is checked is what is copied.
        let mut file = open_unchanged(source)?;
        if signer(&file).as_deref() != Some(organization) {
            return Err(untrusted());
        }
        let mut bytes = Vec::new();
        file.rewind()?;
        file.read_to_end(&mut bytes)?;

        let folder = protected_folder()?;
        let path = folder.join(source.file_name().unwrap_or_default());
        let mut copy = Self { folder, path, lock: None };
        File::create_new(&copy.path)?.write_all(&bytes)?;
        let mut file = open_unchanged(&copy.path)?;
        let mut written = Vec::new();
        file.read_to_end(&mut written)?;
        if written != bytes || signer(&file).as_deref() != Some(organization) {
            return Err(io::Error::other("The protected copy did not match the verified file."));
        }
        copy.lock = Some(file);
        Ok(copy)
    }

    /// Runs the program without a window. Returns its exit code and everything it wrote.
    pub fn run(&self, arguments: &[&str], limit: Duration) -> io::Result<(i32, String)> {
        // Only the folders of Windows are searched for libraries.
        let search = std::env::join_paths(system_folders()).map_err(io::Error::other)?;
        let child = Command::new(&self.path)
            .args(arguments)
            .current_dir(&self.folder)
            .env("PATH", search)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let pid = child.id();
        let (sender, result) = channel();
        thread::spawn(move || sender.send(child.wait_with_output()));
        let Ok(output) = result.recv_timeout(limit) else {
            // The other thread still has the program open, so the ID cannot belong to another one.
            let _ = kill_process(pid);
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("no answer within {} s", limit.as_secs())));
        };
        let output = output?;
        let text = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        Ok((output.status.code().unwrap_or(-1), text.join("\n")))
    }
}

impl Drop for TrustedProgram {
    fn drop(&mut self) {
        self.lock = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_bytes_can_be_read_again() {
        for bytes in [&b"pass word"[..], b""] {
            let hidden = protect(bytes).unwrap();
            assert_ne!(hidden, bytes);
            assert_eq!(unprotect(&hidden).unwrap(), bytes);
        }
        assert!(unprotect(b"something else").is_err());
    }

    #[test]
    fn arguments_arrive_unchanged() {
        assert_eq!(quote("--data-dir"), "--data-dir");
        assert_eq!(quote(""), "\"\"");
        assert_eq!(quote(r"C:\My Data\"), r#""C:\My Data\\""#);
        assert_eq!(quote(r#"a "b" c"#), r#""a \"b\" c""#);
        assert_eq!(quote(r#"a \" c"#), r#""a \\\" c""#);
    }
}
