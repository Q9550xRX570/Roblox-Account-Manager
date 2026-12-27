//! Adds accounts to Auto-Rejoin or changes how one is watched.

use egui::{Align2, Color32, Key, Pos2, Rect, Ui, Vec2, pos2, vec2};

use super::{Dialog, Message, dialog_button};
use crate::accounts::store::Account;
use crate::features::auto_rejoin::Config;
use crate::ui::account_row::{AccountRow, ROW};
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{
    Field, ListBox, Look, NumberField, Scroll, Selection, area, button, check_box, clipped, combo, list_frame, strip,
};

const SMALL: Font = Font::regular(11.0);
const HEADING: Font = Font::semibold(12.0);
/// Room around the contents, and between the two halves.
const MARGIN: f32 = 16.0;
const TOP: f32 = 58.0;

pub struct RejoinSetup {
    /// `None` adds accounts, otherwise the one that is changed.
    account: Option<String>,
    config: Config,
    interval: f64,
    retries: f64,
    groups: Vec<String>,
    group: Option<String>,
    accounts: Vec<Account>,
    selection: Selection,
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
            groups: Vec::new(),
            group: None,
            accounts: Vec::new(),
            selection: Selection::several(),
            focus_user: false,
        }
    }

    pub fn add(core: &Core) -> Self {
        let mut setup = Self::new(Config::default());
        setup.groups = core.groups.names();
        setup.accounts = core.store.accounts();
        setup
    }

    pub fn edit(account: &str, config: &Config) -> Self {
        Self { account: Some(account.to_owned()), ..Self::new(config.clone()) }
    }

    fn show_group(&mut self, core: &Core, group: Option<String>) {
        let assignments = core.groups.assignments();
        self.accounts = core.store.accounts();
        self.accounts.retain(|account| group.is_none() || assignments.get(&account.username) == group.as_ref());
        self.group = group;
        self.selection.clear();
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
        if self.account.is_none() && self.selection.one().is_none() {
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
        let accounts: Vec<String> = match &self.account {
            Some(account) => vec![account.clone()],
            None => self.selection.rows().map(|row| self.accounts[row].username.clone()).collect(),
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

        let font = Font::regular(10.0);
        let names = std::iter::once(None).chain(self.groups.iter().map(|name| Some(name.as_str())));
        let tabs: Vec<(Option<&str>, f32)> =
            names.map(|name| (name, button(name.unwrap_or("All")).font(font).width(ui.painter()))).collect();
        let length = tabs.iter().map(|(_, width)| width + 4.0).sum::<f32>() - 4.0;
        let mut picked = None;
        strip(ui, "groups", line(47.0, 28.0), vec2(length, 24.0), |ui, corner| {
            let mut x = corner.x;
            for (name, width) in &tabs {
                let look = Look::TextTab(self.group.as_deref() == *name);
                let tab = button(name.unwrap_or("All")).id(("group", name)).look(look).font(font);
                if tab.show(ui, area(x, corner.y, *width, 24.0)).clicked() {
                    picked = Some(name.map(str::to_owned));
                }
                x += width + 4.0;
            }
        });
        if let Some(group) = picked {
            self.show_group(core, group);
        }

        let inner = list_frame(ui, Rect::from_min_max(pos2(rect.min.x, rect.min.y + 83.0), rect.max));
        let list = ListBox { height: ROW, count: self.accounts.len(), selection: &mut self.selection };
        list.show(ui, "accounts", inner, |ui, index, rect, selected| {
            let account = &self.accounts[index];
            let flagged = core.store.get(&account.username).is_some_and(|account| account.cookie_valid == Some(false));
            let row = AccountRow::new(core, ui, rect, &account.user_id, selected, flagged);
            let name = row.name(&account.username);
            row.note(&account.note);
            if flagged {
                row.explain(ui, name, &account.username, &core.cookie_status(&account.username, true));
            }
        });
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

        let presence = self.config.check_presence;
        for (name, value, enabled, hint) in [
            (
                "Check account presence",
                &mut self.config.check_presence,
                true,
                "Check whether the account is still online in Roblox before launching.",
            ),
            (
                "Also check the joined game",
                &mut self.config.check_place_id,
                presence,
                "Check whether the account is still in the game it last joined.",
            ),
            ("Check internet before launch", &mut self.config.check_internet, true, ""),
            ("Temporary lock after repeated launches", &mut self.config.temp_lock, true, ""),
        ] {
            check_box(ui, line(15.0, 10.0), name, value, enabled, hint);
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
        vec2(if self.account.is_some() { 440.0 } else { 800.0 }, 600.0)
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(if self.account.is_some() { 420.0 } else { 740.0 }, 480.0))
    }

    fn resize_handle(&self) -> bool {
        true
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let s = style();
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

        setup.account = None;
        assert_eq!(title(&setup).as_deref(), Some("No Selection"));
    }
}
