//! Vivid Colored Liquid-Glass Menu Bar Pet Compositor ("装水的兔子 / 小猫 / 小狗").
//!
//! Each sprite asset is a 44x44 RGBA PNG mask where:
//! - R channel = anti-aliased hollow glass outline alpha (0..255)
//! - G channel = anti-aliased interior liquid vessel mask (0..255)
//!
//! Renders full-color RGBA icons (non-template) so the liquid level is 100% unmistakable
//! even at 22x22pt Retina size:
//! - Glowing vertical-gradient liquid: Aqua Blue (<65%) -> Warm Amber (65-84%) -> Coral Red (>=85%)
//! - Crisp bright specular wave line right across the sloshing water surface
//! - High-contrast glass outline (bright white with subtle dark halo -> pops on both Dark & Light bars!)

use tauri::image::Image;

pub struct PetMaskFrame {
    width: u32,
    height: u32,
    /// Interleaved `(outline_alpha, interior_alpha)` pairs (`width * height`).
    pixels: Vec<(u8, u8)>,
    y_min: f32,
    y_max: f32,
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t).round() as u8
}

/// Alpha-composite foreground `(fr, fg, fb, fa)` over background `(br, bg, bb, ba)`.
#[inline]
fn blend_over(
    bg: (u8, u8, u8, u8),
    fg: (u8, u8, u8, u8),
) -> (u8, u8, u8, u8) {
    let fa = fg.3 as f32 / 255.0;
    let ba = bg.3 as f32 / 255.0;
    let out_a = fa + ba * (1.0 - fa);
    if out_a <= 0.0001 {
        return (0, 0, 0, 0);
    }
    let mix = |fc: u8, bc: u8| -> u8 {
        let v = (fc as f32 * fa + bc as f32 * ba * (1.0 - fa)) / out_a;
        v.round().clamp(0.0, 255.0) as u8
    };
    (
        mix(fg.0, bg.0),
        mix(fg.1, bg.1),
        mix(fg.2, bg.2),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

impl PetMaskFrame {
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, String> {
        let img = Image::from_bytes(bytes).map_err(|e| format!("Invalid pet mask PNG: {e}"))?;
        let width = img.width();
        let height = img.height();
        let rgba = img.rgba();
        let count = (width * height) as usize;
        let mut pixels = Vec::with_capacity(count);
        let mut y_min = height as f32;
        let mut y_max = 0.0f32;

        for idx in 0..count {
            let base = idx * 4;
            let outline = rgba[base];
            let interior = rgba[base + 1];
            if interior > 30 {
                let y = (idx as u32 / width) as f32;
                if y < y_min {
                    y_min = y;
                }
                if y > y_max {
                    y_max = y;
                }
            }
            pixels.push((outline, interior));
        }

        if y_max <= y_min {
            y_min = 4.0;
            y_max = (height as f32) - 4.0;
        }

        Ok(Self {
            width,
            height,
            pixels,
            y_min,
            y_max,
        })
    }

    /// Composite a single 44x44 Retina `Image<'static>`.
    /// - When `solid == true`: classic monochrome template silhouette (for `set_icon_templated`).
    /// - When `solid == false`: vivid full-color liquid-glass vessel (for `set_icon` non-template).
    pub fn render(
        &self,
        fill_pct: f32,
        frame_idx: usize,
        total_frames: usize,
        solid: bool,
    ) -> Image<'static> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut out = vec![0u8; w * h * 4];

        if solid {
            for (idx, &(outline, interior)) in self.pixels.iter().enumerate() {
                out[idx * 4 + 3] = outline.max(interior);
            }
            return Image::new_owned(out, self.width, self.height);
        }

        // Liquid color palette driven by usage severity:
        // < 65%: Electric Cyan/Aqua | 65..85%: Warm Amber | >= 85%: Vivid Coral Red
        let (bot_rgb, top_rgb, surface_rgb) = if fill_pct >= 85.0 {
            ((225u8, 29u8, 72u8), (251u8, 113u8, 133u8), (255u8, 228u8, 230u8))
        } else if fill_pct >= 65.0 {
            ((217u8, 119u8, 6u8), (251u8, 191u8, 36u8), (254u8, 249u8, 195u8))
        } else {
            ((8u8, 145u8, 178u8), (34u8, 211u8, 238u8), (224u8, 242u8, 254u8))
        };

        // Keep slight visual headroom at 90–96% so the animated sloshing water line stays clearly visible!
        let pct_clamped = fill_pct.clamp(0.0, 100.0);
        let visual_ratio = if pct_clamped <= 0.0 {
            0.0
        } else if pct_clamped >= 99.5 {
            1.0
        } else {
            (pct_clamped / 100.0) * 0.90 + 0.04
        };

        let span = (self.y_max - self.y_min).max(1.0);
        let water_y = self.y_max - span * visual_ratio;
        let phase =
            2.0 * std::f32::consts::PI * (frame_idx as f32) / (total_frames.max(1) as f32);
        let wave_amp = if visual_ratio <= 0.03 || visual_ratio >= 0.98 {
            0.0
        } else {
            1.65
        };

        // 1px dark outer halo around the outline so the white glass rim pops on Light Mode menu bars too
        let mut halo_alpha = vec![0u8; w * h];
        for y in 1..h.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                let idx = y * w + x;
                let o = self.pixels[idx].0;
                if o > 30 {
                    let h_val = ((o as f32) * 0.52) as u8;
                    for &(dx, dy) in &[(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                        let nidx = ((y as isize + dy) as usize) * w + ((x as isize + dx) as usize);
                        if halo_alpha[nidx] < h_val {
                            halo_alpha[nidx] = h_val;
                        }
                    }
                }
            }
        }

        for y in 0..h {
            let yf = y as f32;
            let row_off = y * w;
            for x in 0..w {
                let idx = row_off + x;
                let (outline, interior) = self.pixels[idx];
                let halo = halo_alpha[idx];
                if outline == 0 && interior == 0 && halo == 0 {
                    continue;
                }

                // Base: subtle dark outer rim for universal Light/Dark menu bar legibility
                let mut px = (12u8, 16u8, 24u8, halo);

                // Interior: either crystal-clear glass above water line, or vivid glowing liquid below!
                if interior > 0 {
                    let wave_y = water_y + ((x as f32) * 0.30 + phase).sin() * wave_amp;
                    let depth = yf - wave_y;

                    if depth < -0.9 {
                        // Empty hollow glass upper chamber (faint cool tint so silhouette stays readable)
                        let glass_a = ((interior as f32) * 0.14).round() as u8;
                        px = blend_over(px, (200, 225, 245, glass_a));
                    } else if depth.abs() <= 0.95 {
                        // Crisp glowing specular meniscus right along the sloshing wave surface!
                        let surf_a = ((interior as f32) * 0.96).round() as u8;
                        px = blend_over(px, (surface_rgb.0, surface_rgb.1, surface_rgb.2, surf_a));
                    } else {
                        // Vertical gradient vivid liquid fill
                        let grad_t = ((self.y_max - yf) / (span * visual_ratio.max(0.05))).clamp(0.0, 1.0);
                        let lr = lerp_u8(bot_rgb.0, top_rgb.0, grad_t);
                        let lg = lerp_u8(bot_rgb.1, top_rgb.1, grad_t);
                        let lb = lerp_u8(bot_rgb.2, top_rgb.2, grad_t);
                        let liq_a = ((interior as f32) * 0.95).round() as u8;
                        px = blend_over(px, (lr, lg, lb, liq_a));
                    }
                }

                // Foreground: crisp bright white glass outline
                if outline > 0 {
                    px = blend_over(px, (255, 255, 255, outline));
                }

                let base = idx * 4;
                out[base] = px.0;
                out[base + 1] = px.1;
                out[base + 2] = px.2;
                out[base + 3] = px.3;
            }
        }

        Image::new_owned(out, self.width, self.height)
    }
}

pub struct PetMaskLibrary {
    pub rabbit: Vec<PetMaskFrame>,
    pub cat: Vec<PetMaskFrame>,
    pub dog: Vec<PetMaskFrame>,
}

impl PetMaskLibrary {
    pub fn load_embedded() -> Result<Self, String> {
        let rabbit = vec![
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_0.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_1.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_2.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_3.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_4.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_5.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_6.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_7.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_8.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/rabbit_9.png"))?,
        ];
        let cat = vec![
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_0.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_1.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_2.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_3.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_4.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_5.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_6.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_7.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_8.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/cat_9.png"))?,
        ];
        let dog = vec![
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_0.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_1.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_2.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_3.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_4.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_5.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_6.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_7.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_8.png"))?,
            PetMaskFrame::from_png_bytes(include_bytes!("../icons/pets/dog_9.png"))?,
        ];
        Ok(Self { rabbit, cat, dog })
    }

    pub fn render_frames(&self, pet_code: u8, fill_pct: f32, solid: bool) -> Vec<Image<'static>> {
        let masks = match pet_code {
            0 => &self.cat,
            1 => &self.dog,
            _ => &self.rabbit,
        };
        let total = masks.len();
        masks
            .iter()
            .enumerate()
            .map(|(i, m)| m.render(fill_pct, i, total, solid))
            .collect()
    }
}
