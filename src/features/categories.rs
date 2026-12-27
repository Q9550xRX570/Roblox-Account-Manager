//! Order and visibility of the entries of the navigation panel.

use serde_json::{Map, Value, json};

pub const ORDER_SETTING: &str = "nav_category_order";
pub const HIDDEN_SETTING: &str = "nav_category_hidden";

/// From top to bottom, unless the user changed it.
pub const DEFAULT_ORDER: [&str; 7] = [
    "Accounts",
    "Auto-Rejoin",
    "Anti AFK",
    "Multi Roblox",
    "Headless Manager",
    "Settings",
    "Console",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Categories {
    order: Vec<&'static str>,
    hidden: Vec<&'static str>,
}

impl Default for Categories {
    fn default() -> Self {
        Self {
            order: DEFAULT_ORDER.to_vec(),
            hidden: Vec::new(),
        }
    }
}

fn known(names: Option<&Value>) -> Vec<&'static str> {
    let mut result = Vec::new();
    for name in names
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if let Some(name) = DEFAULT_ORDER.into_iter().find(|known| *known == name)
            && !result.contains(&name)
        {
            result.push(name);
        }
    }
    result
}

impl Categories {
    /// Unknown names are dropped, new categories are put next to their neighbor.
    pub fn load(settings: &Map<String, Value>) -> Self {
        let mut order = known(settings.get(ORDER_SETTING));
        for (index, name) in DEFAULT_ORDER.into_iter().enumerate() {
            if !order.contains(&name) {
                let neighbor = DEFAULT_ORDER[..index]
                    .iter()
                    .rev()
                    .find_map(|before| order.iter().position(|other| other == before));
                order.insert(neighbor.map_or(0, |index| index + 1), name);
            }
        }
        let mut categories = Self {
            order,
            hidden: known(settings.get(HIDDEN_SETTING)),
        };
        categories.keep_one_visible();
        categories
    }

    fn keep_one_visible(&mut self) {
        if self.hidden.len() >= self.order.len() {
            let first = self.order[0];
            self.hidden.retain(|name| *name != first);
        }
    }

    pub fn visible(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.order
            .iter()
            .copied()
            .filter(|name| !self.hidden.contains(name))
    }

    pub fn hidden(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.order
            .iter()
            .copied()
            .filter(|name| self.hidden.contains(name))
    }

    pub fn set_visible(&mut self, name: &'static str, visible: bool) {
        self.hidden.retain(|hidden| *hidden != name);
        if !visible {
            self.hidden.push(name);
            self.keep_one_visible();
        }
    }

    /// Moves a category in front of another visible one, or to the end.
    pub fn move_before(&mut self, name: &'static str, before: Option<&str>) {
        if Some(name) == before {
            return;
        }
        self.order.retain(|other| *other != name);
        let index = before.and_then(|before| self.order.iter().position(|other| *other == before));
        self.order.insert(index.unwrap_or(self.order.len()), name);
    }

    pub fn to_settings(&self) -> [(&'static str, Value); 2] {
        let hidden: Vec<_> = self.hidden().collect();
        [
            (ORDER_SETTING, json!(self.order)),
            (HIDDEN_SETTING, json!(hidden)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(value: Value) -> Categories {
        Categories::load(value.as_object().unwrap())
    }

    #[test]
    fn saved_order_is_completed() {
        let categories = load(json!({
            "nav_category_order": ["Console", "Accounts", "Nope", "Console", 3],
            "nav_category_hidden": ["Settings", "Nope"],
        }));
        assert_eq!(
            categories.visible().collect::<Vec<_>>(),
            [
                "Console",
                "Accounts",
                "Auto-Rejoin",
                "Anti AFK",
                "Multi Roblox",
                "Headless Manager"
            ]
        );
        assert_eq!(categories.hidden().collect::<Vec<_>>(), ["Settings"]);
    }

    #[test]
    fn one_category_stays_visible() {
        let categories = load(json!({"nav_category_hidden": DEFAULT_ORDER}));
        assert_eq!(categories.visible().collect::<Vec<_>>(), ["Accounts"]);
    }

    #[test]
    fn moving() {
        let mut categories = Categories::default();
        categories.move_before("Console", Some("Accounts"));
        categories.move_before("Settings", None);
        assert_eq!(categories.visible().next(), Some("Console"));
        assert_eq!(categories.visible().last(), Some("Settings"));
        let settings = Map::from_iter(
            categories
                .to_settings()
                .map(|(key, value)| (key.to_owned(), value)),
        );
        assert_eq!(Categories::load(&settings), categories);
    }
}
