//! Resolve colors using the same calibrated AppKit blending space as macOS.
//! Do not round channels between contrast trials.
use super::{channels, luminance, relative_luminance};
use objc2_app_kit::{NSColor, NSColorSpace};
use std::{cell::RefCell, collections::HashMap};

pub fn to_hex(rgb: [f64; 3]) -> u32 {
    rgb.into_iter()
        .fold(0, |n, v| n * 256 + (v.clamp(0., 1.) * 255.).round() as u32)
}

fn sufficient(light: f64, background: f64) -> bool {
    (light.max(background) + 0.05) / (light.min(background) + 0.05) >= 4.5
}

/// Native text views can supply a partially blended, full-precision color.
pub fn display_channels(value: [f64; 3], background: u32) -> [f64; 3] {
    let bg = luminance(background);
    if sufficient(relative_luminance(value), bg) {
        return value;
    }
    let anchor = if 1.05 / (bg + 0.05) >= (bg + 0.05) / 0.05 {
        1.
    } else {
        0.
    };
    objc2::rc::autoreleasepool(|_| {
        let rgb = NSColorSpace::sRGBColorSpace();
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(value[0], value[1], value[2], 1.);
        let target = NSColor::colorWithSRGBRed_green_blue_alpha(anchor, anchor, anchor, 1.);
        let (mut lo, mut hi) = (0., 1.);
        let mut best = [anchor; 3];
        for _ in 0..8 {
            let weight = (lo + hi) * 0.5;
            let Some(candidate) = color
                .blendedColorWithFraction_ofColor(weight, &target)
                .and_then(|c| c.colorUsingColorSpace(&rgb))
            else {
                break;
            };
            let next = [
                candidate.redComponent(),
                candidate.greenComponent(),
                candidate.blueComponent(),
            ];
            if sufficient(relative_luminance(next), bg) {
                hi = weight;
                best = next;
            } else {
                lo = weight;
            }
        }
        best
    })
}

thread_local! {
    static PALETTE:RefCell<HashMap<(u32,u32),[f64;3]>>=RefCell::default();
}

/// The file tree may have thousands of visible names with the same extension.
pub fn display_color(color: u32, background: u32) -> [f64; 3] {
    let key = (color, background);
    if let Some(value) = PALETTE.with_borrow(|cache| cache.get(&key).copied()) {
        return value;
    }
    let value = display_channels(channels(color), background);
    PALETTE.with_borrow_mut(|cache| {
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, value);
    });
    value
}

/// For callers constrained to opaque 8-bit channels, check again after
/// rounding. Floating-point text rendering uses display_color directly.
pub fn readable(color: u32, background: u32) -> u32 {
    let raw = display_color(color, background);
    let mut packed = to_hex(raw);
    let bg = luminance(background);
    if !sufficient(luminance(packed), bg) {
        let direction = if relative_luminance(raw) > bg {
            1.
        } else {
            -1.
        };
        packed = to_hex(raw.map(|c| c + direction / 255.));
    }
    packed
}
