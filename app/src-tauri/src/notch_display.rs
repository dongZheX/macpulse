//! Native macOS Built-in Display "Skip Notch" (16:10 non-notch HiDPI mode) controller.
//!
//! Uses Apple's real exported `kCGDisplayShowDuplicateLowResolutionModes` key and the modern
//! `CGBeginDisplayConfiguration` / `CGConfigureDisplayWithDisplayMode` /
//! `CGCompleteDisplayConfiguration` transaction API to toggle ONLY the built-in MacBook display
//! between its native notch HiDPI mode (e.g. 1512×982 @ 120Hz) and Apple's 16:10 non-notch HiDPI
//! mode (e.g. 1512×945 @ 120Hz), preserving 120Hz ProMotion and 2x Retina sharpness.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct NotchDisplayStatus {
    /// True if this Mac has a built-in display with both notch and 16:10 non-notch HiDPI modes.
    pub supported: bool,
    /// True if currently in 16:10 non-notch mode (menu bar skips the notch).
    pub notch_hidden: bool,
    pub current_resolution: String,
    pub alternate_resolution: String,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::NotchDisplayStatus;
    use std::ffi::c_void;

    type CGDirectDisplayID = u32;
    type CGDisplayModeRef = *const c_void;
    type CGDisplayConfigRef = *mut c_void;
    type CFArrayRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    type CFIndex = isize;
    type CGError = i32;

    /// `kCGConfigurePermanently` = 2 (persists across apps cleanly without reverting)
    const K_CG_CONFIGURE_PERMANENTLY: u32 = 2;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGDisplayShowDuplicateLowResolutionModes: CFStringRef;

        fn CGGetOnlineDisplayList(
            max_displays: u32,
            online_displays: *mut CGDirectDisplayID,
            display_count: *mut u32,
        ) -> CGError;
        fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> u32;
        fn CGDisplayCopyDisplayMode(display: CGDirectDisplayID) -> CGDisplayModeRef;
        fn CGDisplayCopyAllDisplayModes(
            display: CGDirectDisplayID,
            options: CFDictionaryRef,
        ) -> CFArrayRef;
        fn CGBeginDisplayConfiguration(config: *mut CGDisplayConfigRef) -> CGError;
        fn CGConfigureDisplayWithDisplayMode(
            config: CGDisplayConfigRef,
            display: CGDirectDisplayID,
            mode: CGDisplayModeRef,
            options: CFDictionaryRef,
        ) -> CGError;
        fn CGCompleteDisplayConfiguration(config: CGDisplayConfigRef, option: u32) -> CGError;
        fn CGCancelDisplayConfiguration(config: CGDisplayConfigRef) -> CGError;
        fn CGDisplayModeGetWidth(mode: CGDisplayModeRef) -> usize;
        fn CGDisplayModeGetHeight(mode: CGDisplayModeRef) -> usize;
        fn CGDisplayModeGetPixelWidth(mode: CGDisplayModeRef) -> usize;
        fn CGDisplayModeGetPixelHeight(mode: CGDisplayModeRef) -> usize;
        fn CGDisplayModeGetRefreshRate(mode: CGDisplayModeRef) -> f64;
        fn CGDisplayModeRelease(mode: CGDisplayModeRef);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFArrayGetCount(arr: CFArrayRef) -> CFIndex;
        fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: CFIndex) -> CFTypeRef;
        fn CFDictionaryCreate(
            allocator: CFAllocatorRef,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            num_values: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;
        static kCFBooleanTrue: CFTypeRef;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
    }

    fn find_builtin_display() -> Option<CGDirectDisplayID> {
        let mut displays = [0u32; 16];
        let mut count: u32 = 0;
        let err = unsafe { CGGetOnlineDisplayList(16, displays.as_mut_ptr(), &mut count) };
        if err != 0 {
            return None;
        }
        displays[..count as usize]
            .iter()
            .copied()
            .find(|&id| unsafe { CGDisplayIsBuiltin(id) != 0 })
    }

    /// Uses Apple's real exported `kCGDisplayShowDuplicateLowResolutionModes` CFString constant
    /// (whose runtime string value is `"kCGDisplayResolution"`) so HiDPI modes like 1512×945 @ 120Hz
    /// are returned reliably on macOS 14–26.
    unsafe fn make_hidpi_options() -> CFDictionaryRef {
        let keys = [unsafe { kCGDisplayShowDuplicateLowResolutionModes as CFTypeRef }];
        let vals = [unsafe { kCFBooleanTrue }];
        unsafe {
            CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            )
        }
    }

    #[derive(Clone, Copy)]
    struct ModeInfo {
        mode: CGDisplayModeRef,
        w: usize,
        h: usize,
        pw: usize,
        ph: usize,
        hz: f64,
    }

    unsafe fn read_mode(m: CGDisplayModeRef) -> ModeInfo {
        ModeInfo {
            mode: m,
            w: unsafe { CGDisplayModeGetWidth(m) },
            h: unsafe { CGDisplayModeGetHeight(m) },
            pw: unsafe { CGDisplayModeGetPixelWidth(m) },
            ph: unsafe { CGDisplayModeGetPixelHeight(m) },
            hz: unsafe { CGDisplayModeGetRefreshRate(m) },
        }
    }

    /// Finds the paired notch / non-notch HiDPI mode with identical width, Retina pixelWidth,
    /// and ProMotion refresh rate (height difference between 18pt and 90pt).
    unsafe fn find_notch_pair(
        display: CGDirectDisplayID,
    ) -> Option<(
        ModeInfo,
        Option<ModeInfo>,
        Option<ModeInfo>,
        CFArrayRef,
        CGDisplayModeRef,
    )> {
        let cur_ref = unsafe { CGDisplayCopyDisplayMode(display) };
        if cur_ref.is_null() {
            return None;
        }
        let cur = unsafe { read_mode(cur_ref) };
        let opts = unsafe { make_hidpi_options() };
        let arr = unsafe { CGDisplayCopyAllDisplayModes(display, opts) };
        if !opts.is_null() {
            unsafe { CFRelease(opts) };
        }
        if arr.is_null() {
            unsafe { CGDisplayModeRelease(cur_ref) };
            return None;
        }

        let count = unsafe { CFArrayGetCount(arr) };
        let mut shorter: Option<ModeInfo> = None;
        let mut taller: Option<ModeInfo> = None;

        for i in 0..count {
            let mref = unsafe { CFArrayGetValueAtIndex(arr, i) };
            if mref.is_null() {
                continue;
            }
            let mi = unsafe { read_mode(mref) };
            if mi.w != cur.w || mi.pw != cur.pw || (mi.hz - cur.hz).abs() > 1.5 {
                continue;
            }
            let diff = mi.h as isize - cur.h as isize;
            if (-90..=-18).contains(&diff) {
                // Prefer closest to standard 16:10 notch offset (~37pt HiDPI / ~74px native)
                if shorter.map(|s| mi.h > s.h).unwrap_or(true) {
                    shorter = Some(mi);
                }
            } else if (18..=90).contains(&diff) {
                if taller.map(|t| mi.h < t.h).unwrap_or(true) {
                    taller = Some(mi);
                }
            }
        }

        Some((cur, shorter, taller, arr, cur_ref))
    }

    pub fn get_status() -> NotchDisplayStatus {
        let Some(display) = find_builtin_display() else {
            return NotchDisplayStatus {
                supported: false,
                notch_hidden: false,
                current_resolution: String::new(),
                alternate_resolution: String::new(),
            };
        };

        unsafe {
            let Some((cur, shorter, taller, arr, cur_ref)) = find_notch_pair(display) else {
                return NotchDisplayStatus {
                    supported: false,
                    notch_hidden: false,
                    current_resolution: String::new(),
                    alternate_resolution: String::new(),
                };
            };

            let status = if let Some(t) = taller {
                NotchDisplayStatus {
                    supported: true,
                    notch_hidden: true,
                    current_resolution: format!("{}×{} ({:.0}Hz 无刘海)", cur.w, cur.h, cur.hz),
                    alternate_resolution: format!("{}×{} ({:.0}Hz 原厂)", t.w, t.h, t.hz),
                }
            } else if let Some(s) = shorter {
                NotchDisplayStatus {
                    supported: true,
                    notch_hidden: false,
                    current_resolution: format!("{}×{} ({:.0}Hz 原厂)", cur.w, cur.h, cur.hz),
                    alternate_resolution: format!("{}×{} ({:.0}Hz 无刘海)", s.w, s.h, s.hz),
                }
            } else {
                NotchDisplayStatus {
                    supported: false,
                    notch_hidden: false,
                    current_resolution: format!("{}×{}", cur.w, cur.h),
                    alternate_resolution: String::new(),
                }
            };

            CFRelease(arr);
            CGDisplayModeRelease(cur_ref);
            status
        }
    }

    pub fn set_notch_hidden(hide: bool) -> Result<NotchDisplayStatus, String> {
        let display = find_builtin_display().ok_or_else(|| "未检测到内置刘海屏幕".to_string())?;
        unsafe {
            let Some((cur, shorter, taller, arr, cur_ref)) = find_notch_pair(display) else {
                return Err("当前显示器不支持 16:10 无刘海模式".to_string());
            };

            let target = if hide { shorter } else { taller };
            let res = if let Some(t) = target {
                let mut config: CGDisplayConfigRef = std::ptr::null_mut();
                let begin_err = CGBeginDisplayConfiguration(&mut config);
                if begin_err != 0 || config.is_null() {
                    Err(format!("初始化显示器配置失败 (CGError={begin_err})"))
                } else {
                    let cfg_err =
                        CGConfigureDisplayWithDisplayMode(config, display, t.mode, std::ptr::null());
                    if cfg_err != 0 {
                        CGCancelDisplayConfiguration(config);
                        Err(format!("配置无刘海分辨率失败 (CGError={cfg_err})"))
                    } else {
                        let done_err =
                            CGCompleteDisplayConfiguration(config, K_CG_CONFIGURE_PERMANENTLY);
                        if done_err == 0 {
                            Ok(())
                        } else {
                            Err(format!("提交无刘海显示配置失败 (CGError={done_err})"))
                        }
                    }
                }
            } else {
                let _ = (cur.ph, cur.pw);
                Ok(())
            };

            CFRelease(arr);
            CGDisplayModeRelease(cur_ref);
            res?;
        }
        Ok(get_status())
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::NotchDisplayStatus;
    pub fn get_status() -> NotchDisplayStatus {
        NotchDisplayStatus {
            supported: false,
            notch_hidden: false,
            current_resolution: String::new(),
            alternate_resolution: String::new(),
        }
    }
    pub fn set_notch_hidden(_hide: bool) -> Result<NotchDisplayStatus, String> {
        Err("仅支持 macOS 内置刘海屏".to_string())
    }
}

pub fn get_notch_status() -> NotchDisplayStatus {
    imp::get_status()
}

pub fn set_notch_hidden(hide: bool) -> Result<NotchDisplayStatus, String> {
    imp::set_notch_hidden(hide)
}
