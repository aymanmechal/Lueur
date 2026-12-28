// SPDX-License-Identifier: GPL-3.0-or-later
//! Effets decrits en JSON (voir docs/API-LEDS.md). Un effet = des etapes, chaque etape = des calques.
use crate::{
    color::{self, Rgb},
    layout::Layout,
    paths,
};
use serde_json::{Map, Value, json};
use std::{f32::consts::TAU, fs, path::PathBuf};

const EASES: [&str; 4] = ["linear", "in", "out", "inout"];

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Solid, Pulse, Charge, Fade, Strobe, Wave, Chase, Gradient, Rainbow, Sparkle, Fill, Fire }

const KINDS: [(&str, Kind); 12] = [
    ("solid", Kind::Solid), ("pulse", Kind::Pulse), ("charge", Kind::Charge), ("fade", Kind::Fade), ("strobe", Kind::Strobe),
    ("wave", Kind::Wave), ("chase", Kind::Chase), ("gradient", Kind::Gradient), ("rainbow", Kind::Rainbow),
    ("sparkle", Kind::Sparkle), ("fill", Kind::Fill), ("fire", Kind::Fire),
];

pub fn is_kind(name: &str) -> bool {
    KINDS.iter().any(|(n, _)| *n == name)
}

/// Un nombre, meme ecrit en texte (parametre d'URL).
pub fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n: &f64| n.is_finite())
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => matches!(s.as_str(), "1" | "true" | "on" | "oui"),
        v => number(v).is_some_and(|n| n != 0.0),
    }
}

/// Remplace chaque "$nom" par la variable du meme nom.
fn subst(v: &Value, vars: &Map<String, Value>) -> Value {
    match v {
        Value::String(s) => s.strip_prefix('$').and_then(|n| vars.get(n)).unwrap_or(v).clone(),
        Value::Array(a) => a.iter().map(|x| subst(x, vars)).collect(),
        Value::Object(o) => o.iter().map(|(k, x)| (k.clone(), subst(x, vars))).collect::<Map<_, _>>().into(),
        _ => v.clone(),
    }
}

/// Valeur au hasard entre 0 et 1, toujours la meme pour une graine et un numero donnes.
fn random(seed: u64, i: usize) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i as u64 + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 31)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 29)) >> 40) as f32 / (1u64 << 24) as f32
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn ramp(colors: &[Rgb], q: f32, wrap: bool) -> Rgb {
    let n = colors.len();
    if n == 1 {
        return colors[0];
    }
    let pos = if wrap { q.rem_euclid(1.0) * n as f32 } else { q.clamp(0.0, 1.0) * (n - 1) as f32 };
    let i = (pos as usize).min(if wrap { n - 1 } else { n - 2 });
    mix(colors[i], colors[(i + 1) % n], pos - i as f32)
}

fn hue(h: f32) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let ch = |o: f32| (((h + o).rem_euclid(6.0) - 3.0).abs() - 1.0).clamp(0.0, 1.0) * 255.0;
    [ch(0.0), ch(4.0), ch(2.0)]
}

struct Layer {
    spec: Value,
    kind: Kind,
    colors: Vec<Rgb>,
    mask: Vec<bool>,
    opacity: f32,
    blend: u8, // 0 normal, 1 add, 2 multiply
    axis: Vec<f32>,
    ease: usize,
    seed: u64,
}

impl Layer {
    fn new(spec: Value, l: &Layout, seed: u64) -> Result<Self, String> {
        let text = |k: &str, d: &str| spec.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        let name = text("type", "solid");
        let kind = KINDS.iter().find(|(n, _)| *n == name).map(|k| k.1).ok_or_else(|| {
            format!("type de calque inconnu : {name} ({})", KINDS.map(|k| k.0).join(", "))
        })?;
        let colors = match (spec.get("colors").and_then(Value::as_array).filter(|a| !a.is_empty()), spec.get("color")) {
            (Some(a), _) => a.iter().map(color::parse).collect::<Result<_, _>>()?,
            (None, Some(c)) => vec![color::parse(c)?],
            (None, None) if kind == Kind::Fire => vec![[255.0, 26.0, 0.0], [255.0, 106.0, 0.0], [255.0, 192.0, 0.0]],
            _ => vec![[255.0; 3]],
        };
        let target = ["device", "devices", "strip"].iter().find_map(|k| spec.get(*k)).unwrap_or(&Value::Null);
        let zone = l.zone(spec.get("zone").unwrap_or(&json!("all")))?;
        let mask = l.select(target)?.iter().zip(zone).map(|(a, b)| *a && b).collect();
        let axis = text("axis", if matches!(kind, Kind::Fill | Kind::Fire) { "up" } else { "around" });
        Ok(Self {
            kind, colors, mask,
            opacity: spec.get("opacity").and_then(number).unwrap_or(1.0) as f32,
            blend: ["normal", "add", "multiply"].iter().position(|b| *b == text("blend", "normal"))
                .ok_or("blend : normal, add ou multiply")? as u8,
            axis: l.axis(&axis, spec.get("reverse").is_some_and(truthy))?,
            ease: EASES.iter().position(|e| *e == text("ease", "linear")).unwrap_or(0),
            seed: spec.get("seed").and_then(number).map_or(seed, |s| s as u64),
            spec,
        })
    }

    fn f(&self, k: &str, default: f32) -> f32 {
        self.spec.get(k).and_then(number).map_or(default, |v| v as f32)
    }

    fn eased(&self, from: f32, to: f32, u: f32) -> f32 {
        let e = match self.ease { 1 => u * u, 2 => 1.0 - (1.0 - u) * (1.0 - u), 3 => u * u * (3.0 - 2.0 * u), _ => u };
        self.f("from", from) + (self.f("to", to) - self.f("from", from)) * e
    }

    /// Couleur et intensite de chaque LED. t : secondes depuis le debut de l'etape, d : duree de l'etape.
    fn shape(&self, t: f32, d: f32) -> Box<dyn Fn(usize) -> (Rgb, f32) + '_> {
        let c0 = self.colors[0];
        let many = self.colors.len() > 1;
        let ax = &self.axis;
        let dur = self.f("duration", d * 1000.0) / 1000.0;
        let u = if dur > 0.0 { (t / dur).clamp(0.0, 1.0) } else { 1.0 };
        match self.kind {
            Kind::Solid => Box::new(move |_| (c0, 1.0)),
            Kind::Pulse => {
                let per = self.f("period", 1000.0).max(50.0) / 1000.0;
                let lo = self.f("min", 0.15);
                let m = lo + (1.0 - lo) * (0.5 - 0.5 * (TAU * t / per).cos());
                let c = if many { ramp(&self.colors, t / per, true) } else { c0 };
                Box::new(move |_| (c, m))
            }
            Kind::Charge => {
                let (level, flicker) = (self.eased(0.05, 1.0, u), self.f("flicker", 0.15));
                let seed = self.seed.wrapping_add((t * 1000.0) as u64);
                Box::new(move |i| (c0, level * (1.0 - flicker * random(seed, i))))
            }
            Kind::Fade => {
                let m = self.eased(1.0, 0.0, u);
                Box::new(move |_| (c0, m))
            }
            Kind::Strobe => {
                let per = self.f("period", 120.0).max(20.0) / 1000.0;
                let m = if (t / per) as i64 % 2 == 0 { 1.0 } else { self.f("min", 0.0) };
                Box::new(move |_| (c0, m))
            }
            Kind::Wave => {
                let w = self.f("width", 0.25).max(0.01);
                let pos = (t * self.f("speed", 1.0)).rem_euclid(1.0) * (1.0 + 2.0 * w) - w;
                let sharp = self.f("sharpness", 1.0);
                Box::new(move |i| {
                    let m = (1.0 - (ax[i] - pos).abs() / w).clamp(0.0, 1.0).powf(sharp);
                    if many { (mix(self.colors[1], c0, m), 1.0) } else { (c0, m) }
                })
            }
            Kind::Chase => {
                let (speed, tail) = (self.f("speed", 0.5), self.f("tail", 0.15).max(0.01));
                let count = self.f("count", 1.0).max(1.0) as usize;
                Box::new(move |i| {
                    let m = (0..count).map(|c| 1.0 - (t * speed + c as f32 / count as f32 - ax[i]).rem_euclid(1.0) / tail);
                    (c0, m.fold(0.0, f32::max))
                })
            }
            Kind::Gradient => {
                let (spread, shift) = (self.f("spread", 1.0), t * self.f("speed", 0.0));
                let wrap = self.spec.get("wrap").is_none_or(truthy);
                Box::new(move |i| (ramp(&self.colors, ax[i] * spread + shift, wrap), 1.0))
            }
            Kind::Rainbow => {
                let (spread, shift) = (self.f("spread", 1.0), t * self.f("speed", 0.2));
                Box::new(move |i| (hue(ax[i] * spread + shift), 1.0))
            }
            Kind::Sparkle => {
                let (k, density) = (t * self.f("rate", 12.0).max(1.0), self.f("density", 0.15));
                let seed = self.seed.wrapping_add(k as u64);
                Box::new(move |i| {
                    let m = if random(seed, i) < density { 1.0 - k.fract() } else { 0.0 };
                    let pick = (random(seed ^ 0x5555, i) * self.colors.len() as f32) as usize;
                    (self.colors[pick.min(self.colors.len() - 1)], m)
                })
            }
            Kind::Fill => {
                let (level, soft) = (self.eased(0.0, 1.0, u), self.f("soft", 0.06).max(0.001));
                Box::new(move |i| {
                    let c = if many { ramp(&self.colors, ax[i], false) } else { c0 };
                    (c, ((level * (1.0 + soft) - ax[i]) / soft).clamp(0.0, 1.0))
                })
            }
            Kind::Fire => {
                let (sp, s) = (self.f("speed", 1.0), (self.seed % 1000) as f32);
                Box::new(move |i| {
                    let a = ax[i];
                    let n = 0.5 + 0.25 * (a * 17.0 + t * 9.0 * sp + s).sin() + 0.25 * (a * 7.3 - t * 13.0 * sp + s * 2.0).sin();
                    let heat = (n * (1.1 - 0.6 * a)).clamp(0.0, 1.0);
                    (ramp(&self.colors, heat, false), 0.35 + 0.65 * heat)
                })
            }
        }
    }

    fn apply(&self, out: &mut [Rgb], t: f32, d: f32, level: impl Fn(usize) -> f32) {
        let shape = self.shape(t, d);
        for (i, o) in out.iter_mut().enumerate().filter(|(i, _)| self.mask[*i]) {
            let (c, m) = shape(i);
            let (m, k) = (m * self.opacity, level(i));
            *o = match self.blend {
                1 => std::array::from_fn(|j| o[j] + c[j] * k * m),
                2 => std::array::from_fn(|j| o[j] * (1.0 - m + c[j] / 255.0 * m)),
                _ => std::array::from_fn(|j| o[j] * (1.0 - m) + c[j] * k * m),
            };
        }
    }
}

pub struct Effect {
    pub name: String,
    pub priority: i64,
    pub fade_out: f64,
    pub stopped: Option<f64>,
    /// Part de l'ambiance gardee sous l'effet : 1 scene, 0.25 dim, 0 black.
    under: f32,
    full: bool,
    fade_in: f64,
    steps: Vec<(f64, Vec<Layer>)>,
    /// LED touchees par au moins un calque : la base noire ou assombrie ne concerne qu'elles.
    region: Vec<bool>,
    cycle: f64,
    end: Option<f64>,
    start: f64,
}

impl Effect {
    pub fn new(spec: &Value, vars: &Map<String, Value>, l: &Layout, now: f64) -> Result<Self, String> {
        let spec = spec.as_object().ok_or("un effet est un objet JSON")?;
        let mut all = spec.get("vars").and_then(Value::as_object).cloned().unwrap_or_default();
        all.extend(vars.clone());
        let mut spec = spec.clone();
        spec.remove("vars");
        let spec = subst(&spec.into(), &all);
        let num = |k: &str| spec.get(k).and_then(number).unwrap_or(0.0);
        let steps = match spec.get("steps").and_then(Value::as_array) {
            Some(s) if !s.is_empty() => s.clone(),
            _ if spec.get("type").is_some() || spec.get("layers").is_some() => vec![spec.clone()],
            _ => return Err("effet vide : ajoute \"steps\" (liste d'etapes)".into()),
        };
        let target = spec.get("device").or_else(|| spec.get("devices"));
        let mut seed = (now * 1000.0) as u64;
        let mut parsed = Vec::new();
        for s in &steps {
            let layers = s.get("layers").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![s.clone()]);
            let mut out = Vec::new();
            for mut layer in layers {
                let o = layer.as_object_mut().ok_or("un calque est un objet JSON")?;
                if let Some(t) = target && !["device", "devices", "strip"].iter().any(|k| o.contains_key(*k)) {
                    o.insert("device".into(), t.clone());
                }
                seed = seed.wrapping_add(7919);
                out.push(Layer::new(layer, l, seed)?);
            }
            parsed.push((s.get("ms").and_then(number).unwrap_or(0.0).max(0.0) / 1000.0, out));
        }
        let loops = match spec.get("loop") {
            Some(Value::Bool(true)) => f64::INFINITY,
            v => v.and_then(number).unwrap_or(1.0).max(1.0),
        };
        let cycle: f64 = parsed.iter().map(|s| s.0).sum();
        let endless = loops.is_infinite() || parsed.iter().any(|s| s.0 == 0.0);
        Ok(Self {
            name: spec.get("name").and_then(Value::as_str).unwrap_or("sans-nom").into(),
            priority: num("priority") as i64,
            under: match spec.get("base").and_then(Value::as_str).unwrap_or("scene") {
                "scene" => 1.0,
                "dim" => 0.25,
                "black" => 0.0,
                _ => return Err("base : scene, black ou dim".into()),
            },
            full: spec.get("full").is_some_and(truthy),
            fade_in: num("fade_in") / 1000.0,
            fade_out: num("fade_out") / 1000.0,
            region: (0..l.n).map(|i| parsed.iter().flat_map(|s| &s.1).any(|y| y.mask[i])).collect(),
            end: (!endless).then_some(cycle * loops),
            steps: parsed, cycle, start: now, stopped: None,
        })
    }

    /// Etape en cours : (duree, calques, temps ecoule dans l'etape). None quand l'effet est fini.
    fn step(&self, t: f64) -> Option<(f64, &[Layer], f64)> {
        if self.end.is_some_and(|e| t >= e) {
            return None;
        }
        let endless_step = self.steps.iter().any(|s| s.0 == 0.0);
        let mut left = if endless_step || self.cycle <= 0.0 { t } else { t % self.cycle };
        for (d, layers) in &self.steps {
            if *d == 0.0 || left < *d {
                return Some((*d, layers, left));
            }
            left -= d;
        }
        self.steps.last().map(|(d, layers)| (*d, layers.as_slice(), *d))
    }

    /// Dessine l'effet sur `scene` (deja a la bonne luminosite). `level` : luminosite de chaque LED, ignoree par un
    /// effet « full ». Renvoie faux quand l'effet est fini.
    pub fn render(&self, now: f64, scene: &mut [Rgb], level: &[f32]) -> bool {
        let t = now - self.start;
        let Some((d, layers, local)) = self.step(t) else { return false };
        let mut a = 1.0;
        if self.fade_in > 0.0 {
            a = f64::min(a, t / self.fade_in);
        }
        if let Some(end) = self.end && self.fade_out > 0.0 {
            a = a.min((end - t) / self.fade_out);
        }
        if let Some(s) = self.stopped {
            a = a.min(1.0 - (now - s) / self.fade_out);
            if a <= 0.0 {
                return false;
            }
        }
        let mut out: Vec<Rgb> = scene.iter().zip(&self.region).map(|(c, r)| if *r { c.map(|v| v * self.under) } else { *c }).collect();
        for l in layers {
            l.apply(&mut out, local as f32, d as f32, |i| if self.full { 1.0 } else { level[i] });
        }
        let a = a.clamp(0.0, 1.0) as f32;
        for (s, o) in scene.iter_mut().zip(out) {
            *s = mix(*s, o, a);
        }
        true
    }
}

// ---------- fichiers d'effets ----------

fn clean_name(s: &str) -> Result<String, String> {
    let kept: String = s.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '-' }).collect();
    let name = kept.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if name.is_empty() { Err("donne un nom a l'effet".into()) } else { Ok(name.chars().take(60).collect()) }
}

fn file(name: &str) -> Result<PathBuf, String> {
    Ok(paths::effects().join(clean_name(name)? + ".json"))
}

pub fn list() -> Vec<Value> {
    let mut names: Vec<String> = fs::read_dir(paths::effects()).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(String::from)).collect();
    names.sort();
    names.iter().map(|n| match load(n) {
        Ok(s) => json!({"name": n, "label": s.get("label").unwrap_or(&json!(n)), "description": s.get("description").unwrap_or(&json!("")),
                        "vars": s.get("vars").unwrap_or(&json!({}))}),
        Err(e) => json!({"name": n, "label": n, "description": format!("Fichier illisible : {e}"), "vars": {}}),
    }).collect()
}

pub fn load(name: &str) -> Result<Value, String> {
    let text = fs::read_to_string(file(name)?).map_err(|_| format!("effet introuvable : {name}"))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

/// Verifie l'effet puis l'enregistre. Renvoie son nom.
pub fn save(spec: &Value, name: &str, l: &Layout) -> Result<String, String> {
    let name = clean_name(name)?;
    Effect::new(spec, &Map::new(), l, 0.0)?;
    let mut spec = spec.clone();
    spec["name"] = json!(name);
    fs::write(file(&name)?, serde_json::to_string_pretty(&spec).expect("json")).map_err(|e| e.to_string())?;
    Ok(name)
}

pub fn delete(name: &str) -> Result<String, String> {
    let _ = fs::remove_file(file(name)?);
    clean_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::{desk, mouse, strip};

    fn layout() -> Layout {
        Layout::new(&desk(), vec![strip("ext", 54), mouse(0.0, 1200.0)], None)
    }

    fn at(spec: Value, t: f64) -> Option<Vec<Rgb>> {
        let l = layout();
        let fx = Effect::new(&spec, &Map::new(), &l, 0.0).unwrap();
        let mut scene = vec![[100.0; 3]; l.n];
        fx.render(t, &mut scene, &vec![0.5; l.n]).then_some(scene)
    }

    #[test]
    fn etapes_luminosite_et_fin() {
        let fx = json!({"base": "black", "steps": [{"ms": 1000, "color": "ff0000"}, {"ms": 500, "type": "fade", "color": "00ff00"}]});
        assert_eq!(at(fx.clone(), 0.5).unwrap()[0], [127.5, 0.0, 0.0]);
        assert!((at(fx.clone(), 1.25).unwrap()[3][1] - 63.75).abs() < 0.01);
        assert!(at(fx.clone(), 1.6).is_none());
        let mut full = fx;
        full["full"] = json!(true);
        assert_eq!(at(full, 0.5).unwrap()[0], [255.0, 0.0, 0.0]);
    }

    #[test]
    fn la_base_noire_ne_touche_que_les_appareils_vises() {
        let s = at(json!({"base": "black", "device": "souris", "steps": [{"ms": 100, "color": "000000"}]}), 0.05).unwrap();
        assert_eq!((s[0], s[54]), ([100.0; 3], [0.0; 3]));
    }

    #[test]
    fn variables_en_texte_et_fondu_de_sortie() {
        let l = layout();
        let spec = json!({"vars": {"color": "ff0000", "ms": 100}, "fade_out": 1000, "steps": [{"ms": "$ms", "color": "$color"}]});
        let vars = json!({"ms": "0", "color": "0000ff"}).as_object().unwrap().clone();
        let mut fx = Effect::new(&spec, &vars, &l, 0.0).unwrap();
        fx.stopped = Some(10.0);
        let mut s = vec![[0.0; 3]; l.n];
        assert!(fx.render(10.5, &mut s, &vec![1.0; l.n]));
        assert!((s[0][2] - 127.5).abs() < 0.5);
        assert!(!fx.render(11.1, &mut s, &vec![1.0; l.n]));
    }

    #[test]
    fn tous_les_calques_restent_dans_les_bornes() {
        for (name, _) in KINDS {
            for colors in [json!(["ff0000"]), json!(["ff0000", "00ff00", "0000ff"])] {
                let spec = json!({"base": "black", "full": true, "steps": [{"ms": 3000, "type": name, "colors": colors}]});
                for t in 0..60 {
                    for c in at(spec.clone(), t as f64 * 0.05).unwrap() {
                        assert!(c.iter().all(|v| (-0.01..=255.01).contains(v)), "{name} {c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn les_erreurs_disent_quoi_corriger() {
        let l = layout();
        let err = |v: Value| Effect::new(&v, &Map::new(), &l, 0.0).err().unwrap();
        assert!(err(json!({})).contains("steps"));
        assert!(err(json!({"type": "boum"})).contains("solid, pulse"));
        assert!(err(json!({"type": "solid", "device": "clavier"})).contains("appareil inconnu"));
        assert!(err(json!({"type": "solid", "color": "zz"})).contains("couleur invalide"));
    }

    #[test]
    fn les_effets_livres_sont_valides() {
        for f in fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/effets")).unwrap() {
            let spec = serde_json::from_str(&fs::read_to_string(f.unwrap().path()).unwrap()).unwrap();
            Effect::new(&spec, &Map::new(), &layout(), 0.0).unwrap();
        }
    }

    #[test]
    fn noms_de_fichiers() {
        assert_eq!(clean_name("  Mon Effet / é! ").unwrap(), "mon-effet-é");
        assert!(clean_name("../").is_err());
    }
}
