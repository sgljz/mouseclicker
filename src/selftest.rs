//! 自检：环境 + 钩子 + 连点调度精度（不注入任何真实输入）。

use std::thread;
use std::time::Duration;

use crate::core::engine::ClickEngine;
use crate::core::hook::MouseHook;
use crate::{env_report, platform};

pub fn run() {
    let out = |s: &str| platform::console_write(&format!("{s}\n"));

    out("== 鼠标连点器-Rust 自检 ==");
    out(&format!("操作系统 : {}", env_report::os_long()));
    out(&format!("系统/进程: {}", env_report::arch_long()));
    out(&format!("运行库   : {}", env_report::runtime_long()));
    out(&format!("权限     : {}", env_report::elevation_long()));

    let mut hook = MouseHook::new();
    let hook_ok = hook.start();
    out(&format!(
        "鼠标钩子 : {}",
        if hook_ok {
            "安装成功（WH_MOUSE_LL 全局监听就绪）".to_string()
        } else {
            format!("安装失败，错误码 {}", hook.install_error())
        }
    ));
    out("（自检期间移动鼠标 / 按侧键 2 秒，钩子应正常工作不崩溃）");
    thread::sleep(Duration::from_millis(2000));
    out(&format!(
        "钩子状态 : {}，当前侧键按住={}",
        if hook.installed() {
            "仍在运行"
        } else {
            "已掉线！"
        },
        hook.is_held()
    ));

    let engine = ClickEngine::new(&hook);
    engine.set_dry_run(true); // 不注入真实点击
    engine.set_test_held(true); // 模拟按住
    engine.set_interval(25); // 25ms -> 期望 40 次/秒

    out("");
    out("调度精度测试（干跑，间隔 25ms，持续 1.0 秒，期望约 40 次）...");
    engine.start();
    thread::sleep(Duration::from_millis(1000));
    engine.stop();

    let count = engine.count();
    out(&format!(
        "实际触发 : {} 次（约 {:.1} 次/秒）",
        count, count as f64
    ));
    let timing_ok = (34..=48).contains(&count);
    out(&format!(
        "调度结果 : {}",
        if timing_ok {
            "合格"
        } else {
            "偏差过大（系统定时精度受限，属正常现象）"
        }
    ));
    out(&format!("注入失败 : {} 次", engine.failed()));

    hook.dispose();
    out("");
    out("== 自检完成 ==");
}
