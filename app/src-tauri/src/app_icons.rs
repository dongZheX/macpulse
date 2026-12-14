//! Native macOS App Icon extractor powered by `NSWorkspace.iconForFile:`.
//!
//! Renders crisp 64x64 Retina PNG icons directly from macOS (handling `.icns`,
//! modern `Assets.car` Asset Catalogs, Liquid Glass icons, wrapped iOS/iPadOS apps,
//! and symlinked bundles identically to Finder & Pearcleaner), with an in-memory cache.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2::AnyThread;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace,
        NSGraphicsContext, NSWorkspace,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSDictionary, NSString};

    const ICON_PX: isize = 64;

    fn icon_cache() -> &'static Mutex<HashMap<String, String>> {
        static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn base64_encode(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        let mut chunks = input.chunks_exact(3);
        for c in &mut chunks {
            let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push(TABLE[(n & 0x3F) as usize] as char);
        }
        let rem = chunks.remainder();
        match rem.len() {
            1 => {
                let n = (rem[0] as u32) << 16;
                out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
                out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
                out.push('=');
                out.push('=');
            }
            2 => {
                let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
                out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
                out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
                out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
                out.push('=');
            }
            _ => {}
        }
        out
    }

    fn render_icon_png_data_url(path: &str) -> Option<String> {
        autoreleasepool(|_| unsafe {
            let ws = NSWorkspace::sharedWorkspace();
            let img = ws.iconForFile(&NSString::from_str(path));
            let size = CGSize::new(ICON_PX as f64, ICON_PX as f64);
            img.setSize(size);

            let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                ICON_PX,
                ICON_PX,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                0,
                0,
            )?;
            rep.setSize(size);

            let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
            let prev_ctx = NSGraphicsContext::currentContext();
            NSGraphicsContext::setCurrentContext(Some(&ctx));
            img.drawInRect_fromRect_operation_fraction(
                CGRect::new(CGPoint::new(0.0, 0.0), size),
                CGRect::ZERO,
                NSCompositingOperation::Copy,
                1.0,
            );
            NSGraphicsContext::setCurrentContext(prev_ctx.as_deref());

            let props = NSDictionary::new();
            let data =
                rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)?;
            let bytes = data.to_vec();
            if bytes.is_empty() {
                return None;
            }
            Some(format!("data:image/png;base64,{}", base64_encode(&bytes)))
        })
    }

    pub fn get_app_icons_base64(paths: &[String]) -> HashMap<String, String> {
        let mut result = HashMap::with_capacity(paths.len());
        let mut missing = Vec::new();

        if let Ok(cache) = icon_cache().lock() {
            for p in paths {
                if let Some(url) = cache.get(p) {
                    result.insert(p.clone(), url.clone());
                } else {
                    missing.push(p.clone());
                }
            }
        } else {
            missing.extend(paths.iter().cloned());
        }

        if missing.is_empty() {
            return result;
        }

        let mut newly_rendered = Vec::with_capacity(missing.len());
        for p in missing {
            if let Some(url) = render_icon_png_data_url(&p) {
                result.insert(p.clone(), url.clone());
                newly_rendered.push((p, url));
            }
        }

        if let Ok(mut cache) = icon_cache().lock() {
            for (p, url) in newly_rendered {
                cache.insert(p, url);
            }
        }

        result
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    pub fn get_app_icons_base64(_paths: &[String]) -> HashMap<String, String> {
        HashMap::new()
    }
}

pub use imp::get_app_icons_base64;

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn extracts_png_icon_for_existing_macos_app() {
        let candidate = [
            "/Applications/MacPulse.app",
            "/System/Applications/Calculator.app",
            "/System/Applications/Utilities/Terminal.app",
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .expect("at least one macOS app bundle should exist");

        let icons = get_app_icons_base64(&[candidate.to_string()]);
        let data_url = icons
            .get(candidate)
            .expect("should extract icon data URL for existing app");
        assert!(
            data_url.starts_with("data:image/png;base64,iVBORw0KGgo"),
            "icon should be valid base64 PNG"
        );
    }
}
