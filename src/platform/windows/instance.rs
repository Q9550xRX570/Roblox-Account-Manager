//! Lets copies of the program notice each other.

use std::io;
use std::thread;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HLOCAL, LocalFree, SetLastError, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{
    CREATE_EVENT, CreateEventExW, EVENT_MODIFY_STATE, INFINITE, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{HSTRING, w};

use super::processes::Handle;

/// A name that stays taken until the last program that knows it has ended.
pub struct Instance {
    event: Handle,
    /// Whether nobody had the name before.
    pub is_first: bool,
}

// SAFETY: the handle can be used and closed by every thread.
unsafe impl Send for Instance {}

impl Instance {
    pub fn claim(name: &str) -> io::Result<Self> {
        let name = HSTRING::from(format!("Local\\{name}"));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the texts live until the calls return, the descriptor until it is freed.
        unsafe {
            // A copy with administrator rights can be called by one without them.
            let rights = w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x00100002;;;IU)S:(ML;;NW;;;ME)");
            ConvertStringSecurityDescriptorToSecurityDescriptorW(rights, SDDL_REVISION_1, &mut descriptor, None)?;
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let access = EVENT_MODIFY_STATE.0 | SYNCHRONIZATION_SYNCHRONIZE.0;
            SetLastError(ERROR_SUCCESS);
            let event = CreateEventExW(Some(&attributes), &name, CREATE_EVENT(0), access);
            let is_first = GetLastError() != ERROR_ALREADY_EXISTS;
            LocalFree(Some(HLOCAL(descriptor.0)));
            Ok(Self { event: Handle(event?), is_first })
        }
    }

    /// Asks the first program with this name to show itself.
    pub fn call(&self) -> io::Result<()> {
        // SAFETY: the handle is open.
        unsafe {
            // The user started this program just now, so only it can pass on the right to come to the front.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            Ok(SetEvent(self.event.0)?)
        }
    }

    fn wait(&self) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.event.0, INFINITE) == WAIT_OBJECT_0 }
    }

    /// Keeps the name until the program ends and runs `called` for every [`Self::call`].
    pub fn listen(self, called: impl Fn() + Send + 'static) -> io::Result<()> {
        let work = move || {
            while self.wait() {
                called();
            }
        };
        thread::Builder::new().name("instance".into()).spawn(work).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_first_one_is_called_by_the_others() {
        let name = format!("ram-test-{}", crate::core::uuid::new());
        let first = Instance::claim(&name).unwrap();
        assert!(first.is_first);
        assert!(Instance::claim(&format!("{name}-other")).unwrap().is_first);
        let second = Instance::claim(&name).unwrap();
        assert!(!second.is_first);
        // Whoever comes later still finds the name taken.
        drop(first);
        let first = Instance::claim(&name).unwrap();
        assert!(!first.is_first);
        drop((first, second));

        let (sender, calls) = channel();
        let first = Instance::claim(&name).unwrap();
        assert!(first.is_first);
        first.listen(move || sender.send(()).unwrap()).unwrap();
        for _ in 0..2 {
            Instance::claim(&name).unwrap().call().unwrap();
            calls.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert!(calls.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
