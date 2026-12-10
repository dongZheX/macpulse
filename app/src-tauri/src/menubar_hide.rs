//! Zero-permission native macOS Menu Bar Icon Organizer (Hidden Bar / Vanilla technique).
//!
//! Creates a dedicated AppKit `NSStatusItem` divider (`autosaveName = "dev.macpulse.menubar.separator"`):
//! - Expanded:  `length = 18.0`, subtle `"|"` divider so users can ⌘-drag icons to its left.
//! - Collapsed: `length = 10_000.0`, invisible curtain that pushes every menu bar icon to its left
//!              cleanly off-screen / behind the notch — zero Screen Recording or Accessibility perms!

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSStatusBar, NSStatusItem};
    use objc2_foundation::NSString;
    use std::cell::RefCell;

    const EXPANDED_LEN: f64 = 18.0;
    const COLLAPSED_LEN: f64 = 10_000.0;
    const AUTOSAVE_NAME: &str = "dev.macpulse.menubar.separator";

    thread_local! {
        static SEPARATOR_ITEM: RefCell<Option<Retained<NSStatusItem>>> = const { RefCell::new(None) };
    }

    /// Initialize or update the native `NSStatusItem` collapsible separator on the macOS main thread.
    pub fn apply_state_on_main_thread(enabled: bool, collapsed: bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };

        SEPARATOR_ITEM.with(|slot| {
            let mut guard = slot.borrow_mut();

            if !enabled {
                if let Some(item) = guard.as_ref() {
                    item.setLength(EXPANDED_LEN);
                    item.setVisible(false);
                }
                return;
            }

            let item = guard.get_or_insert_with(|| {
                let bar = NSStatusBar::systemStatusBar();
                let st = bar.statusItemWithLength(EXPANDED_LEN);
                let name = NSString::from_str(AUTOSAVE_NAME);
                st.setAutosaveName(Some(&name));
                st
            });

            item.setVisible(true);
            if collapsed {
                if let Some(btn) = item.button(mtm) {
                    let empty = NSString::from_str("");
                    btn.setTitle(&empty);
                }
                item.setLength(COLLAPSED_LEN);
            } else {
                item.setLength(EXPANDED_LEN);
                if let Some(btn) = item.button(mtm) {
                    let div = NSString::from_str("│");
                    btn.setTitle(&div);
                }
            }
        });
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn apply_state_on_main_thread(_enabled: bool, _collapsed: bool) {}
}

/// Safely schedule updating the collapsible menu bar separator on the macOS main thread.
pub fn apply_organizer_state(app: &tauri::AppHandle, enabled: bool, collapsed: bool) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        imp::apply_state_on_main_thread(enabled, collapsed);
        if let Some(toggle_tray) = app_clone.tray_by_id("macpulse-organizer") {
            let _ = toggle_tray.set_visible(enabled);
            if enabled {
                let arrow = if collapsed { "‹" } else { "›" };
                let _ = toggle_tray.set_title(Some(arrow));
            }
        }
    });
}
