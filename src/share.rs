//! Compact text codes for copying a crosshair between machines.
//!
//! Image layers are never encoded: the file only exists on the sender's PC, and accepting a path
//! from someone else's code would let it point this app at arbitrary files or network shares.

use crate::model::{Crosshair, CrosshairShape, CrosshairStyle, DotShape, MAX_LAYERS};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

const PREFIX: &str = "XH1-";
const LAYER_BYTES: usize = 26;

const FLAG_OUTLINE: u8 = 1;
const FLAG_CENTER_DOT: u8 = 1 << 1;
const FLAG_SQUARE_DOT: u8 = 1 << 2;
const FLAG_ROUNDED_CAPS: u8 = 1 << 3;

/// Positions are part of the share format: append only, never reorder.
const SHAPES: [CrosshairShape; 7] = [
    CrosshairShape::Cross,
    CrosshairShape::TShape,
    CrosshairShape::Dot,
    CrosshairShape::Circle,
    CrosshairShape::Diagonal,
    CrosshairShape::Chevron,
    CrosshairShape::Bracket,
];

/// Returns `None` when there is nothing shareable, i.e. every layer is a custom image.
pub fn encode(crosshair: &Crosshair) -> Option<String> {
    let mut bytes = Vec::with_capacity(crosshair.layers.len() * LAYER_BYTES);
    for layer in &crosshair.layers {
        let Some(shape) = SHAPES.iter().position(|s| *s == layer.shape) else {
            continue;
        };
        bytes.push(shape as u8);
        bytes.push(flags(layer));
        bytes.extend(layer.color);
        bytes.extend(layer.outline_color);
        for value in [
            layer.opacity,
            layer.length,
            layer.thickness,
            layer.gap,
            layer.circle_radius,
            layer.rotation_deg,
            layer.outline_thickness,
            layer.center_dot_size,
        ] {
            bytes.extend(((value * 100.0).round() as u16).to_be_bytes());
        }
    }
    (!bytes.is_empty()).then(|| format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

pub fn decode(code: &str) -> Option<Crosshair> {
    let bytes = URL_SAFE_NO_PAD
        .decode(code.trim().strip_prefix(PREFIX)?)
        .ok()?;
    let valid_len = !bytes.is_empty()
        && bytes.len() % LAYER_BYTES == 0
        && bytes.len() / LAYER_BYTES <= MAX_LAYERS;
    if !valid_len {
        return None;
    }
    let layers = bytes
        .chunks(LAYER_BYTES)
        .map(decode_layer)
        .collect::<Option<Vec<_>>>()?;
    Some(Crosshair { layers })
}

fn flags(layer: &CrosshairStyle) -> u8 {
    [
        (layer.outline_enabled, FLAG_OUTLINE),
        (layer.center_dot, FLAG_CENTER_DOT),
        (layer.center_dot_shape == DotShape::Square, FLAG_SQUARE_DOT),
        (layer.rounded_caps, FLAG_ROUNDED_CAPS),
    ]
    .into_iter()
    .filter(|(set, _)| *set)
    .fold(0, |acc, (_, flag)| acc | flag)
}

fn decode_layer(b: &[u8]) -> Option<CrosshairStyle> {
    let number = |i: usize| u16::from_be_bytes([b[10 + i * 2], b[11 + i * 2]]) as f32 / 100.0;
    let has = |flag: u8| b[1] & flag != 0;
    Some(CrosshairStyle {
        shape: *SHAPES.get(b[0] as usize)?,
        outline_enabled: has(FLAG_OUTLINE),
        center_dot: has(FLAG_CENTER_DOT),
        center_dot_shape: if has(FLAG_SQUARE_DOT) {
            DotShape::Square
        } else {
            DotShape::Circle
        },
        rounded_caps: has(FLAG_ROUNDED_CAPS),
        color: [b[2], b[3], b[4], b[5]],
        outline_color: [b[6], b[7], b[8], b[9]],
        opacity: number(0).clamp(0.05, 1.0),
        length: number(1).clamp(2.0, 60.0),
        thickness: number(2).clamp(1.0, 16.0),
        gap: number(3).clamp(0.0, 40.0),
        circle_radius: number(4).clamp(4.0, 80.0),
        rotation_deg: number(5).clamp(0.0, 360.0),
        outline_thickness: number(6).clamp(0.5, 6.0),
        center_dot_size: number(7).clamp(1.5, 24.0),
        ..CrosshairStyle::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::builtin_presets;

    #[test]
    fn every_builtin_preset_survives_a_roundtrip() {
        for preset in builtin_presets() {
            let code = encode(&preset.style).expect("builtins have no images");
            assert_eq!(decode(&code), Some(preset.style), "{}", preset.name);
        }
    }

    #[test]
    fn rejects_damaged_codes() {
        let code = encode(&Crosshair::default()).unwrap();
        assert_eq!(decode(&code[..code.len() - 4]), None);
        assert_eq!(decode(code.trim_start_matches(PREFIX)), None);
        assert_eq!(decode("XH1-"), None);
        assert_eq!(decode("hello"), None);
    }

    #[test]
    fn image_layers_and_their_paths_are_not_shared() {
        let image = CrosshairStyle {
            shape: CrosshairShape::CustomImage,
            custom_image_path: Some(r"C:\Users\me\secret.png".into()),
            ..CrosshairStyle::default()
        };
        assert_eq!(encode(&image.clone().into()), None);

        let mixed = Crosshair {
            layers: vec![image, CrosshairStyle::default()],
        };
        let decoded = decode(&encode(&mixed).unwrap()).unwrap();
        assert_eq!(decoded, Crosshair::default());
    }
}
