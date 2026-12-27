//! Checks that a background file is what its name says.
//!
//! Themes can come from other people. A program with a different name or a broken file must
//! not get into the theme folder or into a video decoder.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::Path;

use image::{ImageFormat, ImageReader};

use super::model::{ThemeError, Trouble};

/// Bytes of the largest background.
pub const LARGEST: u64 = 250 * 1024 * 1024;
pub const TOO_LARGE: &str = "The background is too large. Choose media smaller than 250 MiB.";
/// Every ending a background can have.
pub const ENDINGS: [&str; 11] = [
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "mp4", "webm", "avi", "mov", "mkv",
];

/// How deep the parts of a video file can be inside of each other.
const DEEPEST: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture(ImageFormat),
    Gif,
    Avi,
    Mp4,
    Mov,
    Webm,
    Mkv,
}

impl Kind {
    /// What a file is, judging by its name.
    pub fn of(path: &Path) -> Option<Self> {
        Some(
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "png" => Self::Picture(ImageFormat::Png),
                "jpg" | "jpeg" => Self::Picture(ImageFormat::Jpeg),
                "webp" => Self::Picture(ImageFormat::WebP),
                "bmp" => Self::Picture(ImageFormat::Bmp),
                "gif" => Self::Gif,
                "avi" => Self::Avi,
                "mp4" => Self::Mp4,
                "mov" => Self::Mov,
                "webm" => Self::Webm,
                "mkv" => Self::Mkv,
                _ => return None,
            },
        )
    }
}

/// Fails unless `path` can be used as a background.
pub(super) fn check(path: &Path) -> Result<(), Trouble> {
    let kind = Kind::of(path).ok_or_else(|| {
        ThemeError::new(
            "Choose a PNG, JPEG, GIF, BMP, WebP, MP4, MOV, WebM, MKV, or AVI background.",
        )
    })?;
    if fs::metadata(path)?.len() > LARGEST {
        return Err(ThemeError::new(TOO_LARGE).into());
    }
    let mut source = Source::open(path)?;
    let valid = match kind {
        Kind::Picture(format) => ImageReader::with_format(source.file, format)
            .decode()
            .is_ok(),
        Kind::Gif => gif(&mut source) == Some(true),
        Kind::Avi => avi(&mut source) == Some(true),
        Kind::Mp4 => mp4(&mut source, true) == Some(true),
        Kind::Mov => mp4(&mut source, false) == Some(true),
        Kind::Webm => matroska(&mut source, b"webm") == Some(true),
        Kind::Mkv => matroska(&mut source, b"matroska") == Some(true),
    };
    if !valid {
        let text = "The background content does not match its file type or is damaged. Choose a valid media file.";
        return Err(ThemeError::new(text).into());
    }
    Ok(())
}

/// A file that is read piece by piece. Every function below returns `None` when the file ends
/// too early or makes no sense.
struct Source {
    file: BufReader<File>,
    position: u64,
    size: u64,
    /// Pieces left to look at, so a prepared file cannot keep the program busy.
    budget: u32,
}

impl Source {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        Ok(Self {
            file: BufReader::new(file),
            position: 0,
            size,
            budget: 1_000_000,
        })
    }

    fn count(&mut self) -> Option<()> {
        self.budget = self.budget.checked_sub(1)?;
        Some(())
    }

    fn go(&mut self, position: u64) -> Option<()> {
        self.file
            .seek_relative(position as i64 - self.position as i64)
            .ok()?;
        self.position = position;
        Some(())
    }

    fn read<const N: usize>(&mut self, end: u64) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        if end.checked_sub(self.position)? < N as u64 {
            return None;
        }
        self.file.read_exact(&mut bytes).ok()?;
        self.position += N as u64;
        Some(bytes)
    }

    fn skip(&mut self, length: u64, end: u64) -> Option<()> {
        if length > end.checked_sub(self.position)? {
            return None;
        }
        self.go(self.position + length)
    }
}

fn gif(source: &mut Source) -> Option<bool> {
    /// Bytes of a color table.
    fn table(flags: u8) -> u64 {
        if flags & 0x80 == 0 {
            0
        } else {
            3 * (2 << (flags & 7))
        }
    }
    /// Skips a chain of blocks and returns how much is in them.
    fn blocks(source: &mut Source) -> Option<u64> {
        let mut total = 0;
        loop {
            source.count()?;
            let [length] = source.read(source.size)?;
            if length == 0 {
                return Some(total);
            }
            source.skip(length.into(), source.size)?;
            total += u64::from(length);
        }
    }

    let end = source.size;
    let header: [u8; 13] = source.read(end)?;
    if !matches!(&header[..6], b"GIF87a" | b"GIF89a")
        || header[6..8] == [0, 0]
        || header[8..10] == [0, 0]
    {
        return None;
    }
    source.skip(table(header[10]), end)?;
    let mut pictures = 0;
    loop {
        source.count()?;
        match source.read(end)? {
            [b';'] => return Some(pictures > 0),
            [b'!'] => {
                source.skip(1, end)?;
                blocks(source)?;
            }
            [b','] => {
                let picture: [u8; 9] = source.read(end)?;
                source.skip(table(picture[8]), end)?;
                let [code_size] = source.read(end)?;
                if (header[10] | picture[8]) & 0x80 == 0
                    || !(1..=8).contains(&code_size)
                    || blocks(source)? == 0
                {
                    return None;
                }
                pictures += 1;
            }
            _ => return None,
        }
    }
}

fn avi(source: &mut Source) -> Option<bool> {
    #[derive(Default)]
    struct Found {
        stream: bool,
        frame: bool,
    }

    fn list(
        source: &mut Source,
        mut position: u64,
        end: u64,
        depth: usize,
        movie: bool,
        found: &mut Found,
    ) -> Option<()> {
        if depth > DEEPEST {
            return None;
        }
        while position < end {
            source.count()?;
            source.go(position)?;
            let kind: [u8; 4] = source.read(end)?;
            let length = u64::from(u32::from_le_bytes(source.read(end)?));
            let inside = position + 8;
            let next = inside + length + length % 2;
            if next > end {
                return None;
            }
            match &kind {
                b"LIST" => {
                    let name: [u8; 4] = source.read(inside + length)?;
                    list(
                        source,
                        inside + 4,
                        inside + length,
                        depth + 1,
                        movie || &name == b"movi",
                        found,
                    )?;
                }
                b"strh" => found.stream |= length >= 48 && &source.read::<4>(end)? == b"vids",
                [b'0'..=b'9', b'0'..=b'9', b'd', b'c' | b'b'] if movie => found.frame |= length > 0,
                _ => {}
            }
            position = next;
        }
        Some(())
    }

    let mut found = Found::default();
    let mut position = 0;
    while position < source.size {
        source.count()?;
        source.go(position)?;
        let size = source.size;
        let riff: [u8; 4] = source.read(size)?;
        let end = position + 8 + u64::from(u32::from_le_bytes(source.read(size)?));
        let name: [u8; 4] = source.read(size)?;
        let expected = if position == 0 { b"AVI " } else { b"AVIX" };
        if &riff != b"RIFF" || &name != expected || end > size || end < position + 12 {
            return None;
        }
        list(source, position + 12, end, 0, false, &mut found)?;
        position = end + end % 2;
    }
    Some(found.stream && found.frame)
}

/// MP4 and MOV files. Only MP4 files have to say what they are.
fn mp4(source: &mut Source, needs_type: bool) -> Option<bool> {
    #[derive(Default)]
    struct Found {
        kind: bool,
        movie: bool,
        track: bool,
        data: bool,
    }

    fn walk(
        source: &mut Source,
        mut position: u64,
        end: u64,
        above: &[[u8; 4]],
        found: &mut Found,
    ) -> Option<()> {
        if above.len() > DEEPEST {
            return None;
        }
        while position < end {
            source.count()?;
            source.go(position)?;
            let mut length = u64::from(u32::from_be_bytes(source.read(end)?));
            let kind: [u8; 4] = source.read(end)?;
            if length == 1 {
                length = u64::from_be_bytes(source.read(end)?);
            } else if length == 0 {
                length = end - position;
            }
            let inside = source.position;
            let next = position.checked_add(length)?;
            if next < inside || next > end {
                return None;
            }
            match &kind {
                b"ftyp" if above.is_empty() => {
                    if next - inside < 8 {
                        return None;
                    }
                    found.kind = true;
                }
                b"mdat" if above.is_empty() => found.data |= next > inside,
                b"hdlr" if above.ends_with(&[*b"moov", *b"trak", *b"mdia"]) => {
                    source.skip(8, next)?;
                    found.track |= &source.read::<4>(next)? == b"vide";
                }
                b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"moof" | b"traf" | b"mvex"
                | b"edts" | b"dinf" => {
                    found.movie |= above.is_empty() && &kind == b"moov";
                    walk(source, inside, next, &[above, &[kind]].concat(), found)?;
                }
                _ => {}
            }
            position = next;
        }
        Some(())
    }

    let mut found = Found::default();
    let size = source.size;
    walk(source, 0, size, &[], &mut found)?;
    Some(found.movie && found.track && found.data && (found.kind || !needs_type))
}

/// WebM and MKV files.
fn matroska(source: &mut Source, document: &[u8]) -> Option<bool> {
    const HEADER: u64 = 0x1A45_DFA3;
    const DOCUMENT_TYPE: u64 = 0x4282;
    const SEGMENT: u64 = 0x1853_8067;
    const TRACKS: u64 = 0x1654_AE6B;
    const TRACK: u64 = 0xAE;
    const TRACK_NUMBER: u64 = 0xD7;
    const TRACK_TYPE: u64 = 0x83;
    const CLUSTER: u64 = 0x1F43_B675;
    const BLOCK_GROUP: u64 = 0xA0;
    const BLOCK: u64 = 0xA1;
    const SIMPLE_BLOCK: u64 = 0xA3;
    /// What can follow a cluster that does not say how long it is.
    const BESIDE_CLUSTER: [u64; 9] = [
        SEGMENT,
        TRACKS,
        CLUSTER,
        0x114D_9B74,
        0x1549_A966,
        0x1C53_BB6B,
        0x1941_A469,
        0x1043_A770,
        0x1254_C367,
    ];

    /// A number whose first byte says how long it is. Names keep the mark for the length.
    fn number(source: &mut Source, end: u64, name: bool) -> Option<u64> {
        let [first] = source.read(end)?;
        let more = first.leading_zeros();
        if more > if name { 3 } else { 7 } {
            return None;
        }
        let mut value = u64::from(if name {
            first
        } else {
            first & (0x7F_u8 >> more)
        });
        for _ in 0..more {
            value = value << 8 | u64::from(source.read::<1>(end)?[0]);
        }
        Some(value)
    }

    /// Reads the name and the place of the element at `position`.
    fn element(source: &mut Source, position: u64, end: u64) -> Option<(u64, u64, u64)> {
        source.count()?;
        source.go(position)?;
        let name = number(source, end, true)?;
        let start = source.position;
        let length = number(source, end, false)?;
        let inside = source.position;
        if length != (1 << (7 * (inside - start))) - 1 {
            let next = inside.checked_add(length).filter(|next| *next <= end)?;
            return Some((name, inside, next));
        }
        // The length is unknown.
        match name {
            SEGMENT => Some((name, inside, end)),
            CLUSTER => {
                let mut position = inside;
                while position < end {
                    source.count()?;
                    source.go(position)?;
                    if BESIDE_CLUSTER.contains(&number(source, end, true)?) {
                        break;
                    }
                    let length = number(source, end, false)?;
                    source.skip(length, end)?;
                    position = source.position;
                }
                Some((name, inside, position))
            }
            _ => None,
        }
    }

    #[derive(Default)]
    struct Found {
        video_tracks: Vec<u64>,
        frames_of: Vec<u64>,
    }

    fn walk(
        source: &mut Source,
        mut position: u64,
        end: u64,
        depth: usize,
        found: &mut Found,
    ) -> Option<()> {
        if depth > DEEPEST {
            return None;
        }
        while position < end {
            let (name, inside, next) = element(source, position, end)?;
            match name {
                TRACK => {
                    let (mut track, mut kind) = (0, 0);
                    let mut position = inside;
                    while position < next {
                        let (name, inside, after) = element(source, position, next)?;
                        if matches!(name, TRACK_NUMBER | TRACK_TYPE) {
                            source.go(inside)?;
                            let mut value = 0;
                            for _ in inside..after {
                                value = value << 8 | u64::from(source.read::<1>(after)?[0]);
                            }
                            *(if name == TRACK_NUMBER {
                                &mut track
                            } else {
                                &mut kind
                            }) = value;
                        }
                        position = after;
                    }
                    if kind == 1 {
                        found.video_tracks.push(track);
                    }
                }
                BLOCK | SIMPLE_BLOCK => {
                    source.go(inside)?;
                    let track = number(source, next, false)?;
                    if next - source.position <= 3 {
                        return None;
                    }
                    if !found.frames_of.contains(&track) {
                        found.frames_of.push(track);
                    }
                }
                SEGMENT | TRACKS | CLUSTER | BLOCK_GROUP => {
                    walk(source, inside, next, depth + 1, found)?
                }
                _ => {}
            }
            position = next;
        }
        Some(())
    }

    let mut found = Found::default();
    let mut is_expected = false;
    let mut position = 0;
    while position < source.size {
        let size = source.size;
        let (name, inside, next) = element(source, position, size)?;
        if name == HEADER && !is_expected {
            let mut position = inside;
            while position < next {
                let (name, inside, after) = element(source, position, next)?;
                if name == DOCUMENT_TYPE && after - inside == document.len() as u64 {
                    source.go(inside)?;
                    is_expected = true;
                    for expected in document {
                        is_expected &= source.read::<1>(after)?[0] == *expected;
                    }
                }
                position = after;
            }
        } else if name == SEGMENT {
            if !is_expected {
                return None;
            }
            walk(source, inside, next, 0, &mut found)?;
        }
        position = next;
    }
    Some(
        found
            .video_tracks
            .iter()
            .any(|track| *track > 0 && found.frames_of.contains(track)),
    )
}

#[cfg(test)]
pub mod testing {
    use std::io::Cursor;

    use image::{ImageFormat, Rgb, RgbImage};

    /// A small picture in one of the supported formats.
    pub fn picture(format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        let picture = RgbImage::from_fn(8, 8, |x, y| Rgb([x as u8 * 20, y as u8 * 20, 90]));
        picture.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    fn riff(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut chunk = [&kind[..], &(content.len() as u32).to_le_bytes(), content].concat();
        chunk.resize(chunk.len().next_multiple_of(2), 0);
        chunk
    }

    /// A video of JPEG pictures.
    pub fn avi(frames: &[Vec<u8>], [width, height]: [u32; 2]) -> Vec<u8> {
        let numbers = |list: &[u32]| {
            list.iter()
                .flat_map(|number| number.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        let count = frames.len() as u32;
        let header = numbers(&[
            100_000, 10_000, 0, 16, count, 0, 1, 65536, width, height, 0, 0, 0, 0,
        ]);
        let stream = [
            &b"vidsMJPG"[..],
            &numbers(&[
                0,
                0,
                0,
                1,
                10,
                0,
                count,
                65536,
                u32::MAX,
                0,
                0,
                width | height << 16,
            ]),
        ]
        .concat();
        let format = [
            &numbers(&[40, width, height, 1 | 24 << 16])[..],
            b"MJPG",
            &numbers(&[width * height * 3, 0, 0, 0, 0]),
        ]
        .concat();
        let stream = [
            &b"strl"[..],
            &riff(b"strh", &stream),
            &riff(b"strf", &format),
        ]
        .concat();
        let header = [
            &b"hdrl"[..],
            &riff(b"avih", &header),
            &riff(b"LIST", &stream),
        ]
        .concat();
        let mut movie = b"movi".to_vec();
        let mut index = Vec::new();
        for frame in frames {
            index.extend(
                [
                    &b"00dc"[..],
                    &numbers(&[16, movie.len() as u32, frame.len() as u32]),
                ]
                .concat(),
            );
            movie.extend(riff(b"00dc", frame));
        }
        riff(
            b"RIFF",
            &[
                &b"AVI "[..],
                &riff(b"LIST", &header),
                &riff(b"LIST", &movie),
                &riff(b"idx1", &index),
            ]
            .concat(),
        )
    }

    /// The parts of a WebM or MKV file. The frames are not real.
    pub fn matroska(document: &str, clusters: usize) -> Vec<u8> {
        let element = |name: u32, content: &[u8]| {
            let name = name.to_be_bytes();
            let first = name.iter().position(|byte| *byte != 0).unwrap();
            [
                &name[first..],
                &(0x4000 | content.len() as u16).to_be_bytes(),
                content,
            ]
            .concat()
        };
        let endless =
            |name: u32, content: &[u8]| [&name.to_be_bytes()[..], &[0xFF], content].concat();
        let track = [
            element(0xD7, &[1]),
            element(0x83, &[1]),
            element(0x86, b"V_VP8"),
        ]
        .concat();
        let cluster = [element(0xE7, &[0]), element(0xA3, b"\x81\0\0\x80frame")].concat();
        let mut segment = element(0x1654_AE6B, &element(0xAE, &track));
        for _ in 0..clusters {
            segment.extend(endless(0x1F43_B675, &cluster));
        }
        let header = element(0x1A45_DFA3, &element(0x4282, document.as_bytes()));
        [header, endless(0x1853_8067, &segment)].concat()
    }

    /// The parts of an MP4 file. The frames are not real.
    pub fn mp4() -> Vec<u8> {
        let part = |kind: &[u8; 4], content: &[u8]| {
            [&(content.len() as u32 + 8).to_be_bytes()[..], kind, content].concat()
        };
        let handler = part(b"hdlr", &[&[0; 8][..], b"vide", &[0; 12]].concat());
        let movie = part(b"moov", &part(b"trak", &part(b"mdia", &handler)));
        [
            part(b"ftyp", b"iso8\0\0\0\0isom"),
            movie,
            part(b"mdat", b"frames"),
        ]
        .concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_valid(name: &str, content: &[u8]) -> bool {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        fs::write(&path, content).unwrap();
        check(&path).is_ok()
    }

    #[test]
    fn complete_files_of_every_kind_are_accepted() {
        let jpeg = testing::picture(ImageFormat::Jpeg);
        for (name, content) in [
            ("a.png", testing::picture(ImageFormat::Png)),
            ("a.JPG", jpeg.clone()),
            ("a.jpeg", jpeg.clone()),
            ("a.gif", testing::picture(ImageFormat::Gif)),
            ("a.bmp", testing::picture(ImageFormat::Bmp)),
            ("a.webp", testing::picture(ImageFormat::WebP)),
            ("a.avi", testing::avi(&[jpeg.clone(), jpeg], [8, 8])),
            ("a.webm", testing::matroska("webm", 24)),
            ("a.mkv", testing::matroska("matroska", 1)),
            ("a.mp4", testing::mp4()),
            ("a.mov", testing::mp4()),
        ] {
            assert!(is_valid(name, &content), "{name}");
        }
    }

    #[test]
    fn damaged_files_are_refused() {
        for (name, format) in [
            ("a.png", ImageFormat::Png),
            ("a.gif", ImageFormat::Gif),
            ("a.bmp", ImageFormat::Bmp),
            ("a.webp", ImageFormat::WebP),
        ] {
            let content = testing::picture(format);
            assert!(!is_valid(name, &content[..content.len() / 2]), "{name}");
        }
        let mut changed = testing::picture(ImageFormat::Png);
        let middle = changed.len() / 2;
        changed[middle] ^= 1;
        assert!(!is_valid("a.png", &changed));
        assert!(!is_valid("a.jpg", b"\xFF\xD8\xFFno picture\xFF\xD9"));
        assert!(!is_valid("a.gif", b"GIF89a\x01\0\x01\0\0\0\0;"));

        let movie = testing::avi(&[testing::picture(ImageFormat::Jpeg)], [8, 8]);
        assert!(!is_valid("a.avi", &movie[..movie.len() / 2]));
        let movie = testing::mp4();
        assert!(!is_valid("a.mp4", &movie[..movie.len() - 3]));
        assert!(!is_valid("a.mp4", &movie[20..]));
        assert!(!is_valid(
            "a.webm",
            b"\x1A\x45\xDF\xA3\x9F\x42\x82\x84webm\0\0\0\0"
        ));
    }

    #[test]
    fn the_name_has_to_fit_the_content() {
        let png = testing::picture(ImageFormat::Png);
        assert!(!is_valid("a.jpg", &png));
        assert!(!is_valid("a.mp4", b"MZ a program"));
        assert!(!is_valid("a.mkv", &testing::matroska("webm", 1)));
        assert!(!is_valid("a.exe", &png));
    }
}
