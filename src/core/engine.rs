//! 连点引擎（高精度注入线程）—— 核心模块之二。
//!
//! 引擎线程只在“已启用且侧键按住”时发左键点击：
//!   - 空闲：阻塞等待事件，不耗 CPU
//!   - 连点：QueryPerformanceCounter 误差补偿 + timeBeginPeriod(1)，避免系统默认
//!     15.6ms 定时精度把 10ms 间隔拖成 30ms+
//!   - 间隔用原子量存储，运行中改动下一拍立即生效
//!   - DryRun / TestHeld：自检模式开关（不注入真实输入，仅验证调度精度）

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::Performance::{
    QueryPerformanceCounter, QueryPerformanceFrequency,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetEvent, SetThreadPriority, WaitForSingleObject, INFINITE,
    THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
};

use crate::config::AppConfig;
use crate::core::hook;
use crate::crashlog;

struct EngineInner {
    wake: isize,
    running: AtomicBool,
    interval_ms: AtomicI32,
    count: AtomicI64,
    failed: AtomicI32,
    dry_run: AtomicBool,
    test_held: AtomicBool,
    last_error: Mutex<Option<String>>,
}

pub struct ClickEngine {
    inner: Arc<EngineInner>,
    thread: Mutex<Option<JoinHandle<()>>>,
    period_active: AtomicBool,
}

impl ClickEngine {
    pub fn new(hook: &hook::MouseHook) -> Self {
        ClickEngine {
            inner: Arc::new(EngineInner {
                wake: hook.wake_event() as isize,
                running: AtomicBool::new(false),
                interval_ms: AtomicI32::new(AppConfig::DEFAULT_INTERVAL),
                count: AtomicI64::new(0),
                failed: AtomicI32::new(0),
                dry_run: AtomicBool::new(false),
                test_held: AtomicBool::new(false),
                last_error: Mutex::new(None),
            }),
            thread: Mutex::new(None),
            period_active: AtomicBool::new(false),
        }
    }

    pub fn running(&self) -> bool {
        self.inner.running.load(SeqCst)
    }

    pub fn count(&self) -> i64 {
        self.inner.count.load(SeqCst)
    }

    pub fn failed(&self) -> i32 {
        self.inner.failed.load(SeqCst)
    }

    pub fn last_error(&self) -> Option<String> {
        self.inner.last_error.lock().unwrap().clone()
    }

    pub fn interval_ms(&self) -> i32 {
        self.inner.interval_ms.load(SeqCst)
    }

    pub fn set_dry_run(&self, v: bool) {
        self.inner.dry_run.store(v, SeqCst);
    }

    pub fn set_test_held(&self, v: bool) {
        self.inner.test_held.store(v, SeqCst);
    }

    /// 运行中修改间隔，立即生效（原子写 + 唤醒事件）。
    pub fn set_interval(&self, mut ms: i32) {
        if ms < AppConfig::MIN_INTERVAL {
            ms = AppConfig::MIN_INTERVAL;
        }
        if ms > AppConfig::MAX_INTERVAL {
            ms = AppConfig::MAX_INTERVAL;
        }
        self.inner.interval_ms.store(ms, SeqCst);
        self.poke();
    }

    /// 唤醒等待中的循环（配置变化 / 启停后调用）。
    pub fn poke(&self) {
        let ev = self.inner.wake as HANDLE;
        if !ev.is_null() {
            unsafe {
                SetEvent(ev);
            }
        }
    }

    pub fn start(&self) -> bool {
        if self.inner.running.load(SeqCst) {
            return true;
        }

        let mut guard = self.thread.lock().unwrap();
        if let Some(h) = guard.as_ref() {
            if !h.is_finished() {
                *self.inner.last_error.lock().unwrap() =
                    Some("上一次的连点线程还没有退出，请稍后再试。".to_string());
                return false;
            }
        }
        *guard = None;

        self.inner.count.store(0, SeqCst);
        self.inner.failed.store(0, SeqCst);
        *self.inner.last_error.lock().unwrap() = None;

        if !self.period_active.swap(true, SeqCst) {
            unsafe {
                timeBeginPeriod(1);
            }
        }

        self.inner.running.store(true, SeqCst);

        let inner = self.inner.clone();
        let handle = thread::Builder::new()
            .name("MouseClicker.Loop".to_string())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    loop_core(&inner);
                }));

                if let Err(payload) = result {
                    let msg = panic_message(&payload);
                    inner.running.store(false, SeqCst);
                    *inner.last_error.lock().unwrap() = Some(msg.clone());
                    crashlog::write(&format!("连点线程异常：{msg}"));
                }
            })
            .expect("无法创建连点线程");

        *guard = Some(handle);
        drop(guard);

        self.poke();
        true
    }

    pub fn stop(&self) -> bool {
        self.inner.running.store(false, SeqCst);
        self.poke();

        let handle = self.thread.lock().unwrap().take();
        let had_period = self.period_active.swap(false, SeqCst);

        let stopped = match handle {
            Some(h) => h.join().is_ok(),
            None => true,
        };

        if had_period {
            unsafe {
                timeEndPeriod(1);
            }
        }

        if !stopped {
            crashlog::write("连点线程在 2 秒内没有退出。");
        }
        stopped
    }
}

impl Drop for ClickEngine {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "未知异常".to_string()
    }
}

fn loop_core(inner: &EngineInner) {
    let wake = inner.wake as HANDLE;

    let mut freq: i64 = 0;
    let mut t0: i64 = 0;
    unsafe {
        QueryPerformanceFrequency(&mut freq);
        QueryPerformanceCounter(&mut t0);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }

    let ticks = || -> i64 {
        let mut t: i64 = 0;
        unsafe {
            QueryPerformanceCounter(&mut t);
        }
        t - t0
    };

    let mut next: i64 = 0; // 0 => 按下的瞬间立即点第一下
    let mut applied_interval = inner.interval_ms.load(SeqCst);

    while inner.running.load(SeqCst) {
        // 未按住侧键：空闲等待（按下、停止、改配置都会唤醒）
        if !hook::is_held_global() && !inner.test_held.load(SeqCst) {
            unsafe {
                WaitForSingleObject(wake, INFINITE);
            }
            next = 0;
            applied_interval = inner.interval_ms.load(SeqCst);
            continue;
        }

        let now = ticks();

        // 到点：注入一次左键单击
        if now >= next {
            if !inner.dry_run.load(SeqCst) {
                let inputs = [
                    mouse_input(MOUSEEVENTF_LEFTDOWN),
                    mouse_input(MOUSEEVENTF_LEFTUP),
                ];
                let sent = unsafe {
                    SendInput(
                        inputs.len() as u32,
                        inputs.as_ptr(),
                        std::mem::size_of::<INPUT>() as i32,
                    )
                };
                if sent as usize == inputs.len() {
                    inner.count.fetch_add(1, SeqCst);
                } else {
                    inner.failed.fetch_add(1, SeqCst);
                }
            } else {
                inner.count.fetch_add(1, SeqCst);
            }

            let mut span = applied_interval as i64 * freq / 1000;
            if span < 1 {
                span = 1;
            }
            next = now + span;
            continue;
        }

        // 间隔运行中被改小：立刻按新间隔重新对齐
        let cur_interval = inner.interval_ms.load(SeqCst);
        if cur_interval != applied_interval {
            applied_interval = cur_interval;
            let mut span = applied_interval as i64 * freq / 1000;
            if span < 1 {
                span = 1;
            }
            next = ticks() + span;
            continue;
        }

        // 没到点：等待变化或短睡
        let remain_ms = (next - ticks()) as f64 * 1000.0 / freq as f64;

        // 短间隔在最后 1.5ms 自旋保精度；长间隔直接等，不占 CPU
        let spin_ms = if applied_interval <= 50 { 1.5 } else { 0.0 };

        if remain_ms > spin_ms {
            let mut wait = (remain_ms - spin_ms) as i32;
            if wait < 1 {
                wait = 1;
            }
            unsafe {
                WaitForSingleObject(wake, wait as u32);
            }
        } else {
            for _ in 0..120 {
                std::hint::spin_loop();
            }
        }
    }
}

fn mouse_input(flag: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flag,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}
