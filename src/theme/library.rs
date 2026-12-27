//! The saved themes: one folder per theme with its document and its own copy of the background.
//!
//! Themes are shared as `.ramtheme` files, archives with the document and the background.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::colors::{self, Palette, Preset, Rgb, Role};
use super::media::{self, Kind};
use super::model::{Background, Theme, ThemeError, Trouble};
use crate::core::{Settings, atomic, json, uuid};

const DOCUMENT: &str = "theme.json";
const LARGEST_DOCUMENT: u64 = 256 * 1024;
const LARGEST_ARCHIVE: u64 = 260 * 1024 * 1024;
/// The setting with the ID of the theme in use.
const ACTIVE: &str = "active_theme";
const DEFAULT_ID: &str = "builtin:default";
/// Set to 1 when the colors of old versions have become a theme.
const MIGRATED: &str = "theme_migration_version";
/// Always the same, so an interrupted migration does not make a second theme.
const MIGRATED_ID: &str = "5a9c6b19-734a-5cfe-8053-18ffb1d8fa18";

/// A theme from a file. Its background stays in a folder of its own until it is saved or discarded.
#[derive(Clone, Debug)]
pub struct Import {
    pub theme: Theme,
    folder: PathBuf,
}

pub struct Library {
    root: PathBuf,
    imports: PathBuf,
    settings: Settings,
    issues: Mutex<Vec<String>>,
    /// Held while the files are used.
    files: Mutex<()>,
}

fn copy(source: impl Read, target: &mut impl Write) -> Result<(), Trouble> {
    if io::copy(&mut source.take(media::LARGEST + 1), target)? > media::LARGEST {
        return Err(ThemeError::new(media::TOO_LARGE).into());
    }
    Ok(())
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|data| data.file_type().is_symlink())
}

/// Whether a text is only the name of a file, without any folder.
fn is_file_name(text: &str) -> bool {
    !text.is_empty() && text != "." && text != ".." && !text.contains(['/', '\\', ':', '\0'])
}

/// The ending of a background, with the dot.
fn ending(path: &Path) -> String {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    format!(".{}", ending.to_ascii_lowercase())
}

impl Library {
    pub fn new(data_dir: &Path, settings: Settings) -> Self {
        let root = data_dir.join("themes");
        Self {
            imports: root.join(".imports"),
            root,
            settings,
            issues: Mutex::default(),
            files: Mutex::default(),
        }
    }

    /// Problems the user should know about.
    pub fn issues(&self) -> Vec<String> {
        self.issues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn add_issue(&self, text: String) {
        let mut issues = self.issues.lock().unwrap_or_else(PoisonError::into_inner);
        if !issues.contains(&text) {
            issues.push(text);
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The folder of a theme.
    fn folder(&self, id: &str) -> Result<PathBuf, ThemeError> {
        if !uuid::is_valid(id) {
            return Err(ThemeError::new(
                "Choose an existing custom theme with a valid ID.",
            ));
        }
        if is_link(&self.root) {
            return Err(ThemeError::new(
                "The theme folder must be a local owned directory, not a link.",
            ));
        }
        let folder = self.root.join(id);
        if is_link(&folder) {
            return Err(ThemeError::new(
                "The theme directory is a link and cannot be used safely.",
            ));
        }
        Ok(folder)
    }

    /// The built-in themes and then the saved ones.
    pub fn themes(&self) -> Vec<Theme> {
        let _files = self.lock();
        let mut themes: Vec<Theme> = colors::PRESETS
            .iter()
            .filter_map(|preset| Theme::builtin(preset.key).ok())
            .collect();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    self.add_issue(format!("The theme library could not be read: {error}"));
                }
                return themes;
            }
        };
        let folders = entries.flatten().filter(|entry| entry.path().is_dir());
        let mut names: Vec<String> = folders
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.retain(|name| !name.starts_with('.'));
        names.sort_unstable();
        for name in names {
            match self.read(&name) {
                Ok(theme) => themes.push(theme),
                Err(error) => self.add_issue(format!("Theme {name} is unavailable: {error}")),
            }
        }
        themes
    }

    pub fn load(&self, id: &str) -> Result<Theme, ThemeError> {
        let _files = self.lock();
        self.read(id)
    }

    fn read(&self, id: &str) -> Result<Theme, ThemeError> {
        if let Some(preset) = id.strip_prefix("builtin:") {
            return Theme::builtin(preset);
        }
        let folder = self.folder(id)?;
        self.read_folder(id, &folder).map_err(|error| {
            error.explain("The saved theme could not be loaded. Keep its files for recovery")
        })
    }

    fn read_folder(&self, id: &str, folder: &Path) -> Result<Theme, Trouble> {
        let path = folder.join(DOCUMENT);
        if fs::metadata(&path)?.len() > LARGEST_DOCUMENT || is_link(&path) {
            return Err(ThemeError::new("The saved theme manifest is linked or too large.").into());
        }
        let mut theme = Theme::from_json(&serde_json::from_slice(&fs::read(&path)?)?)?;
        if theme.id != id {
            let text = "The theme ID does not match its folder. Keep the file for recovery.";
            return Err(ThemeError::new(text).into());
        }
        if !theme.background.path.is_empty() {
            if !is_file_name(&theme.background.path) {
                let text = "The saved background must reference this theme's own media file.";
                return Err(ThemeError::new(text).into());
            }
            let media = folder.join(&theme.background.path);
            if is_link(&media) {
                return Err(ThemeError::new(
                    "The saved background points outside its theme folder.",
                )
                .into());
            }
            if !media.is_file() {
                self.add_issue(format!(
                    "Background for {} is missing. Choose another background in Themes.",
                    theme.name
                ));
            }
            theme.background.path = media.to_string_lossy().into_owned();
        }
        Ok(theme)
    }

    /// Saves a theme under its ID, or as a new one when it has none. Returns the saved theme.
    pub fn save(&self, theme: &Theme, name: Option<&str>) -> Result<Theme, ThemeError> {
        let _files = self.lock();
        self.write(theme, name, None)
    }

    fn write(
        &self,
        theme: &Theme,
        name: Option<&str>,
        id: Option<&str>,
    ) -> Result<Theme, ThemeError> {
        let mut theme = theme.clone();
        if let Some(name) = name {
            theme.name = name.to_owned();
        }
        theme.validate()?;
        theme.name = theme.name.trim().to_owned();
        let is_saved = !theme.id.is_empty()
            && !theme.is_builtin()
            && self.folder(&theme.id)?.join(DOCUMENT).exists();
        if let Some(id) = id {
            theme.id = id.to_owned();
        } else if !is_saved {
            theme.id = uuid::new();
        }
        let folder = self.folder(&theme.id)?;
        let is_new = !folder.exists();
        let mut copied = None;
        let written = self.write_folder(&theme, &folder, &mut copied);
        let file = written.map_err(|error| {
            if let Some(path) = copied
                && let Err(error) = fs::remove_file(path)
                && error.kind() != io::ErrorKind::NotFound
            {
                self.add_issue(format!(
                    "An interrupted background copy could not be removed: {error}"
                ));
            }
            if is_new {
                let _ = fs::remove_dir(&folder);
            }
            error.explain("The theme could not be saved. Check folder access and free disk space")
        })?;
        // The document no longer needs the old backgrounds.
        if let Err(error) = remove_backgrounds(&folder, &file) {
            self.add_issue(format!("Unused backgrounds could not be removed: {error}"));
        }
        theme.background.path = if file.is_empty() {
            String::new()
        } else {
            folder.join(file).to_string_lossy().into_owned()
        };
        Ok(theme)
    }

    /// Returns the name of the background in the folder of the theme.
    fn write_folder(
        &self,
        theme: &Theme,
        folder: &Path,
        copied: &mut Option<PathBuf>,
    ) -> Result<String, Trouble> {
        let mut file = String::new();
        let old = if folder.join(DOCUMENT).exists() {
            Some(self.read(&theme.id)?.background.path)
        } else {
            None
        };
        fs::create_dir_all(folder)?;
        if !theme.background.path.is_empty() {
            let source = Path::new(&theme.background.path);
            if old.is_some_and(|old| Path::new(&old) == source) {
                media::check(source)?;
                file = source
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
            } else {
                if Kind::of(source).is_none() || fs::metadata(source)?.len() > media::LARGEST {
                    media::check(source)?;
                }
                file = format!("background-{}{}", uuid::new(), ending(source));
                let target = folder.join(&file);
                *copied = Some(target.clone());
                copy(File::open(source)?, &mut File::create_new(&target)?)?;
                media::check(&target)?;
            }
        } else if theme.background.enabled {
            let text = "Choose a background file or turn off the background before saving.";
            return Err(ThemeError::new(text).into());
        }
        let mut document = theme.to_json()?;
        document["background"]["path"] = file.as_str().into();
        atomic::write_json(&folder.join(DOCUMENT), &document, ".theme.", true)?;
        Ok(file)
    }

    /// Remembers the theme for the next start.
    pub fn activate(&self, id: &str) -> Result<(), ThemeError> {
        let _files = self.lock();
        self.select(id)
    }

    fn select(&self, id: &str) -> Result<(), ThemeError> {
        self.read(id)?;
        self.settings.save(ACTIVE, id).map(drop).map_err(|error| {
            ThemeError(format!(
                "The active theme could not be saved. Check settings folder access: {error}"
            ))
        })
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<Theme, ThemeError> {
        let _files = self.lock();
        self.folder(id)?;
        self.write(&self.read(id)?, Some(name), None)
    }

    pub fn delete(&self, id: &str) -> Result<(), ThemeError> {
        let _files = self.lock();
        let folder = self.folder(id)?;
        self.read(id)?;
        if self.settings.text(ACTIVE) == id {
            self.select(DEFAULT_ID)?;
        }
        fs::remove_dir_all(folder).map_err(|error| {
            ThemeError(format!(
                "The theme could not be deleted. Close programs using its files: {error}"
            ))
        })
    }

    /// Writes a theme and its background to a `.ramtheme` file.
    pub fn export(&self, theme: &Theme, path: &Path) -> Result<(), ThemeError> {
        let name = format!(".ramtheme-{}.tmp", uuid::new());
        let temporary = path.with_file_name(name);
        let written = pack(theme, &temporary).and_then(|()| Ok(fs::rename(&temporary, path)?));
        written.map_err(|error| {
            let _ = fs::remove_file(&temporary);
            error.explain(
                "The theme could not be exported. Check the destination and free disk space",
            )
        })
    }

    /// Reads a `.ramtheme` file. The theme is not saved yet.
    pub fn import(&self, path: &Path) -> Result<Import, ThemeError> {
        let _files = self.lock();
        let folder = self.imports.join(uuid::new());
        self.unpack(path, &folder).map_err(|error| {
            let _ = fs::remove_dir_all(&folder);
            error.explain("The theme package could not be imported. Choose a valid .ramtheme file")
        })
    }

    fn unpack(&self, path: &Path, folder: &Path) -> Result<Import, Trouble> {
        let refuse = |text: &str| Err(Trouble::from(ThemeError::new(text)));
        if fs::metadata(path)?.len() > LARGEST_ARCHIVE {
            return refuse("The theme archive is too large. The limit is 260 MiB.");
        }
        let mut archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
        let mut names = BTreeSet::new();
        if archive.len() > 2 {
            return refuse(
                "A theme package must contain one theme.json and at most one background.",
            );
        }
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index)?;
            let name = entry.name()?.into_owned();
            let is_plain = entry
                .unix_mode()
                .is_none_or(|mode| matches!(mode & 0o170_000, 0 | 0o100_000));
            if !is_file_name(&name) || !is_plain || entry.is_dir() || entry.encrypted() {
                return refuse(
                    "The theme archive contains unsafe paths, links, or encrypted entries.",
                );
            }
            if entry.size()
                > if name == DOCUMENT {
                    LARGEST_DOCUMENT
                } else {
                    media::LARGEST
                }
            {
                return refuse("The theme package contains an oversized file.");
            }
            names.insert(name);
        }
        if !names.remove(DOCUMENT) {
            return refuse(
                "A theme package must contain one theme.json and at most one background.",
            );
        }
        let mut document = Vec::new();
        archive
            .by_name(DOCUMENT)?
            .take(LARGEST_DOCUMENT + 1)
            .read_to_end(&mut document)?;
        if document.len() as u64 > LARGEST_DOCUMENT {
            return refuse("The theme manifest is too large.");
        }
        let mut document: Value = serde_json::from_slice(&document)?;
        let Some(fields) = document.as_object_mut() else {
            return refuse("The package manifest must be a theme document.");
        };
        // Both only mean something in the installation the theme comes from.
        fields.insert("id".into(), "".into());
        fields.shift_remove("recovery");
        let mut theme = Theme::from_json(&document)?;
        let file = theme.background.path.clone();
        if !file.is_empty() && !names.remove(&file) {
            return refuse("The packaged background is missing or has an unsafe path.");
        }
        if !names.is_empty() {
            return refuse("The theme package contains an unexpected file.");
        }
        if file.is_empty() && theme.background.enabled {
            return refuse("The theme enables a background without including its media.");
        }
        if is_link(&self.root) || is_link(&self.imports) {
            return refuse("The import staging folder must not be a link.");
        }
        fs::create_dir_all(folder)?;
        if !file.is_empty() {
            let target = folder.join(format!("background{}", ending(Path::new(&file))));
            copy(archive.by_name(&file)?, &mut File::create_new(&target)?)?;
            media::check(&target)?;
            theme.background.path = target.to_string_lossy().into_owned();
        }
        Ok(Import {
            theme,
            folder: folder.to_owned(),
        })
    }

    /// Removes the background of an import. Nothing may use it any more.
    pub fn discard_import(&self, import: &Import) -> Result<(), ThemeError> {
        let _files = self.lock();
        match fs::remove_dir_all(&import.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(ThemeError(format!(
                "The imported background could not be cleaned up: {error}"
            ))),
            _ => Ok(()),
        }
    }

    /// The theme the program starts with.
    pub fn startup(&self) -> Theme {
        let _files = self.lock();
        let settings = self.settings.load();
        if settings.get(MIGRATED).and_then(Value::as_i64) != Some(1) {
            match self.migrate(&settings) {
                Ok(theme) => return theme,
                Err(error) => self.add_issue(format!(
                    "Previous appearance migration could not finish and will retry: {error}"
                )),
            }
        }
        let active = self
            .settings
            .get(ACTIVE)
            .unwrap_or_else(|| DEFAULT_ID.into());
        self.read(active.as_str().unwrap_or_default())
            .unwrap_or_else(|error| {
                self.add_issue(format!(
                    "The selected theme is unavailable; Default is active: {error}"
                ));
                if let Err(error) = self.select(DEFAULT_ID) {
                    self.add_issue(error.0);
                }
                Theme::default()
            })
    }

    /// Turns the colors and the background picture of old versions into a theme.
    fn migrate(&self, settings: &Map<String, Value>) -> Result<Theme, ThemeError> {
        let theme = if self.folder(MIGRATED_ID)?.join(DOCUMENT).exists() {
            self.read(MIGRATED_ID)?
        } else {
            let preset = settings
                .get(colors::THEME_SETTING)
                .and_then(Value::as_str)
                .and_then(Preset::find);
            let theme = preset.map_or_else(Theme::default, |preset| {
                Theme::builtin(preset.key).unwrap_or_default()
            });
            let colors = colors::resolve_colors(settings);
            let old = settings.get("custom_background").and_then(Value::as_object);
            let old = old.filter(|old| old.get("enabled").is_some_and(json::truthy));
            if colors == theme.colors && old.is_none() {
                theme
            } else {
                self.write(&self.old_theme(theme, colors, old), None, Some(MIGRATED_ID))?
            }
        };
        self.select(&theme.id)?;
        if let Err(error) = self.settings.save(MIGRATED, 1) {
            self.add_issue(format!(
                "Appearance migration will finish on the next launch: {error}"
            ));
        }
        Ok(theme)
    }

    fn old_theme(
        &self,
        mut theme: Theme,
        colors: Palette,
        background: Option<&Map<String, Value>>,
    ) -> Theme {
        theme.id = String::new();
        theme.name = "My previous theme".into();
        theme.colors = colors;
        if let Some(old) = background {
            let color = |key: &str, default: Rgb| {
                old.get(key)
                    .and_then(Value::as_str)
                    .and_then(Rgb::parse)
                    .unwrap_or(default)
            };
            theme.colors[Role::Text] = color("text", Rgb(0xED, 0xED, 0xED));
            theme.colors[Role::Muted] = color("muted", Rgb(0xAA, 0xAA, 0xAA));
            theme.colors[Role::Line] = color("outline", Rgb(0x24, 0x24, 0x24));
            let blur = old
                .get("blur")
                .and_then(json::integer)
                .unwrap_or(50)
                .clamp(0, 100) as u8;
            let path = json::text(old, "path").to_owned();
            theme.background = Background {
                enabled: true,
                blur,
                dim: (f64::from(blur) * 160.0 / 255.0).round() as u8,
                tint: color("tint", Rgb(0x18, 0x18, 0x18)),
                path,
            };
            if let Err(error) = media::check(Path::new(&theme.background.path)) {
                let error = error.explain("The file could not be read");
                self.add_issue(format!(
                    "Previous background could not be copied. Its colors were preserved: {error}"
                ));
                theme.background.enabled = false;
                let path = std::mem::take(&mut theme.background.path);
                theme.recovery = BTreeMap::from([("legacy_background_path".to_owned(), path)]);
            }
        }
        theme.starting_colors = theme.colors;
        theme
    }
}

/// Removes the backgrounds of a theme except for the one in use.
fn remove_backgrounds(folder: &Path, used: &str) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("background-") && name != used && !entry.file_type()?.is_dir() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Writes the archive with a theme.
fn pack(theme: &Theme, path: &Path) -> Result<(), Trouble> {
    let mut document = theme.to_json()?;
    if let Some(fields) = document.as_object_mut() {
        fields.shift_remove("id");
        fields.shift_remove("recovery");
    }
    let source = Path::new(&theme.background.path);
    let file = if !theme.background.path.is_empty() {
        media::check(source)?;
        format!("background{}", ending(source))
    } else if theme.background.enabled {
        let text = "Choose a background file or turn off the background before exporting.";
        return Err(ThemeError::new(text).into());
    } else {
        String::new()
    };
    document["background"]["path"] = file.as_str().into();
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut archive = ZipWriter::new(File::create_new(path)?);
    archive.start_file(DOCUMENT, options)?;
    archive.write_all(json::pretty(&document).as_bytes())?;
    if !file.is_empty() {
        // Nearly every kind of media is already compressed.
        let is_raw = file.ends_with(".bmp");
        let options = if is_raw {
            options
        } else {
            options.compression_method(CompressionMethod::Stored)
        };
        archive.start_file(&file, options)?;
        copy(File::open(source)?, &mut archive)?;
    }
    if archive.finish()?.metadata()?.len() > LARGEST_ARCHIVE {
        return Err(ThemeError::new("The theme package is too large to export.").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use image::ImageFormat;
    use serde_json::json;

    use super::media::testing;
    use super::*;

    struct Place {
        _folder: tempfile::TempDir,
        root: PathBuf,
        settings: Settings,
        library: Library,
    }

    fn place() -> Place {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_owned();
        fs::write(root.join("source.png"), testing::picture(ImageFormat::Png)).unwrap();
        let settings = Settings::new(&root);
        let library = Library::new(&root, settings.clone());
        Place {
            _folder: folder,
            root,
            settings,
            library,
        }
    }

    impl Place {
        fn draft(&self, media: bool) -> Theme {
            let mut theme = Theme {
                name: "Example".into(),
                ..Theme::default()
            };
            if media {
                theme.background = Background {
                    enabled: true,
                    path: self.root.join("source.png").to_string_lossy().into_owned(),
                    blur: 20,
                    dim: 40,
                    tint: Rgb(0x18, 0x18, 0x18),
                };
            }
            theme
        }

        fn document(&self, id: &str) -> PathBuf {
            self.root.join("themes").join(id).join(DOCUMENT)
        }

        /// A `.ramtheme` file with these files.
        fn package(&self, document: &Value, files: &[(&str, &[u8])]) -> PathBuf {
            let path = self.root.join("theme.ramtheme");
            let mut archive = ZipWriter::new(File::create(&path).unwrap());
            archive
                .start_file(DOCUMENT, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(document.to_string().as_bytes()).unwrap();
            for (name, content) in files {
                archive
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                archive.write_all(content).unwrap();
            }
            archive.finish().unwrap();
            path
        }

        fn refuses(&self, document: &Value, files: &[(&str, &[u8])]) -> String {
            let error = self
                .library
                .import(&self.package(document, files))
                .unwrap_err();
            let imports = self.root.join("themes").join(".imports");
            assert!(
                fs::read_dir(imports).map_or(0, Iterator::count) == 0,
                "nothing is left behind"
            );
            error.0
        }
    }

    #[test]
    fn themes_are_saved_with_their_own_id() {
        let place = place();
        let mut draft = place.draft(false);
        draft.set_color(Role::Text, Rgb(0x12, 0x34, 0x56));
        let saved = place.library.save(&draft, Some("  My colors  ")).unwrap();
        assert_eq!(saved.name, "My colors");
        assert!(uuid::is_valid(&saved.id));
        assert_eq!(place.library.load(&saved.id).unwrap(), saved);
        assert_eq!(saved.starting_colors[Role::Text], Rgb(0xED, 0xED, 0xED));

        let mut again = saved.clone();
        again.set_color(Role::Text, Rgb(1, 2, 3));
        assert_eq!(place.library.save(&again, None).unwrap(), again);
        assert_eq!(place.library.themes().len(), 9);

        for name in ["", "  ", &"a".repeat(81)] {
            assert!(
                place
                    .library
                    .save(&draft, Some(name))
                    .unwrap_err()
                    .0
                    .contains("80 characters")
            );
        }
    }

    #[test]
    fn a_theme_has_its_own_copy_of_the_background() {
        let place = place();
        let mut saved = place.library.save(&place.draft(true), None).unwrap();
        let copy = PathBuf::from(&saved.background.path);
        assert_eq!(copy.parent(), place.document(&saved.id).parent());
        fs::remove_file(place.root.join("source.png")).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), testing::picture(ImageFormat::Png));
        saved.background.blur = 3;
        assert_eq!(place.library.save(&saved, None).unwrap(), saved);
        assert!(copy.exists());

        saved.background = Background::default();
        assert_eq!(
            place.library.save(&saved, None).unwrap().background.path,
            ""
        );
        assert!(!copy.exists());
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let place = place();
        let saved = place.library.save(&place.draft(true), None).unwrap();
        place.library.activate(&saved.id).unwrap();
        let before = fs::read(place.document(&saved.id)).unwrap();
        let broken = place.root.join("broken.png");
        fs::write(&broken, "no picture").unwrap();

        let mut changed = saved.clone();
        changed.set_color(Role::Text, Rgb(1, 2, 3));
        changed.background.path = broken.to_string_lossy().into_owned();
        assert!(
            place
                .library
                .save(&changed, None)
                .unwrap_err()
                .0
                .contains("damaged")
        );
        changed.background.path = place.root.join("gone.png").to_string_lossy().into_owned();
        assert!(
            place
                .library
                .save(&changed, None)
                .unwrap_err()
                .0
                .starts_with("The theme could not be saved.")
        );
        changed.background.path.clear();
        assert!(
            place
                .library
                .save(&changed, None)
                .unwrap_err()
                .0
                .contains("turn off the background")
        );
        assert_eq!(fs::read(place.document(&saved.id)).unwrap(), before);
        assert_eq!(place.library.load(&saved.id).unwrap(), saved);
        assert_eq!(
            fs::read_dir(place.document(&saved.id).parent().unwrap())
                .unwrap()
                .count(),
            2
        );
        assert_eq!(place.settings.text(ACTIVE), saved.id);

        changed.id.clear();
        assert!(place.library.save(&changed, None).is_err());
        assert_eq!(place.library.themes().len(), 9);
    }

    #[test]
    fn themes_can_be_shared() {
        let place = place();
        let mut theme = place.draft(true);
        theme.set_color(Role::AccentSoft, Rgb(0x11, 0x22, 0x33));
        theme
            .recovery
            .insert("legacy_background_path".into(), "C:/private.png".into());
        let path = place.root.join("shared.ramtheme");
        place.library.export(&theme, &path).unwrap();
        let mut archive = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let document: Value = serde_json::from_reader(archive.by_name(DOCUMENT).unwrap()).unwrap();
        assert_eq!(document["background"]["path"], "background.png");
        assert!(document.get("id").is_none() && document.get("recovery").is_none());

        fs::remove_file(place.root.join("source.png")).unwrap();
        let import = place.library.import(&path).unwrap();
        assert_eq!(import.theme.id, "");
        assert_eq!(import.theme.colors, theme.colors);
        assert_eq!(import.theme.customized, theme.customized);
        assert_eq!(import.theme.background.dim, 40);
        let staged = PathBuf::from(&import.theme.background.path);
        assert_eq!(
            fs::read(&staged).unwrap(),
            testing::picture(ImageFormat::Png)
        );
        assert_eq!(place.settings.get(ACTIVE), None);

        let saved = place.library.save(&import.theme, None).unwrap();
        place.library.discard_import(&import).unwrap();
        place.library.discard_import(&import).unwrap();
        assert!(!staged.exists());
        assert!(Path::new(&saved.background.path).exists());
    }

    #[test]
    fn a_failed_export_keeps_the_old_file() {
        let place = place();
        let path = place.root.join("shared.ramtheme");
        fs::write(&path, "old").unwrap();
        let mut theme = place.draft(false);
        theme.background.enabled = true;
        assert!(
            place
                .library
                .export(&theme, &path)
                .unwrap_err()
                .0
                .contains("before exporting")
        );
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(fs::read_dir(&place.root).unwrap().count(), 2);
    }

    #[test]
    fn unsafe_packages_are_refused() {
        let place = place();
        let plain = place.draft(false).to_json().unwrap();
        let changed = |key: &str, value: Value| {
            let mut document = plain.clone();
            document[key] = value;
            document
        };
        assert!(
            place
                .refuses(&changed("version", json!(2)), &[])
                .contains("unsupported")
        );
        assert!(
            place
                .refuses(&changed("colors", json!({"TEXT": "red"})), &[])
                .contains("every supported color")
        );
        assert!(place.refuses(&json!([]), &[]).contains("theme document"));
        for name in [
            "../escape.png",
            "/absolute.png",
            "C:/outside.png",
            "folder\\escape.png",
            "theme.json\0.png",
        ] {
            assert!(
                place
                    .refuses(&plain, &[(name, b"MZ")])
                    .contains("unsafe paths"),
                "{name}"
            );
        }
        assert!(
            place
                .refuses(&plain, &[("extra.exe", b"MZ")])
                .contains("unexpected file")
        );
        assert!(
            place
                .refuses(&plain, &[("a.png", b""), ("b.png", b"")])
                .contains("at most one background")
        );

        let png = testing::picture(ImageFormat::Png);
        let background = |path: &str| {
            changed(
                "background",
                json!({"enabled": true, "path": path, "blur": 0, "dim": 0, "tint": "#181818"}),
            )
        };
        assert!(
            place
                .refuses(&background("a.png"), &[("a.png", b"MZ")])
                .contains("damaged")
        );
        assert!(
            place
                .refuses(&background("a.exe"), &[("a.exe", b"MZ")])
                .contains("Choose a PNG")
        );
        assert!(
            place
                .refuses(&background("a.png"), &[("b.png", &png)])
                .contains("missing")
        );
        assert!(
            place
                .refuses(&background(""), &[])
                .contains("without including")
        );
        assert_eq!(place.library.themes().len(), 8);

        let mut future = background("a.png");
        future["future_field"] = json!({"anything": "allowed"});
        assert!(
            place
                .library
                .import(&place.package(&future, &[("a.png", &png)]))
                .is_ok()
        );
    }

    #[test]
    fn themes_are_renamed_and_deleted() {
        let place = place();
        let saved = place
            .library
            .save(&place.draft(true), Some("../same/name"))
            .unwrap();
        assert_eq!(
            place.library.rename(&saved.id, "  New name ").unwrap().name,
            "New name"
        );
        place.library.activate(&saved.id).unwrap();
        place.library.delete(&saved.id).unwrap();
        assert_eq!(place.settings.text(ACTIVE), DEFAULT_ID);
        assert!(!place.document(&saved.id).parent().unwrap().exists());
        assert!(place.root.join("source.png").exists());
        assert!(place.library.delete(DEFAULT_ID).is_err());
        assert!(place.library.rename("../outside", "x").is_err());
        assert!(place.library.load("../outside").is_err());
    }

    #[test]
    fn a_broken_theme_does_not_stop_the_others() {
        let place = place();
        let saved = place.library.save(&place.draft(false), None).unwrap();
        fs::write(place.document(&saved.id), "{broken").unwrap();
        let values = json!({ACTIVE: saved.id, MIGRATED: 1})
            .as_object()
            .unwrap()
            .clone();
        place.settings.replace(values).unwrap();
        assert_eq!(place.library.startup(), Theme::default());
        assert_eq!(place.settings.text(ACTIVE), DEFAULT_ID);
        assert_eq!(place.library.themes().len(), 8);
        let issues = place.library.issues();
        assert!(
            issues[0].starts_with("The selected theme is unavailable; Default is active"),
            "{issues:?}"
        );
        assert!(
            issues[1].starts_with(&format!("Theme {} is unavailable", saved.id)),
            "{issues:?}"
        );
        assert!(place.document(&saved.id).exists());
    }

    fn with_old_settings(values: Value) -> Place {
        let place = place();
        place
            .settings
            .replace(values.as_object().unwrap().clone())
            .unwrap();
        place
    }

    #[test]
    fn old_colors_become_a_theme_once() {
        let place = with_old_settings(json!({"accent_color": "#FF0000", "other_setting": 42}));
        let mut theme = place.library.startup();
        assert_eq!(theme.name, "My previous theme");
        assert_eq!(theme.colors[Role::Accent], Rgb(0xFF, 0, 0));
        assert_eq!(theme.starting_colors, theme.colors);
        assert_eq!(place.settings.text(ACTIVE), MIGRATED_ID);
        assert_eq!(place.settings.get("other_setting"), Some(json!(42)));

        // As if the last step had been interrupted.
        theme.set_color(Role::Text, Rgb(1, 2, 3));
        place.library.save(&theme, None).unwrap();
        place.settings.remove(MIGRATED).unwrap();
        assert_eq!(place.library.startup(), theme);
        assert_eq!(place.settings.get(MIGRATED), Some(json!(1)));
        assert_eq!(place.library.themes().len(), 9);
        assert_eq!(place.library.startup(), theme);
    }

    #[test]
    fn an_old_background_that_is_gone_keeps_its_colors() {
        let place = with_old_settings(json!({"color_theme": "nord", "custom_background": {
            "enabled": true, "path": "/gone.png", "blur": 50,
            "text": "#123456", "muted": "#223344", "outline": "#334455", "tint": "#445566",
        }}));
        let theme = place.library.startup();
        assert_eq!(theme.colors[Role::Text], Rgb(0x12, 0x34, 0x56));
        assert_eq!(
            (
                theme.background.enabled,
                theme.background.blur,
                theme.background.dim
            ),
            (false, 50, 31)
        );
        assert_eq!(theme.background.tint, Rgb(0x44, 0x55, 0x66));
        assert_eq!(theme.recovery["legacy_background_path"], "/gone.png");
        assert_eq!(place.library.issues().len(), 1);
    }

    #[test]
    fn a_plain_old_preset_stays_a_preset() {
        let settings = json!({"color_theme": "nord", "custom_background": {"enabled": false, "text": "#123456"}});
        let place = with_old_settings(settings);
        assert_eq!(place.library.startup(), Theme::builtin("nord").unwrap());
        assert_eq!(place.settings.text(ACTIVE), "builtin:nord");
        assert_eq!(place.library.themes().len(), 8);
    }

    #[test]
    fn an_old_background_is_taken_over() {
        let place = place();
        let path = place.root.join("source.png").to_string_lossy().into_owned();
        let settings = json!({"custom_background": {"enabled": true, "path": path}});
        place
            .settings
            .replace(settings.as_object().unwrap().clone())
            .unwrap();
        let theme = place.library.startup();
        assert!(theme.background.enabled && theme.recovery.is_empty());
        assert!(theme.background.path.contains(MIGRATED_ID));
        assert_eq!(theme.background.blur, 50);
    }
}
