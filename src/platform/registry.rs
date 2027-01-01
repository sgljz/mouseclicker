//! 只读注册表字符串查询（等价于 C# 的 Registry.GetValue）。

use std::ptr::null_mut;

use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};

use super::wide;

const HKLM: HKEY = HKEY_LOCAL_MACHINE;

/// 读取 HKLM\<subkey> 下 `<name>` 的字符串值；读不到返回 None。
pub fn get_hklm_string(subkey: &str, name: &str) -> Option<String> {
    let subkey_w = wide(subkey);
    let name_w = wide(name);

    unsafe {
        let mut len: u32 = 0;
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
        let r = RegGetValueW(
            HKLM,
            subkey_w.as_ptr(),
            name_w.as_ptr(),
            flags,
            null_mut(),
            null_mut(),
            &mut len,
        );
        if r != 0 || len == 0 {
            return None;
        }

        let mut buf: Vec<u16> = vec![0; (len as usize) / 2 + 1];
        let mut len2 = (buf.len() * 2) as u32;
        let r = RegGetValueW(
            HKLM,
            subkey_w.as_ptr(),
            name_w.as_ptr(),
            flags,
            null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut len2,
        );
        if r != 0 {
            return None;
        }

        let s = super::from_wide(&buf);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}
