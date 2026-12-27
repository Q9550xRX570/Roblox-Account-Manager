//! Keeps versions away from saved files that they would misunderstand.

use std::path::Path;

use serde_json::Value;

use super::atomic;

pub const FILE: &str = "data_format.json";
/// How this version saves its files. It has to grow when older versions would misunderstand them. The version that
/// does so copies the old files and writes this file, `{"format": 2}`, before it changes anything else.
const FORMAT: u64 = 1;

/// Whether this version can work with a data folder. Folders without the file have the first format.
pub fn check(data_dir: &Path) -> Result<(), String> {
    let bytes = match atomic::read(&data_dir.join(FILE)) {
        Ok(None) => return Ok(()),
        Ok(Some(bytes)) => bytes,
        Err(error) => return Err(format!("{FILE} could not be read: {error}")),
    };
    let document: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    match document["format"].as_u64() {
        Some(format) if format <= FORMAT => Ok(()),
        Some(format) => Err(format!("The files have format {format}, this version knows format {FORMAT}.")),
        // Only a newer version writes this file, so its format is not guessed.
        None => Err(format!("{FILE} does not say which format the files have.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn files_of_a_newer_version_are_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(check(folder.path()), Ok(()));
        let with = |text: &str| {
            fs::write(folder.path().join(FILE), text).unwrap();
            check(folder.path())
        };
        assert_eq!(with(r#"{"format": 1}"#), Ok(()));
        assert!(with(r#"{"format": 2, "more": []}"#).unwrap_err().contains("format 2"));
        for text in ["", "[]", "{}", r#"{"format": "3"}"#, r#"{"format": -1}"#] {
            assert!(with(text).is_err(), "{text}");
        }
        fs::remove_file(folder.path().join(FILE)).unwrap();
        fs::create_dir(folder.path().join(FILE)).unwrap();
        assert!(check(folder.path()).is_err());
    }
}
