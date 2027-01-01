//! 主窗口：界面绘制、消息处理、热键录制、托盘、启停控制。

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};

use windows_sys::Win32::Foundation as fnd;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi as gdi;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls as ctl;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as kb;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::config::{AppConfig, SideTrigger, MOD_ALT, MOD_CONTROL, MOD_SHIFT};
use crate::core::engine::ClickEngine;
use crate::core::hook::MouseHook;
use crate::env_report;
use crate::hotkey_text;
use crate::platform;
use crate::sound;
use crate::ui::env_window;
use crate::ui::paint::{self, GdiPlusSession};
use crate::ui::palette as pal;

const ID_EDIT_START: usize = 101;
const ID_EDIT_STOP: usize = 102;
const ID_EDIT_INTERVAL: usize = 103;
const ID_COMBO_TRIGGER: usize = 104;
const ID_CHK_BLOCK: usize = 105;
const ID_CHK_SOUND: usize = 106;

const TIMER_UI: usize = 1;
const HOTKEY_START_ID: i32 = 0xA51;
const HOTKEY_STOP_ID: i32 = 0xA52;
const WM_TRAY: u32 = wm::WM_APP + 1;

const MENU_START: usize = 1001;
const MENU_STOP: usize = 1002;
const MENU_SHOW: usize = 1003;
const MENU_ENV: usize = 1004;
const MENU_EXIT: usize = 1005;

const WINDOW_W: i32 = 460;
const WINDOW_H: i32 = 470;

static APP_PTR: AtomicPtr<AppState> = AtomicPtr::new(null_mut());

unsafe fn app() -> &'static mut AppState {
    &mut *APP_PTR.load(SeqCst)
}

// ---------------------------------------------------------------------------
// 子控件子类化（热键录制框 / 间隔输入框）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    HotkeyStart,
    HotkeyStop,
    Interval,
}

struct EditSubclass {
    kind: EditKind,
    old_proc: isize,
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut EditSubclass;
    if ptr.is_null() {
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = &*ptr;

    match msg {
        wm::WM_LBUTTONDOWN => {
            if data.kind != EditKind::Interval {
                kb::SetFocus(hwnd);
                let is_start = data.kind == EditKind::HotkeyStart;
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    app().begin_recording(is_start);
                }));
                let _ = ok;
                return 0;
            }
        }
        wm::WM_SETCURSOR => {
            if data.kind != EditKind::Interval {
                let hand = wm::LoadCursorW(null_mut(), wm::IDC_HAND);
                wm::SetCursor(hand);
                return 1;
            }
        }
        wm::WM_KEYDOWN => {
            if data.kind == EditKind::Interval {
                let vk = wparam as u32;
                if vk == kb::VK_RETURN as u32 || vk == kb::VK_ESCAPE as u32 {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let st = app();
                        st.apply_interval_from_box(true);
                        kb::SetFocus(st.combo);
                    }));
                    return 0;
                }
            }
        }
        wm::WM_CHAR => {
            if data.kind == EditKind::Interval {
                let ch = wparam as u32;
                if ch >= 32 && !(0x30..=0x39).contains(&ch) {
                    return 0;
                }
            }
        }
        wm::WM_KILLFOCUS => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let st = app();
                match data.kind {
                    EditKind::HotkeyStart | EditKind::HotkeyStop => st.end_recording(),
                    EditKind::Interval => st.apply_interval_from_box(true),
                }
            }));
        }
        wm::WM_NCDESTROY => {
            let p = wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, 0);
            if p != 0 {
                drop(Box::from_raw(p as *mut EditSubclass));
            }
        }
        _ => {}
    }

    let old: wm::WNDPROC = std::mem::transmute(data.old_proc);
    match old {
        Some(f) => f(hwnd, msg, wparam, lparam),
        None => wm::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn subclass_edit(hwnd: HWND, kind: EditKind) {
    unsafe {
        let old = wm::GetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC);
        let data = Box::into_raw(Box::new(EditSubclass {
            kind,
            old_proc: old,
        }));
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, data as isize);
        let proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = edit_subclass_proc;
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, proc as usize as isize);
    }
}

// ---------------------------------------------------------------------------
// 控件小工具
// ---------------------------------------------------------------------------

unsafe fn set_text(hwnd: HWND, s: &str) {
    let w = platform::wide(s);
    wm::SetWindowTextW(hwnd, w.as_ptr());
}

unsafe fn get_text(hwnd: HWND) -> String {
    let len = wm::GetWindowTextLengthW(hwnd).max(0) as usize;
    let mut buf = vec![0u16; len + 1];
    let n = wm::GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(len)])
}

fn rect_contains(r: &fnd::RECT, x: i32, y: i32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn signed_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam & 0xFFFF) as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn copy_wide_buf(buf: &mut [u16], s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    let n = units.len().min(buf.len().saturating_sub(1));
    buf[..n].copy_from_slice(&units[..n]);
    buf[n] = 0;
}

// ---------------------------------------------------------------------------
// 应用状态
// ---------------------------------------------------------------------------

pub struct AppState {
    pub hwnd: HWND,
    pub hinstance: fnd::HINSTANCE,
    dpi: i32,
    scale: f64,

    cfg: AppConfig,
    hook: MouseHook,
    engine: ClickEngine,

    hicon: wm::HICON,
    hicon_small: wm::HICON,
    hcursor_hand: wm::HCURSOR,
    hbrush_bg: gdi::HBRUSH,
    hbrush_white: gdi::HBRUSH,
    hbrush_record: gdi::HBRUSH,
    f_title: gdi::HFONT,
    f_sub: gdi::HFONT,
    f_base: gdi::HFONT,
    f_bold9: gdi::HFONT,
    f_bold10: gdi::HFONT,
    f_input10: gdi::HFONT,

    edit_start: HWND,
    edit_stop: HWND,
    edit_interval: HWND,
    combo: HWND,
    chk_block: HWND,
    chk_sound: HWND,

    start_ok: bool,
    stop_ok: bool,
    recording: bool,
    recording_is_start: bool,
    recording_box: i32,
    loading: bool,
    really_exit: bool,
    balloon_shown: bool,
    last_failed_shown: i32,
    last_reported_error: Option<String>,

    hint_text: String,
    hint_warn: bool,
    count_text: String,
    pill_active: bool,
    pill_caption: String,
    env_summary: String,
    btn_start_text: String,
    btn_stop_text: String,

    hover_btn: i32,
    down_btn: i32,
    hover_link: bool,
    down_link: bool,

    tray_added: bool,
    timer_set: bool,
}

impl AppState {
    fn new(dpi: i32) -> Self {
        let hook = MouseHook::new();
        let engine = ClickEngine::new(&hook);

        let hicon = platform::icon::load_app_icon(32);
        let hicon_small = platform::icon::load_app_icon(16);
        let hcursor_hand = unsafe { wm::LoadCursorW(null_mut(), wm::IDC_HAND) };

        let hbrush_bg = unsafe { gdi::CreateSolidBrush(pal::colorref(pal::BG)) };
        let hbrush_white = unsafe { gdi::CreateSolidBrush(pal::colorref(pal::WHITE)) };
        let hbrush_record = unsafe { gdi::CreateSolidBrush(pal::colorref(pal::RECORD_BG)) };

        let f_title = paint::create_font(dpi, 17.0, true);
        let f_sub = paint::create_font(dpi, 8.5, false);
        let f_base = paint::create_font(dpi, 9.0, false);
        let f_bold9 = paint::create_font(dpi, 9.0, true);
        let f_bold10 = paint::create_font(dpi, 10.0, true);
        let f_input10 = paint::create_font(dpi, 10.0, false);

        AppState {
            hwnd: null_mut(),
            hinstance: null_mut(),
            dpi,
            scale: dpi as f64 / 96.0,
            cfg: AppConfig::default_config(),
            hook,
            engine,
            hicon,
            hicon_small,
            hcursor_hand,
            hbrush_bg,
            hbrush_white,
            hbrush_record,
            f_title,
            f_sub,
            f_base,
            f_bold9,
            f_bold10,
            f_input10,
            edit_start: null_mut(),
            edit_stop: null_mut(),
            edit_interval: null_mut(),
            combo: null_mut(),
            chk_block: null_mut(),
            chk_sound: null_mut(),
            start_ok: false,
            stop_ok: false,
            recording: false,
            recording_is_start: false,
            recording_box: 0,
            loading: true,
            really_exit: false,
            balloon_shown: false,
            last_failed_shown: 0,
            last_reported_error: None,
            hint_text: String::new(),
            hint_warn: false,
            count_text: "已连点 0 次".to_string(),
            pill_active: false,
            pill_caption: "已停用".to_string(),
            env_summary: String::new(),
            btn_start_text: "启用 (F8)".to_string(),
            btn_stop_text: "已停用".to_string(),
            hover_btn: 0,
            down_btn: 0,
            hover_link: false,
            down_link: false,
            tray_added: false,
            timer_set: false,
        }
    }

    fn s(&self, v: i32) -> i32 {
        (v as f64 * self.scale).round() as i32
    }

    /// 把 96 DPI 设计坐标（left, top, width, height）换算成随 DPI 缩放后的 RECT（闭区间）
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

    fn btn_start_rect(&self) -> fnd::RECT {
        self.rc(16, 300, 210, 44)
    }
    fn btn_stop_rect(&self) -> fnd::RECT {
        self.rc(232, 300, 210, 44)
    }
    fn link_rect(&self) -> fnd::RECT {
        self.rc(WINDOW_W - 110, 434, 90, 22)
    }

    fn invalidate(&self) {
        unsafe {
            gdi::InvalidateRect(self.hwnd, null(), 0);
        }
    }

    // ---------------- 窗口创建 ----------------

    fn create_window(&mut self) {
        unsafe {
            let hinst = GetModuleHandleW(null());
            self.hinstance = hinst;

            let cls = platform::wide("MouseClickerMainWnd");
            let wc = wm::WNDCLASSEXW {
                cbSize: size_of::<wm::WNDCLASSEXW>() as u32,
                style: wm::CS_HREDRAW | wm::CS_VREDRAW,
                lpfnWndProc: Some(main_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: self.hicon,
                hCursor: wm::LoadCursorW(null_mut(), wm::IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: self.hicon_small,
            };
            wm::RegisterClassExW(&wc);

            let style = wm::WS_CAPTION
                | wm::WS_SYSMENU
                | wm::WS_MINIMIZEBOX
                | wm::WS_CLIPCHILDREN;
            let mut rc = fnd::RECT {
                left: 0,
                top: 0,
                right: self.s(WINDOW_W),
                bottom: self.s(WINDOW_H),
            };
            wm::AdjustWindowRectEx(&mut rc, style, 0, 0);
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            let sw = wm::GetSystemMetrics(0); // SM_CXSCREEN
            let sh = wm::GetSystemMetrics(1); // SM_CYSCREEN
            let x = (sw - w) / 2;
            let y = (sh - h) / 2;

            let title = platform::wide("鼠标连点器-Rust");
            let hwnd = wm::CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                style,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                hinst,
                self as *mut AppState as *const c_void,
            );
            self.hwnd = hwnd;
            self.create_controls();
        }
    }

    fn mk_child(
        &self,
        class: &str,
        text: &str,
        style: u32,
        ex_style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
        font: gdi::HFONT,
    ) -> HWND {
        unsafe {
            let cls = platform::wide(class);
            let txt = platform::wide(text);
            let hwnd = wm::CreateWindowExW(
                ex_style,
                cls.as_ptr(),
                txt.as_ptr(),
                style | wm::WS_CHILD | wm::WS_VISIBLE,
                self.s(x),
                self.s(y),
                self.s(w),
                self.s(h),
                self.hwnd,
                id as usize as *mut c_void,
                self.hinstance,
                null(),
            );
            if !font.is_null() && !hwnd.is_null() {
                wm::SendMessageW(hwnd, wm::WM_SETFONT, font as usize, 1);
            }
            hwnd
        }
    }

    fn create_controls(&mut self) {
        let edit_style = (wm::ES_CENTER as u32) | (wm::ES_READONLY as u32) | wm::WS_BORDER;
        self.edit_start = self.mk_child(
            "EDIT", "", edit_style, 0,
            108, 102, 190, 30, ID_EDIT_START, self.f_bold10,
        );
        self.edit_stop = self.mk_child(
            "EDIT", "", edit_style, 0,
            108, 146, 190, 30, ID_EDIT_STOP, self.f_bold10,
        );
        subclass_edit(self.edit_start, EditKind::HotkeyStart);
        subclass_edit(self.edit_stop, EditKind::HotkeyStop);

        let combo_style = (wm::CBS_DROPDOWNLIST as u32) | wm::WS_VSCROLL;
        self.combo = self.mk_child(
            "COMBOBOX", "", combo_style, 0,
            108, 190, 190, 140, ID_COMBO_TRIGGER, self.f_base,
        );
        for (idx, item) in ["任一侧键", "后退键（XBUTTON1）", "前进键（XBUTTON2）"].iter().enumerate() {
            let w = platform::wide(item);
            unsafe {
                wm::SendMessageW(self.combo, wm::CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let _ = idx;
        }

        let interval_style = (wm::ES_CENTER as u32) | (wm::ES_NUMBER as u32) | wm::WS_BORDER;
        self.edit_interval = self.mk_child(
            "EDIT", "", interval_style, 0,
            108, 234, 90, 30, ID_EDIT_INTERVAL, self.f_input10,
        );
        unsafe {
            wm::SendMessageW(self.edit_interval, ctl::EM_SETLIMITTEXT, 5, 0);
        }
        subclass_edit(self.edit_interval, EditKind::Interval);

        self.chk_block = self.mk_child(
            "BUTTON", "拦截侧键", wm::BS_AUTOCHECKBOX as u32, 0,
            304, 190, 146, 26, ID_CHK_BLOCK, self.f_base,
        );
        self.chk_sound = self.mk_child(
            "BUTTON", "提示音", wm::BS_AUTOCHECKBOX as u32, 0,
            304, 238, 120, 26, ID_CHK_SOUND, self.f_base,
        );
    }

    // ---------------- 生命周期 ----------------

    fn on_load(&mut self) {
        self.cfg = AppConfig::load();

        self.loading = true;
        unsafe {
            set_text(self.edit_start, &hotkey_text::text(self.cfg.start_mod, self.cfg.start_vk));
            set_text(self.edit_stop, &hotkey_text::text(self.cfg.stop_mod, self.cfg.stop_vk));
            set_text(self.edit_interval, &self.cfg.interval.to_string());
            wm::SendMessageW(
                self.combo,
                wm::CB_SETCURSEL,
                self.cfg.trigger as usize,
                0,
            );
            wm::SendMessageW(
                self.chk_block,
                wm::BM_SETCHECK,
                if self.cfg.block_side { ctl::BST_CHECKED as usize } else { 0 },
                0,
            );
            wm::SendMessageW(
                self.chk_sound,
                wm::BM_SETCHECK,
                if self.cfg.sound { ctl::BST_CHECKED as usize } else { 0 },
                0,
            );
        }
        self.loading = false;

        self.engine.set_interval(self.cfg.interval);

        self.setup_tray();
        self.register_both();

        // 全局鼠标钩子在程序启动时即安装（默认只监听不动作，不影响正常使用）
        let hook_ok = self.hook.start();
        self.apply_hook_config();

        self.update_run_ui();
        self.refresh_status();
        self.update_env_summary();
        self.check_environment(hook_ok);

        unsafe {
            wm::SetTimer(self.hwnd, TIMER_UI, 150, None);
            wm::SendMessageW(self.edit_interval, ctl::EM_SETSEL, 0, 0);
        }
        self.timer_set = true;
    }

    fn cleanup(&mut self) {
        let _ = self.engine.stop();
        self.hook.dispose();
        unsafe {
            if self.tray_added {
                self.tray_remove();
            }
            if self.timer_set && !self.hwnd.is_null() {
                wm::KillTimer(self.hwnd, TIMER_UI);
                self.timer_set = false;
            }
            sound::dispose();
            for f in [
                self.f_title,
                self.f_sub,
                self.f_base,
                self.f_bold9,
                self.f_bold10,
                self.f_input10,
            ] {
                if !f.is_null() {
                    gdi::DeleteObject(f as gdi::HGDIOBJ);
                }
            }
            for b in [self.hbrush_bg, self.hbrush_white, self.hbrush_record] {
                if !b.is_null() {
                    gdi::DeleteObject(b as gdi::HGDIOBJ);
                }
            }
            if !self.hicon.is_null() {
                wm::DestroyIcon(self.hicon);
            }
            if !self.hicon_small.is_null() {
                wm::DestroyIcon(self.hicon_small);
            }
        }
    }

    // ---------------- 托盘 ----------------

    fn setup_tray(&mut self) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY;
            nid.hIcon = self.hicon;
            copy_wide_buf(&mut nid.szTip, "鼠标连点器-Rust：已停用");
            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                self.tray_added = true;
            }
        }
    }

    fn tray_set_tip(&self, tip: &str) {
        if !self.tray_added {
            return;
        }
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_TIP;
            copy_wide_buf(&mut nid.szTip, tip);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn tray_balloon(&self, title: &str, text: &str) {
        if !self.tray_added {
            return;
        }
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_INFO;
            copy_wide_buf(&mut nid.szInfoTitle, title);
            copy_wide_buf(&mut nid.szInfo, text);
            nid.dwInfoFlags = NIIF_INFO;
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn tray_remove(&mut self) {
        if !self.tray_added {
            return;
        }
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        self.tray_added = false;
    }

    fn show_tray_menu(&mut self) {
        unsafe {
            let menu = wm::CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let running = self.engine.running();

            let add = |menu: wm::HMENU, text: &str, id: usize, disabled: bool| {
                let w = platform::wide(text);
                let flags = wm::MF_STRING | if disabled { wm::MF_GRAYED } else { 0 };
                wm::AppendMenuW(menu, flags, id, w.as_ptr());
            };

            add(menu, "启用连点（F8）", MENU_START, running);
            add(menu, "停用连点（F10）", MENU_STOP, !running);
            wm::AppendMenuW(menu, wm::MF_SEPARATOR, 0, null());
            add(menu, "显示主窗口", MENU_SHOW, false);
            add(menu, "运行环境…", MENU_ENV, false);
            wm::AppendMenuW(menu, wm::MF_SEPARATOR, 0, null());
            add(menu, "退出", MENU_EXIT, false);

            let mut pt = POINT { x: 0, y: 0 };
            wm::GetCursorPos(&mut pt);
            wm::SetForegroundWindow(self.hwnd);
            let cmd = wm::TrackPopupMenu(
                menu,
                wm::TPM_RIGHTBUTTON | wm::TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            );
            wm::PostMessageW(self.hwnd, wm::WM_NULL, 0, 0);
            wm::DestroyMenu(menu);

            match cmd as usize {
                MENU_START => self.begin_run(),
                MENU_STOP => self.end_run(),
                MENU_SHOW => self.show_from_tray(),
                MENU_ENV => self.open_env_dialog(),
                MENU_EXIT => {
                    self.really_exit = true;
                    wm::DestroyWindow(self.hwnd);
                }
                _ => {}
            }
        }
    }

    fn hide_to_tray(&mut self) {
        unsafe {
            wm::ShowWindow(self.hwnd, wm::SW_HIDE);
        }
        if !self.balloon_shown {
            self.balloon_shown = true;
            self.tray_balloon("鼠标连点器-Rust", "已最小化到托盘，热键与侧键监听继续有效。");
        }
    }

    fn show_from_tray(&self) {
        unsafe {
            wm::ShowWindow(self.hwnd, wm::SW_SHOWNORMAL);
            wm::SetForegroundWindow(self.hwnd);
        }
    }

    // ---------------- 热键 ----------------

    fn register_one(&self, id: i32, modifiers: u32, vk: u32) -> bool {
        if vk == 0 {
            return false;
        }
        unsafe {
            kb::RegisterHotKey(self.hwnd, id, modifiers | kb::MOD_NOREPEAT, vk) != 0
        }
    }

    fn register_both(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            kb::UnregisterHotKey(self.hwnd, HOTKEY_START_ID);
            kb::UnregisterHotKey(self.hwnd, HOTKEY_STOP_ID);
        }

        self.start_ok = self.register_one(HOTKEY_START_ID, self.cfg.start_mod, self.cfg.start_vk);
        self.stop_ok = self.register_one(HOTKEY_STOP_ID, self.cfg.stop_mod, self.cfg.stop_vk);

        unsafe {
            gdi::InvalidateRect(self.edit_start, null(), 1);
            gdi::InvalidateRect(self.edit_stop, null(), 1);
        }
        self.update_hint();
        self.update_run_ui();
    }

    fn begin_recording(&mut self, is_start: bool) {
        if self.recording {
            return;
        }
        self.recording = true;
        self.recording_is_start = is_start;

        // 录制期间先释放全局热键，否则按键会被我们自己吞掉
        unsafe {
            kb::UnregisterHotKey(self.hwnd, HOTKEY_START_ID);
            kb::UnregisterHotKey(self.hwnd, HOTKEY_STOP_ID);
        }

        self.recording_box = if is_start { 1 } else { 2 };
        unsafe {
            gdi::InvalidateRect(self.edit_start, null(), 1);
            gdi::InvalidateRect(self.edit_stop, null(), 1);
        }
        self.show_hint(
            "请直接按下要绑定的键（F1–F24 / 字母 / 数字，可加 Ctrl、Alt、Shift）。按 Esc 取消。",
            false,
        );
    }

    fn end_recording(&mut self) {
        if !self.recording {
            return;
        }
        self.recording = false;
        self.recording_box = 0;
        unsafe {
            gdi::InvalidateRect(self.edit_start, null(), 1);
            gdi::InvalidateRect(self.edit_stop, null(), 1);
        }
        self.register_both();
    }

    /// 消息泵前置过滤：录制热键时截获键盘消息（对应 C# 的 IMessageFilter.PreFilterMessage）
    fn filter_message(&mut self, msg: &wm::MSG) -> bool {
        if !self.recording {
            return false;
        }
        if msg.message != wm::WM_KEYDOWN && msg.message != wm::WM_SYSKEYDOWN {
            return false;
        }

        let key = msg.wParam as u32;
        let modifier_vks: [u32; 11] = [
            0x11, 0x10, 0x12, 0x5B, 0x5C, 0xA2, 0xA3, 0xA0, 0xA1, 0xA4, 0xA5,
        ];
        if modifier_vks.contains(&key) {
            return false;
        }

        if key == kb::VK_ESCAPE as u32 {
            self.end_recording();
            unsafe {
                kb::SetFocus(self.combo);
            }
            return true;
        }

        self.capture_key(key);
        true
    }

    fn capture_key(&mut self, vk: u32) {
        let mut modifiers: u32 = 0;
        unsafe {
            let ctrl = (kb::GetKeyState(kb::VK_CONTROL as i32) as u16) & 0x8000 != 0;
            let alt = (kb::GetKeyState(kb::VK_MENU as i32) as u16) & 0x8000 != 0;
            let shift = (kb::GetKeyState(kb::VK_SHIFT as i32) as u16) & 0x8000 != 0;
            if ctrl {
                modifiers |= MOD_CONTROL;
            }
            if alt {
                modifiers |= MOD_ALT;
            }
            if shift {
                modifiers |= MOD_SHIFT;
            }
        }

        let allowed = (0x70..=0x87).contains(&vk)
            || (0x41..=0x5A).contains(&vk)
            || (0x30..=0x39).contains(&vk)
            || (0x60..=0x69).contains(&vk);

        if !allowed {
            self.show_hint(
                "这个键不支持。请用 F1–F24、字母、数字，可搭配 Ctrl / Alt / Shift。",
                true,
            );
            return;
        }

        let (other_mod, other_vk) = if self.recording_is_start {
            (self.cfg.stop_mod, self.cfg.stop_vk)
        } else {
            (self.cfg.start_mod, self.cfg.start_vk)
        };

        if modifiers == other_mod && vk == other_vk {
            self.show_hint("启用键和停用键不能是同一个键，请换一个。", true);
            return;
        }

        let label = hotkey_text::text(modifiers, vk);
        if self.recording_is_start {
            self.cfg.start_mod = modifiers;
            self.cfg.start_vk = vk;
            unsafe {
                set_text(self.edit_start, &label);
            }
        } else {
            self.cfg.stop_mod = modifiers;
            self.cfg.stop_vk = vk;
            unsafe {
                set_text(self.edit_stop, &label);
            }
        }

        self.cfg.save();
        self.end_recording();
        unsafe {
            kb::SetFocus(self.combo);
        }
    }

    // ---------------- 设置项 ----------------

    fn apply_hook_config(&self) {
        // 只有在连点启用状态下才真正拦截侧键，停用时绝不影响正常使用
        self.hook
            .set_config(self.cfg.trigger, self.cfg.block_side && self.engine.running());
    }

    fn on_trigger_changed(&mut self) {
        if self.loading {
            return;
        }
        let idx = unsafe { wm::SendMessageW(self.combo, wm::CB_GETCURSEL, 0, 0) } as i32;
        if !(0..=2).contains(&idx) {
            return;
        }
        self.cfg.trigger = SideTrigger::from_index(idx);
        self.cfg.save();
        self.apply_hook_config();
        self.update_hint();
    }

    fn on_interval_text_changed(&mut self) {
        if self.loading || !self.engine.running() {
            return;
        }
        let raw = unsafe { get_text(self.edit_interval) };
        if let Ok(v) = raw.trim().parse::<i32>() {
            if (AppConfig::MIN_INTERVAL..=AppConfig::MAX_INTERVAL).contains(&v) {
                self.cfg.interval = v;
                self.engine.set_interval(v);
                self.update_hint();
            }
        }
    }

    fn apply_interval_from_box(&mut self, save: bool) {
        if self.loading {
            return;
        }
        let raw = unsafe { get_text(self.edit_interval) };
        match raw.trim().parse::<i32>() {
            Ok(v) if (AppConfig::MIN_INTERVAL..=AppConfig::MAX_INTERVAL).contains(&v) => {
                self.cfg.interval = v;
                self.engine.set_interval(v);
                unsafe {
                    set_text(self.edit_interval, &v.to_string());
                }
                if save {
                    self.cfg.save();
                }
                self.update_hint();
            }
            _ => {
                let msg = format!(
                    "连点间隔要填 {} 到 {} 之间的整数（毫秒），已恢复为 {} 毫秒。",
                    AppConfig::MIN_INTERVAL,
                    AppConfig::MAX_INTERVAL,
                    self.cfg.interval
                );
                self.show_hint(&msg, true);
                unsafe {
                    set_text(self.edit_interval, &self.cfg.interval.to_string());
                }
            }
        }
    }

    fn on_block_changed(&mut self) {
        if self.loading {
            return;
        }
        self.cfg.block_side = self.checked(self.chk_block);
        self.cfg.save();
        self.apply_hook_config();
        self.update_hint();
    }

    fn on_sound_changed(&mut self) {
        if self.loading {
            return;
        }
        self.cfg.sound = self.checked(self.chk_sound);
        self.cfg.save();
        if self.cfg.sound {
            sound::play_start();
        }
    }

    fn checked(&self, hwnd: HWND) -> bool {
        unsafe { wm::SendMessageW(hwnd, wm::BM_GETCHECK, 0, 0) as u32 == ctl::BST_CHECKED as u32 }
    }

    // ---------------- 运行控制（主开关） ----------------

    fn begin_run(&mut self) {
        if self.engine.running() {
            return;
        }

        if !self.hook.installed() {
            let msg = format!(
                "全局鼠标钩子未安装（错误码 {}），无法监听侧键。请检查是否被安全软件拦截，或以管理员身份运行。",
                self.hook.install_error()
            );
            self.show_hint(&msg, true);
            return;
        }

        self.apply_interval_from_box(true);
        self.engine.set_interval(self.cfg.interval);

        if !self.engine.start() {
            self.update_run_ui();
            let reason = self
                .engine
                .last_error()
                .unwrap_or_else(|| "无法启动连点线程。".to_string());
            self.show_hint(&format!("启用失败：{reason}"), true);
            return;
        }

        self.apply_hook_config();

        if self.cfg.sound {
            sound::play_start();
        }

        self.last_failed_shown = 0;
        self.last_reported_error = None;

        self.update_run_ui();
        self.refresh_status();
        let s = self.describe_running();
        self.show_hint(&s, false);
    }

    fn end_run(&mut self) {
        if !self.engine.running() {
            return;
        }

        let clean_stop = self.engine.stop();
        self.apply_hook_config();

        if self.cfg.sound {
            sound::play_stop();
        }

        self.update_run_ui();
        self.refresh_status();

        let mut msg = format!("已停用，本次共连点 {} 次。", self.engine.count());
        if !clean_stop {
            msg.push_str("连点线程未在 2 秒内退出，已强制停止。");
        }
        let failed = self.engine.failed();
        if failed > 0 {
            msg.push_str(&format!(
                "其中 {failed} 次注入失败（UAC 提示、锁屏等安全桌面上会被系统拦截）。"
            ));
        }
        self.show_hint(&msg, !clean_stop || failed > 0);
    }

    fn describe_running(&self) -> String {
        format!(
            "已启用：按住{}即连点（每 {} 毫秒左键一次），松开立即停止；按 {} 或点「停用」退出。",
            hotkey_text::side_name(self.cfg.trigger),
            self.cfg.interval,
            hotkey_text::text(self.cfg.stop_mod, self.cfg.stop_vk)
        )
    }

    fn default_hint(&self) -> String {
        format!(
            "默认停用。点「启用」或按 {} 开启后，按住{}就会自动连点左键。",
            hotkey_text::text(self.cfg.start_mod, self.cfg.start_vk),
            hotkey_text::side_name(self.cfg.trigger)
        )
    }

    fn update_run_ui(&mut self) {
        let running = self.engine.running();

        self.btn_start_text = if running {
            "已启用".to_string()
        } else {
            format!("启用 ({})", hotkey_text::name_only(self.cfg.start_vk))
        };
        self.btn_stop_text = if running {
            format!("停用 ({})", hotkey_text::name_only(self.cfg.stop_vk))
        } else {
            "已停用".to_string()
        };

        self.tray_set_tip(if running {
            "鼠标连点器-Rust：已启用（按住侧键连点）"
        } else {
            "鼠标连点器-Rust：已停用"
        });

        self.refresh_status();
    }

    fn refresh_status(&mut self) {
        if !self.engine.running() {
            self.pill_active = false;
            self.pill_caption = "已停用".to_string();
        } else if self.hook.is_held() {
            self.pill_active = true;
            self.pill_caption = "连点中".to_string();
        } else {
            self.pill_active = true;
            self.pill_caption = "已启用 · 待机".to_string();
        }

        self.count_text = format!(
            "已连点 {} 次{}",
            self.engine.count(),
            if self.engine.running() && self.hook.is_held() {
                " · 按住中"
            } else {
                ""
            }
        );

        // 注入失败（安全桌面拦截等）只在数量变化时提示一次
        let failed = self.engine.failed();
        if failed > self.last_failed_shown {
            self.last_failed_shown = failed;
            let msg = format!(
                "有 {failed} 次点击注入被系统拦截（UAC / 锁屏安全桌面），游戏内一般不受影响。"
            );
            self.show_hint(&msg, true);
        }

        let last_err = self.engine.last_error();
        if let Some(err) = last_err {
            if self.last_reported_error.as_deref() != Some(err.as_str()) {
                self.last_reported_error = Some(err.clone());
                let msg = format!("连点线程异常退出：{err}");
                self.show_hint(&msg, true);
                self.update_run_ui();
                return;
            }
        }

        self.invalidate();
    }

    // ---------------- 提示与环境 ----------------

    fn show_hint(&mut self, text: &str, warn: bool) {
        self.hint_text = text.to_string();
        self.hint_warn = warn;
        self.invalidate();
    }

    fn update_hint(&mut self) {
        let text = if self.engine.running() {
            self.describe_running()
        } else {
            self.default_hint()
        };
        self.show_hint(&text, false);
    }

    fn update_env_summary(&mut self) {
        self.env_summary = env_report::summary();
        self.invalidate();
    }

    fn open_env_dialog(&mut self) {
        let items = env_report::items(&self.cfg, self.start_ok, self.stop_ok, Some(&self.hook));
        env_window::show(self.hwnd, self.dpi, items);
        unsafe {
            wm::SetForegroundWindow(self.hwnd);
        }
    }

    fn check_environment(&mut self, hook_ok: bool) {
        let mut problems: Vec<String> = Vec::new();
        if !hook_ok {
            problems.push("全局鼠标钩子安装失败，侧键监听不可用（可能被安全软件拦截）".to_string());
        }
        if !self.start_ok {
            problems.push("启用热键注册失败（可能与其他软件冲突）".to_string());
        }
        if !self.stop_ok {
            problems.push("停用热键注册失败（可能与其他软件冲突）".to_string());
        }
        if !platform::is_elevated() {
            problems.push("当前不是管理员权限，游戏若以管理员运行时侧键监听会失效".to_string());
        }

        if problems.is_empty() {
            self.update_hint();
        } else {
            let msg = format!("环境提示：{}。详见「运行环境」。", problems.join("；"));
            self.show_hint(&msg, true);
        }
    }

    // ---------------- 鼠标交互 ----------------

    fn update_hover(&mut self, x: i32, y: i32) {
        let running = self.engine.running();
        let mut hb = 0;
        if !running && rect_contains(&self.btn_start_rect(), x, y) {
            hb = 1;
        }
        if running && rect_contains(&self.btn_stop_rect(), x, y) {
            hb = 2;
        }
        let hl = rect_contains(&self.link_rect(), x, y);
        if hb != self.hover_btn || hl != self.hover_link {
            self.hover_btn = hb;
            self.hover_link = hl;
            self.invalidate();
        }
    }

    fn client_cursor_pos(&self) -> (i32, i32) {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            wm::GetCursorPos(&mut pt);
            gdi::ScreenToClient(self.hwnd, &mut pt);
            (pt.x, pt.y)
        }
    }

    fn on_lbutton_down(&mut self, x: i32, y: i32) {
        if self.hover_btn != 0 {
            self.down_btn = self.hover_btn;
            unsafe {
                kb::SetCapture(self.hwnd);
            }
            self.invalidate();
            return;
        }
        if rect_contains(&self.link_rect(), x, y) {
            self.down_link = true;
            unsafe {
                kb::SetCapture(self.hwnd);
            }
        }
    }

    fn on_lbutton_up(&mut self, x: i32, y: i32) {
        unsafe {
            kb::ReleaseCapture();
        }
        if self.down_btn != 0 {
            let b = self.down_btn;
            self.down_btn = 0;
            self.update_hover(x, y);
            self.invalidate();
            if b == 1 && self.hover_btn == 1 {
                self.begin_run();
            } else if b == 2 && self.hover_btn == 2 {
                self.end_run();
            }
        }
        if self.down_link {
            self.down_link = false;
            let inside = rect_contains(&self.link_rect(), x, y);
            self.invalidate();
            if inside {
                self.open_env_dialog();
            }
        }
    }

    // ---------------- 绘制 ----------------

    fn on_paint(&mut self) {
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
            self.paint_all(mem);

            gdi::BitBlt(hdc, 0, 0, w, h, mem, 0, 0, gdi::SRCCOPY);
            gdi::SelectObject(mem, old_bmp);
            gdi::DeleteObject(bmp as gdi::HGDIOBJ);
            gdi::DeleteDC(mem);
            gdi::EndPaint(self.hwnd, &ps);
        }
    }

    fn paint_all(&self, hdc: gdi::HDC) {
        unsafe {
            let gp = paint::gp_from_hdc(hdc);

            // 卡片
            let card = self.rc(16, 84, 428, 200);
            paint::round_rect(gp, &card, self.s(12), pal::argb(pal::CARD), Some(pal::argb(pal::BORDER)));

            // 状态胶囊
            let pill = self.rc(328, 16, 112, 30);
            let active = self.pill_active;
            paint::round_rect(
                gp,
                &pill,
                self.s(15),
                pal::argb(if active { pal::PILL_BG_ACTIVE } else { pal::PILL_BG_INACTIVE }),
                None,
            );
            let cy = (pill.top + pill.bottom) / 2;
            paint::fill_ellipse(
                gp,
                pill.left + self.s(14),
                cy - self.s(4),
                self.s(8),
                self.s(8),
                pal::argb(if active { pal::PILL_DOT_ACTIVE } else { pal::PILL_DOT_INACTIVE }),
            );

            // 启用 / 停用按钮
            let running = self.engine.running();
            let start = self.btn_start_rect();
            let stop = self.btn_stop_rect();

            let start_enabled = !running;
            let start_fill = if !start_enabled {
                pal::DISABLED
            } else if self.down_btn == 1 {
                pal::ACCENT_DOWN
            } else if self.hover_btn == 1 {
                pal::ACCENT_HOVER
            } else {
                pal::ACCENT
            };
            paint::round_rect(gp, &start, self.s(10), pal::argb(start_fill), None);

            let stop_enabled = running;
            let stop_fill = if !stop_enabled {
                pal::DISABLED
            } else if self.down_btn == 2 {
                pal::GRAY_DOWN
            } else if self.hover_btn == 2 {
                pal::GRAY_HOVER
            } else {
                pal::GRAY_FILL
            };
            paint::round_rect(
                gp,
                &stop,
                self.s(10),
                pal::argb(stop_fill),
                Some(pal::argb(pal::STOP_BORDER)),
            );

            paint::gp_delete(gp);

            // 文本
            let single = paint::DT_SINGLELINE | paint::DT_VCENTER | paint::DT_NOPREFIX;

            let mut r = self.rc(328 + 28, 16, 112 - 28, 30);
            let pill_text_color = if active {
                pal::PILL_TEXT_ACTIVE
            } else {
                pal::PILL_TEXT_INACTIVE
            };
            paint::draw_text(
                hdc,
                &mut r,
                &self.pill_caption,
                self.f_bold9,
                pal::colorref(pill_text_color),
                paint::DT_LEFT | single,
            );

            let mut r = self.rc(20, 12, 250, 34);
            paint::draw_text(
                hdc,
                &mut r,
                "鼠标连点器-Rust",
                self.f_title,
                pal::colorref(pal::TEXT),
                paint::DT_LEFT | single,
            );

            let mut r = self.rc(20, 46, 220, 18);
            paint::draw_text(
                hdc,
                &mut r,
                "按住侧键 · 自动左键连点",
                self.f_sub,
                pal::colorref(pal::TEXT_SOFT),
                paint::DT_LEFT | single,
            );

            let mut r = self.rc(220, 50, 220, 20);
            paint::draw_text(
                hdc,
                &mut r,
                &self.count_text,
                self.f_sub,
                pal::colorref(pal::TEXT_SOFT),
                paint::DT_RIGHT | single,
            );

            for (label, top) in [
                ("启用热键", 106),
                ("停用热键", 150),
                ("触发侧键", 194),
                ("连点间隔", 238),
            ] {
                let mut r = self.rc(32, top, 72, 22);
                paint::draw_text(
                    hdc,
                    &mut r,
                    label,
                    self.f_base,
                    pal::colorref(pal::TEXT),
                    paint::DT_LEFT | single,
                );
            }

            let mut r = self.rc(204, 238, 100, 22);
            paint::draw_text(
                hdc,
                &mut r,
                "毫秒（10 – 10000）",
                self.f_sub,
                pal::colorref(pal::TEXT_SOFT),
                paint::DT_LEFT | single,
            );

            let mut r = start;
            paint::draw_text(
                hdc,
                &mut r,
                &self.btn_start_text,
                self.f_bold10,
                pal::colorref(if start_enabled {
                    pal::WHITE
                } else {
                    pal::DISABLED_TEXT
                }),
                paint::DT_CENTER | single,
            );

            let mut r = stop;
            paint::draw_text(
                hdc,
                &mut r,
                &self.btn_stop_text,
                self.f_bold10,
                pal::colorref(if stop_enabled {
                    pal::TEXT
                } else {
                    pal::DISABLED_TEXT
                }),
                paint::DT_CENTER | single,
            );

            let mut r = self.rc(20, 354, 420, 42);
            paint::draw_text(
                hdc,
                &mut r,
                &self.hint_text,
                self.f_sub,
                pal::colorref(if self.hint_warn {
                    pal::NOTE
                } else {
                    pal::TEXT_SOFT
                }),
                paint::DT_LEFT | paint::DT_WORDBREAK | paint::DT_NOPREFIX,
            );

            let mut r = self.rc(20, 434, 320, 22);
            paint::draw_text(
                hdc,
                &mut r,
                &self.env_summary,
                self.f_sub,
                pal::colorref(pal::TEXT_SOFT),
                paint::DT_LEFT | single | paint::DT_END_ELLIPSIS,
            );

            let mut r = self.rc(WINDOW_W - 110, 434, 90, 22);
            paint::draw_text(
                hdc,
                &mut r,
                "运行环境 ›",
                self.f_sub,
                pal::colorref(pal::ACCENT),
                paint::DT_RIGHT | single,
            );
        }
    }

    // ---------------- 消息处理 ----------------

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            wm::WM_ERASEBKGND => Some(1),
            wm::WM_PAINT => {
                self.on_paint();
                Some(0)
            }
            wm::WM_COMMAND => {
                let id = (wparam & 0xFFFF) as usize;
                let code = ((wparam >> 16) & 0xFFFF) as u32;
                match (id, code) {
                    (ID_EDIT_INTERVAL, wm::EN_CHANGE) => self.on_interval_text_changed(),
                    (ID_COMBO_TRIGGER, wm::CBN_SELCHANGE) => self.on_trigger_changed(),
                    (ID_CHK_BLOCK, wm::BN_CLICKED) => self.on_block_changed(),
                    (ID_CHK_SOUND, wm::BN_CLICKED) => self.on_sound_changed(),
                    _ => {}
                }
                Some(0)
            }
            wm::WM_HOTKEY => {
                let id = wparam as i32;
                if id == HOTKEY_START_ID {
                    self.begin_run();
                } else if id == HOTKEY_STOP_ID {
                    self.end_run();
                }
                Some(0)
            }
            wm::WM_TIMER => {
                if wparam == TIMER_UI {
                    self.refresh_status();
                    Some(0)
                } else {
                    None
                }
            }
            wm::WM_CLOSE => {
                if !self.really_exit {
                    self.apply_interval_from_box(true);
                    self.hide_to_tray();
                } else {
                    unsafe {
                        wm::DestroyWindow(self.hwnd);
                    }
                }
                Some(0)
            }
            wm::WM_SIZE => {
                if wparam as u32 == wm::SIZE_MINIMIZED as u32 {
                    self.hide_to_tray();
                }
                None
            }
            wm::WM_DESTROY => {
                self.tray_remove();
                unsafe {
                    if self.timer_set {
                        wm::KillTimer(self.hwnd, TIMER_UI);
                        self.timer_set = false;
                    }
                    wm::PostQuitMessage(0);
                }
                Some(0)
            }
            wm::WM_ACTIVATE => {
                if (wparam & 0xFFFF) as u32 == wm::WA_INACTIVE as u32 && self.recording {
                    self.end_recording();
                }
                None
            }
            wm::WM_MOUSEMOVE => {
                let (x, y) = signed_xy(lparam);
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
                if self.hover_btn != 0 || self.hover_link {
                    self.hover_btn = 0;
                    self.hover_link = false;
                    self.invalidate();
                }
                None
            }
            wm::WM_LBUTTONDOWN => {
                let (x, y) = signed_xy(lparam);
                self.update_hover(x, y);
                self.on_lbutton_down(x, y);
                Some(0)
            }
            wm::WM_LBUTTONUP => {
                let (x, y) = signed_xy(lparam);
                self.on_lbutton_up(x, y);
                Some(0)
            }
            wm::WM_SETCURSOR => {
                if (lparam & 0xFFFF) as u32 == wm::HTCLIENT as u32 {
                    let (x, y) = self.client_cursor_pos();
                    let running = self.engine.running();
                    let on_button = (!running && rect_contains(&self.btn_start_rect(), x, y))
                        || (running && rect_contains(&self.btn_stop_rect(), x, y));
                    if on_button || rect_contains(&self.link_rect(), x, y) {
                        unsafe {
                            wm::SetCursor(self.hcursor_hand);
                        }
                        return Some(1);
                    }
                }
                None
            }
            WM_TRAY => {
                let evt = (lparam as u32) & 0xFFFF;
                if evt == wm::WM_RBUTTONUP as u32 {
                    self.show_tray_menu();
                } else if evt == wm::WM_LBUTTONDBLCLK as u32 {
                    self.show_from_tray();
                }
                Some(0)
            }
            wm::WM_CTLCOLORSTATIC | wm::WM_CTLCOLOREDIT | wm::WM_CTLCOLORBTN
            | wm::WM_CTLCOLORLISTBOX => self.on_ctl_color(wparam as gdi::HDC, lparam as HWND),
            _ => None,
        }
    }

    fn on_ctl_color(&self, hdc: gdi::HDC, child: HWND) -> Option<LRESULT> {
        unsafe {
            if child == self.edit_start || child == self.edit_stop {
                let is_start = child == self.edit_start;
                let rec = (is_start && self.recording_box == 1)
                    || (!is_start && self.recording_box == 2);
                if rec {
                    gdi::SetBkColor(hdc, pal::colorref(pal::RECORD_BG));
                    gdi::SetTextColor(hdc, pal::colorref(pal::TEXT));
                    return Some(self.hbrush_record as LRESULT);
                }
                let ok = if is_start { self.start_ok } else { self.stop_ok };
                gdi::SetBkColor(hdc, pal::colorref(pal::WHITE));
                gdi::SetTextColor(
                    hdc,
                    pal::colorref(if ok { pal::TEXT } else { pal::WARN }),
                );
                return Some(self.hbrush_white as LRESULT);
            }
            if child == self.edit_interval
                || child == self.chk_block
                || child == self.chk_sound
                || child == self.combo
            {
                gdi::SetBkColor(hdc, pal::colorref(pal::WHITE));
                gdi::SetTextColor(hdc, pal::colorref(pal::TEXT));
                return Some(self.hbrush_white as LRESULT);
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// 窗口过程与入口
// ---------------------------------------------------------------------------

unsafe extern "system" fn main_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == wm::WM_NCCREATE {
        let cs = &*(lparam as *const wm::CREATESTRUCTW);
        let st = cs.lpCreateParams as *mut AppState;
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_USERDATA, st as isize);
        if !st.is_null() {
            (*st).hwnd = hwnd;
        }
        return wm::DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = wm::GetWindowLongPtrW(hwnd, wm::GWLP_USERDATA) as *mut AppState;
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

pub fn run_app() -> Result<(), String> {
    platform::enable_dpi_awareness();
    #[cfg(not(embedded_manifest))]
    let _visual = platform::visual::VisualStyles::enable();
    let dpi = platform::system_dpi();
    let gp = GdiPlusSession::start();

    let mut state = Box::new(AppState::new(dpi));
    let state_ptr: *mut AppState = &mut *state;
    APP_PTR.store(state_ptr, SeqCst);

    state.create_window();
    if state.hwnd.is_null() {
        APP_PTR.store(null_mut(), SeqCst);
        return Err("主窗口创建失败".to_string());
    }

    state.on_load();
    unsafe {
        wm::ShowWindow(state.hwnd, wm::SW_SHOWNORMAL);
        gdi::UpdateWindow(state.hwnd);
    }

    let mut msg: wm::MSG = unsafe { std::mem::zeroed() };
    loop {
        let r = unsafe { wm::GetMessageW(&mut msg, null_mut(), 0, 0) };
        if r <= 0 {
            break;
        }
        if state.filter_message(&msg) {
            continue;
        }
        unsafe {
            wm::TranslateMessage(&msg);
            wm::DispatchMessageW(&msg);
        }
    }

    state.cleanup();
    APP_PTR.store(null_mut(), SeqCst);
    drop(state);
    drop(gp);
    Ok(())
}
