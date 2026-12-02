//! Antialiased monochrome shapes for the native owner-drawn controls.
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::{Gdi::HDC, GdiPlus::*},
};

pub struct Runtime(usize);
impl Runtime {
    pub fn start() -> Option<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 1,
        };
        let mut token = 0;
        (unsafe { GdiplusStartup(&mut token, &input, null_mut()) } == 0).then_some(Self(token))
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { GdiplusShutdown(self.0) }
        }
    }
}

pub struct Canvas {
    g: *mut GpGraphics,
    black: *mut GpPen,
    white: *mut GpPen,
    ink: *mut GpSolidFill,
    paper: *mut GpSolidFill,
}
impl Canvas {
    pub unsafe fn new(dc: HDC, stroke: f32) -> Option<Self> {
        let mut c = Self {
            g: null_mut(),
            black: null_mut(),
            white: null_mut(),
            ink: null_mut(),
            paper: null_mut(),
        };
        if GdipCreateFromHDC(dc, &mut c.g) != 0
            || GdipCreatePen1(0xff000000, stroke, UnitPixel, &mut c.black) != 0
            || GdipCreatePen1(0xffffffff, stroke, UnitPixel, &mut c.white) != 0
            || GdipCreateSolidFill(0xff000000, &mut c.ink) != 0
            || GdipCreateSolidFill(0xffffffff, &mut c.paper) != 0
        {
            return None;
        }
        GdipSetPageUnit(c.g, UnitPixel);
        GdipSetSmoothingMode(c.g, SmoothingModeAntiAlias8x8);
        Some(c)
    }
    fn pen(&self, light: bool) -> *mut GpPen {
        if light {
            self.white
        } else {
            self.black
        }
    }
    fn fill(&self, light: bool) -> *mut GpBrush {
        if light {
            self.paper.cast()
        } else {
            self.ink.cast()
        }
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), light: bool) {
        unsafe {
            GdipDrawLine(self.g, self.pen(light), a.0, a.1, b.0, b.1);
        }
    }
    pub fn ring(&self, x: f32, y: f32, r: f32, light: bool) {
        unsafe {
            GdipDrawEllipse(self.g, self.pen(light), x - r, y - r, 2. * r, 2. * r);
        }
    }
    pub fn disc(&self, x: f32, y: f32, r: f32, light: bool) {
        unsafe {
            GdipFillEllipse(self.g, self.fill(light), x - r, y - r, 2. * r, 2. * r);
        }
    }
    pub fn rounded(&self, r: RECT, radius: f32, light: bool, outline_light: bool) {
        let (l, t, rr, b) = (
            r.left as f32 + 0.75,
            r.top as f32 + 0.75,
            r.right as f32 - 0.75,
            r.bottom as f32 - 0.75,
        );
        let d = (2. * radius).min(b - t).min(rr - l);
        if d <= 0. {
            return;
        }
        unsafe {
            let mut path = null_mut();
            if GdipCreatePath(FillModeWinding, &mut path) != 0 {
                return;
            }
            for (x, y, angle) in [
                (l, t, 180.),
                (rr - d, t, 270.),
                (rr - d, b - d, 0.),
                (l, b - d, 90.),
            ] {
                GdipAddPathArc(path, x, y, d, d, angle, 90.);
            }
            GdipClosePathFigure(path);
            GdipFillPath(self.g, self.fill(light), path);
            GdipDrawPath(self.g, self.pen(outline_light), path);
            GdipDeletePath(path);
        }
    }
    pub fn dial(&self, x: f32, y: f32, r: f32, unit: f32) {
        use std::f32::consts::TAU;
        self.ring(x, y, r - 12. * unit, false);
        for i in 0..60 {
            let angle = TAU * (i as f32) / 60.;
            let (s, c) = angle.sin_cos();
            let length = if i % 5 == 0 { 8. } else { 3. } * unit;
            self.line(
                (x + s * (r - length), y - c * (r - length)),
                (x + s * r, y - c * r),
                false,
            );
        }
        self.disc(x, y - (r - 12. * unit), 3.5 * unit, false);
    }
    pub fn icon(&self, kind: &str, x: f32, y: f32, u: f32, light: bool) {
        let point = |a: f32, b: f32| (x + a * u, y + b * u);
        let line = |a, b, c, d| self.line(point(a, b), point(c, d), light);
        let frame = |l, t, r, b| {
            line(l, t, r, t);
            line(r, t, r, b);
            line(r, b, l, b);
            line(l, b, l, t);
        };
        match kind {
            "Процессор" => {
                frame(-5., -5., 5., 5.);
                for n in [-3., 0., 3.] {
                    line(n, -8., n, -5.);
                    line(n, 5., n, 8.);
                    line(-8., n, -5., n);
                    line(5., n, 8., n);
                }
            }
            "Видеокарта" => {
                frame(-8., -5., 7., 5.);
                self.ring(x + 2. * u, y, 2.5 * u, light);
                line(-6., 6., -2., 6.);
            }
            "Оперативная память" => {
                frame(-8., -4., 8., 3.);
                for k in [-5., -1., 3., 6.] {
                    line(k, 3., k, 6.);
                }
                for k in [-4., 0., 4.] {
                    line(k, -2., k, 1.);
                }
            }
            "Системная плата" => {
                frame(-6., -8., 6., 8.);
                frame(-4., -5., 1., 0.);
                line(3., -5., 3., 3.);
                line(-3., 4., 1., 4.);
            }
            "Том" | "Тома" => {
                frame(-7., -6., 7., 6.);
                line(-7., 1., 7., 1.);
                line(3., 3.5, 5., 3.5);
            }
            "Система" => {
                frame(-7., -7., 7., 7.);
                line(0., -7., 0., 7.);
                line(-7., 0., 7., 0.);
            }
            _ => self.ring(x, y, 5. * u, light),
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            for p in [self.black, self.white] {
                if !p.is_null() {
                    GdipDeletePen(p);
                }
            }
            for b in [self.ink, self.paper] {
                if !b.is_null() {
                    GdipDeleteBrush(b.cast());
                }
            }
            if !self.g.is_null() {
                GdipDeleteGraphics(self.g);
            }
        }
    }
}
