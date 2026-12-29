//! Drawing for the controls and pages: text with GDI (it gives the sharpest letters), shapes and
//! pictures with GDI+ (it has smooth edges). Colours are `0xRRGGBB`, sizes are pixels.
use super::{
    glyphs,
    theme::{Face, font, px},
};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{COLORREF, RECT, SIZE},
    Graphics::{Gdi::*, GdiPlus::*},
    UI::Shell::SHCreateMemStream,
};

pub fn colorref(rgb: u32) -> COLORREF {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

pub fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// `r` made smaller by `x` at both sides and by `y` above and below.
pub fn inset(r: &RECT, x: i32, y: i32) -> RECT {
    RECT {
        left: r.left + x,
        top: r.top + y,
        right: r.right - x,
        bottom: r.bottom - y,
    }
}

/// A square of `side` in the middle of `r`.
pub fn centred(r: &RECT, side: i32) -> RECT {
    rect(
        r.left + (r.right - r.left - side) / 2,
        r.top + (r.bottom - r.top - side) / 2,
        side,
        side,
    )
}

/// A picture of one rectangle, put on the screen in one step when it is dropped.
pub struct Buffer {
    pub dc: HDC,
    to: HDC,
    area: RECT,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Buffer {
    pub fn new(to: HDC, area: &RECT) -> Self {
        // SAFETY: a compatible context and bitmap for a live one; both are deleted on drop.
        unsafe {
            let dc = CreateCompatibleDC(to);
            let bitmap = CreateCompatibleBitmap(
                to,
                (area.right - area.left).max(1),
                (area.bottom - area.top).max(1),
            );
            let old = SelectObject(dc, bitmap as HGDIOBJ);
            // The same coordinates as on the target.
            SetViewportOrgEx(dc, -area.left, -area.top, null_mut());
            Self {
                dc,
                to,
                area: *area,
                bitmap,
                old,
            }
        }
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        let a = &self.area;
        // SAFETY: the objects made in `new`.
        unsafe {
            BitBlt(
                self.to,
                a.left,
                a.top,
                a.right - a.left,
                a.bottom - a.top,
                self.dc,
                a.left,
                a.top,
                SRCCOPY,
            );
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.dc);
        }
    }
}

pub fn fill(dc: HDC, r: &RECT, color: u32) {
    // SAFETY: a stock brush in a live context.
    unsafe {
        SetDCBrushColor(dc, colorref(color));
        FillRect(dc, r, GetStockObject(DC_BRUSH) as HBRUSH);
    }
}

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// Run `f` with a smooth GDI+ surface over `dc`.
fn smooth(dc: HDC, f: impl FnOnce(*mut GpGraphics)) {
    // SAFETY: GDI+ is started once per thread that draws and stays until the process ends; the
    // surface is deleted before `dc` goes.
    unsafe {
        if !STARTED.replace(true) {
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                ..Default::default()
            };
            let mut token = 0;
            GdiplusStartup(&mut token, &input, null_mut());
        }
        let mut g = null_mut();
        GdipCreateFromHDC(dc, &mut g);
        if g.is_null() {
            return;
        }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        f(g);
        GdipDeleteGraphics(g);
    }
}

fn argb(rgb: u32) -> u32 {
    0xFF00_0000 | rgb
}

/// The outline of a rectangle with round corners. The caller deletes it.
///
/// # Safety
/// GDI+ is started (inside `smooth`).
unsafe fn outline(r: &RECT, radius: f32, inside: f32) -> *mut GpPath {
    let (x, y) = (r.left as f32 + inside, r.top as f32 + inside);
    let (w, h) = (
        (r.right - r.left) as f32 - 2.0 * inside,
        (r.bottom - r.top) as f32 - 2.0 * inside,
    );
    let d = (2.0 * (radius - inside)).clamp(0.1, w.min(h).max(0.1));
    let mut path = null_mut();
    // SAFETY: per the contract above.
    unsafe {
        GdipCreatePath(FillModeAlternate, &mut path);
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
    }
    path
}

/// A rectangle with round corners: its area, its line (colour and width), or both.
pub fn round(dc: HDC, r: &RECT, radius: i32, area: Option<u32>, line: Option<(u32, i32)>) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    smooth(dc, |g| {
        // SAFETY: every object is made and deleted here.
        unsafe {
            if let Some(color) = area {
                let path = outline(r, radius as f32, 0.0);
                let mut brush = null_mut();
                GdipCreateSolidFill(argb(color), &mut brush);
                GdipFillPath(g, brush.cast(), path);
                GdipDeleteBrush(brush.cast());
                GdipDeletePath(path);
            }
            if let Some((color, width)) = line {
                let path = outline(r, radius as f32, width as f32 / 2.0);
                let mut pen = null_mut();
                GdipCreatePen1(argb(color), width as f32, UnitPixel, &mut pen);
                GdipDrawPath(g, pen, path);
                GdipDeletePen(pen);
                GdipDeletePath(path);
            }
        }
    });
}

/// The time left as a ring: `part` of it (0 to 1) in `color`, the rest in `track`.
pub fn ring(dc: HDC, r: &RECT, part: f32, color: u32, track: u32) {
    let width = (r.right - r.left) as f32 / 7.0;
    let side = (r.right - r.left) as f32 - width;
    let (x, y) = (r.left as f32 + width / 2.0, r.top as f32 + width / 2.0);
    smooth(dc, |g| {
        for (color, sweep) in [(track, 360.0), (color, 360.0 * part.clamp(0.0, 1.0))] {
            // SAFETY: the pen is made and deleted here.
            unsafe {
                let mut pen = null_mut();
                GdipCreatePen1(argb(color), width, UnitPixel, &mut pen);
                GdipDrawArc(g, pen, x, y, side, side, 270.0 - sweep, sweep);
                GdipDeletePen(pen);
            }
        }
    });
}

/// A filled circle.
pub fn dot(dc: HDC, r: &RECT, color: u32) {
    round(dc, r, (r.right - r.left) / 2, Some(color), None);
}

/// A picture read from the bytes of an image file.
pub struct Picture(*mut GpBitmap);
impl Picture {
    /// `None` when Windows cannot read it, or when it is unreasonably large.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 4 << 20 {
            return None;
        }
        let mut bitmap = null_mut();
        // `smooth` starts GDI+; a picture needs no surface.
        // SAFETY: a context of the screen, given back at once.
        unsafe {
            let dc = GetDC(null_mut());
            smooth(dc, |_| {});
            ReleaseDC(null_mut(), dc);
        }
        // SAFETY: the stream copies the bytes; the bitmap keeps its own reference to it.
        unsafe {
            let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
            if stream.is_null() {
                return None;
            }
            GdipCreateBitmapFromStream(stream, &mut bitmap);
            // IUnknown::Release, the third entry of every COM object's table.
            let table = *(stream as *const *const unsafe extern "system" fn(*mut core::ffi::c_void) -> u32);
            (*table.add(2))(stream);
        }
        (!bitmap.is_null()).then_some(Self(bitmap))
    }

    /// Fill `r`, with round corners.
    pub fn draw(&self, dc: HDC, r: &RECT, radius: i32) {
        smooth(dc, |g| {
            // SAFETY: a live bitmap; the path is made and deleted here.
            unsafe {
                let path = outline(r, radius as f32, 0.0);
                GdipSetClipPath(g, path, CombineModeReplace);
                GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                GdipDrawImageRectI(
                    g,
                    self.0.cast(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                );
                GdipDeletePath(path);
            }
        });
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: the bitmap made in `read`.
        unsafe { GdipDisposeImage(self.0.cast()) };
    }
}

/// Text in `r`. `flags` are those of DrawText.
pub fn units(dc: HDC, text: &[u16], r: &RECT, face: Face, color: u32, flags: DRAW_TEXT_FORMAT) {
    let mut r = *r;
    if text.is_empty() {
        return;
    }
    // SAFETY: `text` is live for the call and its length is passed.
    unsafe {
        let old = SelectObject(dc, font(face) as HGDIOBJ);
        SetTextColor(dc, colorref(color));
        SetBkMode(dc, TRANSPARENT as i32);
        DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut r, flags);
        SelectObject(dc, old);
    }
}

/// One line of text that ends in "…" when it does not fit.
pub fn line(dc: HDC, text: &str, r: &RECT, face: Face, color: u32, flags: DRAW_TEXT_FORMAT) {
    let text: Vec<u16> = text.encode_utf16().collect();
    units(
        dc,
        &text,
        r,
        face,
        color,
        flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
}

/// How large `text` is, broken to `width` when that is given.
pub fn measure(text: &[u16], face: Face, width: Option<i32>, flags: DRAW_TEXT_FORMAT) -> SIZE {
    let mut r = rect(0, 0, width.unwrap_or(0), 0);
    // Windows would read before the start of an empty slice.
    let text = if text.is_empty() { &[32][..] } else { text };
    // SAFETY: a context of the screen, given back with the font it had.
    unsafe {
        let dc = GetDC(null_mut());
        let old = SelectObject(dc, font(face) as HGDIOBJ);
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut r,
            flags
                | DT_CALCRECT
                | if width.is_some() {
                    DT_WORDBREAK
                } else {
                    DT_SINGLELINE
                },
        );
        SelectObject(dc, old);
        ReleaseDC(null_mut(), dc);
    }
    SIZE {
        cx: r.right,
        cy: r.bottom,
    }
}

/// The size of a sign drawn here.
fn sign_side(face: Face) -> i32 {
    match face {
        Face::Sign(side) => side,
        Face::SmallIcon => px(12),
        Face::LargeIcon => px(40),
        _ => px(16),
    }
}

/// The three signs the icon font lacks, from round shapes on a grid of 16.
fn own_icon(dc: HDC, glyph: char, r: &RECT, face: Face, color: u32) {
    let side = sign_side(face);
    if glyph == glyphs::LETTER_W {
        let flags = DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX | DT_NOCLIP;
        units(dc, &[u16::from(b'W')], r, Face::Letter(side), color, flags);
        return;
    }
    let all = centred(r, side);
    let part = |x: i32, y: i32, w: i32, h: i32| {
        let at = |v: i32| (v * side + 80) / 160;
        let area = rect(all.left + at(x), all.top + at(y), at(w).max(1), at(h).max(1));
        round(dc, &area, at(w.min(h)) / 2, Some(color), None);
    };
    if glyph == glyphs::PAW {
        part(40, 75, 80, 70); // the pad and four toes
        part(5, 55, 30, 40);
        part(40, 15, 32, 45);
        part(88, 15, 32, 45);
        part(125, 55, 30, 40);
    } else {
        part(15, 45, 75, 105); // two halves and a stalk
        part(70, 45, 75, 105);
        part(74, 5, 16, 45);
        part(84, 8, 45, 22);
    }
}

/// A sign of the icon font, in the middle of `r`.
pub fn icon(dc: HDC, glyph: char, r: &RECT, face: Face, color: u32) {
    if glyph == super::theme::EYE_OFF {
        // The font of older Windows 10 lacks this one: the eye with a line through it.
        icon(dc, super::theme::EYE, r, face, color);
        let all = centred(r, sign_side(face));
        let inside = (all.right - all.left) / 8;
        smooth(dc, |g| {
            let mut pen = null_mut();
            // SAFETY: the pen is made and deleted here.
            unsafe {
                GdipCreatePen1(argb(color), px(3) as f32 / 2.0, UnitPixel, &mut pen);
                GdipDrawLineI(
                    g,
                    pen,
                    all.left + inside,
                    all.top + inside,
                    all.right - inside,
                    all.bottom - inside,
                );
                GdipDeletePen(pen);
            }
        });
        return;
    }
    if matches!(glyph, glyphs::PAW | glyphs::APPLE | glyphs::LETTER_W) {
        return own_icon(dc, glyph, r, face, color);
    }
    let mut unit = [0u16; 2];
    let text = glyph.encode_utf16(&mut unit);
    units(
        dc,
        text,
        r,
        face,
        color,
        DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX | DT_NOCLIP,
    );
}

/// What a tile shows.
pub enum Mark<'a> {
    Picture(&'a Picture),
    Glyph(char),
    /// The letter for the title, or the key when it has none.
    Letter,
}

/// The tile of an entry: a rounded square with its picture, its sign or its letter, in the
/// colours that go with the title.
pub fn tile(dc: HDC, r: &RECT, title: &str, mark: &Mark, dark: bool) {
    let side = r.bottom - r.top;
    let radius = side * 22 / 100;
    if let Mark::Picture(picture) = mark {
        picture.draw(dc, r, radius);
        return;
    }
    let mut badge = kpz_ffi::entry_badge(title.to_owned(), dark);
    let look = super::theme::look();
    let line = look.contrast.then(|| {
        // A contrast theme shows only its own colours.
        (badge.background, badge.text) = (look.field, look.text);
        (look.line, px(1).max(1))
    });
    round(dc, r, radius, Some(badge.background), line);
    let glyph = match mark {
        Mark::Glyph(glyph) => Some(*glyph),
        _ if badge.letter.is_empty() => Some(super::theme::KEY),
        _ => None,
    };
    match glyph {
        Some(glyph) => icon(dc, glyph, r, Face::Sign(side * 48 / 100), badge.text),
        None => {
            let text: Vec<u16> = badge.letter.encode_utf16().collect();
            units(
                dc,
                &text,
                r,
                Face::Letter(side * 46 / 100),
                badge.text,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX | DT_NOCLIP,
            );
        }
    }
}

/// A thin line across the top (or down the left) of `r`.
pub fn rule(dc: HDC, x: i32, y: i32, length: i32, down: bool, color: u32) {
    let thin = px(1).max(1);
    let r = if down {
        rect(x, y, thin, length)
    } else {
        rect(x, y, length, thin)
    };
    fill(dc, &r, color);
}
