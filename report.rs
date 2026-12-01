use crate::specs::{wide, Snapshot};
use std::{
    ffi::OsString,
    io::{self, Write},
    mem::{size_of, zeroed},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*},
    UI::Controls::Dialogs::*,
};

pub fn clipboard(owner: HWND, s: &Snapshot) -> bool {
    let text = wide(&s.report());
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if memory.is_null() {
            return false;
        }
        let dst = GlobalLock(memory) as *mut u16;
        if dst.is_null() {
            GlobalFree(memory);
            return false;
        }
        ptr::copy_nonoverlapping(text.as_ptr(), dst, text.len());
        GlobalUnlock(memory);
        let mut ok = false;
        if OpenClipboard(owner) != 0 {
            ok = EmptyClipboard() != 0 && !SetClipboardData(13, memory).is_null();
            CloseClipboard();
        }
        if !ok {
            GlobalFree(memory);
        }
        ok
    }
}
fn save(path: &Path, text: &str) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
pub fn export(owner: HWND, s: &Snapshot) -> Result<bool, String> {
    let mut path = vec![0u16; 32768];
    let name = wide(&format!("PC-Specs-{}.txt", s.host));
    path[..name.len()].copy_from_slice(&name);
    let filter = wide("Текстовый отчёт (*.txt)\0*.txt\0");
    let ext = wide("txt");
    let title = wide("Сохранить отчёт");
    let mut dialog: OPENFILENAMEW = unsafe { zeroed() };
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = owner;
    dialog.lpstrFile = path.as_mut_ptr();
    dialog.nMaxFile = path.len() as u32;
    dialog.lpstrTitle = title.as_ptr();
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrDefExt = ext.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(false)
        } else {
            Err(format!("Ошибка диалога: {error}"))
        };
    }
    let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    let path = PathBuf::from(OsString::from_wide(&path[..len]));
    save(&path, &s.report()).map_err(|e| format!("Не удалось записать файл: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::save;
    use crate::specs::inspect;

    #[test]
    fn export_writes_and_replaces_a_utf8_report() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Отчёт ПК.txt");
        let mut snapshot = inspect();
        let first = snapshot.report();
        save(&path, &first).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), first.as_bytes());

        snapshot.host = "Тестовый компьютер".into();
        let second = snapshot.report();
        save(&path, &second).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), second);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
