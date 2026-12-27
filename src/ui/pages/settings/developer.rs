//! What is only useful for people who write scripts.

use crate::ui::pages::form::Form;

pub fn show(form: &mut Form) {
    form.section("DEVELOPER");
    let hint = "Unlock developer-only features.\nEnables Copy Cookie.";
    if form.setting("developer_mode", false, "Developer Mode", hint) == Some(false) {
        form.core.save_setting("enable_copy_cookie", false);
    }
    let developer = form.core.settings.flag("developer_mode", false);
    let copies = form.core.settings.flag("enable_copy_cookie", false);
    if let Some(on) = form.check_box("Enable Copy Cookie Button", copies, developer, "") {
        form.core.save_setting("enable_copy_cookie", on);
    }
}
