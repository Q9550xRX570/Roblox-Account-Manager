//! The file windows of Windows.

use std::io;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    IPersistFile,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FILEOPENDIALOGOPTIONS, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
    FOLDERID_Desktop, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem, IShellLinkW,
    KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath, SIGDN_FILESYSPATH, ShellLink,
};
use windows::core::{HSTRING, Interface, PCWSTR, Result};

use crate::platform::files::{FileRequest, Kind, Shortcut};

/// Runs work that needs COM.
fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: COM is used by this thread only between these calls.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = work();
        if started {
            CoUninitialize();
        }
        result
    }
}

/// Shows the window and waits. Runs on a thread of its own, so the interface goes on.
pub fn choose_file(request: &FileRequest, owner: isize) -> Option<PathBuf> {
    // SAFETY: COM is started.
    with_com(|| unsafe { show(request, owner) }).ok()
}

/// The folder of the desktop, it can be moved to OneDrive.
pub fn desktop() -> Option<PathBuf> {
    // SAFETY: the text is copied before it is freed.
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(text.0 as *const _));
        path
    }
}

pub fn create_shortcut(path: &Path, shortcut: &Shortcut) -> io::Result<()> {
    let folder = shortcut.target.parent().unwrap_or(Path::new(""));
    let work = || -> Result<()> {
        // SAFETY: COM is started, the texts live until the calls return.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(shortcut.target))?;
            link.SetArguments(&HSTRING::from(shortcut.arguments))?;
            link.SetWorkingDirectory(&HSTRING::from(folder))?;
            link.SetDescription(&HSTRING::from(shortcut.description))?;
            if let Some(icon) = shortcut.icon {
                link.SetIconLocation(&HSTRING::from(icon), 0)?;
            }
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(path), true)
        }
    };
    Ok(with_com(work)?)
}

unsafe fn show(request: &FileRequest, owner: isize) -> Result<PathBuf> {
    // SAFETY: the caller has started COM, all texts live longer than the dialog.
    unsafe {
        let class = if request.kind == Kind::Save { &FileSaveDialog } else { &FileOpenDialog };
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        let mut options: FILEOPENDIALOGOPTIONS = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        options |= match request.kind {
            Kind::Open => FOS_FILEMUSTEXIST,
            Kind::Save => FOS_OVERWRITEPROMPT,
            Kind::Folder => FOS_PICKFOLDERS,
        };
        dialog.SetOptions(options)?;
        dialog.SetTitle(&HSTRING::from(&request.title))?;

        let names: Vec<(HSTRING, HSTRING)> = request
            .filters
            .iter()
            .map(|(name, endings)| {
                let patterns: Vec<String> = endings.iter().map(|ending| format!("*.{ending}")).collect();
                (HSTRING::from(*name), HSTRING::from(patterns.join(";")))
            })
            .collect();
        let filters: Vec<COMDLG_FILTERSPEC> = names
            .iter()
            .map(|(name, patterns)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(patterns.as_ptr()),
            })
            .collect();
        if !filters.is_empty() && request.kind != Kind::Folder {
            dialog.SetFileTypes(&filters)?;
            // Adds the ending when the user leaves it out.
            let ending = request.filters[0].1.first().filter(|ending| **ending != "*");
            if let Some(ending) = ending {
                dialog.SetDefaultExtension(&HSTRING::from(*ending))?;
            }
        }
        if !request.name.is_empty() {
            dialog.SetFileName(&HSTRING::from(&request.name))?;
        }
        if let Some(folder) = &request.folder {
            let item: Result<IShellItem> = SHCreateItemFromParsingName(&HSTRING::from(folder.as_path()), None);
            if let Ok(item) = item {
                dialog.SetFolder(&item)?;
            }
        }

        let owner = (owner != 0).then_some(HWND(owner as *mut _));
        dialog.Show(owner)?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let result = PathBuf::from(String::from_utf16_lossy(path.as_wide()));
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(result)
    }
}
