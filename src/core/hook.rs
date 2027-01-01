//! 全局鼠标钩子（低级钩子 WH_MOUSE_LL）—— 核心模块之一。
//!
//! RegisterHotKey 只能注册键盘热键，拿不到鼠标侧键的“按下/松开”状态；
//! 低级鼠标钩子是系统级的，无论前台是游戏还是管理员窗口都能收到事件。
//! 钩子安装在带消息泵的独立线程上，回调里只做三件事：更新侧键状态、
//! 通过事件唤醒连点引擎、按配置决定是否拦截，立刻返回，保证不拖慢系统鼠标响应。

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::mpsc;
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{GetLastError, HANDLE, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentThreadId, SetEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HC_ACTION, LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED,
    MSG, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_NCXBUTTONDBLCLK, WM_NCXBUTTONDOWN, WM_NCXBUTTONUP,
    WM_QUIT, WM_XBUTTONDBLCLK, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::config::SideTrigger;

// 全局状态（单实例工具，进程内只会有一个 MouseHook 生效）
static TRIGGER: AtomicU32 = AtomicU32::new(0);
static BLOCK: AtomicBool = AtomicBool::new(false);
static X1_DOWN: AtomicBool = AtomicBool::new(false);
static X2_DOWN: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static INSTALL_ERROR: AtomicI32 = AtomicI32::new(0);
static WAKE_EVENT: AtomicIsize = AtomicIsize::new(0);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);

pub struct MouseHook {
    wake: isize,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl MouseHook {
    pub fn new() -> Self {
        let wake = unsafe { CreateEventW(std::ptr::null_mut(), 0, 0, std::ptr::null()) };
        WAKE_EVENT.store(wake as isize, SeqCst);

        // 新实例重置状态（对应 C# 新建对象时各字段的初值）
        TRIGGER.store(SideTrigger::Any as u32, SeqCst);
        BLOCK.store(false, SeqCst);
        X1_DOWN.store(false, SeqCst);
        X2_DOWN.store(false, SeqCst);
        HELD.store(false, SeqCst);
        INSTALLED.store(false, SeqCst);
        INSTALL_ERROR.store(0, SeqCst);
        THREAD_ID.store(0, SeqCst);

        MouseHook {
            wake: wake as isize,
            thread: Mutex::new(None),
        }
    }

    /// 等待/唤醒用的事件句柄（自动重置，连点引擎等待它）
    pub fn wake_event(&self) -> HANDLE {
        self.wake as HANDLE
    }

    /// 触发侧键当前是否处于按住状态
    pub fn is_held(&self) -> bool {
        HELD.load(SeqCst)
    }

    pub fn installed(&self) -> bool {
        INSTALLED.load(SeqCst)
    }

    /// SetWindowsHookEx 的 Win32 错误码（0 = 成功）
    pub fn install_error(&self) -> i32 {
        INSTALL_ERROR.load(SeqCst)
    }

    /// 由主界面调用：更新触发侧键与是否拦截。
    pub fn set_config(&self, trigger: SideTrigger, block: bool) {
        TRIGGER.store(trigger as u32, SeqCst);
        BLOCK.store(block, SeqCst);

        // 换了触发侧键后按住状态可能变化，立刻重算一次
        let held = compute_held();
        if held != HELD.load(SeqCst) {
            HELD.store(held, SeqCst);
            wake_engine();
        }
    }

    pub fn start(&self) -> bool {
        let mut guard = self.thread.lock().unwrap();
        if guard.is_some() {
            return INSTALLED.load(SeqCst);
        }

        let (tx, rx) = mpsc::channel::<bool>();
        let handle = thread::Builder::new()
            .name("MouseClicker.Hook".to_string())
            .spawn(move || hook_thread_proc(tx))
            .expect("无法创建钩子线程");

        *guard = Some(handle);
        drop(guard);

        rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
    }

    pub fn dispose(&mut self) {
        let handle = self.thread.lock().unwrap().take();
        if let Some(h) = handle {
            let tid = THREAD_ID.load(SeqCst);
            if tid != 0 {
                unsafe {
                    PostThreadMessageW(tid, WM_QUIT, 0, 0);
                }
            }
            let _ = h.join();
        }
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        self.dispose();
    }
}

/// 供连点引擎读取全局侧键按住状态
pub fn is_held_global() -> bool {
    HELD.load(SeqCst)
}

fn wake_engine() {
    let ev = WAKE_EVENT.load(SeqCst) as HANDLE;
    if !ev.is_null() {
        unsafe {
            SetEvent(ev);
        }
    }
}

fn hook_thread_proc(tx: mpsc::Sender<bool>) {
    unsafe {
        THREAD_ID.store(GetCurrentThreadId(), SeqCst);

        let hook = SetWindowsHookExW(
            WH_MOUSE_LL,
            Some(hook_proc),
            GetModuleHandleW(std::ptr::null()),
            0,
        );

        if hook.is_null() {
            INSTALL_ERROR.store(GetLastError() as i32, SeqCst);
            INSTALLED.store(false, SeqCst);
            let _ = tx.send(false);
            return;
        }

        INSTALLED.store(true, SeqCst);
        let _ = tx.send(true);

        // 低级钩子的回调经由本线程的消息队列分发，必须有消息泵
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        UnhookWindowsHookEx(hook);
        INSTALLED.store(false, SeqCst);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let msg = wparam as u32;
        let is_down = msg == WM_XBUTTONDOWN || msg == WM_NCXBUTTONDOWN;
        let is_up = msg == WM_XBUTTONUP || msg == WM_NCXBUTTONUP;
        let is_dbl = msg == WM_XBUTTONDBLCLK || msg == WM_NCXBUTTONDBLCLK;

        if is_down || is_up || is_dbl {
            // 钩子回调里绝不能 panic，否则会被系统直接摘掉钩子
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let data = &*(lparam as *const MSLLHOOKSTRUCT);

                // 我们自己注入的左键点击会再流回钩子，必须过滤掉，否则会自反馈
                let injected = (data.flags & LLMHF_INJECTED) != 0
                    || (data.flags & LLMHF_LOWER_IL_INJECTED) != 0;

                if injected {
                    return 0isize;
                }

                let button = ((data.mouseData >> 16) & 0xFFFF) as u32;
                let down = is_down || is_dbl;

                if button == 1 {
                    X1_DOWN.store(down, SeqCst);
                } else if button == 2 {
                    X2_DOWN.store(down, SeqCst);
                }

                let held = compute_held();
                if held != HELD.load(SeqCst) {
                    HELD.store(held, SeqCst);
                    wake_engine();
                }

                // 需要拦截时吞掉这条侧键消息，不再传给系统（游戏就收不到侧键）
                if BLOCK.load(SeqCst) && matches_button(button) {
                    return 1;
                }
                0
            }));

            if let Ok(1) = result {
                return 1;
            }
        }
    }

    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

fn compute_held() -> bool {
    match trigger_from_atomic() {
        SideTrigger::Back => X1_DOWN.load(SeqCst),
        SideTrigger::Forward => X2_DOWN.load(SeqCst),
        SideTrigger::Any => X1_DOWN.load(SeqCst) || X2_DOWN.load(SeqCst),
    }
}

fn matches_button(button: u32) -> bool {
    match trigger_from_atomic() {
        SideTrigger::Back => button == 1,
        SideTrigger::Forward => button == 2,
        SideTrigger::Any => true,
    }
}

fn trigger_from_atomic() -> SideTrigger {
    match TRIGGER.load(SeqCst) {
        1 => SideTrigger::Back,
        2 => SideTrigger::Forward,
        _ => SideTrigger::Any,
    }
}
