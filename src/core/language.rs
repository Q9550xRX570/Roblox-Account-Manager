//! The language of the interface.
//!
//! The program works with English texts, they are also what the log and the saved files contain. Only what is painted
//! goes through [`shown`], which looks for it in `turkish.txt`. All texts of the interface are collected there, each with
//! its translation. What is missing stays English.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::LazyLock;

use super::Settings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Turkish,
}

impl Language {
    pub const SETTING: &str = "language";
    pub const ALL: [Self; 2] = [Self::English, Self::Turkish];

    /// Every language is called what its speakers call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Turkish => "Türkçe",
        }
    }

    /// How it is saved.
    pub fn key(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }

    pub fn load(settings: &Settings) -> Self {
        let saved = settings.text(Self::SETTING);
        Self::ALL.into_iter().find(|language| language.key() == saved).unwrap_or_default()
    }
}

/// A text with values in it, for example `Close {0} clients?`.
struct Template {
    /// What is between the values, one more than there are values.
    parts: Vec<&'static str>,
    /// How many letters have to be the same. Of several templates the one with the most is the right one.
    letters: usize,
    translation: &'static str,
}

struct Texts {
    whole: HashMap<Cow<'static, str>, Cow<'static, str>>,
    templates: Vec<Template>,
}

/// Lines like `English text => translation`. Lines that begin with `#` are headlines.
fn entries(file: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    file.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split_once(" => "))
}

static TURKISH: LazyLock<Texts> = LazyLock::new(|| {
    let (mut whole, mut templates) = (HashMap::new(), Vec::new());
    for (english, translation) in entries(include_str!("turkish.txt")) {
        // The program has real line breaks. There are few entries with one, and they stay until the end.
        let unfold = |text: &'static str| -> Cow<'static, str> {
            if text.contains("\\n") { text.replace("\\n", "\n").into() } else { text.into() }
        };
        if !english.contains("{0}") {
            whole.insert(unfold(english), unfold(translation));
            continue;
        }
        let leak = |text: Cow<'static, str>| -> &'static str {
            match text {
                Cow::Borrowed(text) => text,
                Cow::Owned(text) => text.leak(),
            }
        };
        let parts: Vec<&str> = split(leak(unfold(english))).into_iter().map(|(part, _)| part).collect();
        let letters = parts.iter().map(|part| part.chars().count()).sum();
        templates.push(Template { parts, letters, translation: leak(unfold(translation)) });
    }
    // One that begins with a value fits many texts, `{0} of {1}` also fits `Try 2 of 4`.
    templates.sort_by_key(|template| (template.parts[0].is_empty(), std::cmp::Reverse(template.letters)));
    Texts { whole, templates }
});

/// A value in a text: its number, and whether it is a text of the program that is translated as well, like `{0!}`.
type Value = (usize, bool);

/// Cuts a template at its values. Every part comes with the value behind it, the last one has none.
fn split(text: &str) -> Vec<(&str, Option<Value>)> {
    let mut parts = Vec::new();
    let mut rest = text;
    let mut from = 0;
    while let Some(start) = rest[from..].find('{').map(|at| at + from) {
        let value = rest[start + 1..].split_once('}').and_then(|(inside, _)| {
            let number = inside.strip_suffix('!').unwrap_or(inside);
            Some((inside.len(), (number.parse().ok()?, number.len() < inside.len())))
        });
        let Some((length, value)) = value else {
            from = start + 1;
            continue;
        };
        parts.push((&rest[..start], Some(value)));
        rest = &rest[start + length + 2..];
        from = 0;
    }
    parts.push((rest, None));
    parts
}

impl Template {
    /// Begins with a value and has only one line, so it can also fit texts it was not made for.
    fn is_loose(&self) -> bool {
        self.parts[0].is_empty() && self.parts.iter().all(|part| !part.contains('\n'))
    }

    /// The values of a text that was made with this template.
    fn values<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let (first, last) = (self.parts.first()?, self.parts.last()?);
        let mut rest = text.strip_prefix(first)?;
        let mut values = Vec::new();
        for part in &self.parts[1..self.parts.len() - 1] {
            let (value, behind) = rest.split_once(part)?;
            values.push(value);
            rest = behind;
        }
        values.push(rest.strip_suffix(last)?);
        // A value is never missing, and only the last one can have several lines.
        let (end, before) = values.split_last()?;
        let fits = !end.is_empty() && before.iter().all(|value| !value.is_empty() && !value.contains('\n'));
        fits.then_some(values)
    }

    fn fill(&self, texts: &Texts, values: &[&str]) -> String {
        let mut result = String::new();
        for (part, value) in split(self.translation) {
            result += part;
            let Some((number, is_text)) = value else { continue };
            let value = values.get(number).copied().unwrap_or_default();
            if is_text {
                result += &texts.translate(value).unwrap_or_else(|| value.to_owned());
            } else {
                result += value;
            }
        }
        result
    }
}

impl Texts {
    fn translate(&self, text: &str) -> Option<String> {
        if let Some(found) = self.whole.get(text) {
            return Some(found.clone().into_owned());
        }
        // `{0}, {1}` also fits two paragraphs with a comma in the first one, so paragraphs are looked for before it.
        let has_lines = text.contains('\n');
        let filled = |is_late: bool| {
            let mut templates = self.templates.iter().filter(|template| (has_lines && template.is_loose()) == is_late);
            let found = templates.find_map(|template| Some((template, template.values(text)?)));
            found.map(|(template, values)| template.fill(self, &values))
        };
        if let Some(found) = filled(false) {
            return Some(found);
        }
        // Some messages are put together from several ones.
        for gap in ["\n\n", "\n"] {
            if text.contains(gap) {
                let parts: Vec<_> = text.split(gap).map(|part| (part, self.translate(part))).collect();
                if parts.iter().any(|(_, found)| found.is_some()) {
                    let parts = parts.into_iter().map(|(part, found)| found.unwrap_or_else(|| part.to_owned()));
                    return Some(parts.collect::<Vec<_>>().join(gap));
                }
            }
        }
        filled(true)
    }
}

/// What was looked for already. The same texts are painted again and again.
type Known = HashMap<String, Option<Rc<str>>>;

thread_local! {
    static CURRENT: Cell<Language> = const { Cell::new(Language::English) };
    static VERBATIM: Cell<bool> = const { Cell::new(false) };
    static KNOWN: RefCell<Known> = RefCell::default();
    static MISSING: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
}

/// The language of this thread, only the one of the interface has another than English.
pub fn current() -> Language {
    CURRENT.get()
}

pub fn set(language: Language) {
    CURRENT.set(language);
}

/// The text in the language of the interface.
pub fn shown(text: &str) -> Cow<'_, str> {
    /// Texts with numbers in them change all the time.
    const MOST: usize = 4000;
    if CURRENT.get() == Language::English || VERBATIM.get() || !text.contains(|letter: char| letter.is_alphabetic()) {
        return text.into();
    }
    let known = KNOWN.with_borrow(|known| known.get(text).cloned());
    let found = known.unwrap_or_else(|| {
        let found: Option<Rc<str>> = TURKISH.translate(text).map(Into::into);
        KNOWN.with_borrow_mut(|known| {
            if known.len() >= MOST {
                known.clear();
            }
            known.insert(text.to_owned(), found.clone());
        });
        found
    });
    if found.is_none() {
        MISSING.with_borrow_mut(|missing| _ = missing.as_mut().map(|missing| missing.insert(text.to_owned())));
    }
    found.map_or(text.into(), |found| found.to_string().into())
}

/// Paints texts that belong to the user and not to the program, like names and notes. They are never translated.
pub fn verbatim<T>(paint: impl FnOnce() -> T) -> T {
    /// Also after a panic the next text is translated again.
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            VERBATIM.set(self.0);
        }
    }
    let _before = Before(VERBATIM.replace(true));
    paint()
}

/// Begins to collect the texts without a translation, for tests and for pictures.
pub fn collect_missing() {
    MISSING.set(Some(HashSet::new()));
}

/// What was collected, in order.
pub fn missing() -> Vec<String> {
    let missing = MISSING.take().unwrap_or_default().into_iter();
    // A translation is looked for again when it is painted line by line.
    let found: Vec<Rc<str>> = KNOWN.with_borrow(|known| known.values().flatten().cloned().collect());
    let is_own = |text: &String| found.iter().any(|found| found.contains(text.trim_end_matches('…')));
    let mut missing: Vec<String> = missing.filter(|text| !is_own(text)).collect();
    missing.sort();
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turkish(text: &str) -> String {
        set(Language::Turkish);
        let result = shown(text).into_owned();
        set(Language::English);
        result
    }

    #[test]
    fn texts_are_found_with_their_values() {
        assert_eq!(shown("Accounts"), "Accounts", "English is the usual language");
        assert_eq!(turkish("Accounts"), "Hesaplar");
        assert_eq!(turkish("Close 3 clients?"), "3 oyun kapatılsın mı?");
        // The values can have another order, and some of them are texts of the program.
        assert_eq!(turkish("Launch Join User for Nova?"), "Nova için \"Kullanıcıya Katıl\" başlatılsın mı?");
        assert_eq!(turkish("Close the client of Unknown account?"), "Bilinmeyen hesap hesabının oyunu kapatılsın mı?");
        // Two messages in one.
        let both = "Close the client of Nova?\n\nAuto-Rejoin stops for Nova, otherwise it would join again.";
        assert!(turkish(both).ends_with("?\n\nNova için Otomatik Katılma durur, yoksa yeniden girerdi."));
        // A comma in the first one does not make it a list.
        let both = "The servers do not answer a ping from this computer, so nobody knows which one is the nearest. Nothing \
                    was launched. A firewall or a VPN can be the reason.\n\nThe other ways to join work as usual.";
        let shown = turkish(both);
        assert!(
            shown.starts_with("Sunucular bu") && shown.ends_with("\n\nDiğer katılma yolları her zamanki gibi çalışır.")
        );
        let progress = turkish("Try 2 of 4. 3 of 7 are together. Waiting until the others have loaded...");
        assert!(progress.starts_with("Deneme 2/4. 7 hesaptan 3 tanesi birlikte."), "{progress}");
        assert_eq!(turkish("Nobody has translated this"), "Nobody has translated this");
        assert_eq!(turkish("12 / 30"), "12 / 30");
    }

    #[test]
    fn names_of_the_user_stay() {
        set(Language::Turkish);
        assert_eq!(verbatim(|| shown("Accounts").into_owned()), "Accounts");
        assert_eq!(shown("Accounts"), "Hesaplar");
        set(Language::English);
    }

    #[test]
    fn missing_texts_are_collected() {
        collect_missing();
        for text in ["Accounts", "Something else", "Something else"] {
            turkish(text);
        }
        assert_eq!(missing(), ["Something else"]);
        turkish("Another one");
        assert!(missing().is_empty(), "only when somebody asks for it");
    }

    #[test]
    fn every_entry_is_complete() {
        let mut seen = HashSet::new();
        let values = |text: &str| -> HashSet<usize> {
            split(text).iter().filter_map(|(_, value)| value.map(|(number, _)| number)).collect()
        };
        for line in include_str!("turkish.txt").lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (english, translation) = line.split_once(" => ").unwrap_or_else(|| panic!("no translation: {line}"));
            assert!(!translation.is_empty() && seen.insert(english), "{line}");
            let (known, used) = (values(english), values(translation));
            assert!((0..known.len()).all(|number| known.contains(&number)), "{line}");
            assert!(used.is_subset(&known), "{line}");
            assert_eq!(english.ends_with(':'), translation.ends_with(':'), "{line}");
        }
        assert!(seen.len() > 900);
    }
}
