@echo off
chcp 65001 >nul
rem =====================================================================
rem  MouseClicker-Rust build script
rem  Toolchain: system cargo/windres by default; set WB_DEPEND to a custom
rem  toolchain root (containing rustup\, cargo\, tools\msys2-binutils\) to override
rem  Outputs: main exe (icon + admin manifest) and console selftest exe
rem =====================================================================
setlocal
cd /d "%~dp0"

if not defined WB_DEPEND goto :depend_ready
for %%I in ("%WB_DEPEND%") do set "WB_DEPEND=%%~fI"
set "RUSTUP_HOME=%WB_DEPEND%\rustup"
set "CARGO_HOME=%WB_DEPEND%\cargo"
if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%WB_DEPEND%\build\mouseclicker"
set "TC=%RUSTUP_HOME%\toolchains\stable-x86_64-pc-windows-gnu"
set "PATH=%CARGO_HOME%\bin;%WB_DEPEND%\tools\msys2-binutils\mingw64\bin;%TC%\bin;%TC%\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;%PATH%"
:depend_ready

where cargo.exe >nul 2>nul
if errorlevel 1 (
    echo [ERROR] cargo not found. Install Rust ^(stable, x86_64-pc-windows-gnu^) or set WB_DEPEND to a toolchain root.
    exit /b 1
)

echo [*] Building MouseClicker-Rust ...
cargo build --release --bin MouseClicker --bin MouseClickerSelftest
if errorlevel 1 (
    echo [ERROR] build failed
    exit /b 1
)

copy /Y "%CARGO_TARGET_DIR%\release\MouseClicker.exe" "%~dp0鼠标连点器-Rust.exe" >nul
copy /Y "%CARGO_TARGET_DIR%\release\MouseClickerSelftest.exe" "%~dp0鼠标连点器-Rust-自检.exe" >nul

echo [OK] 鼠标连点器-Rust.exe / 鼠标连点器-Rust-自检.exe
endlocal
