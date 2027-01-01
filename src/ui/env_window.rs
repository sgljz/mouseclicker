//! 运行环境窗口（模态）：展示环境检测项，可复制信息，Esc 或「关闭」退出。
//! 对应原 C# 版 EnvForm；界面全部自绘（与原 WinForms 布局、配色、文案一致，
//! 仅把“.NET Framework”行改为“运行库”说明）。

use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use windows_sys::Win32::Foundation as fnd;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi as gdi;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse as kb;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;
use windows_sys::Win32::UI::Controls as ctl;

use crate::env_report::EnvItem;
use crate::platform;
use crate::ui::paint;
use crate::ui::palette as pal;

const LOGICAL_WIDTH: i32 = 730;
const TOP: i32 = 90;
const ROW_H: i32 = 30;

static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

struct EnvState {
    hwnd: fnd::HWND,
    items: Vec<EnvItem>,
    scale: f64,
    logical_height: i32,
    f_title: gdi::HFONT,
    f_sub: gdi::HFONT,
    f_base: gdi::HFONT,
    f_bold9: gdi::HFONT,
    hbrush_bg: gdi::HBRUSH,
    hbrush_white: gdi::HBRUSH,
    hover_btn: i32,
    down_btn: i32,
}

impl EnvState {
    fn new(items: Vec<EnvItem>, dpi: i32) -> Self {
        let logical_height = TOP + items.len() as i32 * ROW_H + 76;
        let f_title = paint::create_font(dpi, 15.0, true);
        let f_sub = paint::create_font(dpi, 8.5, false);
        let f_base = paint::create_font(dpi, 9.0, false);
        let f_bold9 = paint::create_font(dpi, 9.0, true);
        let hbrush_bg = unsafe { gdi::CreateSolidBrush(pal::colorref(pal::BG)) };
        let hbrush_white = unsafe { gdi::CreateSolidBrush(pal::colorref(pal::WHITE)) };
        EnvState {
            hwnd: null_mut(),
            items,
            scale: dpi as f64 / 96.0,
            logical_height,
            f_title,
            f_sub,
            f_base,
            f_bold9,
            hbrush_bg,
            hbrush_white,
            hover_btn: 0,
            down_btn: 0,
        }
    }

    fn s(&self, v: i32) -> i32 {
        (v as f64 * self.scale).round() as i32
    }

    fn rc(&self, left: i32, top: i32, w: i32, h: i32) -> fnd::RECT {
        let l = self.s(left);
        let t = self.s(top);
        fnd::RECT {
            left: l,
            top: t,
            right: l + self.s(w) - 1,
            bottom: t + self.s(h) - 1,
        }
    }

    fn copy_rect(&self) -> fnd::RECT {
        self.rc(
            LOGICAL_WIDTH - 24 - 96 - 10 - 96,
            self.logical_height - 54,
            96,
            36,
        )
    }

    fn close_rect(&self) -> fnd::RECT {
        self.rc(LOGICAL_WIDTH - 24 - 96, self.logical_height - 54, 96, 36)
    }

    fn on_paint(&self) {
        unsafe {
            let mut ps: gdi::PAINTSTRUCT = std::mem::zeroed();
            let hdc = gdi::BeginPaint(self.hwnd, &mut ps);
            if hdc.is_null() {
                gdi::EndPaint(self.hwnd, &ps);
                return;
            }

            let mut cr = fnd::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            wm::GetClientRect(self.hwnd, &mut cr);
            let w = cr.right;
            let h = cr.bottom;

            let mem = gdi::CreateCompatibleDC(hdc);
            let bmp = gdi::CreateCompatibleBitmap(hdc, w, h);
            let old_bmp = gdi::SelectObject(mem, bmp as gdi::HGDIOBJ);

            gdi::FillRect(mem, &cr, self.hbrush_bg);

            // 圆角按钮（GDI+）
            let gp = paint::gp_from_hdc(mem);
            let copy = self.copy_rect();
            let close = self.close_rect();

            let copy_fill = if self.down_btn == 1 {
                pal::GRAY_DOWN
            } else if self.hover_btn == 1 {
                pal::GRAY_HOVER
            } else {
                pal::GRAY_FILL
            };
            paint::round_rect(
                gp,
                &copy,
                self.s(10),
                pal::argb(copy_fill),
                Some(pal::argb(pal::BORDER)),
            );

            let close_fill = if self.down_btn == 2 {
                pal::ACCENT_DOWN
            } else if self.hover_btn == 2 {
                pal::ACCENT_HOVER
            } else {
                pal::ACCENT
            };
            paint::round_rect(gp, &close, self.s(10), pal::argb(close_fill), None);
            paint::gp_delete(gp);

            let single = paint::DT_SINGLELINE | paint::DT_VCENTER | paint::DT_NOPREFIX;

            let mut r = self.rc(24, 18, 300, 32);
            paint::draw_text(
                mem,
                &mut r,
                "运行环境",
                self.f_title,
                pal::colorref(pal::TEXT),
                paint::DT_LEFT | single,
            );

            let mut r = self.rc(24, 54, LOGICAL_WIDTH - 48, 22);
            paint::draw_text(
                mem,
                &mut r,
                "Windows 10 及以上 · Rust 静态链接运行库（无需安装）· 建议管理员权限",
                self.f_sub,
                pal::colorref(pal::TEXT_SOFT),
                paint::DT_LEFT | single,
            );

            for (i, item) in self.items.iter().enumerate() {
                let y = TOP + i as i32 * ROW_H;
                let mut r = self.rc(24, y, 116, 24);
                paint::draw_text(
                    mem,
                    &mut r,
                    &item.label,
                    self.f_base,
                    pal::colorref(pal::TEXT_SOFT),
                    paint::DT_LEFT | single,
                );

                let mut r = self.rc(24 + 122, y, LOGICAL_WIDTH - 48 - 122, 24);
                paint::draw_text(
                    mem,
                    &mut r,
                    &item.value,
                    if item.warn { self.f_bold9 } else { self.f_base },
                    pal::colorref(if item.warn { pal::NOTE } else { pal::TEXT }),
                    paint::DT_LEFT | single | paint::DT_END_ELLIPSIS,
                );
            }

            let mut r = copy;
            paint::draw_text(
                mem,
                &mut r,
                "复制信息",
                self.f_bold9,
                pal::colorref(pal::TEXT),
                paint::DT_CENTER | single,
            );

            let mut r = close;
            paint::draw_text(
                mem,
                &mut r,
                "关闭",
                self.f_bold9,
                pal::colorref(pal::WHITE),
                paint::DT_CENTER | single,
            );

            gdi::BitBlt(hdc, 0, 0, w, h, mem, 0, 0, gdi::SRCCOPY);
            gdi::SelectObject(mem, old_bmp);
            gdi::DeleteObject(bmp as gdi::HGDIOBJ);
            gdi::DeleteDC(mem);
            gdi::EndPaint(self.hwnd, &ps);
        }
    }

    fn copy_info(&self) {
        let mut sb = String::new();
        for it in &self.items {
            sb.push_str(&format!("{}：{}\r\n", it.label, it.value));
        }
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        sb.push_str(&format!("程序：{exe}\r\n"));
        platform::clipboard_set_text(&sb);
    }

    fn update_hover(&mut self, x: i32, y: i32) {
        // 防御：paint 阶段的坐标换算与 RECT 同源
        let mut hb = 0;
        if rect_contains(&self.copy_rect(), x, y) {
            hb = 1;
        }
        if rect_contains(&self.close_rect(), x, y) {
            hb = 2;
        }
        if hb != self.hover_btn {
            self.hover_btn = hb;
            unsafe {
                gdi::InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            wm::WM_ERASEBKGND => Some(1),
            wm::WM_PAINT => {
                self.on_paint();
                Some(0)
            }
            wm::WM_KEYDOWN => {
                if wparam as u32 == kb::VK_ESCAPE as u32 {
                    unsafe {
                        wm::DestroyWindow(self.hwnd);
                    }
                    Some(0)
                } else {
                    None
                }
            }
            wm::WM_CLOSE => {
                unsafe {
                    wm::DestroyWindow(self.hwnd);
                }
                Some(0)
            }
            wm::WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                self.update_hover(x, y);
                unsafe {
                    let mut tme = kb::TRACKMOUSEEVENT {
                        cbSize: size_of::<kb::TRACKMOUSEEVENT>() as u32,
                        dwFlags: kb::TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    kb::TrackMouseEvent(&mut tme);
                }
                None
            }
            ctl::WM_MOUSELEAVE => {
                if self.hover_btn != 0 {
                    self.hover_btn = 0;
                    unsafe {
                        gdi::InvalidateRect(self.hwnd, null(), 0);
                    }
                }
                None
            }
            wm::WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                self.update_hover(x, y);
                if self.hover_btn != 0 {
                    self.down_btn = self.hover_btn;
                    unsafe {
                        kb::SetCapture(self.hwnd);
                        gdi::InvalidateRect(self.hwnd, null(), 0);
                    }
                }
                Some(0)
            }
            wm::WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                unsafe {
                    kb::ReleaseCapture();
                }
                let b = self.down_btn;
                self.down_btn = 0;
                self.update_hover(x, y);
                unsafe {
                    gdi::InvalidateRect(self.hwnd, null(), 0);
                }
                if b == 1 && self.hover_btn == 1 {
                    self.copy_info();
                } else if b == 2 && self.hover_btn == 2 {
                    unsafe {
                        wm::DestroyWindow(self.hwnd);
                    }
                }
                Some(0)
            }
            wm::WM_SETCURSOR => {
                if (lparam & 0xFFFF) as u32 == wm::HTCLIENT as u32 && self.hover_btn != 0 {
                    unsafe {
                        let hand = wm::LoadCursorW(null_mut(), wm::IDC_HAND);
                        wm::SetCursor(hand);
                    }
                    Some(1)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

impl Drop for EnvState {
    fn drop(&mut self) {
        unsafe {
            for f in [self.f_title, self.f_sub, self.f_base, self.f_bold9] {
                if !f.is_null() {
                    gdi::DeleteObject(f as gdi::HGDIOBJ);
                }
            }
            for b in [self.hbrush_bg, self.hbrush_white] {
                if !b.is_null() {
                    gdi::DeleteObject(b as gdi::HGDIOBJ);
                }
            }
        }
    }
}

fn rect_contains(r: &fnd::RECT, x: i32, y: i32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

unsafe extern "system" fn env_wndproc(
    hwnd: fnd::HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        let st = cs.lpCreateParams as *mut EnvState;
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, st as isize);
        if !st.is_null() {
            (*st).hwnd = hwnd;
        }
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut EnvState;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        st.handle_message(msg, wparam, lparam)
    }));
    match result {
        Ok(Some(v)) => v,
        _ => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 以模态方式显示运行环境窗口（禁用属主窗口，消息循环仍在当前线程）。
pub fn show(owner: fnd::HWND, dpi: i32, items: Vec<EnvItem>) {
    unsafe {
        let hinst = GetModuleHandleW(null());

        if !CLASS_REGISTERED.swap(true, SeqCst) {
            let cls = platform::wide("MouseClickerEnvWnd");
            let wc = wm::WNDCLASSEXW {
                cbSize: size_of::<wm::WNDCLASSEXW>() as u32,
                style: wm::CS_HREDRAW | wm::CS_VREDRAW,
                lpfnWndProc: Some(env_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: crate::platform::icon::load_app_icon(32),
                hCursor: wm::LoadCursorW(null_mut(), wm::IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: crate::platform::icon::load_app_icon(16),
            };
            wm::RegisterClassExW(&wc);
        }

        let state = Box::new(EnvState::new(items, dpi));
        let logical_h = state.logical_height;
        let scale = state.scale;
        let state_ptr = Box::into_raw(state);

        let style = wm::WS_CAPTION | wm::WS_SYSMENU;
        let mut rc = fnd::RECT {
            left: 0,
            top: 0,
            right: (LOGICAL_WIDTH as f64 * scale).round() as i32,
            bottom: (logical_h as f64 * scale).round() as i32,
        };
        wm::AdjustWindowRectEx(&mut rc, style, 0, 0);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;

        let mut orc = fnd::RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        wm::GetWindowRect(owner, &mut orc);
        let x = orc.left + ((orc.right - orc.left) - w) / 2;
        let y = orc.top + ((orc.bottom - orc.top) - h) / 2;

        let cls = platform::wide("MouseClickerEnvWnd");
        let title = platform::wide("运行环境");
        let hwnd = wm::CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            owner,
            null_mut(),
            hinst,
            state_ptr as *const _,
        );

        if hwnd.is_null() {
            drop(Box::from_raw(state_ptr));
            return;
        }

        (*state_ptr).hwnd = hwnd;
        kb::EnableWindow(owner, 0);
        wm::ShowWindow(hwnd, wm::SW_SHOWNORMAL);
        gdi::UpdateWindow(hwnd);
        wm::SetForegroundWindow(hwnd);
        kb::SetFocus(hwnd);

        let mut msg: wm::MSG = std::mem::zeroed();
        while wm::IsWindow(hwnd) != 0 {
            let r = wm::GetMessageW(&mut msg, null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            wm::TranslateMessage(&msg);
            wm::DispatchMessageW(&msg);
        }

        if wm::IsWindow(hwnd) != 0 {
            wm::DestroyWindow(hwnd);
        }
        kb::EnableWindow(owner, 1);
        wm::SetForegroundWindow(owner);

        drop(Box::from_raw(state_ptr));
    }
}
