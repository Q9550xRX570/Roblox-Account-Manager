//! How long another computer needs to answer.

use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::time::Duration;

use windows::Win32::NetworkManagement::IpHelper::{
    ICMP_ECHO_REPLY, IP_SUCCESS, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
};

/// Asks once. Nothing without an answer in time, many computers and firewalls do not answer.
pub fn ping(address: Ipv4Addr, longest: Duration) -> Option<Duration> {
    const MESSAGE: [u8; 32] = *b"abcdefghijklmnopqrstuvwabcdefghi";
    // Room for the answer with the message and what Windows needs behind it, at the right place for its fields.
    let mut answer = [0u64; 32];
    // SAFETY: the handle is open until the end, and both buffers are as large as the call is told.
    let count = unsafe {
        let handle = IcmpCreateFile().ok()?;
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
        let _ = IcmpCloseHandle(handle);
        count
    };
    if count == 0 {
        return None;
    }
    // SAFETY: Windows wrote at least one answer to the beginning.
    let answer = unsafe { answer.as_ptr().cast::<ICMP_ECHO_REPLY>().read() };
    (answer.Status == IP_SUCCESS).then(|| Duration::from_millis(answer.RoundTripTime.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_answers_and_others_may_not() {
        let longest = Duration::from_secs(2);
        assert!(ping(Ipv4Addr::LOCALHOST, longest).unwrap() < longest);
        // An address for documentation, nobody has it.
        assert_eq!(ping(Ipv4Addr::new(192, 0, 2, 1), Duration::from_millis(300)), None);
    }
}
