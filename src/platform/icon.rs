//! 从内嵌的 app.ico 字节在运行时创建 HICON（不依赖资源编译器）。

use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, HICON};

const APP_ICO: &[u8] = include_bytes!("../../app.ico");

fn read_u16(data: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([data[off], data[off + 1]])
}

fn read_u32(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

/// 选择尺寸最接近 `size` 的图标条目并创建 HICON；失败返回空指针。
pub fn load_app_icon(size: i32) -> HICON {
    let data = APP_ICO;
    if data.len() < 6 {
        return std::ptr::null_mut();
    }
    let count = read_u16(data, 4) as usize;

    let mut best: Option<(usize, usize, i32)> = None; // (offset, bytes, distance)

    for i in 0..count {
        let off = 6 + i * 16;
        if off + 16 > data.len() {
            break;
        }
        let w = if data[off] == 0 { 256 } else { data[off] as i32 };
        let bytes = read_u32(data, off + 8) as usize;
        let image_off = read_u32(data, off + 12) as usize;
        if image_off + bytes > data.len() || bytes == 0 {
            continue;
        }
        let dist = (w - size).abs();
        if best.map_or(true, |(_, _, d)| dist < d) {
            best = Some((image_off, bytes, dist));
        }
    }

    let Some((image_off, bytes, _)) = best else {
        return std::ptr::null_mut();
    };

    unsafe {
        CreateIconFromResourceEx(
            data[image_off..].as_ptr(),
            bytes as u32,
            1,          // fIcon = TRUE
            0x0003_0000, // dwVer
            size,
            size,
            0,
        )
    }
}
