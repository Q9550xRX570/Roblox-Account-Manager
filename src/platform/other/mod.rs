//! Stand-ins for systems other than Windows.

pub mod machine;

pub fn system_name() -> String {
    std::env::consts::OS.to_owned()
}

pub fn native_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
}
