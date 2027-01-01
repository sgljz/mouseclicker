# 鼠标连点器-Rust

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows)
![Release](https://img.shields.io/badge/release-v1.0.0-blue)
![License](https://img.shields.io/badge/license-MIT-green)

按住鼠标侧键（前进 / 后退键）期间持续自动左键连点，松开立即停止的 Windows 小工具。本项目是 C# 版（`鼠标连点器-C#`）的完整 Rust 重写，单文件 exe、免安装。

> ⚠️ **风险提示**：模拟键鼠输入可能违反部分游戏 / 软件用户协议，存在被封禁或判定为第三方辅助的风险；请自行判断使用场景。程序需要管理员权限，才能对以管理员权限运行的游戏或程序生效。

## 功能特性

- **按住侧键连点**：按住指定侧键立即开始左键连点，松开立即停止，适合类 Roguelike 游戏等长按左键的场景
- **全局开关热键**：默认 `F8` 启用监听、`F10` 停用监听，支持按键录制改绑（F1–F24 / 字母 / 数字 / 小键盘，可加 Ctrl / Alt / Shift）
- **触发侧键可选**：任一侧键 / 后退键（XBUTTON1）/ 前进键（XBUTTON2）
- **低延迟调度引擎**：默认间隔 10–10000ms，运行中修改立即生效；首拍即触发，QPC 误差补偿，`timeBeginPeriod(1)` + 短间隔末尾自旋
- **可选拦截侧键**：启用监听期间侧键消息不转发给游戏或其他程序，避免触发游戏内侧键绑定
- **全局低级鼠标钩子**：`WH_MOUSE_LL` 独立线程监听，过滤注入事件，不误触发
- **托盘常驻与提示音**：关闭窗口最小化到托盘，热键与侧键监听继续有效；启用 / 停用播放合成提示音
- **运行环境窗口**：展示系统、运行库、权限、钩子错误码、热键、DPI 与路径，可一键复制
- **原生 Win32 自绘界面**：GDI+ 抗锯齿绘制 + 原生 EDIT / COMBOBOX / BUTTON 子控件，单文件约 459KB

## 下载安装

在本仓库 **Releases** 页下载 `v1.0.0` 附件：

| 项目 | 说明 |
|---|---|
| 附件名 | `MouseClicker-Rust-v1.0.0.exe`（中文全称「鼠标连点器-Rust.exe」；因 GitHub 附件名会剥离中文，发布采用 ASCII 名称） |
| 体积 / SHA-256 | 470,016 字节；`257e049d68ec92cccaddd66cb7c1293413634488cad8677f30c0b56beac44aa5` |
| 运行环境 | Windows 10 / 11（x64）；无需 .NET、无需安装运行库 |
| 使用方式 | 双击运行，同意 UAC 提权；内嵌图标与 `requireAdministrator` 清单。拷贝到其他 Win10/11 电脑即可使用，不带 ini 时按默认参数运行 |

## 使用方法

1. 双击 `鼠标连点器-Rust.exe`，同意 UAC 提权。
2. 点「启用」或按 **F8**：进入待机监听（全局鼠标钩子就绪）。
3. 游戏中按住侧键：立即开始左键连点；松开侧键：立即停止（触发侧键默认后退键，可在界面改为前进键或任一侧键）。
4. 点「停用」或按 **F10**：关闭监听，侧键恢复原功能。
5. 关闭窗口 = 最小化到托盘，热键与监听继续有效；右键托盘图标可退出。
6. 配置文件为 exe 同目录的 `MouseClicker.ini`（删除即恢复默认，键名与 C# 版完全一致，可共用旧配置）。

## 构建

环境要求：Rust 工具链（stable，`x86_64-pc-windows-gnu` 目标，仅依赖 `windows-sys 0.101`）、MSYS2 binutils（`as.exe` 用于 raw-dylib，`windres.exe` 用于编译图标与清单资源）。

```bat
build.cmd
```

脚本会编译 release 并把主程序、控制台自检版拷回项目目录，输出 `鼠标连点器-Rust.exe` 与 `鼠标连点器-Rust-自检.exe`。

`build.cmd` 默认使用系统 PATH 中的 `cargo` 与 `windres`；也可设置环境变量 `WB_DEPEND` 指向自定义工具链根目录（内含 `rustup\`、`cargo\`、`tools\msys2-binutils\`），脚本会据此配置 `RUSTUP_HOME`、`CARGO_HOME`、`PATH`，并将 `CARGO_TARGET_DIR` 默认设为该目录下的 `build\mouseclicker`。

> 若使用 GNU 工具链且项目路径含中文，请将 `CARGO_TARGET_DIR` 设为纯 ASCII 目录：`dlltool.exe` 无法正确处理中文路径下的导入库生成。
>
> 若环境中没有 `windres`，`build.rs` 会告警并跳过图标 / 清单嵌入，程序仍可运行：运行时自动启用 DPI 感知、视觉样式、运行时图标，未提权时弹窗引导 `runas` 重启。

## 自检

| 命令 | 用途 |
|---|---|
| `鼠标连点器-Rust-自检.exe`（或 `鼠标连点器-Rust.exe --selftest`，需管理员终端） | 环境检测、钩子安装与保活、25ms×1s 干跑调度精度（34–48 次为合格）、注入失败计数 |
| `cargo test` | 8 项单元测试：INI 兼容解析 / 往返、热键冲突回退、越界值、热键/侧键文案、WAV 头与波形 |

## 项目结构

| 路径 | 说明 |
|---|---|
| `src/main.rs` | GUI 入口：`--selftest`、单实例互斥、提权检测与 `runas` 引导、异常兜底 |
| `src/bin/selftest.rs` | 控制台自检入口 |
| `src/config.rs` | `MouseClicker.ini` 读写（键名、取值、解析规则、原子写入与 C# 版一致） |
| `src/core/hook.rs` | `WH_MOUSE_LL` 全局鼠标钩子：独立线程 + 消息泵、注入过滤、侧键状态机、可选拦截 |
| `src/core/engine.rs` | 连点引擎：`SendInput`、QPC 误差补偿、`timeBeginPeriod(1)`、短间隔自旋、间隔热改 |
| `src/ui/` | 主窗口自绘与原生子控件、运行环境窗口、配色与绘制工具 |
| `src/platform/` | 提权、剪贴板、DPI、图标、注册表读取、视觉样式、互斥体等平台封装 |
| `src/sound.rs` / `src/hotkey_text.rs` / `src/crashlog.rs` / `src/env_report.rs` | 提示音合成、热键/侧键文案、崩溃日志、运行环境检测 |
| `src/selftest.rs` | 自检：环境 → 钩子保活 → 干跑调度精度 |
| `app.ico` / `app.rc` / `MouseClicker.manifest` | 图标、资源脚本与清单（主程序嵌入） |
| `build.rs` / `build.cmd` | 资源编译与一键构建 |
| `.gitignore` | 排除本机 ini、运行产物、编译目录与 `*.exe`（编译结果走 Release，不进仓库） |
| `LICENSE` | MIT 许可证 |

## 与原 C# 版的差异

| 项 | C# 版（鼠标连点器-C#） | Rust 版（鼠标连点器-Rust） |
|---|---|---|
| 运行环境 | .NET Framework 4.0+（Win7–11） | 静态链接单文件，**仅保证 Win10 / 11** |
| 可执行文件 | 约 54 KB | 约 459 KB（LTO + strip），仍无外部运行库依赖 |
| 界面实现 | WinForms 自绘 + 原生子控件 | Win32 双缓冲自绘 + 原生 EDIT / COMBOBOX / BUTTON；布局、配色、文案一致 |
| 环境窗口运行库行 | `.NET Framework` 版本 | 改为 Rust 静态链接运行库说明 |
| 钩子 / 提示音 / 托盘 | WinForms + `SendInput` | 同一套 Win32 接口（`WH_MOUSE_LL`、`SendInput`、`PlaySoundW`、`Shell_NotifyIconW`），逻辑逐项移植 |
| 工具链 | Windows 自带 `csc.exe` | rustup GNU 工具链 + MSYS2 binutils，target 目录须为英文路径 |

## 已知边界

- 仅保证 Windows 10 / 11（Rust 1.101 与 `windows-sys 0.101` 不再支持 Win7 / 8）。
- 部分游戏使用 Raw Input 或屏蔽低级钩子时可能无法感知模拟点击；真实管理员权限下的侧键连点效果需在本机实测确认。
- 启用「拦截侧键」后侧键在本程序监听期间不会传给其他程序；不勾选则侧键同时保留原功能。

## 许可协议

本项目采用 [MIT License](LICENSE) 许可。
