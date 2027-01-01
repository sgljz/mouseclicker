//! 控制台自检入口（不带管理员清单，不弹 UAC）。
//! 用法：MouseClickerSelftest.exe（或主程序 MouseClicker.exe --selftest）

use mouseclicker::{platform, selftest};

fn main() {
    platform::set_utf8_console_output();
    selftest::run();
}
