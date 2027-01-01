//! The windows for picking files and folders.

use std::path::{Path, PathBuf};

use super::choose_file;
pub use super::system::{create_shortcut, desktop};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Open,
    Save,
    Folder,
}

type Filter = (String, &'static [&'static str]);

#[derive(Clone, Debug)]
pub struct FileRequest {
    pub kind: Kind,
    pub title: String,
    /// Suggested file name.
    pub name: String,
    /// Names and endings of the files that are shown.
    pub filters: Vec<Filter>,
    pub folder: Option<PathBuf>,
}

impl FileRequest {
    fn new(kind: Kind, title: &str, name: &str) -> Self {
        Self { kind, title: title.to_owned(), name: name.to_owned(), filters: Vec::new(), folder: None }
    }

    pub fn open(title: &str) -> Self {
        Self::new(Kind::Open, title, "")
    }

    pub fn save(title: &str, name: &str) -> Self {
        Self::new(Kind::Save, title, name)
    }

    pub fn folder(title: &str) -> Self {
        Self::new(Kind::Folder, title, "")
    }

    pub fn filter(mut self, name: &'static str, endings: &'static [&'static str]) -> Self {
        self.filters.push((name.to_owned(), endings));
        self
    }

    pub fn start_in(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folder = Some(folder.into());
        self
    }
}

/// Shows the window of the system and waits for the answer. `owner` comes from [`owner`].
pub fn choose(request: &FileRequest, owner: isize) -> Option<PathBuf> {
    choose_file(request, owner)
}

/// The window that waits for the answer.
pub fn owner() -> isize {
    super::active_window()
}

/// A file that opens a program.
pub struct Shortcut<'a> {
    pub target: &'a Path,
    /// What the program is started with, as one line.
    pub arguments: &'a str,
    pub description: &'a str,
    pub icon: Option<&'a Path>,
}
