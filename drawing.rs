//! Text and layout for the two native Windows views.
use crate::{
    area, busy, px, snapshot,
    specs::{wide, Row},
    COPY, LIST, MODEL, SAVE, START,
};
use std::{cell::RefCell, mem::zeroed};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED},
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::*,
    },
};

const BLACK: u32 = 0;
const WHITE: u32 = 0xffffff;
const LINE: u32 = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
const WRAP: u32 = DT_WORDBREAK | DT_EDITCONTROL;
pub const MARGIN: i32 = 26;
pub const HEADER: i32 = 88;
pub const FOOTER: i32 = 62;

#[derive(Clone, Copy)]
enum Face {
    Title,
    Body,
    Value,
    Small,
}
struct Fonts {
    dpi: u32,
    handles: [HFONT; 4],
}
impl Fonts {
    unsafe fn new(dpi: u32) -> Self {
        let handles = [
            (31, FW_SEMIBOLD),
            (15, FW_NORMAL),
            (17, FW_SEMIBOLD),
            (13, FW_NORMAL),
        ]
        .map(|(size, weight)| {
            CreateFontW(
                -((size * dpi as i32 + 48) / 96),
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
            )
        });
        Self { dpi, handles }
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        for &f in &self.handles {
            unsafe {
                DeleteObject(f);
            }
        }
    }
}
thread_local! {static FONTS:RefCell<Option<Fonts>>=const{RefCell::new(None)};}
unsafe fn text(
    w: HWND,
    dc: HDC,
    value: &str,
    mut r: RECT,
    face: Face,
    color: u32,
    flags: u32,
) -> i32 {
    let dpi = GetDpiForWindow(w).max(96);
    FONTS.with_borrow_mut(|cache| {
        if cache.as_ref().map(|f| f.dpi) != Some(dpi) {
            *cache = Some(Fonts::new(dpi));
        }
        let font = cache.as_ref().unwrap().handles[face as usize];
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let value = wide(value);
        let height = DrawTextW(
            dc,
            value.as_ptr(),
            (value.len() - 1) as i32,
            &mut r,
            flags | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        height
    })
}
pub unsafe fn brush(light: bool) -> HBRUSH {
    GetStockObject(if light { WHITE_BRUSH } else { BLACK_BRUSH })
}
pub unsafe fn start_rect(w: HWND, r: RECT) -> RECT {
    let size = px(w, 102);
    let x = r.right - px(w, MARGIN) - size;
    let y = (r.bottom - size) / 2;
    area(x, y, x + size, y + size)
}
pub unsafe fn background(w: HWND, dc: HDC) {
    let mut r: RECT = zeroed();
    GetClientRect(w, &mut r);
    FillRect(dc, &r, brush(true));
    let p = |n| px(w, n);
    let left = p(MARGIN);
    let right = r.right - left;
    let notice = MODEL.with_borrow(|m| m.notice.clone());
    if let Some(s) = snapshot() {
        text(
            w,
            dc,
            "Конфигурация ПК",
            area(left, p(6), right - p(100), p(48)),
            Face::Title,
            BLACK,
            LINE,
        );
        text(
            w,
            dc,
            &s.host,
            area(left, p(48), right, p(72)),
            Face::Body,
            BLACK,
            LINE,
        );
        FillRect(
            dc,
            &area(left, p(HEADER) - 1, right, p(HEADER)),
            brush(false),
        );
        let footer = r.bottom - p(FOOTER);
        FillRect(dc, &area(left, footer, right, footer + 1), brush(false));
        let status = if busy() {
            "Обновление…"
        } else if notice.is_empty() {
            &s.time
        } else {
            &notice
        };
        text(
            w,
            dc,
            status,
            area(left, footer, right - p(238), r.bottom),
            Face::Small,
            BLACK,
            LINE,
        );
    } else {
        let button = start_rect(w, r);
        let edge = button.left - p(14);
        let mid = r.bottom / 2;
        text(
            w,
            dc,
            "Характеристики ПК",
            area(left, mid - p(42), edge, mid + p(4)),
            Face::Title,
            BLACK,
            LINE,
        );
        let status = if busy() {
            "Идёт проверка оборудования…"
        } else if notice.is_empty() {
            "Локальный отчёт об оборудовании и Windows."
        } else {
            &notice
        };
        text(
            w,
            dc,
            status,
            area(left, mid + p(10), edge, mid + p(55)),
            Face::Body,
            BLACK,
            WRAP,
        );
    }
}
struct RowLayout {
    split: i32,
    label_height: i32,
    value_height: i32,
    detail_height: i32,
    top_gap: i32,
    detail_gap: i32,
}
impl RowLayout {
    unsafe fn measure(w: HWND, dc: HDC, width: i32, row: &Row) -> Self {
        let p = |n| px(w, n);
        let split = (width / 3).clamp(p(138), p(204));
        let measure = |s: &str, face: Face, width: i32| {
            if s.is_empty() {
                0
            } else {
                text(
                    w,
                    dc,
                    s,
                    area(0, 0, width.max(1), 0),
                    face,
                    BLACK,
                    WRAP | DT_CALCRECT,
                )
            }
        };
        Self {
            split,
            label_height: measure(row.label, Face::Body, split - p(16)),
            value_height: measure(&row.value, Face::Value, width - split - p(5)),
            detail_height: measure(&row.detail, Face::Small, width - split - p(5)),
            top_gap: p(9),
            detail_gap: if row.detail.is_empty() { 0 } else { p(2) },
        }
    }
    fn height(&self) -> i32 {
        2 * self.top_gap
            + self
                .label_height
                .max(self.value_height + self.detail_gap + self.detail_height)
    }
}
pub unsafe fn size_rows(w: HWND, list: HWND, width: i32) {
    let Some(data) = snapshot() else {
        return;
    };
    let dc = GetDC(list);
    // Reserve the scrollbar width so adding the scrollbar can't induce a second reflow.
    let width = width
        - windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(w));
    for (i, row) in data.rows.iter().enumerate() {
        let h = RowLayout::measure(w, dc, width, row).height();
        SendMessageW(list, LB_SETITEMHEIGHT, i, h as isize);
    }
    ReleaseDC(list, dc);
}
unsafe fn paint_row(w: HWND, d: &DRAWITEMSTRUCT) {
    let Some(s) = snapshot() else {
        return;
    };
    let Some(row) = s.rows.get(d.itemID as usize) else {
        return;
    };
    let r = d.rcItem;
    let dc = d.hDC;
    let p = |n| px(w, n);
    let layout = RowLayout::measure(w, dc, r.right - r.left, row);
    let top = r.top + layout.top_gap;
    let split = r.left + layout.split;
    text(
        w,
        dc,
        row.label,
        area(r.left, top + p(1), split - p(16), r.bottom),
        Face::Body,
        BLACK,
        WRAP,
    );
    text(
        w,
        dc,
        &row.value,
        area(split, top, r.right - p(5), r.bottom),
        Face::Value,
        BLACK,
        WRAP,
    );
    if !row.detail.is_empty() {
        text(
            w,
            dc,
            &row.detail,
            area(
                split,
                top + layout.value_height + layout.detail_gap,
                r.right - p(5),
                r.bottom,
            ),
            Face::Small,
            BLACK,
            WRAP,
        );
    }
}
pub unsafe fn item(w: HWND, d: &DRAWITEMSTRUCT) {
    let r = d.rcItem;
    let dc = d.hDC;
    let id = d.CtlID as i32;
    FillRect(dc, &r, brush(true));
    let focus = d.itemState & ODS_FOCUS != 0 && d.itemState & ODS_NOFOCUSRECT == 0;
    if id == LIST {
        paint_row(w, d);
    } else {
        let pressed = d.itemState & ODS_SELECTED != 0;
        let dark = matches!(id, START | SAVE) ^ pressed;
        let fg = if dark { WHITE } else { BLACK };
        if id == START {
            let old_brush = SelectObject(dc, brush(!dark));
            let old_pen = SelectObject(dc, GetStockObject(BLACK_PEN));
            Ellipse(dc, r.left, r.top, r.right, r.bottom);
            if focus {
                let inset = px(w, 4);
                SelectObject(dc, GetStockObject(NULL_BRUSH));
                SelectObject(dc, GetStockObject(if dark { WHITE_PEN } else { BLACK_PEN }));
                Ellipse(
                    dc,
                    r.left + inset,
                    r.top + inset,
                    r.right - inset,
                    r.bottom - inset,
                );
            }
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            let caption = if busy() {
                "Проверяем…"
            } else {
                "Начать\nпроверку"
            };
            let h = text(w, dc, caption, r, Face::Body, fg, DT_CENTER | DT_CALCRECT);
            text(
                w,
                dc,
                caption,
                area(r.left, (r.top + r.bottom - h) / 2, r.right, r.bottom),
                Face::Body,
                fg,
                DT_CENTER,
            );
            return;
        }
        if dark {
            FillRect(dc, &r, brush(false));
        }
        let caption = match id {
            COPY => "Копировать",
            SAVE => "Сохранить .txt",
            _ => "Обновить",
        };
        text(w, dc, caption, r, Face::Body, fg, LINE | DT_CENTER);
    }
    if focus {
        let mut f = r;
        InflateRect(&mut f, -2, -2);
        DrawFocusRect(dc, &f);
    }
}
