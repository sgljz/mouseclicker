//! 构建脚本：用 windres 把 app.ico 与 MouseClicker.manifest 编进主程序资源。
//! （仅主程序 MouseClicker.exe 嵌入；控制台自检版 MouseClickerSelftest.exe 不嵌入，与原 C# 版一致）
//! 若环境里找不到 windres，则跳过嵌入并给出告警——程序仍可运行，
//! 运行时兜底逻辑（DPI 感知、提权引导、运行时视觉样式、运行时图标）会接管。
//!
//! 说明：windres 的预处理走 ANSI 命令行，且相对资源路径按当前目录解析，
//! 因此先把 app.rc / app.ico / 清单复制到 OUT_DIR（纯 ASCII 目录）再编译，
//! 避免工程路径含中文时预处理失败。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(embedded_manifest)");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=MouseClicker.manifest");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");

    // 冒烟测试用开关：设置后不嵌入清单（可非提权启动，仅用于界面自测）
    if std::env::var_os("MOUSECLICKER_SKIP_RESOURCE").is_some() {
        println!("cargo:warning=MOUSECLICKER_SKIP_RESOURCE 已设置，跳过资源嵌入（仅冒烟测试）");
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target = std::env::var("TARGET").unwrap_or_default();

    let res_target = if target.starts_with("x86_64") {
        "pe-x86-64"
    } else if target.starts_with("i686") {
        "pe-i386"
    } else if target.starts_with("aarch64") {
        "pe-aarch64"
    } else {
        println!("cargo:warning=未知目标架构 {target}，跳过图标/清单嵌入");
        return;
    };

    let windres = std::env::var("WINDRES")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "windres.exe".to_string());

    // 在 ASCII 的 OUT_DIR 内准备资源编译工作区
    let rc = out_dir.join("app.rc");
    let icon = out_dir.join("app.ico");
    let manifest = out_dir.join("MouseClicker.manifest");
    let copy_ok = fs::copy(manifest_dir.join("app.rc"), &rc).is_ok()
        && fs::copy(manifest_dir.join("app.ico"), &icon).is_ok()
        && fs::copy(manifest_dir.join("MouseClicker.manifest"), &manifest).is_ok();

    if !copy_ok {
        println!("cargo:warning=复制资源文件到 OUT_DIR 失败，跳过图标/清单嵌入，改用运行时兜底");
        return;
    }

    let obj_name = "app_res.o";
    let obj = out_dir.join(obj_name);

    let output = Command::new(&windres)
        .current_dir(&out_dir)
        .arg("--preprocessor=type") // app.rc 无 #include/#define，用 cmd 内置 type 直通，免依赖 gcc
        .arg("--input")
        .arg("app.rc")
        .arg("--output")
        .arg(obj_name)
        .arg(format!("--target={res_target}"))
        .output();

    match output {
        Ok(out) if out.status.success() && obj.exists() => {
            println!("cargo:rustc-link-arg-bin=MouseClicker={}", obj.display());
            println!("cargo:rustc-cfg=embedded_manifest");
        }
        Ok(out) => {
            println!(
                "cargo:warning=windres 执行失败（{}），跳过图标/清单嵌入，改用运行时兜底",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Err(err) => {
            println!(
                "cargo:warning=未找到 windres（{err}），跳过图标/清单嵌入，改用运行时兜底"
            );
        }
    }
}
