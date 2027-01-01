//! How long another computer needs to answer.

use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::time::Duration;

use windows::Win32::Foundation::GetLastError;
use windows::Win32::NetworkManagement::IpHelper::{
    ICMP_ECHO_REPLY, IP_SUCCESS, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
};

/// Asks once. Many computers and firewalls do not answer. Without an answer it returns the number Windows has for the
/// reason, [`super::super::network::NO_REPLY`] when nothing came in time.
pub fn ping(address: Ipv4Addr, longest: Duration) -> Result<Duration, u32> {
    const MESSAGE: [u8; 32] = *b"abcdefghijklmnopqrstuvwabcdefghi";
    // Room for the answer with the message and what Windows needs behind it, at the right place for its fields.
    let mut answer = [0u64; 32];
    // SAFETY: the handle is open until the end, and both buffers are as large as the call is told.
    let (count, error) = unsafe {
        let handle = IcmpCreateFile().map_err(|error| error.code().0 as u32 & 0xFFFF)?;
        let count = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(address.octets()),
            MESSAGE.as_ptr().cast::<c_void>(),
            MESSAGE.len() as u16,
            None,
            answer.as_mut_ptr().cast::<c_void>(),
            size_of_val(&answer) as u32,
            longest.as_millis().clamp(1, 60_000) as u32,
        );
        // Closing could change it.
        let error = GetLastError().0;
        let _ = IcmpCloseHandle(handle);
        (count, error)
    };
    if count == 0 {
        return Err(error);
    }
    // SAFETY: Windows wrote at least one answer to the beginning.
    let answer = unsafe { answer.as_ptr().cast::<ICMP_ECHO_REPLY>().read() };
    if answer.Status == IP_SUCCESS {
        Ok(Duration::from_millis(answer.RoundTripTime.into()))
    } else {
        Err(answer.Status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::network::NO_REPLY;

    #[test]
    fn this_computer_answers_and_others_may_not() {
        let longest = Duration::from_secs(2);
        assert!(ping(Ipv4Addr::LOCALHOST, longest).unwrap() < longest);
        // An address for documentation, nobody has it. A router on the way can say so before the time is over.
        let silent = ping(Ipv4Addr::new(192, 0, 2, 1), Duration::from_millis(300)).unwrap_err();
        println!("error {silent}, {NO_REPLY} is no reply in time");
        assert_ne!(silent, 0);
    }
}
