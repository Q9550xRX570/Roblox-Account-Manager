pub fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub fn architecture() -> String {
    std::env::consts::ARCH.to_owned()
}

fn user_id() -> String {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").map_or_else(|_| "0".into(), |data| data.uid().to_string())
}

/// What the hardware key is made from.
pub fn identifiers() -> Vec<String> {
    vec![host_name(), user_id()]
}

/// The same as version 2.6.4 collected it.
pub fn identifiers_v264() -> Vec<String> {
    identifiers()
}
