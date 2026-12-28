// SPDX-License-Identifier: GPL-3.0-or-later
//! Capture d'ecran (duplication DXGI). La carte graphique reduit l'image (mipmaps, melange en lumiere) : tous les
//! pixels comptent, et le processeur ne lit qu'une image d'environ 240 x 135.
use crate::{ambilight::Image, screens::Screen};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_UNKNOWN, D3D11_SRV_DIMENSION_TEXTURE2D},
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result},
};

/// Largeur visee pour l'image reduite.
const WIDTH: u32 = 160;

unsafe fn device(adapter: Option<&IDXGIAdapter>, kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    D3D11CreateDevice(
        adapter, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, None,
    )?;
    Ok(device.expect("d3d11"))
}

/// Reduit une image sur la carte graphique, puis la lit.
struct Reducer {
    context: ID3D11DeviceContext,
    reduced: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    staging: ID3D11Texture2D,
    level: u32,
    size: (usize, usize),
    rotation: DXGI_MODE_ROTATION,
    /// Une image est partie sur la carte graphique et n'a pas encore ete lue.
    pending: bool,
}

impl Reducer {
    unsafe fn new(device: &ID3D11Device, (w, h): (u32, u32), rotation: DXGI_MODE_ROTATION) -> Result<Self> {
        let level = (w.max(h) / WIDTH).max(1).ilog2();
        let size = ((w >> level).max(1), (h >> level).max(1));
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: level + 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_TYPELESS,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            ..Default::default()
        };
        let mut reduced = None;
        device.CreateTexture2D(&desc, None, Some(&mut reduced))?;
        let reduced = reduced.expect("texture");
        // vue sRGB : les mipmaps melangent de la lumiere, pas des valeurs sRGB
        let view_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: level + 1 } },
        };
        let mut view = None;
        device.CreateShaderResourceView(&reduced, Some(&view_desc), Some(&mut view))?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            ..desc
        };
        let mut staging = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging))?;
        Ok(Self {
            context: device.GetImmediateContext()?,
            reduced,
            view: view.expect("vue"),
            staging: staging.expect("texture"),
            level,
            size: (size.0 as usize, size.1 as usize),
            rotation,
            pending: false,
        })
    }

    unsafe fn push(&mut self, frame: &ID3D11Texture2D) {
        self.context.CopySubresourceRegion(&self.reduced, 0, 0, 0, 0, frame, 0, None);
        self.context.GenerateMips(&self.view);
        self.context.CopySubresourceRegion(&self.staging, 0, 0, 0, 0, &self.reduced, self.level, None);
        self.context.Flush();
        self.pending = true;
    }

    /// Lit l'image envoyee. Faux si la carte graphique n'a pas fini : on la lira au tour suivant.
    unsafe fn read(&mut self, img: &mut Image) -> Result<bool> {
        // pendant un jeu, la carte graphique peut prendre quelques ms : on dort au lieu de bloquer
        for _ in 0..12 {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            match self.context.Map(&self.staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut map)) {
                Ok(()) => {
                    self.copy(&map, img);
                    self.context.Unmap(&self.staging, 0);
                    self.pending = false;
                    return Ok(true);
                }
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }

    /// Copie l'image reduite en la remettant a l'endroit (ecran en portrait : Windows la donne couchee).
    unsafe fn copy(&self, map: &D3D11_MAPPED_SUBRESOURCE, img: &mut Image) {
        let (w, h) = self.size;
        let pitch = map.RowPitch as usize;
        let src = std::slice::from_raw_parts(map.pData as *const u8, pitch * (h - 1) + w * 4);
        img.px.clear();
        if self.rotation == DXGI_MODE_ROTATION_IDENTITY || self.rotation == DXGI_MODE_ROTATION_UNSPECIFIED {
            (img.w, img.h) = (w, h);
            for y in 0..h {
                img.px.extend_from_slice(&src[y * pitch..y * pitch + w * 4]);
            }
            return;
        }
        let half = self.rotation == DXGI_MODE_ROTATION_ROTATE180;
        (img.w, img.h) = if half { (w, h) } else { (h, w) };
        for y in 0..img.h {
            for x in 0..img.w {
                let (sx, sy) = match self.rotation {
                    DXGI_MODE_ROTATION_ROTATE90 => (y, h - 1 - x),
                    DXGI_MODE_ROTATION_ROTATE180 => (w - 1 - x, h - 1 - y),
                    _ => (w - 1 - y, x),
                };
                let i = sy * pitch + sx * 4;
                img.px.extend_from_slice(&src[i..i + 4]);
            }
        }
    }
}

struct Output {
    dup: IDXGIOutputDuplication,
    reducer: Reducer,
    first: bool,
}

impl Output {
    fn open(name: &str) -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut a = 0;
            while let Ok(adapter) = factory.EnumAdapters1(a) {
                a += 1;
                let mut o = 0;
                while let Ok(output) = adapter.EnumOutputs(o) {
                    o += 1;
                    if crate::screens::wide(&output.GetDesc()?.DeviceName) == name {
                        return Self::start(&adapter.cast()?, &output.cast()?);
                    }
                }
            }
        }
        Err(DXGI_ERROR_NOT_FOUND.into())
    }

    unsafe fn start(adapter: &IDXGIAdapter, output: &IDXGIOutput1) -> Result<Self> {
        let device = device(Some(adapter), D3D_DRIVER_TYPE_UNKNOWN)?;
        let dup = output.DuplicateOutput(&device)?;
        let d = dup.GetDesc();
        let reducer = Reducer::new(&device, (d.ModeDesc.Width, d.ModeDesc.Height), d.Rotation)?;
        Ok(Self { dup, reducer, first: true })
    }

    /// Attend une nouvelle image au plus `wait` ms et la lit dans `img`. Renvoie faux si l'ecran n'a pas change.
    unsafe fn grab(&mut self, wait: u32, img: &mut Image) -> Result<bool> {
        if !self.reducer.pending {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            match self.dup.AcquireNextFrame(wait, &mut info, &mut res) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                r => r?,
            }
            // heure a 0 : seule la souris a bouge (sauf au debut, ou Windows donne l'image deja affichee)
            if (info.LastPresentTime != 0 || self.first) && let Some(res) = res {
                self.reducer.push(&res.cast()?);
                self.first = false;
            }
            self.dup.ReleaseFrame()?;
        }
        if self.reducer.pending { self.reducer.read(img) } else { Ok(false) }
    }
}

struct Cam {
    name: String,
    output: Option<Output>,
    retry: Instant,
    image: Image,
}

/// Captures en cours, une par ecran lu.
#[derive(Default)]
pub struct Grabber {
    cams: Vec<Cam>,
}

impl Grabber {
    /// Derniere image de l'ecran, et vrai si elle est nouvelle. Attend au plus `wait` ms qu'il change.
    pub fn grab(&mut self, screen: &Screen, wait: u32) -> (&Image, bool) {
        let i = self.cams.iter().position(|c| c.name == screen.name).unwrap_or_else(|| {
            self.cams.push(Cam { name: screen.name.clone(), output: None, retry: Instant::now(), image: Image::default() });
            self.cams.len() - 1
        });
        let cam = &mut self.cams[i];
        if cam.output.is_none() {
            if Instant::now() < cam.retry {
                std::thread::sleep(Duration::from_millis(wait.min(50) as u64));
                return (&cam.image, false);
            }
            match Output::open(&cam.name) {
                Ok(o) => {
                    crate::info!("capture {} demarree, image lue en {}x{}", cam.name, o.reducer.size.0, o.reducer.size.1);
                    cam.output = Some(o);
                }
                // ecran verrouille, fenetre administrateur, changement de resolution : on reessaie
                Err(_) => {
                    cam.retry = Instant::now() + Duration::from_millis(500);
                    return (&cam.image, false);
                }
            }
        }
        let new = match unsafe { cam.output.as_mut().expect("capture").grab(wait, &mut cam.image) } {
            Ok(new) => new,
            Err(e) => {
                if e.code() != DXGI_ERROR_ACCESS_LOST {
                    crate::warn!("capture {} : {e}", cam.name);
                }
                cam.output = None;
                cam.retry = Instant::now();
                false
            }
        };
        (&cam.image, new)
    }

    /// Arrete la capture des ecrans qu'on ne lit plus.
    pub fn keep(&mut self, names: &[&str]) {
        self.cams.retain(|c| names.contains(&c.name.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    unsafe fn texture(device: &ID3D11Device, w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> ID3D11Texture2D {
        let px: Vec<u8> = (0..w * h).flat_map(|i| { let [r, g, b] = f(i % w, i / w); [b, g, r, 255] }).collect();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
        let mut t = None;
        device.CreateTexture2D(&desc, Some(&data), Some(&mut t)).unwrap();
        t.unwrap()
    }

    fn reduce(w: u32, h: u32, rotation: DXGI_MODE_ROTATION, f: impl Fn(u32, u32) -> [u8; 3]) -> Image {
        unsafe {
            let device = device(None, D3D_DRIVER_TYPE_WARP).unwrap();
            let mut r = Reducer::new(&device, (w, h), rotation).unwrap();
            r.push(&texture(&device, w, h, f));
            let mut img = Image::default();
            while !r.read(&mut img).unwrap() {}
            img
        }
    }

    fn at(i: &Image, x: usize, y: usize) -> [u8; 3] {
        let p = &i.px[(y * i.w + x) * 4..];
        [p[2], p[1], p[0]]
    }

    #[test]
    fn la_reduction_melange_de_la_lumiere() {
        // une ligne blanche sur deux : la moitie de la lumiere, soit 188 en sRGB et pas 128
        let i = reduce(1920, 1080, DXGI_MODE_ROTATION_IDENTITY, |_, y| if y % 2 == 0 { [255; 3] } else { [0; 3] });
        assert_eq!((i.w, i.h, i.px.len()), (240, 135, 240 * 135 * 4));
        assert!(at(&i, 100, 60)[0].abs_diff(188) <= 2, "{:?}", at(&i, 100, 60));
    }

    #[test]
    fn un_ecran_en_portrait_est_remis_a_l_endroit() {
        // image couchee dont la gauche est rouge : a l'endroit, le rouge est en haut (90) ou en bas (270)
        let red_left = |x: u32, _: u32| if x < 960 { [255, 0, 0] } else { [0, 0, 255] };
        let a = reduce(1920, 1080, DXGI_MODE_ROTATION_ROTATE90, red_left);
        assert_eq!((a.w, a.h, at(&a, 60, 10), at(&a, 60, 230)), (135, 240, [255, 0, 0], [0, 0, 255]));
        let b = reduce(1920, 1080, DXGI_MODE_ROTATION_ROTATE270, red_left);
        assert_eq!((at(&b, 60, 10), at(&b, 60, 230)), ([0, 0, 255], [255, 0, 0]));
        let c = reduce(1920, 1080, DXGI_MODE_ROTATION_ROTATE180, red_left);
        assert_eq!((c.w, at(&c, 10, 60), at(&c, 230, 60)), (240, [0, 0, 255], [255, 0, 0]));
    }

    /// Mesure le cout d'une image sur la vraie carte graphique : cargo test --release -- --ignored --nocapture cout
    #[test]
    #[ignore]
    fn cout_d_une_image() {
        use crate::{ambilight, layout::{Layout, tests::{desk, strip}}, system::cpu_time};
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
        unsafe {
            let device = device(None, D3D_DRIVER_TYPE_HARDWARE).unwrap();
            let mut r = Reducer::new(&device, (1920, 1080), DXGI_MODE_ROTATION_IDENTITY).unwrap();
            let frame = texture(&device, 1920, 1080, |x, y| [(x / 8) as u8, (y / 5) as u8, (x + y) as u8]);
            let l = Layout::new(&desk(), vec![strip("ext", 54), strip("int", 54)], None);
            let leds: Vec<_> = l.samples.iter().copied().enumerate().collect();
            let p = ambilight::Params { depth: 0.13, saturation: 1.5, gamma: 2.2, black_threshold: 10.0 };
            let (mut img, mut out, mut bars) = (Image::default(), vec![[0.0; 3]; l.n], ambilight::Bars::default());
            for fps in [20, 30, 60] {
                let n = fps * 8;
                let (c0, t0) = (cpu_time(), Instant::now());
                let mut calc = Duration::ZERO;
                for i in 0..n {
                    r.push(&frame);
                    while !r.read(&mut img).unwrap() {}
                    let t = Instant::now();
                    let b = bars.update(&img, i as f64 / fps as f64);
                    ambilight::read(&img, &leds, None, b, &p, &mut out);
                    calc += t.elapsed();
                    std::thread::sleep(Duration::from_secs(1) / fps - t.elapsed());
                }
            let cpu = (cpu_time() - c0) / t0.elapsed().as_secs_f64() * 100.0;
            println!("a {fps} images/s : {cpu:.2} % d'un coeur, dont calcul des LED {:.0} us par image", calc.as_micros() as f64 / n as f64);
          }
        }
    }

    /// Affiche ce que donne Windows pendant 5 s : cargo test -- --ignored --nocapture duplication
    #[test]
    #[ignore]
    fn duplication() {
        let name = crate::screens::list()[0].name.clone();
        let mut o = Output::open(&name).unwrap();
        let (mut img, t0, mut n) = (Image::default(), Instant::now(), 0);
        while t0.elapsed().as_secs() < 5 {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            match unsafe { o.dup.AcquireNextFrame(500, &mut info, &mut res) } {
                Ok(()) => {
                    n += 1;
                    if n < 6 {
                        println!("{:?} presents {} images {} texture {}", t0.elapsed(), info.LastPresentTime, info.AccumulatedFrames, res.is_some());
                    }
                    unsafe {
                        o.reducer.push(&res.unwrap().cast().unwrap());
                        while !o.reducer.read(&mut img).unwrap() {}
                        o.dup.ReleaseFrame().unwrap();
                    }
                }
                Err(e) => println!("{:?} {e}", t0.elapsed()),
            }
        }
        println!("{n} images, milieu {:?}", if n > 0 { at(&img, img.w / 2, img.h / 2) } else { [0; 3] });
    }
}
