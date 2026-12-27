//! What is only useful for people who write scripts.

use super::form::{Form, INDENT, Number};
use crate::core::Failure;
use crate::features::websocket::{PORT, WebSocketServer};
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::widgets::check_box;

const DOCUMENTATION: &str = "https://www.evanovarram.com/documentation/developer";

pub struct Developer {
    password: String,
    saved: String,
    /// The password field gets the keyboard.
    focus: bool,
}

impl Developer {
    pub fn new(core: &Core) -> Self {
        let saved = WebSocketServer::password(&core.store);
        Self { password: saved.clone(), saved, focus: false }
    }

    pub fn show(&mut self, form: &mut Form) {
        form.section("DEVELOPER");
        let hint = "Unlock developer-only features.\nEnables Copy Cookie and WebSocket controls.";
        if let Some(on) = form.setting("developer_mode", false, "Developer Mode", hint)
            && !on
        {
            form.core.save_setting("enable_copy_cookie", false);
            form.core.save_setting("websocket_enabled", false);
            form.core.websocket.update();
        }
        let developer = form.core.settings.flag("developer_mode", false);
        let copies = form.core.settings.flag("enable_copy_cookie", false);
        if let Some(on) = form.check_box("Enable Copy Cookie Button", copies, developer, "") {
            form.core.save_setting("enable_copy_cookie", on);
        }

        form.section("WEBSOCKET SERVER");
        let enabled = form.core.settings.flag("websocket_enabled", false);
        if let Some(on) = form.check_box("Enable WebSocket Server", enabled, developer, "") {
            form.core.save_setting("websocket_enabled", on);
            form.core.websocket.update();
        }
        let port = form.number(Number {
            key: "websocket_port",
            caption: "Port",
            default: PORT as f64,
            range: 1024.0..=65535.0,
            indent: INDENT,
            ..Number::default()
        });
        if port.is_some() {
            // The number changes with every key, only the last one counts.
            form.core.restart_timer("websocket port", std::time::Duration::from_millis(800), |app| {
                app.core.websocket.update();
            });
        }
        let enabled = developer && form.core.settings.flag("websocket_enabled", false);
        let required = form.core.settings.flag("websocket_require_password", false);
        let row = form.inner_row(15.0);
        let mut on = required;
        check_box(form.ui, row, "Require Password", &mut on, enabled, "");
        if on != required {
            form.core.save_setting("websocket_require_password", on);
            self.focus = on && self.saved.is_empty();
        }
        let enabled = enabled && form.core.settings.flag("websocket_require_password", false);
        let row = form.named_row("Password", "");
        let row = row.with_min_x(row.max.x - 246.0);
        let (place, set) = Form::split(row, 60.0);
        let focus = std::mem::take(&mut self.focus);
        form.field(place, "websocket password", &mut self.password, |field| {
            field.secret(true).limit(256).enabled(enabled).focus(focus).font(Font::regular(11.0))
        });
        if form.button_at(set, "Set", |button| button.enabled(enabled)).clicked() {
            self.save(form.core);
        }
        if form.wide_button("Read Documentation", |button| button).clicked() {
            form.core.open_link(DOCUMENTATION);
        }
    }

    fn save(&mut self, core: &mut Core) {
        if self.password == self.saved {
            return;
        }
        let result = if self.password.is_empty() {
            let text = "Enter a WebSocket password before clicking Set.";
            Err(Failure::new("WEBSOCKET_PASSWORD_REQUIRED", "WebSocket Password Required", text))
        } else {
            WebSocketServer::set_password(&core.store, &self.password)
        };
        match result {
            Ok(()) => self.saved = self.password.clone(),
            Err(failure) => {
                self.password = self.saved.clone();
                core.show_failure(&failure);
            }
        }
    }
}
