//! Zero-permission native macOS Menu Bar Icon Organizer (Hidden Bar / Vanilla technique),
//! unified directly with MacPulse's single running liquid-pet icon.
//!
//! Creates a dedicated AppKit `NSStatusItem` divider (`autosaveName = "dev.macpulse.menubar.divider"`):
//! - Expanded:  `length = 18.0`, subtle `"│"` divider so users can ⌘-drag icons to its left.
//! - Collapsed: `length = 10_000.0`, invisible curtain hiding all icons to the left of the bunny
//!              — WITH live X-coordinate guard so it NEVER pushes the bunny itself off-screen!

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSStatusBar, NSStatusItem};
    use objc2_foundation::{NSFileManager, NSString, NSUserDefaults};
    use std::cell::RefCell;

    const EXPANDED_LEN: f64 = 18.0;
    const COLLAPSED_LEN: f64 = 10_000.0;
    const AUTOSAVE_NAME: &str = "dev.macpulse.menubar.divider";

    /// Tightly-clustered right-edge offsets (`340 / 345 / 350`) strictly to the RIGHT of third-party
    /// & Focus/Sound extras (~404+) so MacPulse's 3 items ALWAYS stick side-by-side as
    /// `[curtain] [‹ toggle] [🐇 bunny]` on the visible right side of MacBook Pro notches!
    const DEFAULT_POSITIONS: &[(&str, f64)] = &[
        ("NSStatusItem Preferred Position Item-0", 340.0),
        ("NSStatusItem Preferred Position dev.macpulse.menubar.toggle", 345.0),
        ("NSStatusItem Preferred Position dev.macpulse.menubar.divider", 350.0),
    ];

    pub fn localized_display_name(bundle_path: &str) -> Option<String> {
        objc2::rc::autoreleasepool(|_| {
            let fm = NSFileManager::defaultManager();
            let ns_path = NSString::from_str(bundle_path);
            let disp = fm.displayNameAtPath(&ns_path).to_string();
            let clean = disp.trim().trim_end_matches(".app").to_string();
            if clean.is_empty() { None } else { Some(clean) }
        })
    }

    pub fn ensure_default_preferred_positions(force: bool) {
        let defaults = NSUserDefaults::standardUserDefaults();
        for &(key_str, pos) in DEFAULT_POSITIONS {
            let key = NSString::from_str(key_str);
            if force || defaults.objectForKey(&key).is_none() {
                defaults.setDouble_forKey(pos, &key);
            }
        }
        defaults.synchronize();
    }

    thread_local! {
        static SEPARATOR_ITEM: RefCell<Option<Retained<NSStatusItem>>> = const { RefCell::new(None) };
    }

    fn current_divider_x(item: &NSStatusItem, mtm: MainThreadMarker) -> Option<f64> {
        let btn = item.button(mtm)?;
        let win = btn.window()?;
        Some(win.frame().origin.x)
    }

    /// Initialize or update the native `NSStatusItem` collapsible divider on the macOS main thread.
    pub fn apply_state_on_main_thread(
        enabled: bool,
        want_collapsed: bool,
        pet_x: Option<f64>,
    ) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };

        SEPARATOR_ITEM.with(|slot| {
            let mut guard = slot.borrow_mut();

            if !enabled {
                if let Some(item) = guard.take() {
                    item.setLength(EXPANDED_LEN);
                    let bar = NSStatusBar::systemStatusBar();
                    bar.removeStatusItem(&item);
                }
                return false;
            }

            let item = guard.get_or_insert_with(|| {
                // Force-seed divider preferred position right before creating a fresh NSStatusItem
                // so macOS 26 ControlCenter ALWAYS places it immediately left of `toggle` (even after Off->On!).
                ensure_default_preferred_positions(true);
                let bar = NSStatusBar::systemStatusBar();
                let st = bar.statusItemWithLength(EXPANDED_LEN);
                let name = NSString::from_str(AUTOSAVE_NAME);
                st.setAutosaveName(Some(&name));
                st
            });

            item.setVisible(true);

            // Safety check: ONLY collapse if the divider is strictly to the LEFT of the pet icon!
            let can_collapse = if want_collapsed {
                match (current_divider_x(item, mtm), pet_x) {
                    (Some(dx), Some(px)) if dx > px + 4.0 => false,
                    _ => true,
                }
            } else {
                false
            };

            if can_collapse {
                if let Some(btn) = item.button(mtm) {
                    let empty = NSString::from_str("");
                    btn.setTitle(&empty);
                }
                item.setLength(COLLAPSED_LEN);
                true
            } else {
                item.setLength(EXPANDED_LEN);
                if let Some(btn) = item.button(mtm) {
                    let div = NSString::from_str("│");
                    btn.setTitle(&div);
                }
                false
            }
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn localized_display_name(_bundle_path: &str) -> Option<String> {
        None
    }
    pub fn ensure_default_preferred_positions(_force: bool) {}
    pub fn apply_state_on_main_thread(
        _enabled: bool,
        want_collapsed: bool,
        _pet_x: Option<f64>,
    ) -> bool {
        want_collapsed
    }
}

/// Query macOS's localized Chinese/system display name for an `.app` bundle.
pub fn localized_display_name(bundle_path: &str) -> Option<String> {
    imp::localized_display_name(bundle_path)
}

/// Seed notch-safe `NSStatusItem Preferred Position` defaults before creating status items.
pub fn ensure_default_preferred_positions() {
    imp::ensure_default_preferred_positions(false);
}

/// Force-reset MacPulse's menu bar item positions back to the visible right side of the notch.
pub fn reset_preferred_positions() {
    imp::ensure_default_preferred_positions(true);
}

/// Safely update the collapsible divider on the macOS main thread.
pub fn apply_organizer_state(app: &tauri::AppHandle, enabled: bool, collapsed: bool) {
    let _ = app.run_on_main_thread(move || {
        #[cfg(target_os = "macos")]
        let anchor_x = crate::native_tray::current_anchor_x_on_main_thread();
        #[cfg(not(target_os = "macos"))]
        let anchor_x: Option<f64> = None;
        let _ = imp::apply_state_on_main_thread(enabled, collapsed, anchor_x);
    });
}
