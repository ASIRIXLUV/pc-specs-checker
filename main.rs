#![windows_subsystem = "windows"]
mod drawing;
mod report;
mod specs;

use drawing::Canvas;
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
// Layout in physical pixels. The instrument shrinks as one unit on short displays.
struct Dial {
    x: i32,
    y: i32,
    radius: i32,
    button: i32,
}
unsafe fn dial(w: HWND, r: RECT) -> Dial {
    let p = |n| px(w, n);
    let radius = ((r.bottom - p(126)) / 2)
        .clamp(p(84), p(150))
        .min((r.right - p(48)) / 2);
    Dial {
        x: r.right / 2,
        y: (r.bottom - p(98)) / 2,
        radius,
        button: radius - p(23),
    }
}
unsafe fn shape_button(w: HWND, id: i32, r: RECT) {
    let child = GetDlgItem(w, id);
    if child.is_null() {
        return;
    }
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    let region = if id == START {
        CreateEllipticRgn(0, 0, width + 1, height + 1)
    } else {
        CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height)
    };
    if !region.is_null() && SetWindowRgn(child, region, 1) == 0 {
        DeleteObject(region);
    }
}
unsafe fn layout(w: HWND) {
    let mut r: RECT = zeroed();
    GetClientRect(w, &mut r);
    if r.bottom <= 0 || r.right <= 0 {
        return;
    }
    let p = |n| px(w, n);
    let pad = p(26);
    let foot = r.bottom - p(70);
    let ready = snapshot().is_some();
    let scanning = busy();
    let d = dial(w, r);
    let start = area(
        d.x - d.button,
        d.y - d.button,
        d.x + d.button,
        d.y + d.button,
    );
    let refresh = area(r.right - pad - p(116), p(29), r.right - pad, p(68));
    let copy = area(
        r.right - pad - p(286),
        foot + p(13),
        r.right - pad - p(154),
        foot + p(53),
    );
    let save = area(
        r.right - pad - p(144),
        foot + p(13),
        r.right - pad,
        foot + p(53),
    );
    for (id, rect, visible, enabled) in [
        (START, start, !ready, !scanning),
        (REFRESH, refresh, ready, !scanning),
        (COPY, copy, ready, true),
        (SAVE, save, ready, true),
    ] {
        place(w, id, rect, visible, enabled);
        if visible {
            shape_button(w, id, rect);
        }
    }
    SetWindowTextW(
        GetDlgItem(w, START),
        wide(if scanning {
            "Проверяем…"
        } else {
            "Начать проверку"
        })
        .as_ptr(),
    );
    place(w, LIST, area(pad, p(97), r.right - pad, foot), ready, true);
    SendDlgItemMessageW(w, LIST, LB_SETITEMHEIGHT, 0, p(78) as isize);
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
unsafe fn background(w: HWND, dc: HDC) {
    let mut r: RECT = zeroed();
    GetClientRect(w, &mut r);
    let p = |n| px(w, n);
    let pad = p(26);
    let unit = GetDpiForWindow(w).max(96) as f32 / 96.;
    FillRect(dc, &r, brush(true));
    let notice = MODEL.with_borrow(|m| m.notice.clone());
    if let Some(s) = snapshot() {
        draw(
            w,
            dc,
            &s.host,
            area(pad, p(7), r.right - pad - p(131), p(31)),
            14,
            FW_SEMIBOLD,
            INK,
            LINE,
        );
        draw(
            w,
            dc,
            "Конфигурация",
            area(pad, p(29), r.right - pad - p(131), p(84)),
            37,
            FW_BOLD,
            INK,
            LINE,
        );
        let foot = r.bottom - p(70);
        let right = r.right - pad - p(298);
        let status = if busy() {
            "Обновление…"
        } else if notice.is_empty() {
            "Проверено"
        } else {
            &notice
        };
        draw(
            w,
            dc,
            status,
            area(pad, foot + p(8), right, foot + p(36)),
            15,
            FW_SEMIBOLD,
            INK,
            LINE,
        );
        draw(
            w,
            dc,
            &s.time,
            area(pad, foot + p(34), right, foot + p(57)),
            13,
            FW_NORMAL,
            INK,
            LINE,
        );
    } else {
        let d = dial(w, r);
        if let Some(c) = Canvas::new(dc, unit) {
            c.dial(d.x as f32, d.y as f32, d.radius as f32, unit);
        }
        let base = d.y + d.radius;
        draw(
            w,
            dc,
            "Проверка компьютера",
            area(pad, base + p(15), r.right - pad, base + p(68)),
            38,
            FW_BOLD,
            INK,
            LINE | DT_CENTER,
        );
        let sub = if !notice.is_empty() {
            &notice
        } else if busy() {
            "Читаем характеристики оборудования…"
        } else {
            "Процессор, графика, память и накопители"
        };
        draw(
            w,
            dc,
            sub,
            area(pad, base + p(67), r.right - pad, base + p(93)),
            16,
            FW_NORMAL,
            INK,
            LINE | DT_CENTER,
        );
    }
}
unsafe fn draw_item(w: HWND, d: &DRAWITEMSTRUCT) {
    let dc = d.hDC;
    let r = d.rcItem;
    let p = |n| px(w, n);
    let unit = GetDpiForWindow(w).max(96) as f32 / 96.;
    let focused = d.itemState & ODS_FOCUS != 0 && d.itemState & ODS_NOFOCUSRECT == 0;
    FillRect(dc, &r, brush(true));
    if d.CtlID == LIST as u32 {
        let Some(s) = snapshot() else {
            return;
        };
        let Some(row) = s.rows.get(d.itemID as usize) else {
            return;
        };
        let card = area(r.left + 1, r.top + p(3), r.right - 1, r.bottom - p(3));
        let x = r.left + p(31);
        let y = (card.top + card.bottom) / 2;
        if let Some(c) = Canvas::new(dc, unit) {
            c.rounded(card, p(21) as f32, true, false);
            if focused {
                let b = p(3);
                c.rounded(
                    area(card.left + b, card.top + b, card.right - b, card.bottom - b),
                    p(18) as f32,
                    true,
                    false,
                );
            }
            c.disc(x as f32, y as f32, p(16) as f32, false);
            c.icon(row.label, x as f32, y as f32, unit, true);
        }
        let split = r.left + ((r.right - r.left) * 35 / 100).clamp(p(155), p(245));
        draw(
            w,
            dc,
            row.label,
            area(x + p(24), card.top, split - p(6), card.bottom),
            14,
            FW_SEMIBOLD,
            INK,
            LINE,
        );
        let has = !row.detail.is_empty();
        draw(
            w,
            dc,
            &row.value,
            area(
                split,
                if has { y - p(25) } else { card.top },
                card.right - p(13),
                if has { y + p(4) } else { card.bottom },
            ),
            18,
            FW_SEMIBOLD,
            INK,
            LINE,
        );
        if has {
            draw(
                w,
                dc,
                &row.detail,
                area(split, y + p(3), card.right - p(13), y + p(25)),
                13,
                FW_NORMAL,
                INK,
                LINE,
            );
        }
    } else {
        let id = d.CtlID as i32;
        let active = d.itemState & ODS_SELECTED != 0;
        let light = (!matches!(id, START | SAVE)) ^ active;
        let center = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let (x, y) = (center.0 as f32, center.1 as f32);
        let radius = (r.bottom - r.top) as f32 / 2. - 2. * unit;
        let mut label = [0u16; 80];
        let n = GetWindowTextW(d.hwndItem, label.as_mut_ptr(), 80);
        let label = String::from_utf16_lossy(&label[..n as usize]);
        if let Some(c) = Canvas::new(dc, 1.35 * unit) {
            if id == START {
                c.disc(x, y, radius, light);
                c.ring(x, y, radius, false);
                if focused {
                    c.ring(x, y, radius - 5. * unit, !light);
                }
                let cy = y - radius * 0.25;
                let k = (radius * 0.13).min(18. * unit);
                c.line((x - k, cy), (x + k, cy), !light);
                c.line((x + k, cy), (x, cy - k), !light);
                c.line((x + k, cy), (x, cy + k), !light);
            } else {
                c.rounded(r, radius + 2. * unit, light, false);
                if focused {
                    let b = p(4);
                    let inner = area(r.left + b, r.top + b, r.right - b, r.bottom - b);
                    c.rounded(inner, radius - 3. * unit, light, !light);
                }
            }
        }
        let fg = if light { INK } else { PAPER };
        if id == START {
            let font = if radius < 90. * unit { 15 } else { 20 };
            let ty = center.1 + (radius * 0.22) as i32;
            // Short diameters use two complete words instead of ellipsizing the command.
            if radius < 82. * unit && label == "Начать проверку" {
                draw(
                    w,
                    dc,
                    "Начать",
                    area(r.left, ty - p(17), r.right, ty + p(2)),
                    font,
                    FW_SEMIBOLD,
                    fg,
                    LINE | DT_CENTER,
                );
                draw(
                    w,
                    dc,
                    "проверку",
                    area(r.left, ty + p(1), r.right, ty + p(20)),
                    font,
                    FW_SEMIBOLD,
                    fg,
                    LINE | DT_CENTER,
                );
            } else {
                draw(
                    w,
                    dc,
                    &label,
                    area(r.left + p(4), ty - p(19), r.right - p(4), ty + p(19)),
                    font,
                    FW_SEMIBOLD,
                    fg,
                    LINE | DT_CENTER,
                );
            }
        } else {
            draw(w, dc, &label, r, 15, FW_SEMIBOLD, fg, LINE | DT_CENTER);
        }
    }
}
unsafe extern "system" fn proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            if !controls(w) {
                return -1;
            }
            for (which, c) in [
                (DWMWA_CAPTION_COLOR, PAPER),
                (DWMWA_TEXT_COLOR, INK),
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
            background(w, dc);
            EndPaint(w, &ps);
            0
        }
        WM_PRINTCLIENT => {
            background(w, wp as HDC);
            0
        }
        WM_CTLCOLORLISTBOX => brush(true) as isize,
        WM_ERASEBKGND => 1,
        WM_MEASUREITEM => {
            (*(lp as *mut MEASUREITEMSTRUCT)).itemHeight = px(w, 78) as u32;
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
        let Some(_graphics) = drawing::Runtime::start() else {
            return;
        };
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
