//! Reads the pictures of a video with the decoders of Windows (Media Foundation).
//!
//! Its libraries are missing in some editions of Windows. They are loaded when a video is opened,
//! so the program itself starts everywhere.

use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;

use image::RgbaImage;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSourceReader, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_VERSION, MFMediaType_Video, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HRESULT, HSTRING, Interface, PCSTR, PCWSTR, s, w};

type Create = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type Open = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;
type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type End = unsafe extern "system" fn() -> HRESULT;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Lives on one thread, which it prepares for the decoders.
pub struct Videos {
    end: End,
    create_type: Create,
    create_attributes: CreateAttributes,
    open: Open,
}

pub struct Video<'a> {
    reader: IMFSourceReader,
    _videos: &'a Videos,
}

fn library(name: PCWSTR) -> Result<HMODULE, String> {
    // SAFETY: only the folder of Windows is searched. The library stays loaded.
    unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|_| "This edition of Windows has no Media Feature Pack.".to_owned())
}

fn function(library: HMODULE, name: PCSTR) -> Result<unsafe extern "system" fn() -> isize, String> {
    // SAFETY: both are valid. The caller knows the real type of the function.
    unsafe { GetProcAddress(library, name) }.ok_or_else(|| "The media libraries of Windows are too old.".to_owned())
}

fn text(error: windows::core::Error) -> String {
    error.to_string()
}

impl Videos {
    pub fn new() -> Result<Self, String> {
        let (platform, reader) = (library(w!("mfplat.dll"))?, library(w!("mfreadwrite.dll"))?);
        // SAFETY: the types are those of the documented functions.
        unsafe {
            let start: Start = std::mem::transmute(function(platform, s!("MFStartup"))?);
            let videos = Self {
                end: std::mem::transmute::<_, End>(function(platform, s!("MFShutdown"))?),
                create_type: std::mem::transmute::<_, Create>(function(platform, s!("MFCreateMediaType"))?),
                create_attributes: std::mem::transmute::<_, CreateAttributes>(function(
                    platform,
                    s!("MFCreateAttributes"),
                )?),
                open: std::mem::transmute::<_, Open>(function(reader, s!("MFCreateSourceReaderFromURL"))?),
            };
            // Dropping it would undo what has not been done yet.
            let videos = std::mem::ManuallyDrop::new(videos);
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(text)?;
            // Without sockets, which are only for streams.
            if let Err(error) = start(MF_VERSION, 1).ok() {
                CoUninitialize();
                return Err(text(error));
            }
            Ok(std::mem::ManuallyDrop::into_inner(videos))
        }
    }

    /// Opens the first video of a file. The sound is not used.
    pub fn open(&self, path: &Path) -> Result<Video<'_>, String> {
        // SAFETY: every object is created here and counted by its type.
        let reader = unsafe {
            let mut attributes = std::ptr::null_mut();
            (self.create_attributes)(&mut attributes, 1).ok().map_err(text)?;
            let attributes = IMFAttributes::from_raw(attributes);
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).map_err(text)?;
            let name = HSTRING::from(path.as_os_str());
            let mut reader = std::ptr::null_mut();
            (self.open)(PCWSTR(name.as_ptr()), attributes.as_raw(), &mut reader).ok().map_err(text)?;
            let reader = IMFSourceReader::from_raw(reader);

            let mut wanted = std::ptr::null_mut();
            (self.create_type)(&mut wanted).ok().map_err(text)?;
            let wanted = IMFMediaType::from_raw(wanted);
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(text)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(text)?;
            let all = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
            reader.SetStreamSelection(all, false).map_err(text)?;
            reader.SetStreamSelection(VIDEO, true).map_err(text)?;
            reader.SetCurrentMediaType(VIDEO, None, &wanted).map_err(text)?;
            reader
        };
        Ok(Video { reader, _videos: self })
    }
}

impl Drop for Videos {
    fn drop(&mut self) {
        // SAFETY: undoes `new`. Videos can not live longer than this.
        unsafe {
            let _ = (self.end)();
            CoUninitialize();
        }
    }
}

/// Where the picture is in the memory of a decoder, which can be larger.
struct Layout {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    full_height: usize,
    /// Bytes from one row to the next. Negative when the last row comes first.
    stride: isize,
}

impl Video<'_> {
    fn layout(&self) -> Result<Layout, String> {
        // SAFETY: `area` has the size that is given.
        unsafe {
            let kind = self.reader.GetCurrentMediaType(VIDEO).map_err(text)?;
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE).map_err(text)?;
            let (full_width, full_height) = ((size >> 32) as usize, size as u32 as usize);
            let stride =
                kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(full_width as isize * 4, |stride| stride as i32 as isize);
            let mut layout = Layout { left: 0, top: 0, width: full_width, height: full_height, full_height, stride };
            let mut area = [0; 16];
            if kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).is_ok() {
                let short = |at: usize| usize::from(u16::from_le_bytes([area[at], area[at + 1]]));
                let long =
                    |at: usize| u32::from_le_bytes([area[at], area[at + 1], area[at + 2], area[at + 3]]) as usize;
                let (left, top, width, height) = (short(2), short(6), long(8), long(12));
                if width > 0 && height > 0 && left + width <= full_width && top + height <= full_height {
                    layout = Layout { left, top, width, height, ..layout };
                }
            }
            Ok(layout)
        }
    }

    /// The next picture and how long it is shown. `None` at the end.
    pub fn next(&mut self) -> Result<Option<(RgbaImage, Duration)>, String> {
        loop {
            let (mut flags, mut sample) = (0, None);
            // SAFETY: all places live long enough.
            unsafe { self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample)) }
                .map_err(text)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            // There are no more pictures after it, asking for them would never end.
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("The file is damaged.".into());
            }
            // There can be gaps.
            let Some(sample) = sample else { continue };
            let layout = self.layout()?;
            // SAFETY: the memory is only used while it is locked, and only as much as there is.
            let picture = unsafe {
                let buffer = sample.ConvertToContiguousBuffer().map_err(text)?;
                let (mut start, mut length) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut start, None, Some(&mut length)).map_err(text)?;
                let picture = copy(std::slice::from_raw_parts(start, length as usize), &layout);
                let _ = buffer.Unlock();
                picture.ok_or("The video has damaged pictures.")?
            };
            // SAFETY: the sample is valid.
            let length = unsafe { sample.GetSampleDuration() }.ok().filter(|length| *length > 0);
            let length = Duration::from_nanos(length.map_or(33_000_000, |length| length as u64 * 100));
            return Ok(Some((picture, length.min(Duration::from_secs(10)))));
        }
    }
}

fn copy(bytes: &[u8], layout: &Layout) -> Option<RgbaImage> {
    let row = layout.stride.unsigned_abs();
    let mut pixels = Vec::with_capacity(layout.width * layout.height * 4);
    for y in layout.top..layout.top + layout.height {
        let y = if layout.stride < 0 { layout.full_height - 1 - y } else { y };
        let start = y * row + layout.left * 4;
        for pixel in bytes.get(start..start + layout.width * 4)?.chunks_exact(4) {
            pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }
    RgbaImage::from_raw(layout.width as u32, layout.height as u32, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_read() {
        // Needs decoders, which are not on every Windows and not in Wine.
        let videos = match Videos::new() {
            Ok(videos) if std::env::var_os("WINEPREFIX").is_none() => videos,
            _ => return eprintln!("skipped"),
        };
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/test/red.mp4");
        let mut video = videos.open(&file).unwrap();
        let mut pictures = 0;
        while let Some((picture, length)) = video.next().unwrap() {
            assert_eq!(picture.dimensions(), (64, 36));
            let [red, green, blue, _] = picture.get_pixel(32, 18).0;
            assert!(red > 200 && green < 50 && blue < 50, "{red} {green} {blue}");
            assert_eq!(length.as_millis(), 100);
            pictures += 1;
        }
        assert_eq!(pictures, 5);
    }
}
