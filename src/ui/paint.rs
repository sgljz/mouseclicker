//! 绘制工具：GDI+ 圆角/椭圆（抗锯齿，对应 C# 的 GraphicsPath + SmoothingMode）
//! 与 GDI 文本/字体（对应 C# 的 TextRenderer.DrawText）。

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, DrawTextW, SelectObject, SetBkMode, SetTextColor, HDC, HFONT, HGDIOBJ,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipClosePathFigure, GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDrawPath, GdipFillEllipseI, GdipFillPath, GdipSetSmoothingMode, GdiplusShutdown,
    GdiplusStartup, GdiplusStartupInput, FillModeAlternate, GpBrush, GpGraphics, GpPath, GpPen,
    GpSolidFill, SmoothingModeAntiAlias, UnitPixel,
};

use crate::platform::wide;

const FONT_FACE: &str = "Microsoft YaHei UI";

pub const DT_LEFT: u32 = 0x0000;
pub const DT_CENTER: u32 = 0x0001;
pub const DT_RIGHT: u32 = 0x0002;
pub const DT_VCENTER: u32 = 0x0004;
pub const DT_WORDBREAK: u32 = 0x0010;
pub const DT_SINGLELINE: u32 = 0x0020;
pub const DT_NOPREFIX: u32 = 0x0800;
pub const DT_END_ELLIPSIS: u32 = 0x8000;

/// GDI+ 生命周期（进程内启动一次）
pub struct GdiPlusSession {
    token: usize,
}

impl GdiPlusSession {
    pub fn start() -> Option<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token: usize = 0;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if status == 0 {
            Some(GdiPlusSession { token })
        } else {
            None
        }
    }
}

impl Drop for GdiPlusSession {
    fn drop(&mut self) {
        unsafe {
            GdiplusShutdown(self.token);
        }
    }
}

/// 按磅值与 DPI 创建“Microsoft YaHei UI”字体（正文字重 400 / 粗体 700）
pub fn create_font(dpi: i32, pt: f32, bold: bool) -> HFONT {
    let height = -((pt * dpi as f32 / 72.0).round() as i32);
    let face = wide(FONT_FACE);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0, // OUT_DEFAULT_PRECIS
            0, // CLIP_DEFAULT_PRECIS
            5, // CLEARTYPE_QUALITY
            0, // DEFAULT_PITCH | FF_DONTCARE
            face.as_ptr(),
        )
    }
}

/// GDI 文本绘制（单行/换行、对齐由 format 决定）
pub fn draw_text(hdc: HDC, rect: &mut RECT, text: &str, font: HFONT, color: COLORREF, format: u32) {
    if text.is_empty() {
        return;
    }
    unsafe {
        let old = SelectObject(hdc, font as HGDIOBJ);
        SetBkMode(hdc, 1); // TRANSPARENT
        SetTextColor(hdc, color);
        let w = wide(text);
        DrawTextW(hdc, w.as_ptr(), -1, rect, format);
        SelectObject(hdc, old);
    }
}

pub unsafe fn gp_from_hdc(hdc: HDC) -> *mut GpGraphics {
    let mut gp: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(hdc, &mut gp) == 0 && !gp.is_null() {
        GdipSetSmoothingMode(gp, SmoothingModeAntiAlias);
    }
    gp
}

pub unsafe fn gp_delete(gp: *mut GpGraphics) {
    if !gp.is_null() {
        GdipDeleteGraphics(gp);
    }
}

/// 圆角矩形填充 + 可选 1px 描边（对应 Ui.RoundRect + FillPath/DrawPath）。
/// 传入的 RECT 按 GDI+ 习惯使用闭区间（right/bottom 为最后一个像素）。
pub unsafe fn round_rect(gp: *mut GpGraphics, r: &RECT, radius: i32, fill_argb: u32, border_argb: Option<u32>) {
    let w = r.right - r.left + 1;
    let h = r.bottom - r.top + 1;
    if gp.is_null() || w <= 0 || h <= 0 {
        return;
    }

    let d = (radius * 2) as f32;
    let (x, y) = (r.left as f32, r.top as f32);
    let (wf, hf) = (w as f32, h as f32);
    let mut path: *mut GpPath = null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path) != 0 || path.is_null() {
        return;
    }

    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + wf - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + wf - d, y + hf - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + hf - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);

    let mut brush: *mut GpSolidFill = null_mut();
    if GdipCreateSolidFill(fill_argb, &mut brush) == 0 && !brush.is_null() {
        GdipFillPath(gp, brush as *mut GpBrush, path);
        GdipDeleteBrush(brush as *mut GpBrush);
    }

    if let Some(bc) = border_argb {
        let mut pen: *mut GpPen = null_mut();
        if GdipCreatePen1(bc, 1.0, UnitPixel, &mut pen) == 0 && !pen.is_null() {
            GdipDrawPath(gp, pen, path);
            GdipDeletePen(pen);
        }
    }

    GdipDeletePath(path);
}

pub unsafe fn fill_ellipse(gp: *mut GpGraphics, x: i32, y: i32, w: i32, h: i32, color_argb: u32) {
    if gp.is_null() {
        return;
    }
    let mut brush: *mut GpSolidFill = null_mut();
    if GdipCreateSolidFill(color_argb, &mut brush) == 0 && !brush.is_null() {
        GdipFillEllipseI(gp, brush as *mut GpBrush, x, y, w, h);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}
