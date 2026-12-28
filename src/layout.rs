// SPDX-License-Identifier: GPL-3.0-or-later
//! Ou sont les LED ? Tout est dans le repere du bureau Windows (pixels, ecran principal en 0,0, y vers le bas).
//!
//! Chaque LED sait quel bord d'ecran lire pour l'ambilight, et ou elle se trouve sur les axes des effets.
//! Un appareil pas place prend la couleur moyenne de l'ecran principal.
use crate::{config::Place, screens::Screen};
use serde_json::Value;

pub const SIDES: [&str; 4] = ["left", "top", "right", "bottom"];
const LEFT: usize = 0;
const TOP: usize = 1;
const RIGHT: usize = 2;

/// Matrice d'une zone (clavier) : numero de LED pour chaque case, ou rien.
pub type Matrix = Vec<Vec<Option<usize>>>;

#[derive(Clone, Debug, Default)]
pub struct Device {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub alias: String,
    pub n: usize,
    pub zones: Vec<(usize, Option<Matrix>)>,
    pub place: Option<Place>,
}

impl Device {
    pub fn is_frame(&self) -> bool {
        matches!(self.place, Some(Place::Frame { .. }))
    }
}

/// Partie d'ecran lue par une LED : un bord entre a et b (0 a 1, de gauche a droite ou de haut en bas), ou tout l'ecran.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub screen: usize,
    pub edge: Option<usize>,
    pub a: f32,
    pub b: f32,
}

#[derive(Default)]
pub struct Layout {
    pub devices: Vec<Device>,
    pub offsets: Vec<usize>,
    pub n: usize,
    pub pos: Vec<[f32; 2]>,
    pub placed: Vec<bool>,
    pub samples: Vec<Sample>,
    dev: Vec<usize>,
    local: Vec<usize>,
    side: Vec<Option<usize>>,
    around: Vec<f32>,
    x: Vec<f32>,
    y: Vec<f32>,
}

impl Layout {
    /// `source` : ecran lu par tous les appareils ; sinon chacun lit l'ecran ou il est pose.
    pub fn new(screens: &[Screen], devices: Vec<Device>, source: Option<usize>) -> Self {
        let fallback = Screen { w: 1920, h: 1080, primary: true, ..Default::default() };
        let pi = screens.iter().position(|s| s.primary).unwrap_or(0);
        let primary = screens.get(pi).unwrap_or(&fallback);
        let n = devices.iter().map(|d| d.n).sum();
        let mut l = Self {
            n,
            pos: vec![[0.0; 2]; n],
            placed: vec![false; n],
            samples: vec![Sample { screen: pi, edge: None, a: 0.0, b: 1.0 }; n],
            side: vec![None; n],
            around: vec![0.0; n],
            ..Default::default()
        };
        let mut o = 0;
        for (di, d) in devices.iter().enumerate() {
            l.offsets.push(o);
            l.dev.extend(std::iter::repeat_n(di, d.n));
            l.local.extend(0..d.n);
            match &d.place {
                Some(Place::Frame { screen, segments, dir, gap, .. }) => {
                    let si = screens.iter().position(|s| s.name == *screen).unwrap_or(pi);
                    l.frame(o, d.n, si, screens.get(si).unwrap_or(primary), segments, dir != "ccw", *gap as f32);
                }
                Some(Place::Spot { x, y, w, h, spread }) => {
                    let rect = [*x as f32, *y as f32, (*w as f32).max(1.0), (*h as f32).max(1.0)];
                    l.spot(o, d, rect, *spread as f32, screens);
                }
                None => {}
            }
            if !l.placed[o..o + d.n].iter().any(|p| *p) {
                for i in 0..d.n {
                    l.around[o + i] = i as f32 / (d.n.max(2) - 1) as f32;
                }
            }
            o += d.n;
        }
        l.devices = devices;
        l.axes(screens, primary);
        if let Some(s) = source {
            l.samples.iter_mut().for_each(|x| x.screen = s);
        }
        l
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(&mut self, o: usize, n: usize, si: usize, s: &Screen, segments: &[(String, u32)], cw: bool, gap: f32) {
        let (x0, y0, w, h) = (s.x as f32, s.y as f32, s.w as f32, s.h as f32);
        let gap = w.max(h) * (gap / 1000.0 + 0.012);
        let mut k = 0;
        for (side, count) in segments {
            let Some(side) = SIDES.iter().position(|x| x == side) else { continue };
            for j in 0..*count {
                if k >= n {
                    break;
                }
                let (mut f0, mut f1) = (j as f32 / *count as f32, (j + 1) as f32 / *count as f32);
                if !cw {
                    (f0, f1) = (1.0 - f1, 1.0 - f0);
                }
                let m = (f0 + f1) / 2.0;
                // sens horaire : gauche de bas en haut, haut de gauche a droite, droite de haut en bas, bas de droite a gauche
                let (p, a, b) = match side {
                    LEFT => ([x0 - gap, y0 + (1.0 - m) * h], 1.0 - f1, 1.0 - f0),
                    TOP => ([x0 + m * w, y0 - gap], f0, f1),
                    RIGHT => ([x0 + w + gap, y0 + m * h], f0, f1),
                    _ => ([x0 + (1.0 - m) * w, y0 + h + gap], 1.0 - f1, 1.0 - f0),
                };
                self.pos[o + k] = p;
                self.placed[o + k] = true;
                self.side[o + k] = Some(side);
                self.samples[o + k] = Sample { screen: si, edge: Some(side), a, b };
                k += 1;
            }
        }
        for i in 0..k {
            self.around[o + i] = i as f32 / (k.max(2) - 1) as f32;
        }
    }

    fn spot(&mut self, o: usize, d: &Device, [x, y, w, h]: [f32; 4], spread: f32, screens: &[Screen]) {
        let mut pts: Vec<Option<[f32; 2]>> = Vec::new();
        for (count, matrix) in &d.zones {
            let base = pts.len();
            pts.extend(std::iter::repeat_n(None, *count));
            let Some(m) = matrix else { continue };
            for (r, row) in m.iter().enumerate() {
                for (c, led) in row.iter().enumerate() {
                    if let Some(p) = led.and_then(|v| pts.get_mut(base + v)) {
                        *p = Some([(c as f32 + 0.5) / row.len() as f32, (r as f32 + 0.5) / m.len() as f32]);
                    }
                }
            }
        }
        pts.resize(d.n, None);
        let free = pts.iter().filter(|p| p.is_none()).count() as f32;
        let mut j = 0.0;
        for (i, p) in pts.into_iter().enumerate() {
            let [fx, fy] = p.unwrap_or_else(|| {
                j += 1.0;
                let f = (j - 0.5) / free;
                if w >= h { [f, 0.5] } else { [0.5, 1.0 - f] }
            });
            let at = [x + fx * w, y + fy * h];
            self.pos[o + i] = at;
            self.placed[o + i] = true;
            if let Some((screen, edge, t)) = nearest_edge(screens, at) {
                let a = (t - spread / 2.0).clamp(0.0, (1.0 - spread).max(0.0));
                self.side[o + i] = Some(edge);
                self.samples[o + i] = Sample { screen, edge: Some(edge), a, b: (a + spread).min(1.0) };
            }
        }
    }

    fn axes(&mut self, screens: &[Screen], primary: &Screen) {
        let corners = screens.iter().flat_map(|s| [[s.x as f32, s.y as f32], [(s.x + s.w) as f32, (s.y + s.h) as f32]]);
        let leds = self.pos.iter().zip(&self.placed).filter(|(_, p)| **p).map(|(p, _)| *p);
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in corners.chain(leds) {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let rel = |p: [f32; 2], k: usize| (p[k] - lo[k]) / (hi[k] - lo[k]).max(1.0);
        let (cx, cy) = (primary.x as f32 + primary.w as f32 / 2.0, primary.y as f32 + primary.h as f32 / 2.0);
        for i in 0..self.n {
            let p = self.pos[i];
            self.x.push(if self.placed[i] { rel(p, 0) } else { 0.5 });
            self.y.push(if self.placed[i] { 1.0 - rel(p, 1) } else { 0.5 });
            // appareil pose : sa position « autour » est l'angle vu du centre de l'ecran principal
            if self.placed[i] && !self.devices[self.dev[i]].is_frame() {
                self.around[i] = (-90.0 - (cy - p[1]).atan2(p[0] - cx).to_degrees()).rem_euclid(360.0) / 360.0;
            }
        }
    }

    pub fn range(&self, di: usize) -> std::ops::Range<usize> {
        self.offsets[di]..self.offsets[di] + self.devices[di].n
    }

    pub fn axis(&self, name: &str, reverse: bool) -> Result<Vec<f32>, String> {
        let mut a: Vec<f32> = match name {
            "around" => self.around.clone(),
            "up" => self.around.iter().map(|v| 1.0 - (2.0 * v - 1.0).abs()).collect(),
            "x" => self.x.clone(),
            "y" => self.y.clone(),
            "center" => self.x.iter().map(|v| (v - 0.5).abs() * 2.0).collect(),
            _ => return Err(format!("axe inconnu : {name} (around, up, x, y, center)")),
        };
        if reverse {
            a.iter_mut().for_each(|v| *v = 1.0 - *v);
        }
        Ok(a)
    }

    /// Masque des LED d'une zone : all, left, top, right, bottom, sides, « left+top », ou [debut, fin].
    pub fn zone(&self, z: &Value) -> Result<Vec<bool>, String> {
        if let Some([a, b]) = z.as_array().map(Vec::as_slice) {
            let (a, b) = (a.as_f64().unwrap_or(0.0) as usize, b.as_f64().unwrap_or(0.0) as usize);
            return Ok(self.local.iter().map(|i| (a..=b).contains(i)).collect());
        }
        let name = z.as_str().unwrap_or_default();
        let mut out = vec![false; self.n];
        for part in name.split('+') {
            let sides: &[usize] = match part {
                "all" => return Ok(vec![true; self.n]),
                "sides" => &[0, 2],
                _ => match SIDES.iter().position(|s| *s == part) {
                    Some(i) => &[[0], [1], [2], [3]][i],
                    None => return Err(format!("zone inconnue : {z} (all, left, top, right, bottom, sides, [debut, fin])")),
                },
            };
            for (o, s) in out.iter_mut().zip(&self.side) {
                *o |= s.is_some_and(|s| sides.contains(&s));
            }
        }
        Ok(out)
    }

    /// Appareils vises : « all », un type (souris, mouse...), un alias, une cle, ou une liste.
    pub fn select_devices(&self, sel: &Value) -> Result<Vec<usize>, String> {
        if let Some(list) = sel.as_array() {
            let mut out = Vec::new();
            for s in list {
                out.extend(self.select_devices(s)?);
            }
            out.sort_unstable();
            out.dedup();
            return Ok(out);
        }
        let text = sel.as_str().map_or_else(|| if sel.is_null() { String::new() } else { sel.to_string() }, |s| s.trim().to_lowercase());
        let frames: Vec<usize> = (0..self.devices.len()).filter(|i| self.devices[*i].is_frame()).collect();
        let found = match text.as_str() {
            "" | "all" | "both" | "tout" => return Ok((0..self.devices.len()).collect()),
            "outer" | "exterieure" | "0" if !frames.is_empty() => vec![frames[0]],
            "inner" | "interieure" | "1" if frames.len() > 1 => vec![frames[1]],
            s => {
                let kind = type_name(s);
                let hit = |d: &Device| [&d.alias, &d.key, &d.name].iter().any(|v| v.to_lowercase() == s) || d.kind == kind;
                (0..self.devices.len()).filter(|i| hit(&self.devices[*i])).collect()
            }
        };
        if found.is_empty() {
            return Err(format!("appareil inconnu : {text} (all, un type comme souris/clavier/bande/manette, ou un alias)"));
        }
        Ok(found)
    }

    pub fn select(&self, sel: &Value) -> Result<Vec<bool>, String> {
        let devs = self.select_devices(sel)?;
        Ok(self.dev.iter().map(|d| devs.contains(d)).collect())
    }

    /// Bandes autour d'un ecran, ou a defaut toutes les bandes LED.
    pub fn strips(&self) -> Vec<usize> {
        let by = |f: &dyn Fn(&Device) -> bool| (0..self.devices.len()).filter(|i| f(&self.devices[*i])).collect::<Vec<_>>();
        let frames = by(&Device::is_frame);
        if frames.is_empty() { by(&|d| d.kind == "ledstrip") } else { frames }
    }
}

fn type_name(s: &str) -> &str {
    match s {
        "bande" | "bandes" | "strip" => "ledstrip",
        "souris" => "mouse",
        "clavier" => "keyboard",
        "manette" => "gamepad",
        "casque" => "headset",
        "tapis" => "mousemat",
        "ram" => "dram",
        "carte-mere" => "motherboard",
        "carte-graphique" => "gpu",
        "ventilateur" => "cooler",
        "boitier" | "tour" => "case",
        "lumiere" => "light",
        "enceinte" => "speaker",
        s => s,
    }
}

/// Bord d'ecran le plus proche d'un point : (ecran, bord, position le long du bord).
fn nearest_edge(screens: &[Screen], [px, py]: [f32; 2]) -> Option<(usize, usize, f32)> {
    let dist = |s: &Screen| {
        let dx = (s.x as f32 - px).max(px - (s.x + s.w) as f32).max(0.0);
        let dy = (s.y as f32 - py).max(py - (s.y + s.h) as f32).max(0.0);
        (dx, dy)
    };
    let len = |s: &Screen| { let (dx, dy) = dist(s); dx.hypot(dy) };
    let (si, s) = screens.iter().enumerate().min_by(|a, b| len(a.1).total_cmp(&len(b.1)))?;
    let (dx, dy) = dist(s);
    let (x0, y0, w, h) = (s.x as f32, s.y as f32, s.w as f32, s.h as f32);
    let edge = if dx == 0.0 && dy == 0.0 {
        let d = [px - x0, py - y0, x0 + w - px, y0 + h - py];
        (0..4).min_by(|a, b| d[*a].total_cmp(&d[*b]))?
    } else if dx >= dy {
        if px < x0 { LEFT } else { RIGHT }
    } else if py < y0 {
        TOP
    } else {
        3
    };
    let t = if edge == LEFT || edge == RIGHT { (py - y0) / h } else { (px - x0) / w };
    Some((si, edge, t.clamp(0.0, 1.0)))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn desk() -> Vec<Screen> {
        vec![
            Screen { name: "A".into(), id: "ida".into(), w: 1920, h: 1080, primary: true, ..Default::default() },
            Screen { name: "B".into(), id: "idb".into(), x: -1920, w: 1920, h: 1080, ..Default::default() },
        ]
    }

    pub fn strip(alias: &str, n: usize) -> Device {
        let segments = vec![("left".into(), 14), ("top".into(), 26), ("right".into(), 14)];
        Device {
            key: format!("ledstrip|{alias}"), name: "Bande".into(), kind: "ledstrip".into(), alias: alias.into(), n,
            zones: vec![(n, None)],
            place: Some(Place::Frame { screen: "A".into(), screen_id: String::new(), segments, dir: "cw".into(), gap: 0.0 }),
        }
    }

    pub fn mouse(x: f64, y: f64) -> Device {
        Device {
            key: "mouse|M".into(), name: "Souris".into(), kind: "mouse".into(), n: 1, zones: vec![(1, None)],
            place: Some(Place::Spot { x, y, w: 100.0, h: 100.0, spread: 0.25 }), ..Default::default()
        }
    }

    #[test]
    fn une_bande_fait_le_tour_de_l_ecran() {
        let l = Layout::new(&desk(), vec![strip("ext", 60)], None);
        let s = |i: usize| l.samples[i];
        assert_eq!((s(0).edge, s(14).edge, s(40).edge), (Some(0), Some(1), Some(2)));
        assert!(s(0).b > 0.99 && s(13).a < 0.01, "la premiere LED est en bas a gauche");
        assert!(s(14).a < 0.01 && s(39).b > 0.99);
        assert_eq!(l.placed.iter().filter(|p| **p).count(), 54);
        assert_eq!((l.around[0], l.around[53]), (0.0, 1.0));
    }

    #[test]
    fn un_appareil_pose_lit_le_bord_le_plus_proche() {
        let l = Layout::new(&desk(), vec![mouse(1500.0, 1300.0), mouse(-2300.0, 500.0)], None);
        assert_eq!((l.samples[0].screen, l.samples[0].edge), (0, Some(3)));
        assert_eq!((l.samples[1].screen, l.samples[1].edge), (1, Some(0)));
    }

    #[test]
    fn l_ecran_source_vaut_pour_tous() {
        let l = Layout::new(&desk(), vec![strip("ext", 54), mouse(1500.0, 1300.0)], Some(1));
        assert!(l.samples.iter().all(|s| s.screen == 1));
        assert_eq!(l.samples[0].edge, Some(0));
    }

    #[test]
    fn vise_par_type_alias_ou_liste() {
        let l = Layout::new(&desk(), vec![strip("ext", 54), strip("int", 54), mouse(0.0, 1200.0)], None);
        let d = |v: Value| l.select_devices(&v).unwrap();
        assert_eq!(d(json!("souris")), [2]);
        assert_eq!(d(json!("INT")), [1]);
        assert_eq!(d(json!("inner")), [1]);
        assert_eq!(d(json!(["bande", "mouse"])), [0, 1, 2]);
        assert_eq!(d(Value::Null), [0, 1, 2]);
        assert!(l.select_devices(&json!("clavier")).is_err());
        assert_eq!(l.zone(&json!("left+top")).unwrap().iter().filter(|m| **m).count(), 80);
        assert_eq!(l.zone(&json!([0, 1])).unwrap().iter().filter(|m| **m).count(), 5);
    }
}
