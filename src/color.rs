// SPDX-License-Identifier: GPL-3.0-or-later
//! Couleurs : lecture (hexadecimal, nom, [r,g,b]), passage sRGB -> lumiere, reglages du blanc.
use serde_json::Value;
use std::sync::OnceLock;

/// Couleur envoyee aux LED, de 0 a 255 par canal. Une LED est lineaire : 128 donne deux fois moins de lumiere que 255.
pub type Rgb = [f32; 3];

const NAMED: &[(&str, &str)] = &[
    ("rouge", "ff0000"), ("bleu", "0050ff"), ("vert", "00ff40"), ("jaune", "ffd000"), ("orange", "ff6a00"),
    ("violet", "9b30ff"), ("rose", "ff2a8a"), ("blanc", "ffffff"), ("cyan", "00e5ff"), ("or", "ffb000"), ("noir", "000000"),
    ("red", "ff0000"), ("blue", "0050ff"), ("green", "00ff40"), ("yellow", "ffd000"), ("purple", "9b30ff"),
    ("pink", "ff2a8a"), ("white", "ffffff"), ("gold", "ffb000"), ("black", "000000"),
];

pub fn parse_str(s: &str) -> Result<Rgb, String> {
    let low = s.trim().to_lowercase();
    let named = NAMED.iter().find(|(n, _)| *n == low).map_or(low.as_str(), |(_, h)| h);
    let mut hex = named.trim_start_matches('#').to_string();
    if hex.len() == 3 && hex.is_ascii() {
        hex = hex.chars().flat_map(|c| [c, c]).collect();
    }
    match u32::from_str_radix(&hex, 16) {
        Ok(v) if hex.len() == 6 && !hex.starts_with('+') => Ok([(v >> 16) as f32, (v >> 8 & 255) as f32, (v & 255) as f32]),
        _ => Err(format!("couleur invalide : « {s} » (attendu \"#ff6a00\" ou un nom)")),
    }
}

pub fn parse(v: &Value) -> Result<Rgb, String> {
    match v {
        Value::Array(a) if a.len() == 3 => {
            let mut c = [0.0; 3];
            for (o, x) in c.iter_mut().zip(a) {
                *o = x.as_f64().ok_or_else(|| format!("couleur invalide : {v}"))? as f32;
            }
            Ok(c)
        }
        Value::String(s) => parse_str(s),
        // « 000000 » passe en parametre d'URL peut arriver sous forme de nombre
        Value::Number(n) => parse_str(&n.to_string()),
        _ => Err(format!("couleur invalide : {v} (attendu \"#ff6a00\" ou un nom)")),
    }
}

pub fn to_hex(c: Rgb) -> String {
    let [r, g, b] = to_bytes(c);
    format!("{r:02x}{g:02x}{b:02x}")
}

pub fn to_bytes(c: Rgb) -> [u8; 3] {
    c.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
}

/// Lumiere (0..1) pour chaque valeur sRGB de l'ecran.
pub fn srgb_to_light() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        })
    })
}

pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Correction du blanc : `gain` s'applique en entier au blanc et pas du tout a une couleur pure.
/// Sans cela, corriger un blanc trop bleu affaiblirait aussi les vrais bleus.
pub fn balance_white(c: Rgb, gain: Rgb) -> Rgb {
    let max = c[0].max(c[1]).max(c[2]);
    if max <= 0.0 {
        return c;
    }
    let white = c[0].min(c[1]).min(c[2]) / max;
    std::array::from_fn(|i| c[i] * (1.0 + (gain[i] - 1.0) * white))
}

/// Gain pour le reglage « Teinte du blanc » d'un appareil : -100 (plus froid) a 100 (plus chaud).
pub fn warmth_gain(warmth: f32) -> Rgb {
    let t = warmth.clamp(-100.0, 100.0) / 100.0;
    if t >= 0.0 { [1.0, 1.0 - 0.18 * t, 1.0 - 0.55 * t] } else { [1.0 + 0.45 * t, 1.0 + 0.12 * t, 1.0] }
}

/// Augmente la saturation sans changer la teinte ni salir les blancs : un gris reste gris, une couleur deja vive
/// s'arrete au bord de ce que la LED sait afficher.
pub fn vivid(c: Rgb, amount: f32) -> Rgb {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    if max <= 1e-6 {
        return c;
    }
    let sat = (max - min) / max;
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let mut k = 1.0 + (amount - 1.0) * smoothstep(0.05, 0.45, sat);
    if k > 1.0 && y > min {
        k = k.min(y / (y - min)); // au-dela, un canal passerait sous zero et la teinte tournerait
    }
    let out: Rgb = std::array::from_fn(|i| (y + (c[i] - y) * k).max(0.0));
    let top = out[0].max(out[1]).max(out[2]);
    if top > 1.0 { out.map(|v| v / top) } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lit_toutes_les_ecritures() {
        for v in [json!("#ff6a00"), json!("ff6a00"), json!("orange"), json!([255, 106, 0])] {
            assert_eq!(parse(&v).unwrap(), [255.0, 106.0, 0.0]);
        }
        assert_eq!(parse(&json!("f60")).unwrap(), [255.0, 102.0, 0.0]);
        for v in [json!("zzz"), json!("ff6a0"), json!(null), json!([1, 2]), json!("+f6a00")] {
            assert!(parse(&v).is_err(), "{v}");
        }
    }

    #[test]
    fn vivid_garde_les_gris_et_la_teinte() {
        for g in [0.1, 0.5, 1.0] {
            assert_eq!(vivid([g; 3], 3.0), [g; 3]);
        }
        // un blanc a peine bleute ne devient pas violet
        let w = vivid([0.93, 0.94, 0.97], 2.5);
        assert!(w[2] - w[0] < 0.06, "{w:?}");
        let c = vivid([0.6, 0.3, 0.2], 3.0);
        assert!(c[0] > c[1] && c[1] >= c[2] && c[2] >= 0.0 && c[0] <= 1.0, "{c:?}");
    }

    #[test]
    fn corriger_le_blanc_ne_touche_pas_les_couleurs_pures() {
        let gain = warmth_gain(100.0);
        assert_eq!(balance_white([0.0, 0.0, 255.0], gain), [0.0, 0.0, 255.0]);
        let w = balance_white([255.0; 3], gain);
        assert!((w[2] - 255.0 * 0.45).abs() < 0.1);
    }
}
