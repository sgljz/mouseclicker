//! 运行时启用 Common Controls v6 视觉样式（等价于原清单里的 comctl32 v6 依赖，
//! 让复选框 / 下拉框 / 输入框保持 Win10/11 原生外观）。
//! 实现方式：把清单写到用户目录，通过 CreateActCtxW + ActivateActCtx 激活。

use std::fs;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    ActivateActCtx, CreateActCtxW, DeactivateActCtx, ReleaseActCtx, ACTCTXW,
};

use super::wide;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.1.0.0" name="MouseClicker.app" type="win32" />
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
    </dependentAssembly>
  </dependency>
</assembly>
"#;

pub struct VisualStyles {
    ctx: HANDLE,
    cookie: usize,
}

impl VisualStyles {
    /// 启用视觉样式；任何一步失败都静默返回 None（界面退化为经典样式，不影响功能）。
    pub fn enable() -> Option<Self> {
        let dir = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(std::env::temp_dir)
            .join("MouseClicker");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("MouseClicker.manifest");
        if fs::write(&path, MANIFEST.as_bytes()).is_err() {
            return None;
        }

        let src = wide(&path.to_string_lossy());
        let ctx = unsafe {
            let actx = ACTCTXW {
                cbSize: std::mem::size_of::<ACTCTXW>() as u32,
                dwFlags: 0,
                lpSource: src.as_ptr(),
                wProcessorArchitecture: 0,
                wLangId: 0,
                lpAssemblyDirectory: std::ptr::null(),
                lpResourceName: std::ptr::null::<u16>(),
                lpApplicationName: std::ptr::null::<u16>(),
                hModule: null_mut(),
            };
            CreateActCtxW(&actx)
        };
        if ctx.is_null() || ctx == INVALID_HANDLE_VALUE {
            return None;
        }

        let mut cookie: usize = 0;
        if unsafe { ActivateActCtx(ctx, &mut cookie) } == 0 {
            unsafe {
                ReleaseActCtx(ctx);
            }
            return None;
        }

        Some(VisualStyles { ctx, cookie })
    }
}

impl Drop for VisualStyles {
    fn drop(&mut self) {
        unsafe {
            DeactivateActCtx(0, self.cookie);
            ReleaseActCtx(self.ctx);
        }
    }
}
