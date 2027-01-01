//! What identifies this computer. The key of the account file is made from it, so the
//! values have to be exactly the ones the Python version reads.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize,
    EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64,
    IMAGE_FILE_MACHINE_I386,
};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VariantClear};
use windows::Win32::System::Wmi::{
    IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE, WbemLocator,
};
use windows::core::{BSTR, HSTRING, PCWSTR, PWSTR};

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

const VALUES: [(&str, &str); 3] = [
    ("Win32_ComputerSystemProduct", "UUID"),
    ("Win32_Processor", "ProcessorId"),
    ("Win32_BaseBoard", "SerialNumber"),
];

pub fn host_name() -> String {
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is as long as the call is told.
    let result = unsafe {
        GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(PWSTR(buffer.as_mut_ptr())), &mut length)
    };
    if result.is_err() {
        return std::env::var("COMPUTERNAME").unwrap_or_default();
    }
    String::from_utf16_lossy(&buffer[..length as usize])
}

/// The processor type in the words of Windows.
pub fn architecture() -> String {
    let (mut program, mut machine) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    // SAFETY: both results are valid places.
    let known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut program, Some(&mut machine)) }.is_ok();
    match machine {
        IMAGE_FILE_MACHINE_ARM64 if known => "ARM64".into(),
        IMAGE_FILE_MACHINE_I386 if known => "x86".into(),
        _ => "AMD64".into(),
    }
}

/// What the hardware key is made from.
pub fn identifiers() -> Vec<String> {
    // COM gets a thread of its own, other parts of the program start it differently.
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(from_wmi().ok().flatten()));
    // Windows can need long right after it has started, and a broken installation never answers.
    let direct = receiver.recv_timeout(Duration::from_secs(20)).ok().flatten();
    direct.unwrap_or_else(|| {
        let values = from_powershell();
        // Once more, a key that is made from only some of the values is hard to find again.
        if values.len() == VALUES.len() { values } else { from_powershell() }
    })
}

/// `None` when the answer could differ from the one PowerShell gives.
fn from_wmi() -> windows::core::Result<Option<Vec<String>>> {
    // SAFETY: COM is started before and ended after everything that uses it.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = connect().and_then(|service| {
            let mut values = Vec::new();
            for (class, property) in VALUES {
                match read(&service, class, property)? {
                    Some(value) => values.push(value),
                    None => return Ok(None),
                }
            }
            Ok(Some(values))
        });
        CoUninitialize();
        result
    }
}

unsafe fn connect() -> windows::core::Result<IWbemServices> {
    let none = BSTR::new();
    // SAFETY: the caller has started COM.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let service = locator.ConnectServer(&BSTR::from("root\\cimv2"), &none, &none, &none, 0, &none, None)?;
        CoSetProxyBlanket(
            &service,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(service)
    }
}

/// The value, if there is exactly one and it is not blank.
unsafe fn read(service: &IWbemServices, class: &str, property: &str) -> windows::core::Result<Option<String>> {
    let query = BSTR::from(format!("SELECT {property} FROM {class}"));
    let mut found = Vec::new();
    // SAFETY: the caller has started COM, all places are valid during the calls.
    unsafe {
        let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
        let rows = service.ExecQuery(&BSTR::from("WQL"), &query, flags, None)?;
        loop {
            let mut row = [None];
            let mut count = 0;
            rows.Next(WBEM_INFINITE, &mut row, &mut count).ok()?;
            let [Some(row)] = row else { break };
            let mut value = VARIANT::default();
            row.Get(&HSTRING::from(property), 0, &mut value, None, None)?;
            let content = &value.Anonymous.Anonymous;
            let text = (content.vt == VT_BSTR).then(|| String::from_utf16_lossy(&content.Anonymous.bstrVal));
            VariantClear(&mut value)?;
            found.push(text);
        }
    }
    Ok(match found.as_slice() {
        [Some(value)] if !value.trim().is_empty() => Some(value.trim().to_owned()),
        _ => None,
    })
}

fn powershell(command: &str, limit: Duration) -> Option<String> {
    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .creation_flags(super::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        output.read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                return None;
            }
        }
    };
    let bytes = reader.join().ok()?.ok()?;
    // Bytes that are no text are left out, like Python does.
    let text: String = bytes.utf8_chunks().map(|chunk| chunk.valid()).collect();
    status.success().then_some(text)
}

fn from_powershell() -> Vec<String> {
    let readers = VALUES.map(|(class, property)| {
        let command = format!("(Get-CimInstance {class}).{property}");
        thread::spawn(move || powershell(&command, Duration::from_secs(10)))
    });
    let mut values: Vec<String> = Vec::new();
    for reader in readers {
        match reader.join().ok().flatten() {
            Some(value) => values.push(value.trim().to_owned()),
            None => {
                values.extend([host_name(), architecture()]);
                break;
            }
        }
    }
    values
}

/// The same as version 2.6.4 collected it.
pub fn identifiers_v264() -> Vec<String> {
    let command = "$computer=Get-CimInstance Win32_ComputerSystemProduct;\
                   $processor=Get-CimInstance Win32_Processor;\
                   $board=Get-CimInstance Win32_BaseBoard;\
                   Write-Output $computer.UUID;\
                   Write-Output $processor.ProcessorId;\
                   Write-Output $board.SerialNumber";
    match powershell(command, Duration::from_secs(15)) {
        Some(output) => {
            output.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect()
        }
        None => vec![host_name(), architecture()],
    }
}
