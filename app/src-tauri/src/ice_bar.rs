//! Native macOS floating "Ice Bar" secondary menu bar panel.
//!
//! Engineered specifically for macOS 14–26 (Tahoe) with:
//! - Strict `autoreleasepool` isolation & RAII `CfRef` (zero ObjC / CoreFoundation leaks!)
//! - Direct linked `kCGWindow*` statics (zero per-window `CFString` allocation churn)
//! - 250ms `AXUIElementSetMessagingTimeout` (never stalls 6s on `SIGSTOP`-frozen apps)
//! - Multi-monitor bundle-ID track scoring + native Retina App Icons & SF Symbols + live badges
//! - Safe `setReleasedWhenClosed(false)` + leak-proof global & local click dismissal

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSBackingStoreType, NSBezelStyle, NSButton, NSButtonType, NSColor, NSEvent, NSEventMask,
        NSFont, NSImage, NSImageScaling, NSPanel, NSScreen, NSTextAlignment, NSTextField,
        NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
        NSVisualEffectView, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSObject, NSString};
    use tauri::{AppHandle, Manager};

    use crate::{EngineState, menubar_hide, spawn_open_reaped};

    // -------------------------------------------------------------------------
    // CoreFoundation / CoreGraphics / ApplicationServices C FFI + RAII Wrapper
    // -------------------------------------------------------------------------
    type CFTypeRef = *const c_void;
    type CFArrayRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFNumberRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    type AXUIElementRef = *const c_void;
    type CGWindowListOption = u32;
    type CGWindowID = u32;
    type CFIndex = isize;
    type CFTypeID = usize;

    const K_CG_WINDOW_LIST_OPTION_ALL: CGWindowListOption = 0;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_CF_NUMBER_SINT32_TYPE: i32 = 3;
    const K_CF_NUMBER_SINT64_TYPE: i32 = 4;
    const K_AX_ERROR_SUCCESS: i32 = 0;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGWindowLayer: CFStringRef;
        static kCGWindowBounds: CFStringRef;
        static kCGWindowOwnerPID: CFStringRef;
        static kCGWindowOwnerName: CFStringRef;
        static kCGWindowName: CFStringRef;

        fn CGWindowListCopyWindowInfo(
            option: CGWindowListOption,
            relative_to_window: CGWindowID,
        ) -> CFArrayRef;
        fn CGRectMakeWithDictionaryRepresentation(
            dict: CFDictionaryRef,
            rect: *mut CGRect,
        ) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
        fn CFStringGetTypeID() -> CFTypeID;
        fn CFArrayGetCount(arr: CFArrayRef) -> CFIndex;
        fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: CFIndex) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
        fn CFDictionaryCreate(
            allocator: CFAllocatorRef,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            num_values: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;
        fn CFNumberGetValue(num: CFNumberRef, the_type: i32, value_ptr: *mut c_void) -> bool;
        fn CFStringCreateWithCString(
            alloc: CFAllocatorRef,
            c_str: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: CFIndex,
            encoding: u32,
        ) -> bool;
        static kCFBooleanTrue: CFTypeRef;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> i32;
        fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> i32;
        fn AXValueGetValue(value: CFTypeRef, the_type: u32, value_ptr: *mut c_void) -> bool;
    }

    /// Null-safe RAII guard ensuring every owned `CFTypeRef` / `AXUIElementRef` is released on drop.
    struct CfGuard(CFTypeRef);

    impl CfGuard {
        fn new(ptr: CFTypeRef) -> Self {
            Self(ptr)
        }
        fn as_ptr(&self) -> CFTypeRef {
            self.0
        }
        fn is_null(&self) -> bool {
            self.0.is_null()
        }
    }

    impl Drop for CfGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn cf_str(s: &str) -> CfGuard {
        let c = CString::new(s).unwrap_or_else(|_| CString::new("").unwrap());
        let p = unsafe {
            CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), K_CF_STRING_ENCODING_UTF8)
        };
        CfGuard::new(p)
    }

    unsafe fn cf_string_to_rust(cf: CFTypeRef) -> Option<String> {
        if cf.is_null() {
            return None;
        }
        if unsafe { CFGetTypeID(cf) != CFStringGetTypeID() } {
            return None;
        }
        let mut buf = [0u8; 1024];
        let ok = unsafe {
            CFStringGetCString(
                cf,
                buf.as_mut_ptr() as *mut c_char,
                buf.len() as CFIndex,
                K_CF_STRING_ENCODING_UTF8,
            )
        };
        if !ok {
            return None;
        }
        let cstr = unsafe { CStr::from_ptr(buf.as_ptr() as *const c_char) };
        Some(cstr.to_string_lossy().into_owned())
    }

    unsafe fn dict_get_i64_key(dict: CFDictionaryRef, key: CFStringRef) -> Option<i64> {
        let val = unsafe { CFDictionaryGetValue(dict, key) };
        if val.is_null() {
            return None;
        }
        let mut out: i64 = 0;
        if unsafe {
            CFNumberGetValue(
                val,
                K_CF_NUMBER_SINT64_TYPE,
                &mut out as *mut i64 as *mut c_void,
            )
        } {
            Some(out)
        } else {
            let mut out32: i32 = 0;
            let ok32 = unsafe {
                CFNumberGetValue(
                    val,
                    K_CF_NUMBER_SINT32_TYPE,
                    &mut out32 as *mut i32 as *mut c_void,
                )
            };
            ok32.then_some(out32 as i64)
        }
    }

    unsafe fn dict_get_string_key(dict: CFDictionaryRef, key: CFStringRef) -> Option<String> {
        let val = unsafe { CFDictionaryGetValue(dict, key) };
        unsafe { cf_string_to_rust(val) }
    }

    unsafe fn dict_get_rect_key(dict: CFDictionaryRef, key: CFStringRef) -> Option<CGRect> {
        let val = unsafe { CFDictionaryGetValue(dict, key) };
        if val.is_null() {
            return None;
        }
        let mut rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0));
        if unsafe { CGRectMakeWithDictionaryRepresentation(val, &mut rect) } {
            Some(rect)
        } else {
            None
        }
    }

    fn create_ax_app_with_timeout(pid: i32) -> CfGuard {
        let g = CfGuard::new(unsafe { AXUIElementCreateApplication(pid) });
        if !g.is_null() {
            // 250ms timeout guarantees we NEVER stall for macOS's 6s default on SIGSTOP-frozen apps!
            unsafe { AXUIElementSetMessagingTimeout(g.as_ptr(), 0.25) };
        }
        g
    }

    fn ax_copy_attr(elem: AXUIElementRef, attr_name: &str) -> Option<CfGuard> {
        let key = cf_str(attr_name);
        if key.is_null() {
            return None;
        }
        let mut out: CFTypeRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyAttributeValue(elem, key.as_ptr(), &mut out) };
        let guard = CfGuard::new(out);
        if err == K_AX_ERROR_SUCCESS && !guard.is_null() {
            Some(guard)
        } else {
            None
        }
    }

    pub fn is_accessibility_trusted() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    pub fn request_accessibility_permission() -> bool {
        unsafe {
            let key = cf_str("AXTrustedCheckOptionPrompt");
            if key.is_null() {
                return false;
            }
            let keys = [key.as_ptr()];
            let vals = [kCFBooleanTrue];
            let opts = CfGuard::new(CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            ));
            if opts.is_null() {
                return false;
            }
            AXIsProcessTrustedWithOptions(opts.as_ptr())
        }
    }

    // -------------------------------------------------------------------------
    // Hidden Menu Bar Item Model & Discovery (macOS 14–26 Tahoe compatible)
    // -------------------------------------------------------------------------
    #[derive(Clone, Debug)]
    pub enum HiddenItemKind {
        App {
            bundle_id: String,
            pid: i32,
            app_path: Option<String>,
        },
        SystemExtra {
            ax_id: String,
            symbol_name: String,
            settings_url: &'static str,
        },
    }

    #[derive(Clone, Debug)]
    pub struct HiddenBarItem {
        pub title: String,
        pub badge: Option<String>,
        pub kind: HiddenItemKind,
    }

    #[derive(Clone, Debug)]
    struct RawStatusWin {
        x: f64,
        y: i32,
        w: f64,
        owner_pid: i32,
        name: String,
    }

    fn system_extra_meta(
        token: &str,
    ) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
        let lower = token.to_ascii_lowercase();
        if lower.contains("sound") || lower.contains("audio") {
            Some((
                "com.apple.menuextra.sound",
                "声音",
                "speaker.wave.2.fill",
                "x-apple.systempreferences:com.apple.Sound-Settings.extension",
            ))
        } else if lower.contains("focus") {
            Some((
                "com.apple.menuextra.focusmode",
                "专注模式",
                "moon.fill",
                "x-apple.systempreferences:com.apple.Focus-Settings.extension",
            ))
        } else if lower.contains("bluetooth") {
            Some((
                "com.apple.menuextra.bluetooth",
                "蓝牙",
                "dot.radiowaves.left.and.right",
                "x-apple.systempreferences:com.apple.BluetoothSettings",
            ))
        } else if lower.contains("airdrop") {
            Some((
                "com.apple.menuextra.airdrop",
                "隔空投送",
                "airplayaudio",
                "x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension",
            ))
        } else if lower.contains("display") || lower.contains("mirror") {
            Some((
                "com.apple.menuextra.display",
                "显示器与镜像",
                "rectangle.on.rectangle",
                "x-apple.systempreferences:com.apple.Displays-Settings.extension",
            ))
        } else if lower.contains("nowplaying") || lower.contains("music") {
            Some((
                "com.apple.menuextra.nowplaying",
                "正在播放",
                "play.circle.fill",
                "x-apple.systempreferences:com.apple.ControlCenter-Settings.extension",
            ))
        } else if lower.contains("keyboard") || lower.contains("brightness") {
            Some((
                "com.apple.menuextra.keyboardbrightness",
                "键盘亮度",
                "light.max",
                "x-apple.systempreferences:com.apple.Keyboard-Settings.extension",
            ))
        } else if lower.contains("timemachine") {
            Some((
                "com.apple.menuextra.timemachine",
                "时间机器",
                "clock.arrow.circlepath",
                "x-apple.systempreferences:com.apple.Time-Machine-Settings.extension",
            ))
        } else if lower.contains("vpn") {
            Some((
                "com.apple.menuextra.vpn",
                "VPN",
                "network.badge.shield.half.filled",
                "x-apple.systempreferences:com.apple.Network-Settings.extension",
            ))
        } else {
            None
        }
    }

    fn friendly_app_name(bundle_id: &str, app_path: Option<&str>, fallback: &str) -> String {
        if let Some(p) = app_path
            && let Some(localized) = menubar_hide::localized_display_name(p)
        {
            return localized;
        }
        match bundle_id {
            "com.tencent.xinWeChat" => "微信".to_string(),
            "com.netease.macmail" => "网易邮箱大师".to_string(),
            "com.baidu.hi.mac" => "如流".to_string(),
            "com.runningwithcrayons.Alfred" => "Alfred".to_string(),
            "cn.better365.iRightMousePro" => "超级右键".to_string(),
            "com.Snipaste" => "Snipaste".to_string(),
            "com.baidu.DuGuanJia" | "com.duguanjia.desk" => "度管家".to_string(),
            "com.anthropic.claudefordesktop" => "Claude".to_string(),
            "notion.id" => "Notion".to_string(),
            _ => fallback.to_string(),
        }
    }

    fn read_ax_extras_badge(pid: i32) -> Option<String> {
        if pid <= 0 || !is_accessibility_trusted() {
            return None;
        }
        let ax_app = create_ax_app_with_timeout(pid);
        if ax_app.is_null() {
            return None;
        }
        let extras = ax_copy_attr(ax_app.as_ptr(), "AXExtrasMenuBar")?;
        let children = ax_copy_attr(extras.as_ptr(), "AXChildren")?;
        let count = unsafe { CFArrayGetCount(children.as_ptr()) };
        if count <= 0 {
            return None;
        }
        let first = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), 0) };
        if first.is_null() {
            return None;
        }
        let title_ref = ax_copy_attr(first, "AXTitle")?;
        let s = unsafe { cf_string_to_rust(title_ref.as_ptr()) }?;
        let trimmed = s.trim();
        if !trimmed.is_empty() && trimmed.chars().count() <= 6 {
            Some(trimmed.to_string())
        } else {
            None
        }
    }

    fn collect_hidden_cc_extras_from_ax(cc_pid: i32) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if cc_pid <= 0 || !is_accessibility_trusted() {
            return out;
        }
        let ax_app = create_ax_app_with_timeout(cc_pid);
        if ax_app.is_null() {
            return out;
        }
        let Some(extras) = ax_copy_attr(ax_app.as_ptr(), "AXExtrasMenuBar") else {
            return out;
        };
        let Some(children) = ax_copy_attr(extras.as_ptr(), "AXChildren") else {
            return out;
        };

        let count = unsafe { CFArrayGetCount(children.as_ptr()) };
        for i in 0..count {
            let child = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
            if child.is_null() {
                continue;
            }
            let id_str = ax_copy_attr(child, "AXIdentifier")
                .and_then(|g| unsafe { cf_string_to_rust(g.as_ptr()) })
                .unwrap_or_default();
            if id_str.is_empty() {
                continue;
            }
            let mut is_hidden_pos = false;
            if let Some(pos_ref) = ax_copy_attr(child, "AXPosition") {
                let mut pt = CGPoint::new(0.0, 0.0);
                // kAXValueCGPointType = 1
                if unsafe { AXValueGetValue(pos_ref.as_ptr(), 1, &mut pt as *mut CGPoint as *mut c_void) } {
                    is_hidden_pos = pt.x < -100.0;
                }
            }
            if is_hidden_pos {
                let desc_str = ax_copy_attr(child, "AXDescription")
                    .and_then(|g| unsafe { cf_string_to_rust(g.as_ptr()) })
                    .unwrap_or_default();
                out.push((id_str, desc_str));
            }
        }
        out
    }

    pub fn discover_hidden_items() -> Vec<HiddenBarItem> {
        // Strict autoreleasepool drains all Cocoa objects (NSRunningApplication, NSURL, NSString)
        // immediately on return — zero memory leak on background threads!
        autoreleasepool(|_| {
            let mut raw_windows: Vec<RawStatusWin> = Vec::new();
            let mut cc_pid: i32 = 0;

            unsafe {
                let list = CfGuard::new(CGWindowListCopyWindowInfo(K_CG_WINDOW_LIST_OPTION_ALL, 0));
                if list.is_null() {
                    return Vec::new();
                }
                let count = CFArrayGetCount(list.as_ptr());
                for i in 0..count {
                    let dict = CFArrayGetValueAtIndex(list.as_ptr(), i);
                    if dict.is_null() {
                        continue;
                    }
                    if dict_get_i64_key(dict, kCGWindowLayer) != Some(25) {
                        continue;
                    }
                    let Some(rect) = dict_get_rect_key(dict, kCGWindowBounds) else {
                        continue;
                    };
                    if rect.size.height <= 0.0 || rect.size.height > 46.0 || rect.size.width <= 0.0 {
                        continue;
                    }
                    let owner_pid =
                        dict_get_i64_key(dict, kCGWindowOwnerPID).unwrap_or(0) as i32;
                    let owner_name =
                        dict_get_string_key(dict, kCGWindowOwnerName).unwrap_or_default();
                    let name = dict_get_string_key(dict, kCGWindowName).unwrap_or_default();

                    if owner_name == "Control Center" || owner_name == "控制中心" {
                        cc_pid = owner_pid;
                    }

                    raw_windows.push(RawStatusWin {
                        x: rect.origin.x,
                        y: rect.origin.y.round() as i32,
                        w: rect.size.width,
                        owner_pid,
                        name,
                    });
                }
            }

            let mut by_y: HashMap<i32, Vec<RawStatusWin>> = HashMap::new();
            for w in raw_windows {
                by_y.entry(w.y).or_default().push(w);
            }
            for vec in by_y.values_mut() {
                vec.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            }

            let is_divider = |w: &RawStatusWin| {
                w.name == "dev.macpulse.menubar.divider"
                    || (w.name == "dev.macpulse.desktop" && w.w > 500.0)
                    || (w.w > 2000.0)
            };

            let bundle_id_score = |vec: &[RawStatusWin]| -> usize {
                vec.iter()
                    .filter(|w| {
                        w.name.contains('.')
                            && !w.name.starts_with("Item-")
                            && !w.name.starts_with("BentoBox")
                            && w.name != "dev.macpulse.menubar.divider"
                            && w.name != "dev.macpulse.menubar.toggle"
                    })
                    .count()
            };

            let primary_y: Option<i32> = by_y
                .iter()
                .filter(|(_, vec)| vec.iter().any(is_divider))
                .max_by_key(|(y, vec)| (bundle_id_score(vec), if **y == 0 { 1 } else { 0 }))
                .map(|(y, _)| *y);

            let Some(py) = primary_y else {
                return Vec::new();
            };

            let primary_track = by_y.get(&py).cloned().unwrap_or_default();
            let Some(div) = primary_track.iter().find(|w| is_divider(w)) else {
                return Vec::new();
            };
            let div_x = div.x;

            let hidden_primary: Vec<RawStatusWin> = primary_track
                .iter()
                .filter(|w| !is_divider(w) && (w.x + w.w) <= (div_x + 3.0))
                .cloned()
                .collect();

            let secondary_hidden: Vec<RawStatusWin> = by_y
                .iter()
                .filter(|&(&y, _)| y != py)
                .find_map(|(_, vec)| {
                    let sdiv = vec.iter().find(|w| is_divider(w))?;
                    let sx = sdiv.x;
                    let items: Vec<RawStatusWin> = vec
                        .iter()
                        .filter(|w| !is_divider(w) && (w.x + w.w) <= (sx + 3.0))
                        .cloned()
                        .collect();
                    Some(items)
                })
                .unwrap_or_default();

            let workspace = NSWorkspace::sharedWorkspace();
            let running = workspace.runningApplications();
            let mut app_by_bundle: HashMap<String, (i32, Option<String>, String)> = HashMap::new();
            let mut app_by_pid: HashMap<i32, (String, Option<String>, String)> = HashMap::new();
            for app in running.iter() {
                let pid = app.processIdentifier();
                let bid = app
                    .bundleIdentifier()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let path = app
                    .bundleURL()
                    .and_then(|u| u.path())
                    .map(|p| p.to_string());
                let loc_name = app
                    .localizedName()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| bid.clone());
                if !bid.is_empty() {
                    app_by_bundle
                        .entry(bid.clone())
                        .or_insert((pid, path.clone(), loc_name.clone()));
                    app_by_pid.insert(pid, (bid, path, loc_name));
                }
            }

            let mut ax_cc_extras = collect_hidden_cc_extras_from_ax(cc_pid);

            let mut results: Vec<HiddenBarItem> = Vec::new();
            for (idx, win) in hidden_primary.iter().enumerate() {
                if win.name == "dev.macpulse.desktop"
                    || win.name == "dev.macpulse.menubar.toggle"
                {
                    continue;
                }

                let candidate_bundle: Option<String> = if win.name.contains('.')
                    && !win.name.starts_with("Item-")
                    && !win.name.starts_with("BentoBox")
                {
                    Some(win.name.clone())
                } else if win.owner_pid != cc_pid && win.owner_pid > 0 {
                    app_by_pid.get(&win.owner_pid).map(|(b, _, _)| b.clone())
                } else {
                    None
                };

                if let Some(bid) = candidate_bundle {
                    if let Some((ax_id, title, sym, url)) = system_extra_meta(&bid) {
                        results.push(HiddenBarItem {
                            title: title.to_string(),
                            badge: None,
                            kind: HiddenItemKind::SystemExtra {
                                ax_id: ax_id.to_string(),
                                symbol_name: sym.to_string(),
                                settings_url: url,
                            },
                        });
                        continue;
                    }

                    let (pid, mut app_path, fallback_name) = app_by_bundle
                        .get(&bid)
                        .cloned()
                        .unwrap_or((0, None, bid.clone()));

                    if app_path.is_none()
                        && let Some(url) = workspace
                            .URLForApplicationWithBundleIdentifier(&NSString::from_str(&bid))
                    {
                        app_path = url.path().map(|p| p.to_string());
                    }

                    let title = friendly_app_name(&bid, app_path.as_deref(), &fallback_name);
                    let badge = read_ax_extras_badge(pid);
                    results.push(HiddenBarItem {
                        title,
                        badge,
                        kind: HiddenItemKind::App {
                            bundle_id: bid,
                            pid,
                            app_path,
                        },
                    });
                    continue;
                }

                let sec_name = secondary_hidden
                    .get(idx)
                    .filter(|sw| (sw.w - win.w).abs() <= 2.0)
                    .map(|sw| sw.name.as_str())
                    .unwrap_or(win.name.as_str());

                if let Some((ax_id, title, sym, url)) = system_extra_meta(sec_name) {
                    ax_cc_extras.retain(|(id, _)| id != ax_id);
                    results.push(HiddenBarItem {
                        title: title.to_string(),
                        badge: None,
                        kind: HiddenItemKind::SystemExtra {
                            ax_id: ax_id.to_string(),
                            symbol_name: sym.to_string(),
                            settings_url: url,
                        },
                    });
                } else if !ax_cc_extras.is_empty() {
                    let (ax_id, desc) = ax_cc_extras.remove(0);
                    if let Some((mapped_id, title, sym, url)) = system_extra_meta(&ax_id) {
                        results.push(HiddenBarItem {
                            title: if desc.is_empty() {
                                title.to_string()
                            } else {
                                desc
                            },
                            badge: None,
                            kind: HiddenItemKind::SystemExtra {
                                ax_id: mapped_id.to_string(),
                                symbol_name: sym.to_string(),
                                settings_url: url,
                            },
                        });
                    } else {
                        results.push(HiddenBarItem {
                            title: if desc.is_empty() {
                                "系统图标".to_string()
                            } else {
                                desc
                            },
                            badge: None,
                            kind: HiddenItemKind::SystemExtra {
                                ax_id,
                                symbol_name: "switch.2".to_string(),
                                settings_url:
                                    "x-apple.systempreferences:com.apple.ControlCenter-Settings.extension",
                            },
                        });
                    }
                }
            }

            results
        })
    }

    // -------------------------------------------------------------------------
    // Native AXExtrasMenuBar Click Forwarding
    // -------------------------------------------------------------------------
    fn ax_press_app_status_item(pid: i32) -> bool {
        if pid <= 0 || !is_accessibility_trusted() {
            return false;
        }
        let ax_app = create_ax_app_with_timeout(pid);
        if ax_app.is_null() {
            return false;
        }
        let Some(extras) = ax_copy_attr(ax_app.as_ptr(), "AXExtrasMenuBar") else {
            return false;
        };
        let Some(children) = ax_copy_attr(extras.as_ptr(), "AXChildren") else {
            return false;
        };
        let count = unsafe { CFArrayGetCount(children.as_ptr()) };
        if count <= 0 {
            return false;
        }
        let first = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), 0) };
        if first.is_null() {
            return false;
        }
        let act = cf_str("AXPress");
        unsafe { AXUIElementPerformAction(first, act.as_ptr()) == K_AX_ERROR_SUCCESS }
    }

    fn ax_press_control_center_extra(ax_id: &str) -> bool {
        if !is_accessibility_trusted() {
            return false;
        }
        autoreleasepool(|_| {
            let workspace = NSWorkspace::sharedWorkspace();
            let cc_pid = workspace
                .runningApplications()
                .iter()
                .find(|a| {
                    a.bundleIdentifier()
                        .map(|b| b.to_string() == "com.apple.controlcenter")
                        .unwrap_or(false)
                })
                .map(|a| a.processIdentifier())
                .unwrap_or(0);
            if cc_pid <= 0 {
                return false;
            }
            let ax_app = create_ax_app_with_timeout(cc_pid);
            if ax_app.is_null() {
                return false;
            }
            let Some(extras) = ax_copy_attr(ax_app.as_ptr(), "AXExtrasMenuBar") else {
                return false;
            };
            let Some(children) = ax_copy_attr(extras.as_ptr(), "AXChildren") else {
                return false;
            };

            let count = unsafe { CFArrayGetCount(children.as_ptr()) };
            for i in 0..count {
                let child = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
                if child.is_null() {
                    continue;
                }
                let matched = ax_copy_attr(child, "AXIdentifier")
                    .and_then(|g| unsafe { cf_string_to_rust(g.as_ptr()) })
                    .map(|s| s == ax_id)
                    .unwrap_or(false);
                if matched {
                    let act = cf_str("AXPress");
                    return unsafe {
                        AXUIElementPerformAction(child, act.as_ptr()) == K_AX_ERROR_SUCCESS
                    };
                }
            }
            false
        })
    }

    fn trigger_item(app: &AppHandle, item: HiddenBarItem) {
        let app_clone = app.clone();
        if is_accessibility_trusted() {
            // Bump auto_collapse_gen so an older recollapse thread can never race with a newer action
            let epoch = app_clone
                .state::<EngineState>()
                .auto_collapse_gen
                .fetch_add(1, Ordering::SeqCst)
                + 1;
            menubar_hide::apply_organizer_state(&app_clone, true, false);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(65));
                let pressed = match &item.kind {
                    HiddenItemKind::App { pid, bundle_id, .. } => {
                        let ok = ax_press_app_status_item(*pid);
                        if !ok {
                            spawn_open_reaped(vec!["-b".to_string(), bundle_id.clone()]);
                        }
                        ok
                    }
                    HiddenItemKind::SystemExtra {
                        ax_id,
                        settings_url,
                        ..
                    } => {
                        let ok = ax_press_control_center_extra(ax_id);
                        if !ok {
                            spawn_open_reaped(vec![settings_url.to_string()]);
                        }
                        ok
                    }
                };
                let wait_secs = if pressed { 8 } else { 2 };
                std::thread::sleep(Duration::from_secs(wait_secs));
                let cur_epoch = app_clone
                    .state::<EngineState>()
                    .auto_collapse_gen
                    .load(Ordering::SeqCst);
                if cur_epoch == epoch {
                    crate::recollapse_if_still_enabled(&app_clone);
                }
            });
        } else {
            match item.kind {
                HiddenItemKind::App { bundle_id, .. } => {
                    spawn_open_reaped(vec!["-b".to_string(), bundle_id]);
                }
                HiddenItemKind::SystemExtra { settings_url, .. } => {
                    spawn_open_reaped(vec![settings_url.to_string()]);
                }
            }
        }
    }

    // -------------------------------------------------------------------------
    // Floating Frosted-Glass Ice Bar NSPanel + Controller
    // -------------------------------------------------------------------------
    struct SharedActionContext {
        app: Option<AppHandle>,
        items: Vec<HiddenBarItem>,
    }

    static ACTION_CTX: OnceLock<Mutex<SharedActionContext>> = OnceLock::new();
    static CACHED_ITEMS: OnceLock<Mutex<Vec<HiddenBarItem>>> = OnceLock::new();
    static CACHE_REFRESHING: AtomicBool = AtomicBool::new(false);

    fn action_ctx() -> &'static Mutex<SharedActionContext> {
        ACTION_CTX.get_or_init(|| {
            Mutex::new(SharedActionContext {
                app: None,
                items: Vec::new(),
            })
        })
    }

    fn cached_items() -> &'static Mutex<Vec<HiddenBarItem>> {
        CACHED_ITEMS.get_or_init(|| Mutex::new(Vec::new()))
    }

    pub fn cached_hidden_count() -> usize {
        cached_items().lock().map(|v| v.len()).unwrap_or(0)
    }

    /// Deduplicated off-main-thread refresh of hidden status bar items & AX unread badges.
    pub fn refresh_cache_background_dedup() {
        if CACHE_REFRESHING
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        std::thread::spawn(|| {
            let fresh = discover_hidden_items();
            if let Ok(mut slot) = cached_items().lock() {
                *slot = fresh;
            }
            CACHE_REFRESHING.store(false, Ordering::Release);
        });
    }

    fn take_fast_items() -> Vec<HiddenBarItem> {
        if let Ok(slot) = cached_items().lock()
            && !slot.is_empty()
        {
            return slot.clone();
        }
        let fresh = discover_hidden_items();
        if let Ok(mut slot) = cached_items().lock() {
            *slot = fresh.clone();
        }
        fresh
    }

    struct PanelState {
        panel: Option<Retained<NSPanel>>,
        controller: Option<Retained<MacPulseIceBarController>>,
        global_monitor: Option<Retained<AnyObject>>,
        local_monitor: Option<Retained<AnyObject>>,
    }

    thread_local! {
        static PANEL_STATE: RefCell<PanelState> = const {
            RefCell::new(PanelState {
                panel: None,
                controller: None,
                global_monitor: None,
                local_monitor: None,
            })
        };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "MacPulseIceBarController"]
        struct MacPulseIceBarController;

        impl MacPulseIceBarController {
            #[unsafe(method(handleClick:))]
            fn handle_click(&self, sender: &NSButton) {
                let tag = sender.tag();
                hide_panel_internal();

                let (app_opt, item_opt) = {
                    let guard = action_ctx().lock().ok();
                    let app = guard.as_ref().and_then(|g| g.app.clone());
                    let item = if tag >= 0 {
                        guard.as_ref().and_then(|g| g.items.get(tag as usize).cloned())
                    } else {
                        None
                    };
                    (app, item)
                };

                match tag {
                    -1003 => {
                        let _ = request_accessibility_permission();
                    }
                    _ => {
                        if let (Some(app), Some(item)) = (app_opt, item_opt) {
                            trigger_item(&app, item);
                        }
                    }
                }
            }
        }
    );

    impl MacPulseIceBarController {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(());
            unsafe { msg_send![super(this), init] }
        }
    }

    fn resolve_icon_for_item(item: &HiddenBarItem) -> Option<Retained<NSImage>> {
        match &item.kind {
            HiddenItemKind::App {
                bundle_id,
                app_path,
                ..
            } => {
                let ws = NSWorkspace::sharedWorkspace();
                let resolved_path = app_path.clone().or_else(|| {
                    ws.URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))
                        .and_then(|u| u.path())
                        .map(|p| p.to_string())
                });
                if let Some(path) = resolved_path {
                    let img = ws.iconForFile(&NSString::from_str(&path));
                    img.setSize(CGSize::new(22.0, 22.0));
                    return Some(img);
                }
                NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str("app.dashed"),
                    None,
                )
            }
            HiddenItemKind::SystemExtra { symbol_name, .. } => {
                let img = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(symbol_name),
                    None,
                )?;
                img.setTemplate(true);
                img.setSize(CGSize::new(17.0, 17.0));
                Some(img)
            }
        }
    }

    fn remove_monitors_if_any(
        global_opt: Option<Retained<AnyObject>>,
        local_opt: Option<Retained<AnyObject>>,
    ) {
        if let Some(m) = global_opt {
            unsafe { NSEvent::removeMonitor(&m) };
        }
        if let Some(m) = local_opt {
            unsafe { NSEvent::removeMonitor(&m) };
        }
    }

    fn hide_panel_internal() {
        let (global_opt, local_opt, panel_opt) = PANEL_STATE.with(|cell| {
            let Ok(mut st) = cell.try_borrow_mut() else {
                return (None, None, None);
            };
            st.controller = None;
            (
                st.global_monitor.take(),
                st.local_monitor.take(),
                st.panel.take(),
            )
        });
        remove_monitors_if_any(global_opt, local_opt);
        if let Some(panel) = panel_opt {
            panel.orderOut(None);
        }
    }

    pub fn hide_panel_on_main_thread() {
        hide_panel_internal();
    }

    pub fn toggle_panel_on_main_thread(app: &AppHandle) {
        let visible = PANEL_STATE.with(|cell| {
            cell.borrow()
                .panel
                .as_ref()
                .map(|p| p.isVisible())
                .unwrap_or(false)
        });
        if visible {
            hide_panel_internal();
        } else {
            show_panel_on_main_thread(app);
        }
    }

    pub fn show_panel_on_main_thread(app: &AppHandle) {
        autoreleasepool(|_| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };

            hide_panel_internal();

            let items = take_fast_items();
            refresh_cache_background_dedup();
            let ax_trusted = is_accessibility_trusted();

            if let Ok(mut ctx) = action_ctx().lock() {
                ctx.app = Some(app.clone());
                ctx.items = items.clone();
            }

            let pad_x: f64 = 10.0;
            let pad_y: f64 = 8.0;
            let btn_size: f64 = 34.0;
            let gap: f64 = 4.0;
            let max_per_row: usize = 12;

            let item_count = items.len();
            let rows = if item_count == 0 {
                1
            } else {
                item_count.div_ceil(max_per_row)
            };
            let cols_first_row = if item_count == 0 {
                0
            } else {
                item_count.min(max_per_row)
            };

            let items_row_w = if item_count == 0 {
                210.0
            } else {
                cols_first_row as f64 * btn_size + (cols_first_row.saturating_sub(1)) as f64 * gap
            };

            let footer_h = if ax_trusted { 0.0 } else { 24.0 };
            let min_w = if ax_trusted { 64.0 } else { 320.0 };
            let panel_w = (pad_x * 2.0 + items_row_w).max(min_w);
            let panel_h = pad_y * 2.0
                + rows as f64 * btn_size
                + (rows.saturating_sub(1)) as f64 * gap
                + footer_h;

            let mouse = NSEvent::mouseLocation();
            let screens = NSScreen::screens(mtm);
            let active_screen = screens
                .iter()
                .find(|s| {
                    let f = s.frame();
                    mouse.x >= f.origin.x
                        && mouse.x <= f.origin.x + f.size.width
                        && mouse.y >= f.origin.y
                        && mouse.y <= f.origin.y + f.size.height
                })
                .or_else(|| NSScreen::mainScreen(mtm));

            let (panel_x, panel_y) = if let Some(screen) = active_screen {
                let sf = screen.frame();
                let vf = screen.visibleFrame();
                let menu_bottom =
                    (vf.origin.y + vf.size.height).min(sf.origin.y + sf.size.height - 24.0);
                let min_x = sf.origin.x + 12.0;
                let max_x = (sf.origin.x + sf.size.width - panel_w - 12.0).max(min_x);
                let x = (mouse.x - panel_w / 2.0).clamp(min_x, max_x);
                let y = menu_bottom - panel_h - 6.0;
                (x, y)
            } else {
                (mouse.x - panel_w / 2.0, mouse.y - panel_h - 14.0)
            };

            let frame = CGRect::new(CGPoint::new(panel_x, panel_y), CGSize::new(panel_w, panel_h));
            let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
            let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
                mtm.alloc::<NSPanel>(),
                frame,
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            // Critical for objc2 Retained<NSPanel> safety (prevents AppKit double-release!)
            unsafe { panel.setReleasedWhenClosed(false) };
            panel.setLevel(101); // NSPopUpMenuWindowLevel
            panel.setFloatingPanel(true);
            panel.setHidesOnDeactivate(false);
            panel.setOpaque(false);
            panel.setBackgroundColor(Some(&NSColor::clearColor()));
            panel.setHasShadow(true);
            panel.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::Transient
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );

            let effect = NSVisualEffectView::initWithFrame(
                mtm.alloc::<NSVisualEffectView>(),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(panel_w, panel_h)),
            );
            effect.setMaterial(NSVisualEffectMaterial::Popover);
            effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            effect.setState(NSVisualEffectState::Active);
            effect.setWantsLayer(true);
            if let Some(layer) = effect.layer() {
                layer.setCornerRadius(14.0);
                layer.setMasksToBounds(true);
                layer.setBorderWidth(0.75);
                let border_color = NSColor::separatorColor().colorWithAlphaComponent(0.35);
                layer.setBorderColor(Some(&border_color.CGColor()));
            }

            let controller = MacPulseIceBarController::new(mtm);

            if items.is_empty() {
                let label = NSTextField::labelWithString(
                    &NSString::from_str("暂无隐藏图标 · ⌘+拖动图标到左侧收纳"),
                    mtm,
                );
                label.setFrame(CGRect::new(
                    CGPoint::new(pad_x + 4.0, footer_h + pad_y + 8.0),
                    CGSize::new(items_row_w, 18.0),
                ));
                label.setFont(Some(&NSFont::systemFontOfSize(11.5)));
                label.setTextColor(Some(&NSColor::secondaryLabelColor()));
                effect.addSubview(&label);
            } else {
                for (idx, item) in items.iter().enumerate() {
                    let row = idx / max_per_row;
                    let col = idx % max_per_row;
                    let bx = pad_x + col as f64 * (btn_size + gap);
                    let by = footer_h + pad_y + (rows - 1 - row) as f64 * (btn_size + gap);

                    let btn = NSButton::initWithFrame(
                        mtm.alloc::<NSButton>(),
                        CGRect::new(CGPoint::new(bx, by), CGSize::new(btn_size, btn_size)),
                    );
                    btn.setTitle(&NSString::from_str(""));
                    btn.setBezelStyle(NSBezelStyle::AccessoryBarAction);
                    btn.setBordered(true);
                    btn.setButtonType(NSButtonType::MomentaryPushIn);
                    btn.setImageScaling(NSImageScaling::ScaleProportionallyDown);
                    btn.setShowsBorderOnlyWhileMouseInside(true);
                    btn.setTag(idx as isize);
                    unsafe {
                        btn.setTarget(Some(&controller));
                        btn.setAction(Some(sel!(handleClick:)));
                    }
                    if let Some(img) = resolve_icon_for_item(item) {
                        btn.setImage(Some(&img));
                    }
                    let tip = match &item.badge {
                        Some(b) => format!("{}（{}）", item.title, b),
                        None => item.title.clone(),
                    };
                    btn.setToolTip(Some(&NSString::from_str(&tip)));
                    effect.addSubview(&btn);

                    if let Some(badge) = &item.badge {
                        let bw = (badge.chars().count() as f64 * 6.2 + 7.0).clamp(15.0, 32.0);
                        let bh = 13.0;
                        let badge_lbl =
                            NSTextField::labelWithString(&NSString::from_str(badge), mtm);
                        badge_lbl.setFrame(CGRect::new(
                            CGPoint::new(bx + btn_size - bw + 1.0, by + btn_size - bh - 1.0),
                            CGSize::new(bw, bh),
                        ));
                        badge_lbl.setAlignment(NSTextAlignment::Center);
                        badge_lbl.setFont(Some(&NSFont::boldSystemFontOfSize(8.5)));
                        badge_lbl.setTextColor(Some(&NSColor::whiteColor()));
                        badge_lbl.setWantsLayer(true);
                        if let Some(blayer) = badge_lbl.layer() {
                            blayer.setBackgroundColor(Some(&NSColor::systemRedColor().CGColor()));
                            blayer.setCornerRadius(6.5);
                            blayer.setMasksToBounds(true);
                        }
                        effect.addSubview(&badge_lbl);
                    }
                }
            }

            if !ax_trusted {
                let ax_btn = NSButton::initWithFrame(
                    mtm.alloc::<NSButton>(),
                    CGRect::new(
                        CGPoint::new(pad_x, 4.0),
                        CGSize::new(panel_w - pad_x * 2.0, 20.0),
                    ),
                );
                ax_btn.setTitle(&NSString::from_str(
                    "🔓 点此开启「辅助功能」，点击上方图标即可直接弹出原版菜单",
                ));
                ax_btn.setBordered(false);
                ax_btn.setFont(Some(&NSFont::systemFontOfSize(10.5)));
                ax_btn.setTag(-1003);
                unsafe {
                    ax_btn.setTarget(Some(&controller));
                    ax_btn.setAction(Some(sel!(handleClick:)));
                }
                effect.addSubview(&ax_btn);
            }

            panel.setContentView(Some(&effect));
            panel.orderFrontRegardless();

            let panel_frame = panel.frame();
            let anchor_x = mouse.x;
            let anchor_y = mouse.y;

            let is_outside = move |loc: CGPoint| -> bool {
                let inside_panel = loc.x >= panel_frame.origin.x
                    && loc.x <= panel_frame.origin.x + panel_frame.size.width
                    && loc.y >= panel_frame.origin.y
                    && loc.y <= panel_frame.origin.y + panel_frame.size.height;
                let on_toggle =
                    (loc.x - anchor_x).abs() <= 24.0 && (loc.y - anchor_y).abs() <= 24.0;
                !inside_panel && !on_toggle
            };

            let global_block = RcBlock::new(move |_ev: std::ptr::NonNull<NSEvent>| {
                if is_outside(NSEvent::mouseLocation()) {
                    hide_panel_internal();
                }
            });
            let global_monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown
                    | NSEventMask::RightMouseDown
                    | NSEventMask::OtherMouseDown,
                &global_block,
            );

            // Local monitor so clicking MacPulse's own main window also dismisses the Ice Bar cleanly!
            let local_block = RcBlock::new(move |ev: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
                if is_outside(NSEvent::mouseLocation()) {
                    hide_panel_internal();
                }
                ev.as_ptr()
            });
            let local_monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::LeftMouseDown
                        | NSEventMask::RightMouseDown
                        | NSEventMask::OtherMouseDown,
                    &local_block,
                )
            };

            // Atomically replace & cleanly remove any previous monitor outside borrow (zero leaks, zero unwrap!)
            let (old_g, old_l) = PANEL_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.panel = Some(panel);
                st.controller = Some(controller);
                (
                    std::mem::replace(&mut st.global_monitor, global_monitor),
                    std::mem::replace(&mut st.local_monitor, local_monitor),
                )
            });
            remove_monitors_if_any(old_g, old_l);
        });
    }
}

#[cfg(target_os = "macos")]
pub fn toggle_ice_bar(app: &tauri::AppHandle) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        imp::toggle_panel_on_main_thread(&app_clone);
    });
}

#[cfg(target_os = "macos")]
pub fn refresh_hidden_items_cache() {
    imp::refresh_cache_background_dedup();
}

#[cfg(target_os = "macos")]
pub fn hide_panel_on_main_thread() {
    imp::hide_panel_on_main_thread();
}

#[cfg(target_os = "macos")]
pub fn toggle_panel_on_main_thread(app: &tauri::AppHandle) {
    imp::toggle_panel_on_main_thread(app);
}

#[cfg(target_os = "macos")]
pub fn is_accessibility_trusted() -> bool {
    imp::is_accessibility_trusted()
}

#[cfg(target_os = "macos")]
pub fn request_accessibility_permission() -> bool {
    imp::request_accessibility_permission()
}

#[cfg(target_os = "macos")]
pub fn hidden_items_count() -> usize {
    imp::cached_hidden_count()
}

#[cfg(not(target_os = "macos"))]
pub fn toggle_ice_bar(_app: &tauri::AppHandle) {}
#[cfg(not(target_os = "macos"))]
pub fn refresh_hidden_items_cache() {}
#[cfg(not(target_os = "macos"))]
pub fn is_accessibility_trusted() -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
pub fn request_accessibility_permission() -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
pub fn hidden_items_count() -> usize {
    0
}
