#![windows_subsystem = "windows"]
mod drawing;
mod report;
mod specs;

use drawing::{brush, FOOTER, HEADER, MARGIN};
use specs::{wide, Snapshot};
use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT},
        HiDpi::*,
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

const REFRESH: i32 = 101;
const COPY: i32 = 102;
const START: i32 = 103;
const SAVE: i32 = 104;
const LIST: i32 = 105;
const POLL: usize = 1;

#[derive(Default)]
struct Model {
    snapshot: Option<Rc<Snapshot>>,
    scan: Option<Receiver<Snapshot>>,
    notice: String,
}
thread_local! { static MODEL:RefCell<Model>=RefCell::default(); }
fn snapshot() -> Option<Rc<Snapshot>> {
    MODEL.with_borrow(|m| m.snapshot.clone())
}
fn busy() -> bool {
    MODEL.with_borrow(|m| m.scan.is_some())
}
fn message(w: HWND, text: &str) {
    MODEL.with_borrow_mut(|m| m.notice = text.into());
    unsafe {
        InvalidateRect(w, null(), 0);
    }
}

unsafe fn px(w: HWND, n: i32) -> i32 {
    ((n as i64 * GetDpiForWindow(w).max(96) as i64 + 48) / 96) as i32
}
fn area(x: i32, y: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right,
        bottom,
    }
}
unsafe fn controls(w: HWND) -> bool {
    for (id, name) in [
        (START, "Начать проверку"),
        (REFRESH, "Обновить"),
        (COPY, "Копировать"),
        (SAVE, "Сохранить .txt"),
    ] {
        if CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide(name).as_ptr(),
            WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
            0,
            0,
            0,
            0,
            w,
            id as usize as HMENU,
            GetModuleHandleW(null()),
            null(),
        )
        .is_null()
        {
            return false;
        }
    }
    let style = WS_CHILD
        | WS_TABSTOP
        | WS_VSCROLL
        | (LBS_OWNERDRAWVARIABLE | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32;
    !CreateWindowExW(
        0,
        wide("LISTBOX").as_ptr(),
        wide("Характеристики компьютера").as_ptr(),
        style,
        0,
        0,
        0,
        0,
        w,
        LIST as HMENU,
        GetModuleHandleW(null()),
        null(),
    )
    .is_null()
}
unsafe fn place(w: HWND, id: i32, r: RECT, visible: bool, enabled: bool) {
    let child = GetDlgItem(w, id);
    if child.is_null() {
        return;
    }
    MoveWindow(
        child,
        r.left,
        r.top,
        (r.right - r.left).max(1),
        (r.bottom - r.top).max(1),
        1,
    );
    EnableWindow(child, enabled as i32);
    ShowWindow(child, if visible { SW_SHOWNA } else { SW_HIDE });
}
unsafe fn layout(w: HWND) {
    let mut r: RECT = zeroed();
    GetClientRect(w, &mut r);
    if r.bottom <= 0 || r.right <= 0 {
        return;
    }
    let p = |n| px(w, n);
    let pad = p(MARGIN);
    let right = r.right - pad;
    let foot = r.bottom - p(FOOTER);
    let ready = snapshot().is_some();
    let start = drawing::start_rect(w, r);
    place(w, START, start, !ready, !busy());
    if !ready {
        let size = start.right - start.left;
        let region = CreateEllipticRgn(0, 0, size + 1, size + 1);
        if !region.is_null() && SetWindowRgn(GetDlgItem(w, START), region, 1) == 0 {
            DeleteObject(region);
        }
    }
    place(
        w,
        REFRESH,
        area(right - p(94), p(16), right, p(51)),
        ready,
        !busy(),
    );
    place(
        w,
        COPY,
        area(right - p(232), foot + p(13), right - p(130), foot + p(49)),
        ready,
        true,
    );
    place(
        w,
        SAVE,
        area(right - p(120), foot + p(13), right, foot + p(49)),
        ready,
        true,
    );
    place(w, LIST, area(pad, p(HEADER), right, foot), ready, true);
    if ready {
        drawing::size_rows(w, GetDlgItem(w, LIST), right - pad);
    }
    InvalidateRect(w, null(), 0);
}
unsafe fn fit_results(w: HWND, rows: usize) {
    if IsZoomed(w) != 0 {
        return;
    }
    let mut monitor: MONITORINFO = zeroed();
    monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut monitor) == 0 {
        return;
    }
    let bounds = monitor.rcWork;
    let mut r: RECT = zeroed();
    GetWindowRect(w, &mut r);
    let width = (r.right - r.left)
        .max(px(w, 740))
        .min(bounds.right - bounds.left);
    let height = (r.bottom - r.top)
        .max(px(w, HEADER + FOOTER + 45 + rows.min(10) as i32 * 62))
        .min(bounds.bottom - bounds.top);
    let x = ((r.left + r.right - width) / 2).clamp(bounds.left, bounds.right - width);
    let y = ((r.top + r.bottom - height) / 2).clamp(bounds.top, bounds.bottom - height);
    SetWindowPos(
        w,
        null_mut(),
        x,
        y,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}
unsafe fn start(w: HWND) {
    if busy() {
        return;
    }
    let (send, recv) = mpsc::channel();
    if thread::Builder::new()
        .name("hardware-scan".into())
        .spawn(move || {
            let _ = send.send(specs::inspect());
        })
        .is_err()
    {
        message(w, "Не удалось начать проверку");
        return;
    }
    MODEL.with_borrow_mut(|m| {
        m.scan = Some(recv);
        m.notice.clear();
    });
    SetTimer(w, POLL, 80, None);
    layout(w);
}
unsafe fn poll(w: HWND) {
    let result = MODEL.with_borrow(|m| m.scan.as_ref().map(Receiver::try_recv));
    if matches!(result, Some(Err(TryRecvError::Empty))) {
        return;
    }
    KillTimer(w, POLL);
    MODEL.with_borrow_mut(|m| m.scan = None);
    if let Some(Ok(data)) = result {
        let first = snapshot().is_none();
        let data = Rc::new(data);
        let list = GetDlgItem(w, LIST);
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        MODEL.with_borrow_mut(|m| m.snapshot = Some(data.clone()));
        for r in &data.rows {
            let text = wide(&format!("{}  {}", r.line(), r.detail));
            SendMessageW(list, LB_ADDSTRING, 0, text.as_ptr() as isize);
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        if first {
            fit_results(w, data.rows.len());
        }
        layout(w);
        InvalidateRect(list, null(), 1);
        SetFocus(GetDlgItem(w, REFRESH));
    } else {
        layout(w);
        message(w, "Не удалось завершить проверку");
    }
}
unsafe fn command(w: HWND, id: i32) {
    match id {
        START if snapshot().is_none() => start(w),
        REFRESH if snapshot().is_some() => start(w),
        COPY => {
            if let Some(s) = snapshot() {
                message(
                    w,
                    if report::clipboard(w, &s) {
                        "Отчёт скопирован"
                    } else {
                        "Буфер обмена занят"
                    },
                );
            }
        }
        SAVE => {
            if let Some(s) = snapshot() {
                match report::export(w, &s) {
                    Ok(true) => message(w, "Отчёт сохранён"),
                    Ok(false) => (),
                    Err(e) => {
                        MessageBoxW(
                            w,
                            wide(&e).as_ptr(),
                            wide("PC Specs Checker").as_ptr(),
                            MB_OK,
                        );
                    }
                }
            }
        }
        _ => (),
    }
}
unsafe extern "system" fn proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            if !controls(w) {
                return -1;
            }
            for (which, c) in [
                (DWMWA_CAPTION_COLOR, 0xffffff),
                (DWMWA_TEXT_COLOR, 0),
                (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32),
            ] {
                DwmSetWindowAttribute(w, which as u32, (&c as *const u32).cast(), 4);
            }
            layout(w);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(w, &mut ps);
            drawing::background(w, dc);
            EndPaint(w, &ps);
            0
        }
        WM_PRINTCLIENT => {
            drawing::background(w, wp as HDC);
            0
        }
        WM_CTLCOLORLISTBOX => brush(true) as isize,
        WM_ERASEBKGND => 1,
        WM_MEASUREITEM => {
            (*(lp as *mut MEASUREITEMSTRUCT)).itemHeight = px(w, 52) as u32;
            1
        }
        WM_DRAWITEM => {
            drawing::item(w, &*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_COMMAND => {
            command(w, (wp & 0xffff) as i32);
            0
        }
        WM_TIMER if wp == POLL => {
            poll(w);
            0
        }
        WM_SIZE => {
            if wp != SIZE_MINIMIZED as usize {
                layout(w);
            }
            0
        }
        WM_GETMINMAXINFO => {
            (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                x: px(w, 490),
                y: px(w, if snapshot().is_some() { 350 } else { 188 }),
            };
            0
        }
        WM_DPICHANGED => {
            let r = *(lp as *const RECT);
            SetWindowPos(
                w,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            layout(w);
            0
        }
        WM_DESTROY => {
            KillTimer(w, POLL);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(w, msg, wp, lp),
    }
}
fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide("PCSpecsCheckerRust");
        let instance = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = zeroed();
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        wc.lpfnWndProc = Some(proc);
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hbrBackground = brush(true);
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let scale = GetDpiForSystem() as i32;
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
        let width = (550 * scale / 96).min(work.right - work.left);
        let height = (206 * scale / 96).min(work.bottom - work.top);
        let w = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("PC Specs Checker").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            work.left + (work.right - work.left - width) / 2,
            work.top + (work.bottom - work.top - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if w.is_null() {
            return;
        }
        ShowWindow(w, SW_SHOW);
        SetFocus(GetDlgItem(w, START));
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN {
                let key = msg.wParam as u16;
                let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                let id = match (key, ctrl) {
                    (VK_F5, _) => Some(REFRESH),
                    (0x43, true) => Some(COPY),
                    (0x53, true) => Some(SAVE),
                    _ => None,
                };
                if let Some(id) = id {
                    command(w, id);
                    continue;
                }
                if key == VK_RETURN {
                    let id = GetDlgCtrlID(GetFocus());
                    if [START, REFRESH, COPY, SAVE].contains(&id) {
                        command(w, id);
                        continue;
                    }
                }
            }
            if IsDialogMessageW(w, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
