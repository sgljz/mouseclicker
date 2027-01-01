//! 控制台自检版（不带管理员清单，不弹 UAC），对应原 C# 版 MouseClickerSelftest.exe。
//! 用法：MouseClickerSelftest.exe（或主程序 MouseClicker.exe --selftest）

use mouseclicker::{platform, selftest};

fn main() {
    platform::set_utf8_console_output();
    selftest::run();
}
