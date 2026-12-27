//! Unpacks downloaded archives.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use zip::ZipArchive;

/// The place of an entry below a folder. `None` when the name leads somewhere else.
fn inside(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
    {
        if part == ".." || part.contains([':', '\0']) {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Unpacks an archive into a folder. `progress` gets the finished part, from 0 to 1.
pub fn extract(archive: &Path, folder: &Path, progress: impl Fn(f64)) -> io::Result<()> {
    let mut archive = ZipArchive::new(io::BufReader::new(File::open(archive)?))?;
    let count = archive.len();
    for index in 0..count {
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        let place = inside(&name).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("The archive contains an unsafe path: {name}"),
            )
        })?;
        let place = folder.join(place);
        if entry.is_dir() || name.ends_with('\\') {
            fs::create_dir_all(place)?;
        } else {
            if let Some(parent) = place.parent() {
                fs::create_dir_all(parent)?;
            }
            io::copy(&mut entry, &mut File::create(place)?)?;
        }
        progress((index + 1) as f64 / count as f64);
    }
    Ok(())
}

/// Packs texts, for tests of downloads.
#[cfg(test)]
pub fn pack(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut archive = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, text) in files {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_stay_in_their_folder() {
        let folder = tempfile::tempdir().unwrap();
        let (archive, target) = (folder.path().join("a.zip"), folder.path().join("target"));
        fs::write(
            &archive,
            pack(&[("a.txt", "1"), ("b\\c\\d.txt", "2"), ("/e/./f.txt", "3")]),
        )
        .unwrap();
        extract(&archive, &target, |_| {}).unwrap();
        for (name, text) in [("a.txt", "1"), ("b/c/d.txt", "2"), ("e/f.txt", "3")] {
            assert_eq!(fs::read_to_string(target.join(name)).unwrap(), text);
        }
        for name in ["../x.txt", "a\\..\\..\\x.txt", "C:\\x.txt", "a.txt:x"] {
            fs::write(&archive, pack(&[(name, "1")])).unwrap();
            let error = extract(&archive, &target, |_| {}).unwrap_err();
            assert!(error.to_string().contains(name), "{error}");
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
