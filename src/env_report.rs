//! 运行环境检测：操作系统、位数、权限、DPI、钩子、热键。
//! 原 C# 版的 .NET Framework 行改为 Rust 运行库说明。

use crate::config::AppConfig;
use crate::core::hook::MouseHook;
use crate::hotkey_text;
use crate::platform;
use crate::platform::registry::get_hklm_string;

const WIN_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

pub struct EnvItem {
    pub label: String,
    pub value: String,
    pub warn: bool,
}

pub fn os_build() -> i32 {
    // 注册表里的 CurrentBuildNumber 不受进程清单 / 兼容性垫片影响，更可靠
    if let Some(s) = get_hklm_string(WIN_KEY, "CurrentBuildNumber") {
        if let Ok(build) = s.trim().parse::<i32>() {
            if build > 0 {
                return build;
            }
        }
    }
    0
}

pub fn os_family() -> String {
    let build = os_build();
    if build >= 22000 {
        return "Windows 11".to_string();
    }
    if build >= 10240 {
        return "Windows 10".to_string();
    }
    get_hklm_string(WIN_KEY, "ProductName").unwrap_or_else(|| "Windows".to_string())
}

pub fn os_short() -> String {
    let mut product = get_hklm_string(WIN_KEY, "ProductName").unwrap_or_else(|| "Windows".to_string());

    if os_build() >= 22000 && product.contains("Windows 10") {
        product = product.replace("Windows 10", "Windows 11");
    }

    let display = get_hklm_string(WIN_KEY, "DisplayVersion")
        .or_else(|| get_hklm_string(WIN_KEY, "ReleaseId"));

    match display {
        Some(d) => format!("{product} {d}"),
        None => product,
    }
}

pub fn os_long() -> String {
    let mut build = os_build().to_string();
    if let Some(ubr) = get_hklm_string(WIN_KEY, "UBR") {
        build.push('.');
        build.push_str(&ubr);
    }
    format!("{}（Build {}）", os_short(), build)
}

pub fn runtime_long() -> String {
    // Rust 目标为静态链接运行库（GNU 目标默认静态链接 libgcc/libstd），不依赖 .NET 或 VC 运行库
    "Rust 静态链接运行库（无外部运行库依赖）".to_string()
}

pub fn arch_long() -> String {
    format!(
        "系统 {} · 进程 {}",
        if os_is_64bit() { "64 位" } else { "32 位" },
        if cfg!(target_pointer_width = "64") {
            "64 位"
        } else {
            "32 位"
        }
    )
}

fn os_is_64bit() -> bool {
    match std::env::var("PROCESSOR_ARCHITECTURE").ok().as_deref() {
        Some("AMD64") | Some("ARM64") => true,
        Some("x86") => std::env::var("PROCESSOR_ARCHITEW6432")
            .map(|v| !v.is_empty())
            .unwrap_or(false),
        _ => cfg!(target_pointer_width = "64"),
    }
}

pub fn elevation_long() -> String {
    if platform::is_elevated() {
        "管理员（鼠标钩子与点击注入对所有窗口生效）".to_string()
    } else {
        "标准用户（未提权，游戏若以管理员运行则钩子 / 点击会失效）".to_string()
    }
}

pub fn dpi_long() -> String {
    let dpi = platform::system_dpi();
    let percent = (dpi as f64 * 100.0 / 96.0).round() as i32;
    format!(
        "{dpi} DPI（约 {percent}%）· {}",
        platform::dpi_awareness_desc()
    )
}

pub fn summary() -> String {
    format!(
        "{} · Rust · {} · {}",
        os_family(),
        if cfg!(target_pointer_width = "64") {
            "x64"
        } else {
            "x86"
        },
        if platform::is_elevated() {
            "管理员"
        } else {
            "标准用户"
        }
    )
}

pub fn items(cfg: &AppConfig, start_ok: bool, stop_ok: bool, hook: Option<&MouseHook>) -> Vec<EnvItem> {
    let mut items = Vec::new();
    let mut push = |label: &str, value: String, warn: bool| {
        items.push(EnvItem {
            label: label.to_string(),
            value,
            warn,
        });
    };

    push("操作系统", os_long(), false);
    push("系统 / 进程", arch_long(), false);
    push("运行库", format!("{}（Win10 / 11 直接运行，无需安装）", runtime_long()), false);
    push("运行权限", elevation_long(), !platform::is_elevated());

    let (hook_value, hook_warn) = match hook {
        None => ("尚未安装".to_string(), true),
        Some(h) if h.installed() => (
            "已安装（全局侧键监听正常，前台为管理员窗口也有效）".to_string(),
            false,
        ),
        Some(h) => (
            format!(
                "安装失败（错误码 {}，可能被安全软件拦截）",
                h.install_error()
            ),
            true,
        ),
    };
    push("鼠标钩子", hook_value, hook_warn);

    push("触发侧键", hotkey_text::side_name(cfg.trigger).to_string(), false);
    push(
        "启用热键",
        format!(
            "{} · {}",
            hotkey_text::text(cfg.start_mod, cfg.start_vk),
            if start_ok { "已注册" } else { "注册失败（可能被别的程序占用）" }
        ),
        !start_ok,
    );
    push(
        "停用热键",
        format!(
            "{} · {}",
            hotkey_text::text(cfg.stop_mod, cfg.stop_vk),
            if stop_ok { "已注册" } else { "注册失败（可能被别的程序占用）" }
        ),
        !stop_ok,
    );
    push("显示缩放", dpi_long(), false);
    push("配置文件", AppConfig::file_path().to_string_lossy().to_string(), false);
    push(
        "程序目录",
        format!("{}\\", AppConfig::exe_dir().to_string_lossy()),
        false,
    );

    items
}
