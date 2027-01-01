//! 崩溃日志：写到用户目录（程序目录可能只读），超过 1 MB 自动轮转。
//! 路径：%LOCALAPPDATA%\MouseClicker\MouseClicker-crash.log

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const MAX_BYTES: u64 = 1024 * 1024;

static SYNC: Mutex<()> = Mutex::new(());

pub fn file_path() -> PathBuf {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(std::env::temp_dir);

    dir.join("MouseClicker").join("MouseClicker-crash.log")
}

pub fn write(message: &str) {
    if message.is_empty() {
        return;
    }

    let _guard = SYNC.lock();
    let _ = std::panic::catch_unwind(|| {
        let path = file_path();
        if let Some(dir) = path.parent() {
            if !dir.exists() {
                let _ = fs::create_dir_all(dir);
            }
        }

        if let Ok(info) = fs::metadata(&path) {
            if info.len() > MAX_BYTES {
                let mut old = path.clone().into_os_string();
                old.push(".old");
                let old = PathBuf::from(old);
                let _ = fs::remove_file(&old);
                let _ = fs::rename(&path, &old);
            }
        }

        let line = format!("{}  {}\r\n", timestamp(), message);
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(line.as_bytes());
        }
    });
}

fn timestamp() -> String {
    let mut st = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}
