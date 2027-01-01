//! 配置持久化：与 exe 同目录的 MouseClicker.ini（删掉即可恢复默认）。
//!
//! 键名、取值、解析规则、原子写入方式与原 C# 版完全一致，可直接复用已有配置文件。

use std::fs;
use std::path::{Path, PathBuf};

/// 触发侧键
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SideTrigger {
    /// 任一侧键
    Any = 0,
    /// XBUTTON1，多数鼠标为“后退键”
    Back = 1,
    /// XBUTTON2，多数鼠标为“前进键”
    Forward = 2,
}

impl SideTrigger {
    pub fn from_index(idx: i32) -> SideTrigger {
        match idx {
            1 => SideTrigger::Back,
            2 => SideTrigger::Forward,
            _ => SideTrigger::Any,
        }
    }
}

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConfig {
    pub start_mod: u32,
    pub start_vk: u32,
    pub stop_mod: u32,
    pub stop_vk: u32,
    pub interval: i32,
    pub trigger: SideTrigger,
    pub block_side: bool,
    pub sound: bool,
}

impl AppConfig {
    pub const DEFAULT_START_VK: u32 = 0x77; // F8
    pub const DEFAULT_STOP_VK: u32 = 0x79; // F10
    pub const DEFAULT_INTERVAL: i32 = 40;

    pub const MIN_INTERVAL: i32 = 10;
    pub const MAX_INTERVAL: i32 = 10000;

    pub fn default_config() -> Self {
        AppConfig {
            start_mod: 0,
            start_vk: Self::DEFAULT_START_VK,
            stop_mod: 0,
            stop_vk: Self::DEFAULT_STOP_VK,
            interval: Self::DEFAULT_INTERVAL,
            trigger: SideTrigger::Any,
            block_side: false,
            sound: true,
        }
    }

    /// 程序所在目录（exe 同目录）
    pub fn exe_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn file_path() -> PathBuf {
        Self::exe_dir().join("MouseClicker.ini")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::file_path())
    }

    pub fn load_from(path: &Path) -> Self {
        match fs::read(path) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                Self::parse(text)
            }
            // 读不出来就用默认值，不打断启动
            Err(_) => Self::default_config(),
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut c = Self::default_config();

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }

            let Some(eq) = line.find('=') else { continue };
            if eq == 0 {
                continue;
            }

            let key = line[..eq].trim().to_ascii_lowercase();
            let val = line[eq + 1..].trim();

            match key.as_str() {
                "startmod" => {
                    if let Ok(v) = val.parse::<u32>() {
                        c.start_mod = v & 0x7;
                    }
                }
                "startvk" => {
                    if let Ok(v) = val.parse::<u32>() {
                        if v > 0 && v <= 0xFF {
                            c.start_vk = v;
                        }
                    }
                }
                "stopmod" => {
                    if let Ok(v) = val.parse::<u32>() {
                        c.stop_mod = v & 0x7;
                    }
                }
                "stopvk" => {
                    if let Ok(v) = val.parse::<u32>() {
                        if v > 0 && v <= 0xFF {
                            c.stop_vk = v;
                        }
                    }
                }
                "interval" => {
                    if let Ok(v) = val.parse::<i32>() {
                        if (Self::MIN_INTERVAL..=Self::MAX_INTERVAL).contains(&v) {
                            c.interval = v;
                        }
                    }
                }
                "trigger" => {
                    c.trigger = match val {
                        "back" => SideTrigger::Back,
                        "forward" => SideTrigger::Forward,
                        _ => SideTrigger::Any,
                    };
                }
                "blockside" => c.block_side = parse_bool(val, false),
                "sound" => c.sound = parse_bool(val, true),
                _ => {}
            }
        }

        if c.start_vk == c.stop_vk && c.start_mod == c.stop_mod {
            c.stop_mod = 0;
            c.stop_vk = Self::DEFAULT_STOP_VK;
            if c.start_vk == c.stop_vk && c.start_mod == c.stop_mod {
                c.start_mod = 0;
                c.start_vk = Self::DEFAULT_START_VK;
            }
        }

        c
    }

    pub fn to_ini_string(&self) -> String {
        let trigger = match self.trigger {
            SideTrigger::Back => "back",
            SideTrigger::Forward => "forward",
            SideTrigger::Any => "any",
        };

        let lines = [
            "# MouseClicker 鼠标连点器配置（删掉本文件即可恢复默认）".to_string(),
            "# trigger: any=任一侧键 back=后退键(XBUTTON1) forward=前进键(XBUTTON2)".to_string(),
            format!("startMod={}", self.start_mod),
            format!("startVk={}", self.start_vk),
            format!("stopMod={}", self.stop_mod),
            format!("stopVk={}", self.stop_vk),
            format!("interval={}", self.interval),
            format!("trigger={}", trigger),
            format!("blockSide={}", if self.block_side { "1" } else { "0" }),
            format!("sound={}", if self.sound { "1" } else { "0" }),
        ];

        let mut s = lines.join("\r\n");
        s.push_str("\r\n");
        s
    }

    pub fn save(&self) {
        let path = Self::file_path();
        let tmp = path.with_extension("ini.tmp");

        // 只读目录等情况下静默失败，功能不受影响
        let _ = (|| -> std::io::Result<()> {
            fs::write(&tmp, self.to_ini_string().as_bytes())?;
            if path.exists() {
                if fs::rename(&tmp, &path).is_err() {
                    let _ = fs::remove_file(&path);
                    fs::rename(&tmp, &path)?;
                }
            } else {
                fs::rename(&tmp, &path)?;
            }
            Ok(())
        })();
    }
}

fn parse_bool(s: &str, def: bool) -> bool {
    match s.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => true,
        "0" | "false" | "off" | "no" => false,
        _ => def,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_existing_csharp_ini() {
        let text = "# MouseClicker 鼠标连点器配置（删掉本文件即可恢复默认）\r\n\
                    # trigger: any=任一侧键 back=后退键(XBUTTON1) forward=前进键(XBUTTON2)\r\n\
                    startMod=0\r\nstartVk=119\r\nstopMod=0\r\nstopVk=121\r\n\
                    interval=40\r\ntrigger=back\r\nblockSide=0\r\nsound=1\r\n";
        let c = AppConfig::parse(text);
        assert_eq!(c.start_mod, 0);
        assert_eq!(c.start_vk, 0x77);
        assert_eq!(c.stop_mod, 0);
        assert_eq!(c.stop_vk, 0x79);
        assert_eq!(c.interval, 40);
        assert_eq!(c.trigger, SideTrigger::Back);
        assert!(!c.block_side);
        assert!(c.sound);
    }

    #[test]
    fn defaults_and_round_trip() {
        let c = AppConfig::default_config();
        assert_eq!(c.trigger, SideTrigger::Any);
        assert_eq!(c.interval, 40);
        assert_eq!(AppConfig::parse(&c.to_ini_string()), c);
    }

    #[test]
    fn duplicate_hotkeys_fall_back() {
        let c = AppConfig::parse("startMod=2\nstartVk=65\nstopMod=2\nstopVk=65\n");
        assert_eq!((c.stop_mod, c.stop_vk), (0, AppConfig::DEFAULT_STOP_VK));
        assert_eq!((c.start_mod, c.start_vk), (2, 65));

        let c = AppConfig::parse("startMod=0\nstartVk=121\nstopMod=0\nstopVk=121\n");
        assert_eq!((c.stop_mod, c.stop_vk), (0, AppConfig::DEFAULT_STOP_VK));
        assert_eq!((c.start_mod, c.start_vk), (0, AppConfig::DEFAULT_START_VK));
    }

    #[test]
    fn rejects_out_of_range_values() {
        let c = AppConfig::parse("interval=5\nstartVk=300\nstopVk=0\nblockside=maybe\nsound=off\n");
        assert_eq!(c.interval, 40);
        assert_eq!(c.start_vk, 0x77);
        assert_eq!(c.stop_vk, 0x79);
        assert!(!c.block_side);
        assert!(!c.sound);
    }
}
