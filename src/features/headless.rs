//! Hides Roblox windows, the games keep running.

use serde_json::Value;

use crate::core::Settings;

/// Accounts whose windows are hidden as soon as they appear.
pub fn auto_hide(settings: &Settings) -> Vec<String> {
    let names = settings.get("headless_auto_hide_accounts");
    let names = names.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let mut result: Vec<String> = Vec::new();
    for name in names {
        if !name.is_empty() && !result.iter().any(|known| known == name) {
            result.push(name.to_owned());
        }
    }
    result
}
