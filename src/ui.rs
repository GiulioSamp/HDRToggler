//! GDI+ painting for the panel. Layout values are in DIPs; a world transform scales them per DPI.
//! GDI+ rather than Direct2D: Direct2D's rasterizer commits ~55 MB that is never handed back.

use std::ptr::null_mut;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::core::PCWSTR;

use crate::hdr::Monitor;

pub const WIDTH: f32 = 340.0;
pub const PAD: f32 = 16.0;
const HEADER_H: f32 = 82.0;
const CARD_H: f32 = 62.0;
const GAP: f32 = 8.0;
const EMPTY_H: f32 = 40.0;
const FOOTER_H: f32 = 52.0;
pub const EDGE_MARGIN: f32 = 12.0;

pub const BG: u32 = 0x15110F;
const SURFACE: u32 = 0x1F1814;
const SURFACE_HOT: u32 = 0x29201B;
const SURFACE_ON: u32 = 0x2B1911;
const SURFACE_ON_HOT: u32 = 0x351E14;
const TEXT: u32 = 0xF5EDE6;
const MUTED: u32 = 0x9E928A;
const RUST: u32 = 0xE8692E;
const RUST_LIGHT: u32 = 0xF28A43;
const RUST_DEEP: u32 = 0xB23D1A;
const OXIDE: u32 = 0x5A2414;
const KNOB_OFF: u32 = 0xBFB3AA;
const KNOB_ON: u32 = 0xFFF4EC;
const WHITE: u32 = 0xFFFFFF;

pub const VERSION_LINE: &str = concat!("v", env!("CARGO_PKG_VERSION"), " \u{00B7} now 100% oxidized");

pub fn panel_height(n: usize) -> f32 {
    let body = if n == 0 { EMPTY_H } else { n as f32 * CARD_H + (n - 1) as f32 * GAP };
    HEADER_H + body + PAD + FOOTER_H
}

/// (left, top, right, bottom) of monitor card `i`.
pub fn card_rect(i: usize) -> (f32, f32, f32, f32) {
    let top = HEADER_H + i as f32 * (CARD_H + GAP);
    (PAD, top, WIDTH - PAD, top + CARD_H)
}

pub fn collapse_rect(n: usize) -> (f32, f32, f32, f32) {
    let h = panel_height(n);
    (WIDTH - PAD - 32.0, h - FOOTER_H + 10.0, WIDTH - PAD, h - 10.0)
}

/// Scales a DIP rect to physical pixels for `dpi`.
pub fn to_px((l, t, r, b): (f32, f32, f32, f32), dpi: u32) -> RECT {
    let s = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
    RECT { left: s(l), top: s(t), right: s(r), bottom: s(b) }
}

fn argb(rgb: u32, alpha: f32) -> u32 {
    (((alpha.clamp(0.0, 1.0) * 255.0).round() as u32) << 24) | rgb
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub struct ItemState {
    pub hot: bool,
    pub pressed: bool,
    pub focus: bool,
}

#[derive(Clone, Copy)]
enum Align {
    Near,
    Far,
}

struct Font(*mut GpFont);

pub struct Gfx {
    token: usize,
    families: Vec<*mut GpFontFamily>,
    format: *mut GpStringFormat,
    title: Font,
    badge: Font,
    name: Font,
    body: Font,
    small: Font,
}

impl Gfx {
    pub fn new() -> Option<Self> {
        unsafe {
            let mut token = 0;
            let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
            if GdiplusStartup(&mut token, &input, null_mut()) != Ok {
                return None;
            }
            let mut gfx = Self {
                token,
                families: Vec::new(),
                format: null_mut(),
                title: Font(null_mut()),
                badge: Font(null_mut()),
                name: Font(null_mut()),
                body: Font(null_mut()),
                small: Font(null_mut()),
            };

            // Generic typographic: no GDI+ padding around text. It is a shared object, so clone before changing it.
            let mut typographic = null_mut();
            GdipStringFormatGetGenericTypographic(&mut typographic);
            GdipCloneStringFormat(typographic, &mut gfx.format);
            let flags = StringFormatFlagsNoWrap.0 | StringFormatFlagsMeasureTrailingSpaces.0;
            GdipSetStringFormatFlags(gfx.format, flags);
            GdipSetStringFormatTrimming(gfx.format, StringTrimmingEllipsisCharacter);
            GdipSetStringFormatLineAlign(gfx.format, StringAlignmentCenter);

            // Variable Segoe UI on Windows 11, classic Segoe UI on Windows 10. GDI+ knows only regular
            // and bold, so semibold comes from the named-instance family.
            let semibold = ["Segoe UI Variable Text Semibold", "Segoe UI Semibold"];
            let display = ["Segoe UI Variable Display Semib", "Segoe UI Semibold"];
            let regular = ["Segoe UI Variable Text", "Segoe UI"];
            gfx.title = gfx.font(&display, 18.0, FontStyleRegular)?;
            gfx.badge = gfx.font(&regular, 9.0, FontStyleBold)?;
            gfx.name = gfx.font(&semibold, 13.5, FontStyleRegular)?;
            gfx.body = gfx.font(&regular, 12.0, FontStyleRegular)?;
            gfx.small = gfx.font(&regular, 11.5, FontStyleRegular)?;
            Some(gfx)
        }
    }

    fn font(&mut self, candidates: &[&str], size: f32, style: FontStyle) -> Option<Font> {
        unsafe {
            for name in candidates.iter().copied().chain(["Arial"]) {
                let mut family = null_mut();
                if GdipCreateFontFamilyFromName(PCWSTR(wide(name).as_ptr()), null_mut(), &mut family) != Ok {
                    continue;
                }
                self.families.push(family);
                let mut font = null_mut();
                if GdipCreateFont(family, size, style.0, UnitPixel, &mut font) == Ok {
                    return Some(Font(font));
                }
            }
            None
        }
    }

    /// Draws through an off-screen bitmap so the blit to `hdc` is flicker-free.
    fn paint(&self, hdc: HDC, rc: &RECT, dpi: u32, draw: impl FnOnce(&Canvas, f32, f32)) {
        let (pw, ph) = (rc.right - rc.left, rc.bottom - rc.top);
        if pw <= 0 || ph <= 0 {
            return;
        }
        unsafe {
            let mem = CreateCompatibleDC(Some(hdc));
            let bmp = CreateCompatibleBitmap(hdc, pw, ph);
            let old = SelectObject(mem, bmp.into());

            let mut g = null_mut();
            if GdipCreateFromHDC(mem, &mut g) == Ok {
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
                GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
                let scale = dpi as f32 / 96.0;
                GdipScaleWorldTransform(g, scale, scale, MatrixOrderPrepend);
                GdipGraphicsClear(g, argb(BG, 1.0));
                draw(&Canvas { g, gfx: self }, pw as f32 / scale, ph as f32 / scale);
                GdipDeleteGraphics(g);
                let _ = BitBlt(hdc, rc.left, rc.top, pw, ph, Some(mem), 0, 0, SRCCOPY);
            }

            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
        }
    }

    pub fn paint_panel(&self, hdc: HDC, rc: &RECT, dpi: u32, monitors: &[Monitor]) {
        self.paint(hdc, rc, dpi, |c, w, h| {
            // Oxide streak along the top edge.
            c.fill_rect_gradient(0.0, 0.0, w, 3.0, &[(0.0, RUST_DEEP), (0.45, RUST_LIGHT), (1.0, OXIDE)]);

            c.text("HDR Toggler", &self.title, (PAD, 14.0, w - 110.0, 40.0), TEXT, 1.0, Align::Near);

            // "Rust Treatment Edition" badge, letter-spaced by hand.
            let label = "RUST TREATMENT EDITION";
            let spacing = 1.3;
            let widths: Vec<f32> = label.chars().map(|ch| c.measure(&ch.to_string(), &self.badge)).collect();
            let text_w = widths.iter().sum::<f32>() + spacing * (widths.len() - 1) as f32;
            let (bx, by, bh) = (PAD, 46.0, 20.0);
            let bw = text_w + 18.0;
            c.fill_round(bx, by, bw, bh, bh / 2.0, argb(RUST, 0.12));
            c.stroke_round(bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, bh / 2.0, argb(RUST, 0.45));
            let mut x = bx + 9.0;
            for (ch, cw) in label.chars().zip(&widths) {
                c.text(&ch.to_string(), &self.badge, (x, by, x + cw + 2.0, by + bh), RUST_LIGHT, 1.0, Align::Near);
                x += cw + spacing;
            }

            if monitors.is_empty() {
                let r = (PAD, HEADER_H, w - PAD, HEADER_H + EMPTY_H);
                c.text("No HDR-capable display detected", &self.body, r, MUTED, 1.0, Align::Near);
            } else {
                // Summary on the right: "1 of 2 on" with a status dot.
                let on = monitors.iter().filter(|m| m.hdr).count();
                let summary = format!("{on} of {} on", monitors.len());
                let r = (w - PAD - 90.0, 18.0, w - PAD, 36.0);
                c.text(&summary, &self.body, r, if on > 0 { TEXT } else { MUTED }, 1.0, Align::Far);
                let (dx, dy) = (w - PAD - c.measure(&summary, &self.body) - 10.0, 27.0);
                if on > 0 {
                    c.fill_ellipse(dx, dy, 6.5, argb(RUST, 0.25));
                    c.fill_ellipse(dx, dy, 3.5, argb(RUST, 1.0));
                } else {
                    c.fill_ellipse(dx, dy, 3.5, argb(MUTED, 0.5));
                }
            }

            // Footer.
            c.fill_rect(0.0, h - FOOTER_H, w, 1.0, argb(WHITE, 0.07));
            c.text(VERSION_LINE, &self.small, (PAD, h - FOOTER_H, w - 100.0, h), MUTED, 0.8, Align::Near);
        });
    }

    pub fn paint_card(&self, hdc: HDC, rc: &RECT, dpi: u32, m: &Monitor, busy: bool, st: &ItemState) {
        self.paint(hdc, rc, dpi, |c, w, h| {
            let on = m.hdr;
            let hot = st.hot && !st.pressed;
            let fill = match (on, hot) {
                (true, true) => SURFACE_ON_HOT,
                (true, false) => SURFACE_ON,
                (false, true) => SURFACE_HOT,
                (false, false) => SURFACE,
            };
            c.fill_round(0.0, 0.0, w, h, 10.0, argb(fill, 1.0));
            let edge = if on { argb(RUST, 0.5) } else { argb(WHITE, 0.07) };
            c.stroke_round(0.5, 0.5, w - 1.0, h - 1.0, 10.0, edge);

            let (tw, th) = (40.0, 22.0);
            let tx = w - 16.0 - tw;
            c.text(&m.name, &self.name, (16.0, 10.0, tx - 12.0, 31.0), TEXT, 1.0, Align::Near);
            let (status, ink) = match (busy, on) {
                (true, _) => ("Switching\u{2026}", MUTED),
                (false, true) => ("HDR on", RUST_LIGHT),
                (false, false) => ("HDR off", MUTED),
            };
            c.text(status, &self.body, (16.0, 31.0, tx - 12.0, 50.0), ink, 1.0, Align::Near);

            // Switch.
            let ty = (h - th) / 2.0;
            if on {
                c.fill_round_gradient(tx, ty, tw, th, th / 2.0, RUST_LIGHT, RUST_DEEP);
            } else {
                c.fill_round(tx, ty, tw, th, th / 2.0, argb(WHITE, 0.10));
                c.stroke_round(tx + 0.5, ty + 0.5, tw - 1.0, th - 1.0, th / 2.0, argb(WHITE, 0.12));
            }
            let kx = if on { tx + tw - th / 2.0 } else { tx + th / 2.0 };
            c.fill_ellipse(kx, ty + th / 2.0, 7.5, argb(if on { KNOB_ON } else { KNOB_OFF }, 1.0));

            if st.focus {
                c.focus_ring(w, h, 10.0);
            }
        });
    }

    /// Chevron pointing down, towards the tray.
    pub fn paint_collapse(&self, hdc: HDC, rc: &RECT, dpi: u32, st: &ItemState) {
        self.paint(hdc, rc, dpi, |c, w, h| {
            if st.hot || st.pressed {
                c.fill_round(0.0, 0.0, w, h, 6.0, argb(WHITE, if st.pressed { 0.04 } else { 0.08 }));
            }
            let (cx, cy) = (w / 2.0, h / 2.0 + 1.0);
            let ink = argb(if st.hot { TEXT } else { MUTED }, 1.0);
            c.polyline(&[(cx - 5.0, cy - 2.5), (cx, cy + 2.5), (cx + 5.0, cy - 2.5)], ink, 1.6);
            if st.focus {
                c.focus_ring(w, h, 6.0);
            }
        });
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe {
            for f in [&self.title, &self.badge, &self.name, &self.body, &self.small] {
                if !f.0.is_null() {
                    GdipDeleteFont(f.0);
                }
            }
            for family in &self.families {
                GdipDeleteFontFamily(*family);
            }
            if !self.format.is_null() {
                GdipDeleteStringFormat(self.format);
            }
            GdiplusShutdown(self.token);
        }
    }
}

/// One paint pass. Every GDI+ object is created and freed inside a single call.
struct Canvas<'a> {
    g: *mut GpGraphics,
    gfx: &'a Gfx,
}

impl Canvas<'_> {
    fn round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        let d = (r * 2.0).min(w).min(h);
        let mut p = null_mut();
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut p);
            GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
        }
        p
    }

    fn with_solid(&self, color: u32, f: impl FnOnce(*mut GpBrush)) {
        unsafe {
            let mut b = null_mut();
            if GdipCreateSolidFill(color, &mut b) == Ok {
                f(b.cast());
                GdipDeleteBrush(b.cast());
            }
        }
    }

    fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.with_solid(color, |b| unsafe {
            GdipFillRectangle(self.g, b, x, y, w, h);
        });
    }

    fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let p = Self::round_path(x, y, w, h, r);
        self.with_solid(color, |b| unsafe {
            GdipFillPath(self.g, b, p);
        });
        unsafe { GdipDeletePath(p) };
    }

    fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        self.stroke_round_width(x, y, w, h, r, color, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke_round_width(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32, width: f32) {
        unsafe {
            let p = Self::round_path(x, y, w, h, r);
            let mut pen = null_mut();
            if GdipCreatePen1(color, width, UnitWorld, &mut pen) == Ok {
                GdipDrawPath(self.g, pen, p);
                GdipDeletePen(pen);
            }
            GdipDeletePath(p);
        }
    }

    fn polyline(&self, points: &[(f32, f32)], color: u32, width: f32) {
        let points: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, width, UnitWorld, &mut pen) == Ok {
                GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
                GdipSetPenLineJoin(pen, LineJoinRound);
                GdipDrawLines(self.g, pen, points.as_ptr(), points.len() as i32);
                GdipDeletePen(pen);
            }
        }
    }

    fn fill_ellipse(&self, cx: f32, cy: f32, r: f32, color: u32) {
        self.with_solid(color, |b| unsafe {
            GdipFillEllipse(self.g, b, cx - r, cy - r, r * 2.0, r * 2.0);
        });
    }

    fn gradient(x: f32, y: f32, w: f32, h: f32, stops: &[(f32, u32)]) -> *mut GpLineGradient {
        let rect = RectF { X: x, Y: y, Width: w, Height: h };
        let (first, last) = (stops[0].1, stops[stops.len() - 1].1);
        let mut b = null_mut();
        unsafe {
            GdipCreateLineBrushFromRect(&rect, argb(first, 1.0), argb(last, 1.0), LinearGradientModeHorizontal, WrapModeTileFlipXY, &mut b);
            if stops.len() > 2 {
                let colors: Vec<u32> = stops.iter().map(|s| argb(s.1, 1.0)).collect();
                let positions: Vec<f32> = stops.iter().map(|s| s.0).collect();
                GdipSetLinePresetBlend(b, colors.as_ptr(), positions.as_ptr(), stops.len() as i32);
            }
        }
        b
    }

    fn fill_rect_gradient(&self, x: f32, y: f32, w: f32, h: f32, stops: &[(f32, u32)]) {
        unsafe {
            let b = Self::gradient(x, y, w, h, stops);
            GdipFillRectangle(self.g, b.cast(), x, y, w, h);
            GdipDeleteBrush(b.cast());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round_gradient(&self, x: f32, y: f32, w: f32, h: f32, r: f32, from: u32, to: u32) {
        unsafe {
            let b = Self::gradient(x, y, w, h, &[(0.0, from), (1.0, to)]);
            let p = Self::round_path(x, y, w, h, r);
            GdipFillPath(self.g, b.cast(), p);
            GdipDeletePath(p);
            GdipDeleteBrush(b.cast());
        }
    }

    fn focus_ring(&self, w: f32, h: f32, r: f32) {
        self.stroke_round_width(1.0, 1.0, w - 2.0, h - 2.0, r, argb(WHITE, 0.75), 1.5);
    }

    fn text(&self, s: &str, font: &Font, (l, t, r, b): (f32, f32, f32, f32), rgb: u32, alpha: f32, align: Align) {
        let s = wide(s);
        let rect = RectF { X: l, Y: t, Width: r - l, Height: b - t };
        let align = match align {
            Align::Near => StringAlignmentNear,
            Align::Far => StringAlignmentFar,
        };
        self.with_solid(argb(rgb, alpha), |brush| unsafe {
            GdipSetStringFormatAlign(self.gfx.format, align);
            GdipDrawString(self.g, PCWSTR(s.as_ptr()), -1, font.0, &rect, self.gfx.format, brush);
        });
    }

    fn measure(&self, s: &str, font: &Font) -> f32 {
        let s = wide(s);
        let layout = RectF { X: 0.0, Y: 0.0, Width: 1000.0, Height: 100.0 };
        let mut bounds = RectF::default();
        unsafe {
            GdipSetStringFormatAlign(self.gfx.format, StringAlignmentNear);
            GdipMeasureString(self.g, PCWSTR(s.as_ptr()), -1, font.0, &layout, self.gfx.format, &mut bounds, null_mut(), null_mut());
        }
        bounds.Width
    }
}
