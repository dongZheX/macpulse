//! 100% Native AppKit `NSStatusItem` controllers for MacPulse:
//! 1. `Item-0` (🐇 Liquid-Glass Pet): Pre-caches its 10 `Retained<NSImage>` frames on the main
//!    thread (zero per-frame bitmap allocations, `AtomicBool` in-flight backpressure, wrapped in
//!    `autoreleasepool`). Clicking opens MacPulse's clean control menu.
//! 2. `dev.macpulse.menubar.toggle` (`‹` / `›` Dedicated 1-Click Organizer Button):
//!    Works on the VERY FIRST click from any background app (zero `TaoTrayTarget` bugs).
//!    Left-click toggles Ice Bar (notch-proof!) or top-bar expand; Right-click triggers the other.

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSBitmapImageRep, NSDeviceRGBColorSpace, NSEventMask, NSEventModifierFlags,
        NSEventType, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
        NSVariableStatusItemLength,
    };
    use objc2_core_foundation::CGSize;
    use objc2_foundation::{NSObject, NSString};
    use tauri::{AppHandle, Emitter, Manager};

    use crate::{
        EngineState, fill_metric_to_code, ice_bar, notch_display, open_menubar_settings,
        pet_to_code, save_menubar_config, show_main_window, toggle_organizer_collapsed,
    };

    const TOGGLE_AUTOSAVE_NAME: &str = "dev.macpulse.menubar.toggle";

    const TAG_SHOW: isize = 1;
    const TAG_ICE_BAR: isize = 2;
    const TAG_TOGGLE_ORG: isize = 3;
    const TAG_PET_RABBIT: isize = 10;
    const TAG_PET_CAT: isize = 11;
    const TAG_PET_DOG: isize = 12;
    const TAG_PET_PULSE: isize = 13;
    const TAG_FILL_DISK: isize = 20;
    const TAG_FILL_MEMORY: isize = 21;
    const TAG_FILL_SOLID: isize = 22;
    const TAG_NOTCH: isize = 30;
    const TAG_AWAKE: isize = 31;
    const TAG_SYS_SETTINGS: isize = 32;
    const TAG_QUIT: isize = 99;

    struct SharedTrayContext {
        app: Option<AppHandle>,
        vitals_line: String,
    }

    static SHARED_CTX: OnceLock<Mutex<SharedTrayContext>> = OnceLock::new();
    /// Coalesces animation ticks so frames never pile up on the main queue during modal NSMenu tracking.
    static FRAME_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

    fn shared_ctx() -> &'static Mutex<SharedTrayContext> {
        SHARED_CTX.get_or_init(|| {
            Mutex::new(SharedTrayContext {
                app: None,
                vitals_line: "📊 系统状态：读取中...".to_string(),
            })
        })
    }

    struct NativeTrayState {
        pet_item: Option<Retained<NSStatusItem>>,
        toggle_item: Option<Retained<NSStatusItem>>,
        controller: Option<Retained<MacPulseStatusController>>,
        /// Pre-built Retina `NSImage` frames (rebuilt ONLY when pet/metric/fill bucket changes!).
        cached_frames: Vec<Retained<NSImage>>,
    }

    thread_local! {
        static TRAY_STATE: RefCell<NativeTrayState> = const {
            RefCell::new(NativeTrayState {
                pet_item: None,
                toggle_item: None,
                controller: None,
                cached_frames: Vec::new(),
            })
        };
    }

    fn current_app() -> Option<AppHandle> {
        shared_ctx().lock().ok().and_then(|g| g.app.clone())
    }

    fn make_menu_item(
        mtm: MainThreadMarker,
        title: &str,
        tag: isize,
        enabled: bool,
        controller: &MacPulseStatusController,
    ) -> Retained<NSMenuItem> {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc::<NSMenuItem>(),
                &NSString::from_str(title),
                if enabled {
                    Some(sel!(handleMenuAction:))
                } else {
                    None
                },
                &NSString::from_str(""),
            )
        };
        item.setTag(tag);
        item.setEnabled(enabled);
        if enabled {
            unsafe {
                item.setTarget(Some(controller));
            }
        }
        item
    }

    fn build_native_control_menu(
        mtm: MainThreadMarker,
        app: &AppHandle,
        controller: &MacPulseStatusController,
    ) -> Retained<NSMenu> {
        let cfg = app
            .state::<EngineState>()
            .menubar_cfg
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default();
        let vitals = shared_ctx()
            .lock()
            .map(|g| g.vitals_line.clone())
            .unwrap_or_else(|_| "📊 系统状态：读取中...".to_string());

        let menu = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &NSString::from_str(""));
        menu.setAutoenablesItems(false);

        menu.addItem(&make_menu_item(
            mtm,
            "⚡ 打开 MacPulse 主面板",
            TAG_SHOW,
            true,
            controller,
        ));
        menu.addItem(&make_menu_item(mtm, &vitals, 0, false, controller));
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        menu.addItem(&make_menu_item(
            mtm,
            "🧊 弹出下方悬浮图标栏（Ice Bar · 无视刘海）",
            TAG_ICE_BAR,
            true,
            controller,
        ));

        let org_label = if !cfg.organizer_enabled {
            "📂 开启状态栏收纳并收起左侧图标".to_string()
        } else if cfg.organizer_collapsed {
            if cfg.organizer_auto_collapse_secs > 0 {
                format!(
                    "📂 展开顶部隐藏图标（{}秒自动收起）",
                    cfg.organizer_auto_collapse_secs
                )
            } else {
                "📂 展开顶部隐藏图标".to_string()
            }
        } else {
            "📁 立即收起左侧图标".to_string()
        };
        menu.addItem(&make_menu_item(
            mtm,
            &org_label,
            TAG_TOGGLE_ORG,
            true,
            controller,
        ));
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        let sub_parent = make_menu_item(mtm, "🎨 切换萌宠与水位含义", 0, true, controller);
        let sub = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &NSString::from_str(""));
        sub.setAutoenablesItems(false);
        sub.addItem(&make_menu_item(mtm, "🐇 装水小兔", TAG_PET_RABBIT, true, controller));
        sub.addItem(&make_menu_item(mtm, "🐱 装水小猫", TAG_PET_CAT, true, controller));
        sub.addItem(&make_menu_item(mtm, "🐕 装水小狗", TAG_PET_DOG, true, controller));
        sub.addItem(&make_menu_item(
            mtm,
            "⚡ 经典脉冲图标（静态）",
            TAG_PET_PULSE,
            true,
            controller,
        ));
        sub.addItem(&NSMenuItem::separatorItem(mtm));
        sub.addItem(&make_menu_item(
            mtm,
            "💧 水位表示：磁盘占用率",
            TAG_FILL_DISK,
            true,
            controller,
        ));
        sub.addItem(&make_menu_item(
            mtm,
            "💧 水位表示：内存占用率",
            TAG_FILL_MEMORY,
            true,
            controller,
        ));
        sub.addItem(&make_menu_item(
            mtm,
            "⬛ 外观：纯实心剪影",
            TAG_FILL_SOLID,
            true,
            controller,
        ));
        sub_parent.setSubmenu(Some(&sub));
        menu.addItem(&sub_parent);

        let notch = notch_display::get_notch_status();
        let notch_label = if notch.notch_hidden {
            format!("🖥️ 恢复原厂刘海屏（当前 {}）", notch.current_resolution)
        } else if notch.supported {
            format!("🖥️ 跳过刘海屏（切至 {}）", notch.alternate_resolution)
        } else {
            "🖥️ 当前屏幕无刘海（无需跳过）".to_string()
        };
        menu.addItem(&make_menu_item(
            mtm,
            &notch_label,
            TAG_NOTCH,
            notch.supported,
            controller,
        ));
        menu.addItem(&make_menu_item(
            mtm,
            "☕ 切换防休眠 (Sleep Guard)",
            TAG_AWAKE,
            true,
            controller,
        ));
        menu.addItem(&make_menu_item(
            mtm,
            "⚙️ 系统「菜单栏」应用显隐设置...",
            TAG_SYS_SETTINGS,
            true,
            controller,
        ));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&make_menu_item(mtm, "退出 MacPulse", TAG_QUIT, true, controller));

        menu
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "MacPulseStatusController"]
        struct MacPulseStatusController;

        impl MacPulseStatusController {
            #[unsafe(method(handlePetClick:))]
            fn handle_pet_click(&self, _sender: &AnyObject) {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let Some(app) = current_app() else {
                    return;
                };

                ice_bar::hide_panel_on_main_thread();
                let menu = build_native_control_menu(mtm, &app, self);

                // Clone out before performClick so TRAY_STATE is NEVER borrowed across modal RunLoop.
                let item_opt = TRAY_STATE.with(|cell| cell.borrow().pet_item.clone());
                if let Some(item) = item_opt
                    && let Some(btn) = item.button(mtm)
                {
                    item.setMenu(Some(&menu));
                    unsafe {
                        btn.performClick(None);
                    }
                    item.setMenu(None);
                }
            }

            #[unsafe(method(handleToggleClick:))]
            fn handle_toggle_click(&self, _sender: &AnyObject) {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let Some(app) = current_app() else {
                    return;
                };

                let ns_app = NSApplication::sharedApplication(mtm);
                let is_right = ns_app
                    .currentEvent()
                    .map(|ev| {
                        ev.r#type() == NSEventType::RightMouseDown
                            || ev.r#type() == NSEventType::RightMouseUp
                            || ev.modifierFlags().contains(NSEventModifierFlags::Control)
                    })
                    .unwrap_or(false);

                let left_mode = app
                    .state::<EngineState>()
                    .menubar_cfg
                    .lock()
                    .map(|c| c.left_click_mode.clone())
                    .unwrap_or_else(|_| "ice_bar".to_string());

                let do_ice_bar = if left_mode == "ice_bar" {
                    !is_right
                } else {
                    is_right
                };

                if do_ice_bar {
                    ice_bar::toggle_panel_on_main_thread(&app);
                } else {
                    ice_bar::hide_panel_on_main_thread();
                    let _ = toggle_organizer_collapsed(&app);
                }
            }

            #[unsafe(method(handleMenuAction:))]
            fn handle_menu_action(&self, sender: &NSMenuItem) {
                let Some(app) = current_app() else {
                    return;
                };
                let tag = sender.tag();
                match tag {
                    TAG_SHOW => show_main_window(&app),
                    TAG_ICE_BAR => ice_bar::toggle_panel_on_main_thread(&app),
                    TAG_TOGGLE_ORG => {
                        let _ = toggle_organizer_collapsed(&app);
                    }
                    TAG_PET_RABBIT | TAG_PET_CAT | TAG_PET_DOG | TAG_PET_PULSE => {
                        let pet_id = match tag {
                            TAG_PET_CAT => "cat",
                            TAG_PET_DOG => "dog",
                            TAG_PET_PULSE => "pulse",
                            _ => "rabbit",
                        }
                        .to_string();
                        let state = app.state::<EngineState>();
                        state
                            .active_pet
                            .store(pet_to_code(&pet_id), Ordering::Relaxed);
                        if let Ok(mut cfg) = state.menubar_cfg.lock() {
                            cfg.pet = pet_id;
                            save_menubar_config(&cfg);
                            let _ = app.emit("macpulse-menubar-config", cfg.clone());
                        }
                    }
                    TAG_FILL_DISK | TAG_FILL_MEMORY | TAG_FILL_SOLID => {
                        let metric = match tag {
                            TAG_FILL_MEMORY => "memory",
                            TAG_FILL_SOLID => "solid",
                            _ => "disk",
                        }
                        .to_string();
                        let state = app.state::<EngineState>();
                        state
                            .fill_metric
                            .store(fill_metric_to_code(&metric), Ordering::Relaxed);
                        if let Ok(mut cfg) = state.menubar_cfg.lock() {
                            cfg.fill_metric = metric;
                            save_menubar_config(&cfg);
                            let _ = app.emit("macpulse-menubar-config", cfg.clone());
                        }
                    }
                    TAG_NOTCH => {
                        let cur = notch_display::get_notch_status();
                        if let Ok(next) = notch_display::set_notch_hidden(!cur.notch_hidden) {
                            let _ = app.emit("macpulse-notch-status", next);
                        }
                    }
                    TAG_AWAKE => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let _ = eng.toggle_sleep_guard(None);
                        }
                    }
                    TAG_SYS_SETTINGS => {
                        let _ = open_menubar_settings();
                    }
                    TAG_QUIT => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let _ = eng.set_sleep_guard(false, None);
                        }
                        app.exit(0);
                    }
                    _ => {}
                }
            }
        }
    );

    impl MacPulseStatusController {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(());
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Builds a premultiplied Retina `NSImage` from straight RGBA bytes.
    fn build_ns_image_from_rgba(
        rgba: &[u8],
        width: u32,
        height: u32,
        is_template: bool,
    ) -> Option<Retained<NSImage>> {
        if width == 0 || height == 0 || rgba.len() < (width * height * 4) as usize {
            return None;
        }
        unsafe {
            let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                width as isize,
                height as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                (width * 4) as isize,
                32,
            )?;
            let dst = rep.bitmapData();
            if dst.is_null() {
                return None;
            }
            // Premultiply RGB by alpha so NSBitmapImageRep renders crisp anti-aliased edges
            let dst_slice = std::slice::from_raw_parts_mut(dst, (width * height * 4) as usize);
            for (d, s) in dst_slice.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                let a = s[3] as u16;
                d[0] = ((s[0] as u16 * a + 127) / 255) as u8;
                d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
                d[2] = ((s[2] as u16 * a + 127) / 255) as u8;
                d[3] = s[3];
            }
            let img = NSImage::initWithSize(
                NSImage::alloc(),
                CGSize::new(
                    (width as f64 / 2.0).max(16.0),
                    (height as f64 / 2.0).max(16.0),
                ),
            );
            img.addRepresentation(&rep);
            img.setTemplate(is_template);
            Some(img)
        }
    }

    fn update_toggle_button_visual(
        item: &NSStatusItem,
        mtm: MainThreadMarker,
        enabled: bool,
        collapsed: bool,
    ) {
        item.setVisible(enabled);
        if !enabled {
            return;
        }
        if let Some(btn) = item.button(mtm) {
            let symbol_name = if collapsed {
                "chevron.left.circle"
            } else {
                "chevron.right.circle.fill"
            };
            if let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol_name),
                None,
            ) {
                img.setTemplate(true);
                btn.setImage(Some(&img));
                btn.setTitle(&NSString::from_str(""));
            } else {
                btn.setTitle(&NSString::from_str(if collapsed { "‹" } else { "›" }));
            }
            let tip = if collapsed {
                "MacPulse 独立收纳按钮 · 左键=一键弹出下方悬浮栏(无视刘海) · 右键=展开顶部图标"
            } else {
                "MacPulse 独立收纳按钮 · 左键=收起/悬浮栏 · 右键=收起顶部图标"
            };
            btn.setToolTip(Some(&NSString::from_str(tip)));
        }
    }

    pub fn init_on_main_thread(
        app: &AppHandle,
        initial_rgba: Vec<u8>,
        width: u32,
        height: u32,
        is_template: bool,
    ) {
        autoreleasepool(|_| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };

            if let Ok(mut ctx) = shared_ctx().lock() {
                ctx.app = Some(app.clone());
            }

            let bar = NSStatusBar::systemStatusBar();
            let pet_item = bar.statusItemWithLength(NSVariableStatusItemLength);
            pet_item.setAutosaveName(Some(&NSString::from_str("Item-0")));

            let controller = MacPulseStatusController::new(mtm);

            let mut init_frames = Vec::new();
            if let Some(btn) = pet_item.button(mtm) {
                if let Some(img) =
                    build_ns_image_from_rgba(&initial_rgba, width, height, is_template)
                {
                    btn.setImage(Some(&img));
                    init_frames.push(img);
                }
                btn.setToolTip(Some(&NSString::from_str(
                    "MacPulse · 奔跑=CPU · 彩色水位=磁盘 · 点击打开主面板与设置",
                )));
                btn.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
                unsafe {
                    btn.setTarget(Some(&controller));
                    btn.setAction(Some(sel!(handlePetClick:)));
                }
            }

            TRAY_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.pet_item = Some(pet_item);
                st.controller = Some(controller);
                st.cached_frames = init_frames;
            });
        });
    }

    pub fn ensure_toggle_button_on_main_thread(enabled: bool, collapsed: bool) {
        autoreleasepool(|_| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };

            if !enabled {
                let removed = TRAY_STATE.with(|cell| cell.borrow_mut().toggle_item.take());
                if let Some(item) = removed {
                    let bar = NSStatusBar::systemStatusBar();
                    bar.removeStatusItem(&item);
                }
                return;
            }

            let existing = TRAY_STATE.with(|cell| cell.borrow().toggle_item.clone());
            if let Some(item) = existing {
                update_toggle_button_visual(&item, mtm, true, collapsed);
                return;
            }

            let controller_opt = TRAY_STATE.with(|cell| cell.borrow().controller.clone());
            let Some(controller) = controller_opt else {
                return;
            };

            // Force-seed preferred positions right before creating a fresh toggle NSStatusItem
            // so macOS 26 ControlCenter ALWAYS places it right next to the bunny (x ≈ 1049),
            // even after turning organizer Off and back On!
            crate::menubar_hide::reset_preferred_positions();

            let bar = NSStatusBar::systemStatusBar();
            let toggle_item = bar.statusItemWithLength(24.0);
            toggle_item.setAutosaveName(Some(&NSString::from_str(TOGGLE_AUTOSAVE_NAME)));
            if let Some(btn) = toggle_item.button(mtm) {
                btn.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
                unsafe {
                    btn.setTarget(Some(&controller));
                    btn.setAction(Some(sel!(handleToggleClick:)));
                }
            }
            update_toggle_button_visual(&toggle_item, mtm, true, collapsed);

            TRAY_STATE.with(|cell| {
                cell.borrow_mut().toggle_item = Some(toggle_item);
            });
        });
    }

    /// Uploads a new pre-baked frame set (1 or 10 frames) to main-thread `Retained<NSImage>` cache.
    /// Called ONLY when pet/metric/water-level bucket changes (almost never!), eliminating per-frame churn.
    pub fn upload_frames_on_main_thread(
        frames: Vec<(Vec<u8>, u32, u32)>,
        is_template: bool,
        show_index: usize,
    ) {
        autoreleasepool(|_| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let built: Vec<Retained<NSImage>> = frames
                .iter()
                .filter_map(|(rgba, w, h)| build_ns_image_from_rgba(rgba, *w, *h, is_template))
                .collect();
            if built.is_empty() {
                return;
            }
            let first = built[show_index % built.len()].clone();
            let item_opt = TRAY_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.cached_frames = built;
                st.pet_item.clone()
            });
            if let Some(item) = item_opt
                && let Some(btn) = item.button(mtm)
            {
                btn.setImage(Some(&first));
            }
        });
    }

    /// Zero-allocation frame tick: swaps `btn.setImage()` to a pre-cached `Retained<NSImage>`.
    pub fn show_cached_frame_on_main_thread(frame_idx: usize) {
        autoreleasepool(|_| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let pair = TRAY_STATE.with(|cell| {
                let Ok(st) = cell.try_borrow() else {
                    return None;
                };
                if st.cached_frames.is_empty() {
                    return None;
                }
                let img = st.cached_frames[frame_idx % st.cached_frames.len()].clone();
                let item = st.pet_item.clone()?;
                Some((item, img))
            });
            if let Some((item, img)) = pair
                && let Some(btn) = item.button(mtm)
            {
                btn.setImage(Some(&img));
            }
        });
        FRAME_IN_FLIGHT.store(false, Ordering::Release);
    }

    pub fn set_title_and_tooltip_on_main_thread(title: Option<String>, tooltip: Option<String>) {
        autoreleasepool(|_| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let item_opt = TRAY_STATE.with(|cell| cell.borrow().pet_item.clone());
            if let Some(item) = item_opt
                && let Some(btn) = item.button(mtm)
            {
                if let Some(t) = title {
                    btn.setTitle(&NSString::from_str(&t));
                }
                if let Some(tip) = tooltip {
                    btn.setToolTip(Some(&NSString::from_str(&tip)));
                }
            }
        });
    }

    pub fn update_vitals_line(line: String) {
        if let Ok(mut ctx) = shared_ctx().lock() {
            ctx.vitals_line = line;
        }
    }

    pub fn current_anchor_x_on_main_thread() -> Option<f64> {
        let mtm = MainThreadMarker::new()?;
        let (toggle_opt, pet_opt) = TRAY_STATE.with(|cell| {
            let st = cell.borrow();
            (st.toggle_item.clone(), st.pet_item.clone())
        });
        for item in [toggle_opt, pet_opt].into_iter().flatten() {
            if let Some(btn) = item.button(mtm)
                && let Some(win) = btn.window()
            {
                let f = win.frame();
                if f.size.width > 4.0 && f.origin.x > 0.0 {
                    return Some(f.origin.x);
                }
            }
        }
        None
    }

    pub fn try_begin_frame_tick() -> bool {
        FRAME_IN_FLIGHT
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }
}

#[cfg(target_os = "macos")]
pub fn init_native_tray(
    app: &tauri::AppHandle,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    is_template: bool,
) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        imp::init_on_main_thread(&app_clone, rgba, width, height, is_template);
    });
}

#[cfg(target_os = "macos")]
pub fn sync_toggle_button(app: &tauri::AppHandle, enabled: bool, collapsed: bool) {
    let _ = app.run_on_main_thread(move || {
        imp::ensure_toggle_button_on_main_thread(enabled, collapsed);
    });
}

#[cfg(target_os = "macos")]
pub fn upload_pet_frames(
    app: &tauri::AppHandle,
    frames: Vec<(Vec<u8>, u32, u32)>,
    is_template: bool,
    show_index: usize,
) {
    let _ = app.run_on_main_thread(move || {
        imp::upload_frames_on_main_thread(frames, is_template, show_index);
    });
}

#[cfg(target_os = "macos")]
pub fn show_pet_frame(app: &tauri::AppHandle, frame_idx: usize) {
    if !imp::try_begin_frame_tick() {
        return;
    }
    let _ = app.run_on_main_thread(move || {
        imp::show_cached_frame_on_main_thread(frame_idx);
    });
}

#[cfg(target_os = "macos")]
pub fn set_title_and_tooltip(
    app: &tauri::AppHandle,
    title: Option<String>,
    tooltip: Option<String>,
) {
    let _ = app.run_on_main_thread(move || {
        imp::set_title_and_tooltip_on_main_thread(title, tooltip);
    });
}

#[cfg(target_os = "macos")]
pub fn update_vitals_line(line: String) {
    imp::update_vitals_line(line);
}

#[cfg(target_os = "macos")]
pub fn current_anchor_x_on_main_thread() -> Option<f64> {
    imp::current_anchor_x_on_main_thread()
}
