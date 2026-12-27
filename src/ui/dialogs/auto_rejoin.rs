//! Adds accounts to Auto-Rejoin or changes how one is watched.

use egui::{Align2, Color32, Key, Pos2, Rect, Ui, Vec2, pos2, vec2};

use super::account_picker::AccountPicker;
use super::{ButtonRow, Dialog, Message, dialog_button, modern};
use crate::features::auto_rejoin::Config;
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::pages::form::{Form, font};
use crate::ui::pages::modern::show_form;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Field, Look, NumberField, Scroll, area, button, check_box, clipped, combo, radio};

const SMALL: Font = Font::regular(11.0);
const HEADING: Font = Font::semibold(12.0);
/// Room around the contents, and between the two halves.
const MARGIN: f32 = 16.0;
const TOP: f32 = 58.0;
const ABOUT: &str = "These accounts join their game again when they lose the connection. \
    Ctrl / Shift to select multiple accounts.";
/// Room between the accounts and the answers in the modern interface.
const BETWEEN: f32 = 18.0;

/// The options that are turned on or off: name, state, whether it can be changed, explanation.
fn checks(config: &mut Config) -> [(&'static str, &mut bool, bool, &'static str); 4] {
    let presence = config.check_presence;
    [
        (
            "Check account presence",
            &mut config.check_presence,
            true,
            "Check whether the account is still online in Roblox before launching.",
        ),
        (
            "Also check the joined game",
            &mut config.check_place_id,
            presence,
            "Check whether the account is still in the game it last joined.",
        ),
        ("Check internet before launch", &mut config.check_internet, true, ""),
        ("Temporary lock after repeated launches", &mut config.temp_lock, true, ""),
    ]
}

pub struct RejoinSetup {
    /// `None` adds accounts, otherwise the one that is changed.
    account: Option<String>,
    config: Config,
    interval: f64,
    retries: f64,
    accounts: Option<AccountPicker>,
    /// The field with a wrong answer gets the keyboard.
    focus_user: bool,
}

impl RejoinSetup {
    fn new(config: Config) -> Self {
        Self {
            account: None,
            interval: config.check_interval as f64,
            retries: config.max_retries as f64,
            config,
            accounts: None,
            focus_user: false,
        }
    }

    pub fn add(core: &Core) -> Self {
        let mut accounts = AccountPicker::new(core, &[]);
        accounts.warns = true;
        Self { accounts: Some(accounts), ..Self::new(Config::default()) }
    }

    pub fn edit(account: &str, config: &Config) -> Self {
        Self { account: Some(account.to_owned()), ..Self::new(config.clone()) }
    }

    /// What is wrong with the answers.
    fn problem(&self) -> Option<Message> {
        let config = &self.config;
        let (user, place) = (config.target_user.trim(), config.place_id.trim());
        let number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        let zero = |text: &str| number(text) && text.bytes().all(|byte| byte == b'0');
        if config.join_user {
            let letters = user.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            if user.is_empty() || user.len() > 20 || !letters {
                return Some(Message::warning("Invalid User", "Enter a Roblox username or user ID."));
            }
            if zero(user) {
                return Some(Message::warning("Invalid User ID", "User ID must be a positive number."));
            }
        } else if place.is_empty() {
            return Some(Message::warning("Missing Place ID", "Enter a Place ID to monitor."));
        } else if !number(place) || zero(place) {
            return Some(Message::error("Invalid Place ID", "Place ID must be a number."));
        }
        if self.accounts.as_ref().is_some_and(|accounts| accounts.count() == 0) {
            return Some(Message::warning("No Selection", "Select at least one account from the list."));
        }
        None
    }

    /// Only the answers that belong to the chosen destination.
    fn answers(&self) -> Config {
        let of = |text: &String, used: bool| if used { text.trim().to_owned() } else { String::new() };
        let config = &self.config;
        let user = config.join_user;
        Config {
            target_user: of(&config.target_user, user),
            place_id: of(&config.place_id, !user),
            private_server: of(&config.private_server, !user),
            job_id: of(&config.job_id, !user),
            check_interval: self.interval.round() as i64,
            max_retries: self.retries.round() as i64,
            ..config.clone()
        }
    }

    fn finish(&mut self, core: &mut Core) -> bool {
        if let Some(problem) = self.problem() {
            self.focus_user = self.config.join_user;
            core.open(problem);
            return true;
        }
        let accounts = match &self.accounts {
            Some(accounts) => accounts.chosen(),
            None => self.account.iter().cloned().collect(),
        };
        let config = self.answers();
        core.act(move |app| app.save_rejoin(&accounts, &config));
        false
    }

    fn account_list(&mut self, core: &Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let line = |top: f32, height: f32| area(rect.min.x, rect.min.y + top, rect.width(), height);
        text::label(ui.painter(), line(0.0, 16.0), Align2::LEFT_CENTER, "Accounts", HEADING, s.text);
        let hint = "Ctrl / Shift to select multiple accounts";
        text::label(ui.painter(), line(24.0, 15.0), Align2::LEFT_CENTER, hint, SMALL, s.muted);

        if let Some(accounts) = &mut self.accounts {
            accounts.show(core, ui, Rect::from_min_max(line(47.0, 0.0).min, rect.max));
        }
    }

    fn form(&mut self, ui: &mut Ui, corner: Pos2, width: f32) {
        let s = style();
        let mut y = corner.y;
        let mut line = |height: f32, gap: f32| {
            let place = area(corner.x, y, width, height);
            y += height + gap;
            place
        };
        let label = |ui: &Ui, rect: Rect, label: &str, font: Font, color: Color32| {
            text::label(ui.painter(), rect, Align2::LEFT_CENTER, label, font, color);
        };
        if let Some(account) = &self.account {
            label(ui, line(15.0, 10.0), &format!("Account: {account}"), SMALL, s.muted);
        }
        label(ui, line(16.0, 10.0), "Destination", HEADING, s.text);
        let options = ["Join a place", "Join a user"];
        let selected = usize::from(self.config.join_user);
        if let Some(choice) = combo(ui, "destination", line(34.0, 10.0), &options, selected, SMALL, true) {
            self.config.join_user = choice == 1;
        }
        if self.config.join_user {
            label(ui, line(15.0, 6.0), "Roblox username or user ID", SMALL, s.muted);
            let field = Field::new("user", &mut self.config.target_user).placeholder("Username or user ID").limit(20);
            field.font(SMALL).focus(std::mem::take(&mut self.focus_user)).show(ui, line(34.0, 10.0));
        } else {
            let fields = [
                ("Place ID", "e.g. 8562822414", &mut self.config.place_id),
                ("Private server link or code (optional)", "optional", &mut self.config.private_server),
                ("Job ID (optional)", "optional", &mut self.config.job_id),
            ];
            for (index, (name, placeholder, value)) in fields.into_iter().enumerate() {
                label(ui, line(15.0, 6.0), name, SMALL, s.muted);
                let gap = if index == 2 { 10.0 } else { 6.0 };
                Field::new(name, value).placeholder(placeholder).font(SMALL).show(ui, line(34.0, gap));
            }
        }
        ui.painter().rect_filled(line(1.0, 10.0), 0.0, s.line);

        label(ui, line(16.0, 10.0), "Monitoring", HEADING, s.text);
        let half = ((width - 12.0) / 2.0).floor();
        let right = |rect: Rect| area(rect.min.x + half + 12.0, rect.min.y, width - half - 12.0, rect.height());
        let names = line(15.0, 12.0);
        label(ui, names, "Check every", SMALL, s.muted);
        label(ui, right(names), "Maximum retries", SMALL, s.muted);
        let numbers = line(38.0, 10.0);
        let interval = NumberField::new("interval", 5.0..=300.0).step(5.0).suffix(" s").font(SMALL).arrows();
        interval.show(ui, area(numbers.min.x, numbers.min.y, half, 38.0), &mut self.interval);
        let retries = NumberField::new("retries", 1.0..=50.0).font(SMALL).arrows();
        retries.show(ui, right(numbers), &mut self.retries);

        for (name, value, enabled, hint) in checks(&mut self.config) {
            check_box(ui, line(15.0, 10.0), name, value, enabled, hint);
        }
    }

    /// The answers in the modern interface.
    fn cards(&mut self, form: &mut Form) {
        form.section("DESTINATION");
        let row = form.row(24.0);
        let middle = (row.min.x + row.width() / 2.0).floor();
        let user = self.config.join_user;
        for (rect, name, to_user) in
            [(row.with_max_x(middle), "Join a place", false), (row.with_min_x(middle), "Join a user", true)]
        {
            if radio(form.ui, rect, name, user == to_user, true, "") {
                self.config.join_user = to_user;
            }
        }
        let mut field = |name: &str, placeholder: &str, value: &mut String, limit: usize, focus: bool| {
            form.words(name, style().muted);
            let row = form.row(34.0);
            form.field(row, name, value, |field| field.placeholder(placeholder).limit(limit).focus(focus));
        };
        let config = &mut self.config;
        if config.join_user {
            let focus = std::mem::take(&mut self.focus_user);
            field("Roblox username or user ID", "Username or user ID", &mut config.target_user, 20, focus);
        } else {
            field("Place ID", "e.g. 8562822414", &mut config.place_id, usize::MAX, false);
            field("Private server link or code", "Optional", &mut config.private_server, usize::MAX, false);
            field("Job ID", "Optional", &mut config.job_id, usize::MAX, false);
        }

        form.section("MONITORING");
        let place = form.value_row("Check every", "", 80.0, 0.0);
        let interval = NumberField::new("interval", 5.0..=300.0).step(5.0).suffix(" s").font(font()).underlined();
        interval.show(form.ui, place, &mut self.interval);
        let place = form.value_row("Maximum retries", "", 80.0, 0.0);
        let retries = NumberField::new("retries", 1.0..=50.0).font(font()).underlined();
        retries.show(form.ui, place, &mut self.retries);
        for (name, value, enabled, hint) in checks(&mut self.config) {
            if let Some(on) = form.check_box(name, *value, enabled, hint) {
                *value = on;
            }
        }
    }

    fn show_modern(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let mut body = modern::body(ui);
        if let Some(accounts) = &mut self.accounts {
            body = modern::about(ui, body, ABOUT);
            let half = ((body.width() - BETWEEN) / 2.0).floor();
            accounts.show(core, ui, body.with_max_x(body.min.x + half));
            body.min.x += half + BETWEEN;
        } else if let Some(account) = &self.account {
            body = modern::about(ui, body, &format!("{account} joins its game again when it loses the connection."));
        }
        show_form(core, ui, body, |form| self.cards(form));
        let label = if self.account.is_some() { "Save Changes" } else { "Add Account" };
        match ButtonRow::wide(&[label, "Cancel"]).show(ui, 0.0, 0.0) {
            Some(0) => self.finish(core),
            Some(_) => false,
            None => true,
        }
    }

    /// Height of everything [`Self::form`] draws.
    fn form_height(&self) -> f32 {
        let account = if self.account.is_some() { 25.0 } else { 0.0 };
        let fields = if self.config.join_user { 55.0 } else { 177.0 };
        account + 70.0 + fields + 10.0 + 11.0 + 26.0 + 27.0 + 38.0 + 4.0 * 25.0
    }
}

impl Dialog for RejoinSetup {
    fn title(&self) -> String {
        if self.account.is_some() { "Edit Auto-Rejoin" } else { "Add Account to Auto-Rejoin" }.into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        // Everything can be seen without scrolling in the modern interface.
        let height = if style().modern { 666.0 } else { 600.0 };
        vec2(if self.account.is_some() { 440.0 } else { 800.0 }, height)
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(if self.account.is_some() { 420.0 } else { 740.0 }, 480.0))
    }

    fn resize_handle(&self) -> bool {
        true
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let s = style();
        if s.modern {
            return self.show_modern(core, ui);
        }
        let window = ui.max_rect();
        let (left, right) = (window.min.x + MARGIN, window.max.x - MARGIN);
        let title = area(left, window.min.y + 14.0, right - left, 30.0);
        text::label(ui.painter(), title, Align2::LEFT_CENTER, &self.title(), Font::bold(13.0), s.text);
        let cross = button("\u{2715}").look(Look::Plain).font(Font::regular(13.0)).padding(0.0);
        let mut keep = !cross.show(ui, area(right - 22.0, window.min.y + 18.0, 22.0, 30.0)).clicked();

        let bottom = window.max.y - 64.0;
        let body = Rect::from_min_max(pos2(left, window.min.y + TOP), pos2(right, bottom));
        let mut form = body;
        if self.account.is_none() {
            let half = ((body.width() - MARGIN) / 2.0).floor();
            self.account_list(core, ui, Rect::from_min_max(body.min, pos2(left + half, bottom)));
            form.min.x = left + half + MARGIN;
        }
        let scroll = Scroll::vertical(ui, "form", form, self.form_height());
        let origin = scroll.origin();
        // The frames of the fields may reach the very edge.
        clipped(ui, "form", scroll.view, |ui| self.form(ui, origin, scroll.view.width()));
        scroll.finish(ui);

        let label = if self.account.is_some() { "Save Changes" } else { "Add Account" };
        let save = dialog_button(label).look(Look::Primary).font(Font::bold(11.0));
        let width = save.width(ui.painter());
        let save = save.show(ui, area(right - width, window.max.y - 50.0, width, 36.0));
        let cancel = dialog_button("Cancel");
        let room = cancel.width(ui.painter());
        let cancel = cancel.show(ui, area(right - width - 14.0 - room, window.max.y - 48.0, room, 32.0));
        keep &= !cancel.clicked();
        let enter = !cancel.has_focus() && !save.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if keep && (save.clicked() || enter) {
            keep = self.finish(core);
        }
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_checked_like_the_original() {
        let title = |setup: &RejoinSetup| setup.problem().map(|message| message.title());
        let mut setup = RejoinSetup::edit("A", &Config::default());
        assert_eq!(title(&setup).as_deref(), Some("Missing Place ID"));
        for place in ["abc", "0", "00", "-5", "1.5"] {
            setup.config.place_id = place.into();
            assert_eq!(title(&setup).as_deref(), Some("Invalid Place ID"), "{place}");
        }
        setup.config.place_id = " 12 ".into();
        assert_eq!(title(&setup), None);
        setup.config.join_user = true;
        for user in ["", "two words", "name-with-dash", "ünal"] {
            setup.config.target_user = user.into();
            assert_eq!(title(&setup).as_deref(), Some("Invalid User"), "{user}");
        }
        setup.config.target_user = "0".into();
        assert_eq!(title(&setup).as_deref(), Some("Invalid User ID"));
        setup.config.target_user = " Some_User1 ".into();
        assert_eq!(title(&setup), None);
        // Nothing of the other destination is kept.
        let answers = setup.answers();
        assert_eq!((answers.target_user.as_str(), answers.place_id.as_str()), ("Some_User1", ""));

        setup.accounts = Some(AccountPicker::default());
        assert_eq!(title(&setup).as_deref(), Some("No Selection"));
    }
}
