//! The file in which Roblox itself keeps the settings of the player.

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
use sha2::{Digest, Sha256};

use crate::core::{Failure, Outcome, atomic};
use crate::say;

/// Types whose values the program understands, everything else is a text.
const KNOWN: [&str; 10] = [
    "bool",
    "int",
    "int64",
    "float",
    "double",
    "token",
    "string",
    "BinaryString",
    "SharedString",
    "SecurityCapabilities",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Name of the setting. Parts of a value are written like `Size.X`.
    pub key: String,
    pub kind: String,
    pub value: String,
    /// Where the element is below the list of settings.
    pub path: Vec<usize>,
    /// The bytes that are replaced by a new value.
    range: Range<usize>,
    /// The name of an element without content, which gets an end tag with its value.
    closed: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SettingsFile {
    pub path: PathBuf,
    pub hash: String,
    pub read_only: bool,
    pub entries: Vec<Entry>,
    text: String,
}

fn invalid(path: &Path, message: &str, detail: impl std::fmt::Display) -> Failure {
    Failure::new(
        "ROBLOX_SETTINGS_XML_INVALID",
        "Roblox Settings XML Invalid",
        message,
    )
    .detail(format!("Path: {}\n{detail}", path.display()))
}

fn write_failure(path: &Path, error: &io::Error) -> Failure {
    let failure = if error.kind() == io::ErrorKind::PermissionDenied {
        Failure::new(
            "ROBLOX_SETTINGS_ATTRIBUTE_FAILED",
            "Roblox Settings File Is Locked",
            "Windows did not allow the Roblox settings file to be changed.",
        )
    } else {
        Failure::new(
            "ROBLOX_SETTINGS_WRITE_FAILED",
            "Roblox Settings Could Not Be Written",
            "The Roblox settings file could not be updated.",
        )
    };
    failure.detail(format!("Path: {}\n{error}", path.display()))
}

/// Roblox cannot change a file that is read-only.
pub fn set_read_only(path: &Path, read_only: bool) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    #[cfg_attr(not(windows), allow(clippy::permissions_set_readonly_false))]
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions)
}

fn hash_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn elements<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(Node::is_element)
}

fn name_of(node: Node) -> String {
    let name = node.attribute("name").filter(|name| !name.is_empty());
    name.unwrap_or_else(|| node.tag_name().name()).to_owned()
}

/// Where the content of an element without children is written.
fn place_of(text: &str, node: Node) -> Option<(Range<usize>, Option<String>)> {
    let all = node.range();
    let element = &text[all.clone()];
    let mut quote = None;
    let end = element.bytes().position(|byte| {
        match (quote, byte) {
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            _ => {}
        }
        quote.is_none() && byte == b'>'
    })?;
    if element[..end].ends_with('/') {
        let name = element[1..end]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()?;
        return Some((all.start + end - 1..all.end, Some(name.to_owned())));
    }
    Some((all.start + end + 1..all.start + element.rfind("</")?, None))
}

fn collect(
    text: &str,
    node: Node,
    path: Vec<usize>,
    key: String,
    parent: &str,
    found: &mut Vec<Entry>,
) {
    let tag = node.tag_name().name();
    let mut children = elements(node).enumerate().peekable();
    if children.peek().is_some() {
        for (index, child) in children {
            let path = [&path[..], &[index]].concat();
            collect(
                text,
                child,
                path,
                format!("{key}.{}", name_of(child)),
                tag,
                found,
            );
        }
        return;
    }
    let kind = match (parent, tag) {
        ("Vector2" | "Vector3", _) => "float",
        (_, tag) if KNOWN.contains(&tag) => tag,
        _ => "string",
    };
    let Some((range, closed)) = place_of(text, node) else {
        return;
    };
    let value = node.text().unwrap_or_default().to_owned();
    let mut key = key;
    if found.iter().any(|entry| entry.key == key) {
        let path: Vec<String> = path.iter().map(usize::to_string).collect();
        key = format!("{key} [{}]", path.join("."));
    }
    found.push(Entry {
        key,
        kind: kind.to_owned(),
        value,
        path,
        range,
        closed,
    });
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl SettingsFile {
    pub fn read(path: &Path) -> Outcome<Self> {
        if !path.is_file() {
            return Err(Failure::new(
                "ROBLOX_SETTINGS_NOT_FOUND",
                "Roblox Settings Not Found",
                "The settings XML file was not found. Launch Roblox once or choose a different location.",
            )
            .detail(format!("Expected path: {}", path.display())));
        }
        let failed = |error: io::Error| {
            Failure::new(
                "ROBLOX_SETTINGS_READ_FAILED",
                "Roblox Settings Could Not Be Read",
                "The Roblox settings file could not be read.",
            )
            .detail(format!("Path: {}\n{error}", path.display()))
        };
        let read_only = fs::metadata(path).map_err(failed)?.permissions().readonly();
        let bytes = fs::read(path).map_err(failed)?;
        let hash = hash_of(&bytes);
        let message = "The Roblox settings file contains invalid XML.";
        let text = String::from_utf8(bytes).map_err(|error| invalid(path, message, error))?;
        let entries = Self::parse(path, &text, message)?;
        Ok(Self {
            path: path.to_owned(),
            hash,
            read_only,
            entries,
            text,
        })
    }

    fn parse(path: &Path, text: &str, message: &str) -> Outcome<Vec<Entry>> {
        let document = Document::parse(text).map_err(|error| invalid(path, message, error))?;
        let mut items = document.descendants().filter(|node| {
            node.is_element()
                && node.tag_name().name() == "Item"
                && node.attribute("class") == Some("UserGameSettings")
        });
        let list = items
            .find_map(|item| elements(item).find(|child| child.tag_name().name() == "Properties"));
        let list = list.ok_or_else(|| {
            Failure::new(
                "ROBLOX_SETTINGS_PROPERTIES_MISSING",
                "Roblox Settings Properties Missing",
                "The UserGameSettings properties could not be found.",
            )
            .detail(format!("Path: {}", path.display()))
        })?;
        let mut entries = Vec::new();
        for (index, element) in elements(list).enumerate() {
            collect(
                text,
                element,
                vec![index],
                name_of(element),
                "",
                &mut entries,
            );
        }
        Ok(entries)
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// Everything but the new values stays exactly as Roblox wrote it.
    fn with(&self, changes: &[(String, String)]) -> String {
        let mut places: Vec<(&Entry, &str)> = changes
            .iter()
            .filter_map(|(key, value)| Some((self.entry(key)?, value.as_str())))
            .collect();
        places.sort_by_key(|(entry, _)| std::cmp::Reverse(entry.range.start));
        let mut text = self.text.clone();
        for (entry, value) in places {
            let value = escape(value);
            let new = entry
                .closed
                .as_ref()
                .map_or(value.clone(), |name| format!(">{value}</{name}>"));
            text.replace_range(entry.range.clone(), &new);
        }
        text
    }

    /// Changes values and whether the file can be written. The last contents are kept in a
    /// second file. Returns the new state.
    pub fn write(&self, changes: &[(String, String)], read_only: bool) -> Outcome<Self> {
        let path = &self.path;
        if changes.is_empty() {
            set_read_only(path, read_only).map_err(|error| write_failure(path, &error))?;
            return Self::read(path);
        }
        if fs::read(path).is_ok_and(|bytes| hash_of(&bytes) != self.hash) {
            let message = "Roblox changed the settings file after it was loaded. Reload it before applying changes.";
            return Err(Failure::new(
                "ROBLOX_SETTINGS_CHANGED",
                "Roblox Settings Changed",
                message,
            )
            .detail(format!("Path: {}", path.display())));
        }
        let mut backup = path.clone().into_os_string();
        backup.push(".ram.bak");
        let backup = PathBuf::from(backup);
        let copied = (|| {
            if backup.is_file() {
                set_read_only(&backup, false)?;
            }
            fs::copy(path, &backup)
        })();
        copied.map_err(|error| {
            Failure::new(
                "ROBLOX_SETTINGS_BACKUP_FAILED",
                "Roblox Settings Backup Failed",
                "A backup of the Roblox settings file could not be created.",
            )
            .detail(format!("Path: {}\n{error}", path.display()))
        })?;

        let text = self.with(changes);
        Self::parse(
            path,
            &text,
            "The updated Roblox settings file did not contain valid XML.",
        )?;
        let written = (|| {
            set_read_only(path, false)?;
            atomic::write(path, text.as_bytes(), ".GlobalBasicSettings_13.xml.", false)?;
            set_read_only(path, read_only)
        })();
        let result = written
            .map_err(|error| write_failure(path, &error))
            .and_then(|()| Self::read(path));
        if result.is_err() {
            let restored = (|| {
                set_read_only(path, false)?;
                fs::copy(&backup, path)?;
                set_read_only(path, self.read_only)
            })();
            if let Err(error) = restored {
                say!("[ERROR] Failed to restore Roblox settings backup: {error}");
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"<roblox version="4">
	<Item class="Other"><Properties><int name="Wrong">1</int></Properties></Item>
	<Item class="UserGameSettings" referent="a>b">
		<Properties>
			<bool name="Fullscreen">false</bool>
			<string name="Empty" />
			<string name='Quoted "x">'>a &amp; b</string>
			<BinaryString name="Data"></BinaryString>
			<Vector2 name="Size">
				<X>800</X>
				<Y>600</Y>
			</Vector2>
			<UniqueId name="Id">ff</UniqueId>
			<int name="Twice">1</int>
			<int name="Twice">2</int>
		</Properties>
	</Item>
</roblox>
"#;

    fn file(folder: &Path) -> SettingsFile {
        let path = folder.join("settings.xml");
        fs::write(&path, TEXT).unwrap();
        SettingsFile::read(&path).unwrap()
    }

    #[test]
    fn settings_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let file = file(folder.path());
        let list: Vec<(&str, &str, &str)> = file
            .entries
            .iter()
            .map(|e| (e.key.as_str(), e.kind.as_str(), e.value.as_str()))
            .collect();
        assert_eq!(
            list,
            [
                ("Fullscreen", "bool", "false"),
                ("Empty", "string", ""),
                ("Quoted \"x\">", "string", "a & b"),
                ("Data", "BinaryString", ""),
                ("Size.X", "float", "800"),
                ("Size.Y", "float", "600"),
                ("Id", "string", "ff"),
                ("Twice", "int", "1"),
                ("Twice [7]", "int", "2"),
            ]
        );
        assert_eq!(file.entry("Size.Y").unwrap().path, [4, 1]);
        assert!(!file.read_only);
    }

    #[test]
    fn only_changed_values_are_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let file = file(folder.path());
        let change = |key: &str, value: &str| (key.to_owned(), value.to_owned());
        let changes = [
            change("Twice [7]", "30"),
            change("Empty", "<now>"),
            change("Data", "&"),
            change("Size.X", "1024"),
            change("Fullscreen", "true"),
        ];
        let new = file.write(&changes, true).unwrap();
        let expected = TEXT
            .replace(
                "<string name=\"Empty\" />",
                "<string name=\"Empty\" >&lt;now&gt;</string>",
            )
            .replace("<int name=\"Twice\">2<", "<int name=\"Twice\">30<")
            .replace("\"Data\"><", "\"Data\">&amp;<")
            .replace("800", "1024")
            .replace("false", "true");
        assert_eq!(fs::read_to_string(&file.path).unwrap(), expected);
        assert!(new.read_only);
        assert_eq!(new.entry("Empty").unwrap().value, "<now>");
        assert_ne!(new.hash, file.hash);
        assert_eq!(
            fs::read_to_string(folder.path().join("settings.xml.ram.bak")).unwrap(),
            TEXT
        );

        let late = file.write(&[change("Size.X", "5")], false).unwrap_err();
        assert_eq!(late.code, "ROBLOX_SETTINGS_CHANGED");

        // Works again although the file and its copy are locked now.
        set_read_only(&folder.path().join("settings.xml.ram.bak"), true).unwrap();
        let again = new.write(&[change("Size.X", "5")], false).unwrap();
        assert!(!again.read_only);
        assert_eq!(
            fs::read_to_string(folder.path().join("settings.xml.ram.bak")).unwrap(),
            expected
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    #[test]
    fn broken_files_are_explained() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.xml");
        let code = || SettingsFile::read(&path).unwrap_err().code;
        assert_eq!(code(), "ROBLOX_SETTINGS_NOT_FOUND");
        fs::write(&path, "<a><b></a>").unwrap();
        assert_eq!(code(), "ROBLOX_SETTINGS_XML_INVALID");
        fs::write(&path, b"<a>\xff</a>").unwrap();
        assert_eq!(code(), "ROBLOX_SETTINGS_XML_INVALID");
        fs::write(&path, "<a/>").unwrap();
        assert_eq!(code(), "ROBLOX_SETTINGS_PROPERTIES_MISSING");
    }
}
