//! Which values the settings of Roblox can have.

use std::ops::RangeInclusive;

use crate::core::{Failure, Outcome};

fn whole(text: &str, range: RangeInclusive<i128>) -> Option<String> {
    text.parse()
        .ok()
        .filter(|number| range.contains(number))
        .map(|number: i128| number.to_string())
}

fn number(text: &str) -> Option<f64> {
    text.parse().ok().filter(|number: &f64| number.is_finite())
}

/// Checks a value and brings it into the form that is saved.
pub fn checked(key: &str, kind: &str, value: &str) -> Outcome<String> {
    let text = value.trim();
    let (result, code, title, message) = match key {
        "FramerateCap" => (
            whole(text, -1..=999),
            "ROBLOX_FRAMERATE_VALUE_INVALID",
            "Invalid Framerate Cap",
            "Framerate Cap must be between -1 and 999.",
        ),
        "MasterVolume" => (
            number(text)
                .filter(|volume| (0.0..=1.0).contains(volume))
                .map(|volume| format!("{volume:.1}")),
            "ROBLOX_MASTER_VOLUME_INVALID",
            "Invalid Master Volume",
            "Master Volume must be between 0.0 and 1.0.",
        ),
        "SavedQualityLevel" => (
            whole(text, 0..=10),
            "ROBLOX_START_QUALITY_INVALID",
            "Invalid Start Quality",
            "Start Quality must be between 0 and 10.",
        ),
        _ => {
            let (result, message) = match kind {
                "bool" => {
                    let text = text.to_lowercase();
                    (
                        matches!(&*text, "true" | "false").then_some(text),
                        "Boolean values must be true or false.",
                    )
                }
                "int" | "int64" | "token" => (
                    whole(text, i128::MIN..=i128::MAX),
                    "This setting requires a whole number.",
                ),
                "float" | "double" => (
                    number(text).map(|_| text.to_owned()),
                    "This setting requires a finite decimal number.",
                ),
                _ => return Ok(value.to_owned()),
            };
            return result.ok_or_else(|| {
                Failure::new(
                    "ROBLOX_SETTINGS_VALUE_INVALID",
                    "Invalid Roblox Setting Value",
                    message,
                )
                .detail(format!("Type: {kind}\nValue: {value}"))
            });
        }
    };
    result.ok_or_else(|| {
        Failure::new(code, title, message).detail(format!("Setting: {key}\nValue: {value}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_checked_by_their_type() {
        let value = |kind, text| checked("Other", kind, text).ok();
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(value("bool", " TRUE "), some("true"));
        assert_eq!(value("bool", "yes"), None);
        assert_eq!(value("int", " +7 "), some("7"));
        assert_eq!(
            value("int64", "123456789012345678901"),
            some("123456789012345678901")
        );
        assert_eq!(value("token", "1.5"), None);
        assert_eq!(value("float", " 1e3 "), some("1e3"));
        assert_eq!(value("double", "inf"), None);
        assert_eq!(value("string", " as it is "), some(" as it is "));
    }

    #[test]
    fn known_settings_have_limits() {
        let code = |key, text| checked(key, "int", text).unwrap_err().code;
        assert_eq!(checked("FramerateCap", "int", "-1").unwrap(), "-1");
        assert_eq!(
            code("FramerateCap", "1000"),
            "ROBLOX_FRAMERATE_VALUE_INVALID"
        );
        assert_eq!(
            checked("MasterVolume", "float", "0.300000012").unwrap(),
            "0.3"
        );
        assert_eq!(code("MasterVolume", "1.1"), "ROBLOX_MASTER_VOLUME_INVALID");
        assert_eq!(
            code("SavedQualityLevel", "x"),
            "ROBLOX_START_QUALITY_INVALID"
        );
    }
}
