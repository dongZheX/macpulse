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

    /// Default right-edge offsets so MacPulse's single unified pet (`Item-0`) and its collapsible
    /// divider (`dev.macpulse.menubar.divider`) sit cleanly on the VISIBLE right side of MacBook
    /// Pro notches (never swallowed behind the notch!).
    const DEFAULT_POSITIONS: &[(&str, f64)] = &[
        ("NSStatusItem Preferred Position Item-0", 350.0),
        ("NSStatusItem Preferred Position dev.macpulse.menubar.divider", 395.0),
    ];

    pub fn localized_display_name(bundle_path: &str) -> Option<String> {
        let fm = NSFileManager::defaultManager();
        let ns_path = NSString::from_str(bundle_path);
        let disp = fm.displayNameAtPath(&ns_path).to_string();
        let clean = disp.trim().trim_end_matches(".app").to_string();
        if clean.is_empty() { None } else { Some(clean) }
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
                if let Some(item) = guard.as_ref() {
                    item.setLength(EXPANDED_LEN);
                    item.setVisible(false);
                }
                return false;
            }

            let item = guard.get_or_insert_with(|| {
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
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        let pet_x = app_clone
            .tray_by_id("macpulse-tray")
            .and_then(|t| t.rect().ok().flatten())
            .map(|r| match r.position {
                tauri::Position::Physical(p) => p.x as f64,
                tauri::Position::Logical(p) => p.x,
            });
        let _ = imp::apply_state_on_main_thread(enabled, collapsed, pet_x);
    });
}
