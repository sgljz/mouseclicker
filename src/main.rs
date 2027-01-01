//! 主程序入口（GUI）：单实例 → 提权检测与引导 → 主窗口消息循环。
//! 亦支持 `--selftest`：附加到父进程控制台后执行自检（对应原 C# 版 Program.Main）。

#![windows_subsystem = "windows"]

use std::panic::AssertUnwindSafe;
use std::ptr::null_mut;

use mouseclicker::{crashlog, platform, selftest, ui};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON1, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO,
};

fn main() {
    // 自检模式：不注入任何真实输入，只测环境与调度精度
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        platform::attach_parent_console();
        platform::set_utf8_console_output();
        selftest::run();
        return;
    }

    let instance = match platform::acquire_single_instance("MouseClicker.SingleInstance") {
        Some(i) => i,
        None => {
            platform::message_box(
                null_mut(),
                "鼠标连点器-Rust 已经在运行了（请看托盘图标）。",
                "鼠标连点器-Rust",
                MB_OK | MB_ICONINFORMATION,
            );
            return;
        }
    };

    // 正常情况下应以管理员身份启动（原 C# 版由清单 requireAdministrator 触发 UAC）；
    // 未提权时弹窗说明影响并提供一键 runas 重启（与 C# 版兜底逻辑一致）
    if !platform::is_elevated() {
        let r = platform::message_box(
            null_mut(),
            "当前未以管理员权限运行。\n\
             游戏或对战平台若以管理员身份运行，侧键监听和点击注入都会失效。\n\n\
             是否立即以管理员身份重启？\n\
             （选「否」将以受限模式继续运行）",
            "鼠标连点器-Rust - 需要提权",
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON1,
        );
        if r == IDYES {
            if !platform::restart_elevated() {
                platform::message_box(
                    null_mut(),
                    "提权重启失败（可能取消了 UAC 确认），请手动右键以管理员身份运行。",
                    "鼠标连点器-Rust",
                    MB_OK | MB_ICONWARNING,
                );
            }
            return;
        }
    }

    let result = std::panic::catch_unwind(AssertUnwindSafe(|| ui::main_window::run_app()));
    match result {
        Ok(Ok(())) => {}
        Ok(Err(err)) => report_fatal(&err),
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "未知异常".to_string()
            };
            report_fatal(&msg);
        }
    }

    drop(instance);
}

fn report_fatal(message: &str) {
    crashlog::write(message);
    platform::message_box(
        null_mut(),
        &format!(
            "程序发生未处理的异常，已写入日志：\n{}",
            crashlog::file_path().display()
        ),
        "鼠标连点器-Rust",
        MB_OK | MB_ICONERROR,
    );
}
