//! Interface fonts.
//!
//! On Windows the interface uses Segoe UI from the system. Selawik, Microsoft's open
//! font with the same letter widths, is built in for systems without it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::epaint::text::{
    FallbackRequest, FontInsert, FontPriority, FontProvider, InsertFontFamily,
};
use egui::{FontData, FontDefinitions, FontFamily, FontId};

/// The styles used by the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    SemiBold,
    Bold,
    Italic,
    Mono,
}

impl Weight {
    const ALL: [Self; 5] = [
        Self::Regular,
        Self::SemiBold,
        Self::Bold,
        Self::Italic,
        Self::Mono,
    ];

    pub fn family(self) -> FontFamily {
        match self {
            Self::Regular => FontFamily::Proportional,
            Self::Mono => FontFamily::Monospace,
            Self::SemiBold => FontFamily::Name("semibold".into()),
            Self::Bold => FontFamily::Name("bold".into()),
            Self::Italic => FontFamily::Name("italic".into()),
        }
    }

    fn system_file(self) -> &'static str {
        match self {
            Self::Regular => "segoeui.ttf",
            Self::SemiBold => "seguisb.ttf",
            Self::Bold => "segoeuib.ttf",
            Self::Italic => "segoeuii.ttf",
            Self::Mono => "consola.ttf",
        }
    }

    fn built_in(self) -> &'static [u8] {
        match self {
            Self::Regular | Self::Italic | Self::Mono => {
                include_bytes!("../../assets/fonts/selawk.ttf")
            }
            Self::SemiBold => include_bytes!("../../assets/fonts/selawksb.ttf"),
            Self::Bold => include_bytes!("../../assets/fonts/selawkb.ttf"),
        }
    }
}

/// A font size and style. Sizes are in points of the 96 DPI interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub weight: Weight,
    pub size: f32,
}

impl Font {
    pub const fn regular(size: f32) -> Self {
        Self {
            weight: Weight::Regular,
            size,
        }
    }

    pub const fn semibold(size: f32) -> Self {
        Self {
            weight: Weight::SemiBold,
            size,
        }
    }

    pub const fn bold(size: f32) -> Self {
        Self {
            weight: Weight::Bold,
            size,
        }
    }

    pub const fn mono(size: f32) -> Self {
        Self {
            weight: Weight::Mono,
            size,
        }
    }

    pub fn id(self) -> FontId {
        FontId::new(self.size, self.weight.family())
    }

    /// Whole pixels above the baseline, from the metrics of Segoe UI and Consolas.
    pub fn ascent(self) -> f32 {
        let units = if self.weight == Weight::Mono {
            1884.0
        } else {
            2210.0
        };
        (self.size * units / 2048.0).round()
    }

    pub fn descent(self) -> f32 {
        (self.size * 514.0 / 2048.0).round()
    }

    pub fn line_height(self) -> f32 {
        self.ascent() + self.descent()
    }

    /// Where a line starts that is in the middle of `room`. An odd pixel stays above it,
    /// like in the original.
    pub fn center_in(self, room: f32) -> f32 {
        ((room - self.line_height()) / 2.0).round()
    }
}

fn system_fonts_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Some(PathBuf::from(root).join("Fonts"))
}

/// The font file, and whether it is the one of the system.
fn load(dir: Option<&Path>, weight: Weight) -> (FontData, bool) {
    if let Some(dir) = dir
        && let Ok(bytes) = std::fs::read(dir.join(weight.system_file()))
        && skrifa::FontRef::new(&bytes).is_ok()
    {
        return (FontData::from_owned(bytes), true);
    }
    if weight == Weight::Mono && !cfg!(windows) {
        for path in ["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"] {
            if let Ok(bytes) = std::fs::read(path) {
                return (FontData::from_owned(bytes), true);
            }
        }
    }
    let mut bytes = weight.built_in().to_vec();
    use_segoe_line_height(&mut bytes);
    (FontData::from_owned(bytes), false)
}

/// Selawik has the letter widths of Segoe UI but tighter lines. Give it the same line
/// height, so the interface looks the same with both.
fn use_segoe_line_height(font: &mut [u8]) {
    let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    for n in 0..tables {
        let record = 12 + n * 16;
        if &font[record..record + 4] == b"hhea" {
            let at = |n: usize| usize::from(font[record + n]);
            let table = at(8) << 24 | at(9) << 16 | at(10) << 8 | at(11);
            font[table + 4..table + 6].copy_from_slice(&2210i16.to_be_bytes());
            font[table + 6..table + 8].copy_from_slice(&(-514i16).to_be_bytes());
            return;
        }
    }
}

/// A font of the interface for [`super::glyphs::GlyphPainter`].
pub struct PaintedFont {
    pub family: FontFamily,
    pub data: FontData,
    /// The letters are upright in the file and have to be slanted.
    pub slanted: bool,
}

/// Fonts for egui, and the same fonts for the painter.
pub fn load_all() -> (FontDefinitions, Vec<PaintedFont>) {
    let dir = system_fonts_dir();
    let mut definitions = FontDefinitions::empty();
    let mut painted = Vec::new();
    for weight in Weight::ALL {
        let (data, from_system) = load(dir.as_deref(), weight);
        let name = weight.system_file().to_owned();
        definitions
            .font_data
            .insert(name.clone(), Arc::new(data.clone()));
        definitions.families.insert(weight.family(), vec![name]);
        painted.push(PaintedFont {
            family: weight.family(),
            data,
            slanted: weight == Weight::Italic && !from_system,
        });
    }
    (definitions, painted)
}

/// Finds system fonts for characters Segoe UI does not have.
pub struct SystemFallback {
    dir: Option<PathBuf>,
}

impl SystemFallback {
    pub fn new() -> Self {
        Self {
            dir: system_fonts_dir(),
        }
    }

    fn candidates(chr: char) -> &'static [&'static str] {
        match chr as u32 {
            // Emoji first, symbols that are usually drawn in color.
            0x1F000..=0x1FBFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F => {
                &["seguiemj.ttf", "seguisym.ttf"]
            }
            0x0E00..=0x0EFF | 0x1780..=0x17FF => &["leelawui.ttf", "tahoma.ttf"],
            0x0900..=0x0DFF => &["nirmala.ttc", "nirmala.ttf"],
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF => &["malgun.ttf"],
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF61..=0xFF9F => {
                &["YuGothM.ttc", "YuGothR.ttc", "msgothic.ttc", "msyh.ttc"]
            }
            0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF => &[
                "msyh.ttc",
                "simsun.ttc",
                "msjh.ttc",
                "YuGothM.ttc",
                "simsunb.ttf",
            ],
            _ => &[
                "seguisym.ttf",
                "seguiemj.ttf",
                "seguihis.ttf",
                "ebrima.ttf",
                "tahoma.ttf",
            ],
        }
    }
}

impl FontProvider for SystemFallback {
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let chr = request.cluster.chars().next()?;
        let mut files: Vec<PathBuf> = Vec::new();
        if let Some(dir) = &self.dir {
            files.extend(Self::candidates(chr).iter().map(|name| dir.join(name)));
        } else {
            files.extend(
                [
                    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                ]
                .map(PathBuf::from),
            );
        }
        for path in files {
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let has_letter = skrifa::FontRef::from_index(&bytes, 0).is_ok_and(|font| {
                use skrifa::MetadataProvider as _;
                font.charmap().map(chr).is_some()
            });
            if !has_letter {
                continue;
            }
            let name = path.file_name()?.to_string_lossy().into_owned();
            return Some(FontInsert {
                name,
                data: FontData::from_owned(bytes),
                families: vec![InsertFontFamily {
                    family: request.family.clone(),
                    priority: FontPriority::Lowest,
                }],
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_font_gets_the_line_height_of_segoe() {
        for weight in Weight::ALL {
            let mut bytes = weight.built_in().to_vec();
            use_segoe_line_height(&mut bytes);
            let font = skrifa::FontRef::new(&bytes).unwrap();
            use skrifa::MetadataProvider as _;
            let metrics = font.metrics(
                skrifa::instance::Size::unscaled(),
                skrifa::instance::LocationRef::default(),
            );
            assert_eq!((metrics.ascent, metrics.descent), (2210.0, -514.0));
        }
    }

    #[test]
    fn label_heights_match_the_original() {
        let heights = [9.0, 11.0, 12.0, 13.0].map(|size| Font::regular(size).line_height());
        assert_eq!(heights, [12.0, 15.0, 16.0, 17.0]);
    }
}
