// SPDX-License-Identifier: GPL-3.0-or-later
//! De l'image de l'ecran (reduite par la carte graphique) a la couleur de chaque LED.
//!
//! Tout se calcule en lumiere, pas en valeurs sRGB : c'est ce que melange l'oeil. Dans chaque zone, les pixels vifs et
//! proches du bord comptent plus : une zone moitie rouge moitie grise donne du rouge, pas du marron.
use crate::{
    color::{Rgb, smoothstep, srgb_to_light, vivid},
    layout::Sample,
};

/// Image a l'endroit, 4 octets par pixel (bleu, vert, rouge, inutilise).
#[derive(Clone, Default)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Image {
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.w + x) * 4;
        [self.px[i + 2], self.px[i + 1], self.px[i]]
    }

    fn brightest(&self, x: usize, y: usize) -> u8 {
        let [r, g, b] = self.at(x, y);
        r.max(g).max(b)
    }
}

pub struct Params {
    pub depth: f32,
    pub saturation: f32,
    pub gamma: f32,
    pub black_threshold: f32,
}

/// Rectangle lu dans l'image, en pixels : gauche, haut, droite, bas.
type Area = [usize; 4];

/// Bandes noires des films (haut et bas, gauche et droite), en part de l'image. Elles ne changent qu'apres
/// confirmation : ni une scene sombre ni un sous-titre dans la bande ne font sauter le cadrage.
#[derive(Default)]
pub struct Bars {
    now: [f32; 2],
    seen: [f32; 2],
    since: f64,
}

impl Bars {
    const MAX: f32 = 0.25;

    fn measure(img: &Image) -> Option<[[f32; 2]; 2]> {
        let dark_row = |y: usize| (0..img.w).step_by(3).map(|x| img.brightest(x, y) as u32).sum::<u32>() < 8 * img.w.div_ceil(3) as u32;
        let dark_col = |x: usize| (0..img.h).step_by(3).map(|y| img.brightest(x, y) as u32).sum::<u32>() < 8 * img.h.div_ceil(3) as u32;
        let count = |n: usize, dark: &dyn Fn(usize) -> bool| {
            let lim = (n as f32 * Self::MAX) as usize;
            (0..=lim).find(|i| !dark(*i)).map(|i| i as f32 / n as f32)
        };
        let v = [count(img.h, &dark_row), count(img.h, &|y| dark_row(img.h - 1 - y))];
        let h = [count(img.w, &dark_col), count(img.w, &|x| dark_col(img.w - 1 - x))];
        match (v, h) {
            ([Some(a), Some(b)], [Some(c), Some(d)]) => Some([[a, b], [c, d]]),
            _ => None, // image presque noire : on ne peut rien dire
        }
    }

    pub fn update(&mut self, img: &Image, now: f64) -> [f32; 2] {
        let Some(m) = Self::measure(img) else { return self.now };
        // une bande grandit si les deux cotes sont noirs, et diminue si les deux cotes sont allumes
        let want: [f32; 2] = std::array::from_fn(|k| {
            let (lo, hi) = (m[k][0].min(m[k][1]), m[k][0].max(m[k][1]));
            if lo > self.now[k] { lo } else if hi < self.now[k] { hi } else { self.now[k] }
        });
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.012 && (a[1] - b[1]).abs() < 0.012;
        if near(want, self.now) {
            self.since = now;
        } else if !near(want, self.seen) {
            (self.seen, self.since) = (want, now);
        } else {
            let shrink = want[0] < self.now[0] || want[1] < self.now[1];
            if now - self.since > if shrink { 0.25 } else { 1.2 } {
                self.now = want;
            }
        }
        self.now
    }
}

#[derive(Clone, Copy, Default)]
struct Sum {
    vivid: Rgb,
    weight: f32,
    plain: Rgb,
    count: f32,
}

impl Sum {
    #[inline]
    fn add(&mut self, c: [u8; 3], lut: &[f32; 256], near: f32) {
        let c = [lut[c[0] as usize], lut[c[1] as usize], lut[c[2] as usize]];
        let max = c[0].max(c[1]).max(c[2]);
        let chroma = max - c[0].min(c[1]).min(c[2]);
        let w = near * (0.03 + chroma + 0.25 * max);
        for k in 0..3 {
            self.vivid[k] += c[k] * w;
            self.plain[k] += c[k] * near;
        }
        self.weight += w;
        self.count += near;
    }

    fn diff(&self, o: &Sum) -> Sum {
        Sum {
            vivid: std::array::from_fn(|k| self.vivid[k] - o.vivid[k]),
            weight: self.weight - o.weight,
            plain: std::array::from_fn(|k| self.plain[k] - o.plain[k]),
            count: self.count - o.count,
        }
    }

    /// Teinte des pixels vifs, a mi-chemin entre la lumiere moyenne et celle des pixels vifs.
    fn color(&self) -> Rgb {
        if self.count <= 1e-6 || self.weight <= 1e-9 {
            return [0.0; 3];
        }
        let v = self.vivid.map(|x| (x / self.weight).max(0.0));
        let p = self.plain.map(|x| (x / self.count).max(0.0));
        let y = |c: Rgb| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let (yv, yp) = (y(v), y(p));
        if yv <= 1e-6 { p } else { v.map(|x| x * (yv + yp) * 0.5 / yv) }
    }
}

/// Sommes cumulees le long d'un bord : la couleur de n'importe quelle portion se lit ensuite en deux acces.
fn profile(img: &Image, [x0, y0, x1, y1]: Area, edge: usize, depth: f32) -> Vec<Sum> {
    let lut = srgb_to_light();
    let vertical = edge == 0 || edge == 2;
    let (len, across) = if vertical { (y1 - y0, x1 - x0) } else { (x1 - x0, y1 - y0) };
    let d = ((across as f32 * depth) as usize).clamp(1, across);
    let mut out = vec![Sum::default(); len + 1];
    let near: Vec<f32> = (0..d).map(|j| 1.0 - 0.7 * j as f32 / d as f32).collect();
    let mut put = |i: usize, j: usize, x: usize, y: usize| out[i + 1].add(img.at(x, y), lut, near[j]);
    match edge {
        0 => (0..len).for_each(|i| (0..d).for_each(|j| put(i, j, x0 + j, y0 + i))),
        2 => (0..len).for_each(|i| (0..d).for_each(|j| put(i, j, x1 - 1 - j, y0 + i))),
        1 => (0..d).for_each(|j| (0..len).for_each(|i| put(i, j, x0 + i, y0 + j))),
        _ => (0..d).for_each(|j| (0..len).for_each(|i| put(i, j, x0 + i, y1 - 1 - j))),
    }
    for i in 1..=len {
        let p = out[i - 1];
        let s = &mut out[i];
        for k in 0..3 {
            s.vivid[k] += p.vivid[k];
            s.plain[k] += p.plain[k];
        }
        s.weight += p.weight;
        s.count += p.count;
    }
    out
}

fn area(img: &Image, zone: Option<[f32; 4]>, bars: [f32; 2]) -> Area {
    let [l, t, r, b] = zone.unwrap_or([bars[1], bars[0], 1.0 - bars[1], 1.0 - bars[0]]);
    let x0 = ((l * img.w as f32).round() as usize).min(img.w - 1);
    let y0 = ((t * img.h as f32).round() as usize).min(img.h - 1);
    let x1 = ((r * img.w as f32).round() as usize).clamp(x0 + 1, img.w);
    let y1 = ((b * img.h as f32).round() as usize).clamp(y0 + 1, img.h);
    [x0, y0, x1, y1]
}

/// Ecrit dans `out` la lumiere (0..1) voulue pour chaque LED de `leds` (numero de LED, partie d'ecran).
pub fn read(img: &Image, leds: &[(usize, Sample)], zone: Option<[f32; 4]>, bars: [f32; 2], p: &Params, out: &mut [Rgb]) {
    if img.w == 0 || img.h == 0 {
        return;
    }
    let area = area(img, zone, bars);
    let mut edges: [Option<Vec<Sum>>; 4] = Default::default();
    let mut whole = None;
    for (led, s) in leds {
        let c = match s.edge {
            Some(e) => {
                let sums = edges[e].get_or_insert_with(|| profile(img, area, e, p.depth));
                let len = (sums.len() - 1) as f32;
                // chaque LED deborde un peu sur ses voisines : le degrade est continu d'une LED a l'autre
                let more = (s.b - s.a) * 0.25;
                let a = (((s.a - more) * len).round().max(0.0) as usize).min(sums.len() - 2);
                let b = (((s.b + more) * len).round() as usize).clamp(a + 1, sums.len() - 1);
                sums[b].diff(&sums[a]).color()
            }
            None => *whole.get_or_insert_with(|| {
                let mut sum = Sum::default();
                for y in (area[1]..area[3]).step_by(2) {
                    for x in (area[0]..area[2]).step_by(2) {
                        sum.add(img.at(x, y), srgb_to_light(), 1.0);
                    }
                }
                sum.color()
            }),
        };
        out[*led] = shape(c, p);
    }
}

/// Saturation, contraste et noirs.
fn shape(c: Rgb, p: &Params) -> Rgb {
    let c = vivid(c, p.saturation);
    let max = c[0].max(c[1]).max(c[2]);
    if max <= 0.0 {
        return c;
    }
    let level = max.powf(1.0 / 2.2) * 255.0;
    let floor = if p.black_threshold > 0.0 { smoothstep(p.black_threshold * 0.6, p.black_threshold * 1.4, level) } else { 1.0 };
    // le contraste agit sur la luminosite seulement : la teinte et la saturation ne bougent pas
    let k = floor * max.powf(p.gamma / 2.2) / max;
    c.map(|v| v * k)
}

/// Rapproche chaque LED de sa cible. Un petit ecart est lisse (pas de scintillement), un changement de plan passe tout
/// de suite. Le calcul se fait sur la racine de la lumiere, plus proche de ce que voit l'oeil.
/// Renvoie vrai tant que quelque chose bouge.
pub fn follow(state: &mut Rgb, target: Rgb, dt: f32, tau: f32) -> bool {
    let (s, t) = (state.map(f32::sqrt), target.map(f32::sqrt));
    let gap = (0..3).map(|k| (t[k] - s[k]).abs()).fold(0.0, f32::max);
    if gap < 0.003 {
        *state = target;
        return false;
    }
    let tau = tau / (1.0 + 7.0 * smoothstep(0.10, 0.45, gap));
    let alpha = 1.0 - (-dt / tau.max(1e-3)).exp();
    *state = std::array::from_fn(|k| { let v = s[k] + (t[k] - s[k]) * alpha; v * v });
    true
}

/// Duree du lissage (secondes) pour le reglage « Douceur » (0 a 0,9).
pub fn tau(smoothing: f32) -> f32 {
    0.4 * smoothing.clamp(0.0, 1.0).powf(1.5)
}

/// Cadre de la video dans l'image (video verticale, film) : gauche, haut, droite, bas en parts de l'image.
/// On regarde la mediane de chaque colonne puis de chaque ligne : le texte d'une page sombre ne trompe pas la detection.
pub fn find_video(img: &Image) -> Option<[f64; 4]> {
    const DARK: u8 = 20;
    let (mut x, mut y) = (0..img.w, 0..img.h);
    let lit = |mut v: Vec<u8>| { let m = v.len() / 2; *v.select_nth_unstable(m).1 >= DARK };
    let span = |r: std::ops::Range<usize>, f: &dyn Fn(usize) -> bool| Some(r.clone().find(|i| f(*i))?..r.rev().find(|i| f(*i))? + 1);
    for _ in 0..2 {
        x = span(0..img.w, &|c| lit(y.clone().map(|r| img.brightest(c, r)).collect()))?;
        y = span(0..img.h, &|r| lit(x.clone().map(|c| img.brightest(c, r)).collect()))?;
    }
    let part = |v: usize, n: usize| (v as f64 / n as f64 * 1e4).round() / 1e4;
    Some([part(x.start, img.w), part(y.start, img.h), part(x.end, img.w), part(y.end, img.h)])
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Params = Params { depth: 0.13, saturation: 1.5, gamma: 2.2, black_threshold: 10.0 };
    const LEFT: Sample = Sample { screen: 0, edge: Some(0), a: 0.0, b: 1.0 };

    fn image(f: impl Fn(usize, usize) -> [u8; 3]) -> Image {
        let (w, h) = (240, 135);
        let px = (0..w * h).flat_map(|i| { let [r, g, b] = f(i % w, i / w); [b, g, r, 255] }).collect();
        Image { w, h, px }
    }

    fn one(img: &Image, s: Sample) -> Rgb {
        let mut out = [[0.0; 3]];
        read(img, &[(0, s)], None, [0.0; 2], &P, &mut out);
        out[0]
    }

    #[test]
    fn un_ecran_blanc_donne_un_blanc_plein() {
        let c = one(&image(|_, _| [255; 3]), LEFT);
        assert!(c.iter().all(|v| (v - 1.0).abs() < 0.01), "{c:?}");
    }

    #[test]
    fn chaque_bord_lit_son_cote() {
        let img = image(|x, y| if x < 40 { [255, 0, 0] } else if x >= 200 { [0, 0, 255] } else if y < 30 { [0, 255, 0] } else { [0; 3] });
        let at = |edge, a, b| one(&img, Sample { screen: 0, edge: Some(edge), a, b });
        assert!(at(0, 0.0, 1.0)[0] > 0.9);
        assert!(at(2, 0.0, 1.0)[2] > 0.9);
        assert!(at(1, 0.4, 0.6)[1] > 0.9);
        assert!(at(3, 0.4, 0.6).iter().all(|v| *v < 0.01));
    }

    #[test]
    fn la_couleur_vive_l_emporte_sur_le_gris() {
        let c = one(&image(|_, y| if y % 2 == 0 { [220, 30, 20] } else { [90, 90, 90] }), LEFT);
        assert!(c[0] > 6.0 * c[1], "{c:?}");
    }

    #[test]
    fn les_bandes_noires_demandent_confirmation() {
        let film = image(|_, y| if (17..118).contains(&y) { [120; 3] } else { [0; 3] });
        let sub = image(|x, y| if (17..118).contains(&y) || (y > 122 && (60..180).contains(&x)) { [120; 3] } else { [0; 3] });
        let full = image(|_, _| [120; 3]);
        let mut b = Bars::default();
        assert_eq!(b.update(&film, 0.0)[0], 0.0);
        b.update(&film, 0.5);
        assert!(b.update(&film, 1.5)[0] > 0.12);
        assert!(b.update(&sub, 2.0)[0] > 0.12 && b.update(&sub, 5.0)[0] > 0.12, "un sous-titre ne change rien");
        assert!(b.update(&image(|_, _| [0; 3]), 6.0)[0] > 0.12, "une image noire non plus");
        b.update(&full, 7.0);
        assert_eq!(b.update(&full, 7.3)[0], 0.0);
    }

    #[test]
    fn suit_vite_un_changement_et_lisse_le_bruit() {
        let (mut cut, mut noise) = ([0.0; 3], [0.25; 3]);
        follow(&mut cut, [1.0; 3], 0.033, 0.1);
        follow(&mut noise, [0.27; 3], 0.033, 0.1);
        assert!(cut[0] > 0.8, "{cut:?}");
        assert!(noise[0] < 0.257, "{noise:?}");
        for _ in 0..200 { follow(&mut noise, [0.27; 3], 0.033, 0.1); }
        assert_eq!(noise, [0.27; 3]);
    }

    #[test]
    fn trouve_une_video_verticale() {
        let v = find_video(&image(|x, _| if (82..158).contains(&x) { [150; 3] } else { [12; 3] })).unwrap();
        assert!((v[0] - 82.0 / 240.0).abs() < 0.01 && (v[2] - 158.0 / 240.0).abs() < 0.01 && v[1] == 0.0 && v[3] == 1.0, "{v:?}");
        assert!(find_video(&image(|_, _| [5; 3])).is_none());
    }
}
