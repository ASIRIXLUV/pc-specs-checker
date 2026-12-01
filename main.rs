#![windows_subsystem = "windows"]
mod report;
mod specs;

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
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED},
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
const INK: u32 = 0;
const PAPER: u32 = 0xffffff;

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
unsafe fn brush(light: bool) -> HBRUSH {
    GetStockObject(if light { WHITE_BRUSH } else { BLACK_BRUSH })
}
unsafe fn draw(
    w: HWND,
    dc: HDC,
    s: &str,
    mut r: RECT,
    height: i32,
    weight: u32,
    color: u32,
    flags: u32,
) {
    let font = CreateFontW(
        -px(w, height),
        0,
        0,
        0,
        weight as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        ANTIALIASED_QUALITY as u32,
        0,
        wide("Segoe UI").as_ptr(),
    );
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    let text = wide(s);
    DrawTextW(
        dc,
        text.as_ptr(),
        (text.len() - 1) as i32,
        &mut r,
        flags | DT_NOPREFIX,
    );
    SelectObject(dc, old);
    DeleteObject(font);
}
const LINE: u32 = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;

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
        | (LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32;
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
    let p = |n| px(w, n);
    let pad = p(32);
    let foot = r.bottom - p(76);
    let ready = snapshot().is_some();
    let scanning = busy();
    let middle = (r.bottom + p(50)) / 2;
    place(
        w,
        START,
        area(pad, middle + p(28), pad + p(210), middle + p(76)),
        !ready,
        !scanning,
    );
    SetWindowTextW(
        GetDlgItem(w, START),
        wide(if scanning {
            "Проверяем…"
        } else {
            "Начать проверку"
        })
        .as_ptr(),
    );
    place(
        w,
        REFRESH,
        area(r.right - pad - p(114), p(75), r.right - pad, p(113)),
        ready,
        !scanning,
    );
    place(w, LIST, area(pad, p(142), r.right - pad, foot), ready, true);
    SendDlgItemMessageW(w, LIST, LB_SETITEMHEIGHT, 0, p(70) as isize);
    place(
        w,
        COPY,
        area(
            r.right - pad - p(292),
            foot + p(19),
            r.right - pad - p(156),
            foot + p(57),
        ),
        ready,
        true,
    );
    place(
        w,
        SAVE,
        area(
            r.right - pad - p(146),
            foot + p(19),
            r.right - pad,
            foot + p(57),
        ),
        ready,
        true,
    );
    InvalidateRect(w, null(), 0);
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
unsafe fn paint(w: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(w, &mut ps);
    let mut r: RECT = zeroed();
    GetClientRect(w, &mut r);
    let p = |n| px(w, n);
    let pad = p(32);
    FillRect(dc, &ps.rcPaint, brush(true));
    FillRect(dc, &area(0, 0, r.right, p(50)), brush(false));
    draw(
        w,
        dc,
        "PC Specs Checker",
        area(pad, 0, r.right - pad, p(50)),
        17,
        FW_SEMIBOLD,
        PAPER,
        LINE,
    );
    let notice = MODEL.with_borrow(|m| m.notice.clone());
    if let Some(s) = snapshot() {
        draw(
            w,
            dc,
            &s.host,
            area(r.right / 2, 0, r.right - pad, p(50)),
            14,
            FW_NORMAL,
            PAPER,
            LINE | DT_RIGHT,
        );
        draw(
            w,
            dc,
            "Конфигурация",
            area(pad, p(63), r.right - pad - p(125), p(124)),
            37,
            FW_BOLD,
            INK,
            LINE,
        );
        let foot = r.bottom - p(76);
        for y in [p(141), foot] {
            FillRect(dc, &area(pad, y, r.right - pad, y + 1), brush(false));
        }
        let right = r.right - pad - p(302);
        draw(
            w,
            dc,
            if busy() {
                "Обновление…"
            } else if notice.is_empty() {
                "Проверено"
            } else {
                &notice
            },
            area(pad, foot + p(12), right, foot + p(39)),
            15,
            FW_SEMIBOLD,
            INK,
            LINE,
        );
        draw(
            w,
            dc,
            &s.time,
            area(pad, foot + p(39), right, foot + p(61)),
            13,
            FW_NORMAL,
            INK,
            LINE,
        );
    } else {
        let mid = (r.bottom + p(50)) / 2;
        draw(
            w,
            dc,
            "Проверка компьютера",
            area(pad, mid - p(96), r.right - pad, mid - p(28)),
            41,
            FW_BOLD,
            INK,
            LINE,
        );
        let sub = if !notice.is_empty() {
            &notice
        } else if busy() {
            "Читаем характеристики оборудования…"
        } else {
            "Процессор, графика, память, диски и Windows."
        };
        draw(
            w,
            dc,
            sub,
            area(pad, mid - p(24), r.right - pad, mid + p(12)),
            17,
            FW_NORMAL,
            INK,
            LINE,
        );
    }
    EndPaint(w, &ps);
}
unsafe fn draw_item(w: HWND, d: &DRAWITEMSTRUCT) {
    let dc = d.hDC;
    let r = d.rcItem;
    let p = |n| px(w, n);
    if d.CtlID == LIST as u32 {
        FillRect(dc, &r, brush(true));
        let Some(s) = snapshot() else {
            return;
        };
        let Some(row) = s.rows.get(d.itemID as usize) else {
            return;
        };
        let split = r.left + ((r.right - r.left) / 3).min(p(240));
        draw(
            w,
            dc,
            row.label,
            area(r.left + p(4), r.top, split - p(8), r.bottom),
            15,
            FW_NORMAL,
            INK,
            LINE,
        );
        let has_detail = !row.detail.is_empty();
        draw(
            w,
            dc,
            &row.value,
            area(
                split,
                r.top + if has_detail { p(7) } else { 0 },
                r.right - p(4),
                if has_detail { r.top + p(40) } else { r.bottom },
            ),
            19,
            FW_SEMIBOLD,
            INK,
            LINE,
        );
        if has_detail {
            draw(
                w,
                dc,
                &row.detail,
                area(split, r.top + p(38), r.right - p(4), r.bottom - p(6)),
                14,
                FW_NORMAL,
                INK,
                LINE,
            );
        }
        FillRect(
            dc,
            &area(r.left, r.bottom - 1, r.right, r.bottom),
            brush(false),
        );
        if d.itemState & ODS_FOCUS != 0 {
            DrawFocusRect(dc, &r);
        }
    } else {
        let primary = matches!(d.CtlID as i32, START | SAVE);
        let light = (!primary) ^ (d.itemState & ODS_SELECTED != 0);
        FillRect(dc, &r, brush(light));
        FrameRect(dc, &r, brush(false));
        let mut label = [0u16; 80];
        let n = GetWindowTextW(d.hwndItem, label.as_mut_ptr(), 80);
        draw(
            w,
            dc,
            &String::from_utf16_lossy(&label[..n as usize]),
            r,
            16,
            FW_SEMIBOLD,
            if light { INK } else { PAPER },
            LINE | DT_CENTER,
        );
        if d.itemState & ODS_FOCUS != 0 && d.itemState & ODS_NOFOCUSRECT == 0 {
            let inner = area(r.left + p(4), r.top + p(4), r.right - p(4), r.bottom - p(4));
            FrameRect(dc, &inner, brush(!light));
        }
    }
}
unsafe extern "system" fn proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            if !controls(w) {
                return -1;
            }
            for (which, c) in [(DWMWA_CAPTION_COLOR, INK), (DWMWA_TEXT_COLOR, PAPER)] {
                DwmSetWindowAttribute(w, which as u32, (&c as *const u32).cast(), 4);
            }
            layout(w);
            0
        }
        WM_PAINT => {
            paint(w);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MEASUREITEM => {
            (*(lp as *mut MEASUREITEMSTRUCT)).itemHeight = px(w, 70) as u32;
            1
        }
        WM_DRAWITEM => {
            draw_item(w, &*(lp as *const DRAWITEMSTRUCT));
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
                x: px(w, 540),
                y: px(w, 380),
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
        let width = (800 * scale / 96).min(work.right - work.left);
        let height = (720 * scale / 96).min(work.bottom - work.top);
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
