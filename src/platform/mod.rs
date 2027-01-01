//! Win32 平台小工具：UTF-16 转换、消息框、剪贴板、提权、DPI、控制台输出、单实例。

pub mod icon;
pub mod registry;
pub mod visual;

use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION};
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetConsoleOutputCP, WriteConsoleW, ATTACH_PARENT_PROCESS,
    STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcessToken,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetProcessDpiAwareness, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, SetProcessDPIAware, SW_SHOWNORMAL,
};

pub type Hwnd = HWND;

/// UTF-8 → 以 NUL 结尾的 UTF-16 宽字符串
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// UTF-16 缓冲区（以 NUL 或长度截止）→ String
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn hwnd_is_valid(h: HWND) -> bool {
    !h.is_null()
}

// ---------------- 消息框 ----------------

pub fn message_box(hwnd: HWND, text: &str, caption: &str, flags: u32) -> i32 {
    let t = wide(text);
    let c = wide(caption);
    unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), flags) }
}

// ---------------- 提权 ----------------

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x0008 /* TOKEN_QUERY */, &mut token) == 0 {
            return false;
        }

        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);

        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// 以管理员身份重新启动自身（ShellExecuteW "runas"）。成功返回 true。
pub fn restart_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    unsafe {
        let r = ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        (r as isize) > 32
    }
}

// ---------------- 剪贴板 ----------------

pub fn clipboard_set_text(text: &str) {
    let _ = std::panic::catch_unwind(|| unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return;
        }
        EmptyClipboard();

        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = units.len() * 2;
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !hmem.is_null() {
            let dst = GlobalLock(hmem) as *mut u16;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
                GlobalUnlock(hmem);
            }
            // 13 = CF_UNICODETEXT
            if SetClipboardData(13, hmem).is_null() {
                // 失败时所有权仍归我们，此处不额外释放以避免重复释放风险
            }
        }
        CloseClipboard();
    });
}

// ---------------- DPI ----------------

/// 声明系统 DPI 感知（等价于原清单里的 <dpiAware>true</dpiAware>）。
/// 清单未能嵌入时作为兜底；已由清单声明时重复调用无副作用。
pub fn enable_dpi_awareness() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE) == 0 {
            SetProcessDPIAware();
        }
    }
}

pub fn system_dpi() -> i32 {
    unsafe {
        let d = GetDpiForSystem();
        if d > 0 {
            return d as i32;
        }
        let hdc = GetDC(null_mut());
        let dpi = GetDeviceCaps(hdc, LOGPIXELSX as i32);
        ReleaseDC(null_mut(), hdc);
        if dpi > 0 {
            dpi
        } else {
            96
        }
    }
}

pub fn dpi_awareness_desc() -> &'static str {
    unsafe {
        let mut awareness: i32 = 0;
        if GetProcessDpiAwareness(null_mut(), &mut awareness) == 0 {
            return match awareness {
                2 => "Per-Monitor 感知",
                1 => "System DPI 感知",
                _ => "DPI 不感知",
            };
        }
    }
    "未声明 DPI 感知"
}

// ---------------- 控制台输出（--selftest / 自检版） ----------------

pub const ATTACH_PARENT: u32 = ATTACH_PARENT_PROCESS;

pub fn attach_parent_console() -> bool {
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 }
}

pub fn set_utf8_console_output() {
    unsafe {
        SetConsoleOutputCP(65001);
    }
}

/// 写一行到控制台：优先 WriteConsoleW（不受代码页影响），输出被重定向时退回标准输出。
pub fn console_write(s: &str) {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            let units: Vec<u16> = s.encode_utf16().collect();
            let mut written: u32 = 0;
            if WriteConsoleW(
                h,
                units.as_ptr(),
                units.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            ) != 0
            {
                return;
            }
        }
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(s.as_bytes());
    let _ = std::io::stdout().flush();
}

// ---------------- 单实例 ----------------

pub struct SingleInstance {
    handle: HANDLE,
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                CloseHandle(self.handle);
            }
        }
    }
}

/// 获取命名互斥锁；已存在同名实例时返回 None。
pub fn acquire_single_instance(name: &str) -> Option<SingleInstance> {
    let wname = wide(name);
    unsafe {
        let handle = CreateMutexW(null_mut(), 1, wname.as_ptr());
        if handle.is_null() {
            return None;
        }
        let err = GetLastError();
        if err == 183 /* ERROR_ALREADY_EXISTS */ {
            CloseHandle(handle);
            return None;
        }
        Some(SingleInstance { handle })
    }
}
