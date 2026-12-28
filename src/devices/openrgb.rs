// SPDX-License-Identifier: GPL-3.0-or-later
//! Client du serveur OpenRGB (protocole reseau, version 4) et lancement du serveur livre avec Lueur.
use crate::{color::{Rgb, to_bytes}, config::OpenRgb, layout::Matrix, paths, system};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};

pub const TASK: &str = "Lueur OpenRGB";
const PROTOCOL: u32 = 4;

const CONTROLLER_COUNT: u32 = 0;
const CONTROLLER_DATA: u32 = 1;
const PROTOCOL_VERSION: u32 = 40;
const CLIENT_NAME: u32 = 50;
const LIST_UPDATED: u32 = 100;
const RESCAN: u32 = 140;
const UPDATE_LEDS: u32 = 1050;
const UPDATE_MODE: u32 = 1101;
const SAVE_MODE: u32 = 1102;

const HAS_BRIGHTNESS: u32 = 1 << 4;
const CAN_SAVE: u32 = 1 << 8;

const TYPES: [&str; 19] = [
    "motherboard", "dram", "gpu", "cooler", "ledstrip", "keyboard", "mouse", "mousemat", "headset", "headset_stand",
    "gamepad", "light", "speaker", "virtual", "storage", "case", "microphone", "accessory", "keypad",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mode {
    name: String,
    value: i32,
    flags: u32,
    speed: [u32; 3],      // min, max, actuelle
    brightness: [u32; 3], // min, max, actuelle
    colors_range: [u32; 2],
    direction: u32,
    color_mode: u32,
    colors: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Controller {
    pub kind: &'static str,
    pub name: String,
    pub vendor: String,
    pub serial: String,
    pub leds: usize,
    pub zones: Vec<(usize, Option<Matrix>)>,
    modes: Vec<Mode>,
}

/// Lecture d'un bloc de donnees d'OpenRGB (petit-boutiste, textes precedes de leur longueur).
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> io::Result<&[u8]> {
        if self.0.len() < n {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "donnees OpenRGB incompletes"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    fn u16(&mut self) -> io::Result<usize> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn text(&mut self) -> io::Result<String> {
        let n = self.u16()?;
        Ok(String::from_utf8_lossy(self.take(n)?).trim_end_matches('\0').to_string())
    }

    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> io::Result<T>) -> io::Result<Vec<T>> {
        (0..self.u16()?).map(|_| f(self)).collect()
    }

    fn mode(&mut self) -> io::Result<Mode> {
        let (name, value, flags) = (self.text()?, self.u32()? as i32, self.u32()?);
        let (speed_min, speed_max, bright_min, bright_max) = (self.u32()?, self.u32()?, self.u32()?, self.u32()?);
        let colors_range = [self.u32()?, self.u32()?];
        let (speed, bright) = (self.u32()?, self.u32()?);
        Ok(Mode {
            name, value, flags, colors_range,
            speed: [speed_min, speed_max, speed],
            brightness: [bright_min, bright_max, bright],
            direction: self.u32()?,
            color_mode: self.u32()?,
            colors: self.list(Self::u32)?,
        })
    }

    fn zone(&mut self) -> io::Result<(usize, Option<Matrix>)> {
        self.text()?;
        self.take(12)?; // type, minimum et maximum de LED
        let leds = self.u32()? as usize;
        let matrix = if self.u16()? > 0 {
            let (h, w) = (self.u32()?, self.u32()?);
            let mut row = |_| (0..w).map(|_| self.u32().map(|v| (v != u32::MAX).then_some(v as usize))).collect::<io::Result<Vec<_>>>();
            Some((0..h).map(&mut row).collect::<io::Result<Matrix>>()?)
        } else {
            None
        };
        self.list(|r| { r.text()?; r.take(12).map(|_| ()) })?; // segments
        Ok((leds, matrix.filter(|m| !m.is_empty())))
    }

    fn controller(&mut self) -> io::Result<Controller> {
        self.u32()?; // taille du bloc
        let kind = TYPES.get(self.u32()? as usize).copied().unwrap_or("unknown");
        let (name, vendor) = (self.text()?, self.text()?);
        let (_description, _version, serial, _location) = (self.text()?, self.text()?, self.text()?, self.text()?);
        let count = self.u16()?;
        self.u32()?; // mode actif
        let modes = (0..count).map(|_| self.mode()).collect::<io::Result<_>>()?;
        let zones = self.list(Self::zone)?;
        let leds = self.list(|r| { r.text()?; r.u32() })?.len();
        Ok(Controller { kind, name, vendor, serial: serial.trim().into(), leds, zones, modes })
    }
}

impl Mode {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(((self.name.len() + 1) as u16).to_le_bytes());
        out.extend(self.name.as_bytes());
        out.push(0);
        let nums = [
            self.value as u32, self.flags, self.speed[0], self.speed[1], self.brightness[0], self.brightness[1],
            self.colors_range[0], self.colors_range[1], self.speed[2], self.brightness[2], self.direction, self.color_mode,
        ];
        out.extend(nums.iter().flat_map(|v| v.to_le_bytes()));
        out.extend((self.colors.len() as u16).to_le_bytes());
        out.extend(self.colors.iter().flat_map(|v| v.to_le_bytes()));
    }
}

pub struct Client {
    sock: TcpStream,
    count: usize,
    buf: Vec<u8>,
}

impl Client {
    pub fn connect(o: &OpenRgb) -> io::Result<(Self, Vec<Controller>)> {
        let sock = TcpStream::connect_timeout(&address(o)?, Duration::from_millis(500))?;
        sock.set_nodelay(true)?;
        sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        sock.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut c = Self { sock, count: 0, buf: Vec::new() };
        c.send(0, PROTOCOL_VERSION, &PROTOCOL.to_le_bytes())?;
        let server = Reader(&c.wait_for(PROTOCOL_VERSION)?).u32()?;
        if server < PROTOCOL {
            return Err(io::Error::other(format!("OpenRGB trop ancien (protocole {server}) : il faut la version 0.9 ou plus")));
        }
        c.send(0, CLIENT_NAME, b"Lueur\0")?;
        c.send(0, CONTROLLER_COUNT, &[])?;
        c.count = Reader(&c.wait_for(CONTROLLER_COUNT)?).u32()? as usize;
        let mut found = Vec::new();
        for i in 0..c.count {
            c.send(i, CONTROLLER_DATA, &PROTOCOL.to_le_bytes())?;
            found.push(Reader(&c.wait_for(CONTROLLER_DATA)?).controller()?);
        }
        c.sock.set_nonblocking(true)?;
        Ok((c, found))
    }

    fn send(&mut self, dev: usize, packet: u32, data: &[u8]) -> io::Result<()> {
        let mut msg = Vec::with_capacity(16 + data.len());
        msg.extend(b"ORGB");
        msg.extend([dev as u32, packet, data.len() as u32].iter().flat_map(|v| v.to_le_bytes()));
        msg.extend(data);
        self.sock.set_nonblocking(false)?;
        let r = self.sock.write_all(&msg);
        self.sock.set_nonblocking(true)?;
        r
    }

    /// Prochain message complet deja recu, s'il y en a un.
    fn next(&mut self) -> io::Result<Option<(u32, Vec<u8>)>> {
        loop {
            if self.buf.len() >= 16 {
                let size = u32::from_le_bytes(self.buf[12..16].try_into().unwrap()) as usize;
                if self.buf.len() >= 16 + size {
                    let packet = u32::from_le_bytes(self.buf[8..12].try_into().unwrap());
                    let rest = self.buf.split_off(16 + size);
                    let data = self.buf.split_off(16);
                    self.buf = rest;
                    return Ok(Some((packet, data)));
                }
            }
            let mut chunk = [0; 8192];
            match self.sock.read(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::ConnectionReset.into()),
                Ok(n) => self.buf.extend(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }

    fn wait_for(&mut self, packet: u32) -> io::Result<Vec<u8>> {
        self.sock.set_nonblocking(false)?;
        loop {
            match self.next()? {
                Some((p, data)) if p == packet => return Ok(data),
                Some(_) => {}
                None => return Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    /// La liste des appareils a-t-elle change ? Lit les reponses deja la, puis repose la question.
    /// Au demarrage du PC, OpenRGB trouve les appareils un par un, parfois pendant une minute.
    pub fn changed(&mut self) -> io::Result<bool> {
        let mut changed = false;
        while let Some((packet, data)) = self.next()? {
            changed |= match packet {
                LIST_UPDATED => true,
                CONTROLLER_COUNT => Reader(&data).u32()? as usize != self.count,
                _ => false,
            };
        }
        self.send(0, CONTROLLER_COUNT, &[])?;
        Ok(changed)
    }

    pub fn rescan(&mut self) -> io::Result<()> {
        self.send(0, RESCAN, &[])
    }

    fn set_mode(&mut self, dev: usize, index: usize, mode: &Mode, save: bool) -> io::Result<()> {
        let mut data = vec![0; 4];
        data.extend((index as u32).to_le_bytes());
        mode.write(&mut data);
        let size = data.len() as u32;
        data[..4].copy_from_slice(&size.to_le_bytes());
        self.send(dev, UPDATE_MODE, &data)?;
        if save { self.send(dev, SAVE_MODE, &data) } else { Ok(()) }
    }

    /// Passe l'appareil en pilotage direct, a la luminosite maximale de l'appareil : c'est Lueur qui la regle ensuite.
    pub fn set_direct(&mut self, dev: usize, c: &Controller) -> io::Result<()> {
        for name in ["Direct", "Custom"] {
            if let Some((i, m)) = c.modes.iter().enumerate().find(|(_, m)| m.name == name) {
                let mut m = m.clone();
                if m.flags & HAS_BRIGHTNESS != 0 {
                    m.brightness[2] = m.brightness[1];
                }
                return self.set_mode(dev, i, &m, false);
            }
        }
        Ok(())
    }

    /// Mode « Off » de l'appareil, enregistre dedans si possible : beaucoup de souris et de manettes reprennent leur
    /// effet interne quand le PC ne les pilote plus. Renvoie vrai si l'appareil a ce mode.
    pub fn set_off(&mut self, dev: usize, c: &Controller) -> io::Result<bool> {
        let Some((i, m)) = c.modes.iter().enumerate().find(|(_, m)| m.name.eq_ignore_ascii_case("off")) else { return Ok(false) };
        self.set_mode(dev, i, m, m.flags & CAN_SAVE != 0)?;
        Ok(true)
    }

    pub fn set_colors(&mut self, dev: usize, colors: &[Rgb]) -> io::Result<()> {
        let mut data = Vec::with_capacity(6 + colors.len() * 4);
        data.extend((6 + colors.len() as u32 * 4).to_le_bytes());
        data.extend((colors.len() as u16).to_le_bytes());
        for c in colors {
            data.extend(to_bytes(*c));
            data.push(0);
        }
        self.send(dev, UPDATE_LEDS, &data)
    }
}

// ---------- lancement du serveur ----------

fn address(o: &OpenRgb) -> io::Result<SocketAddr> {
    format!("{}:{}", o.host, o.port).parse().map_err(io::Error::other)
}

pub fn listening(o: &OpenRgb) -> bool {
    address(o).is_ok_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok())
}

pub fn find_exe() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    [
        paths::app_dir().join(r"openrgb\OpenRGB.exe"),
        local.join(r"Programs\OpenRGB\OpenRGB.exe"),
        PathBuf::from(r"C:\Program Files\OpenRGB\OpenRGB.exe"),
    ]
    .into_iter()
    .find(|p| p.exists())
}

/// Serveur OpenRGB lance par Lueur (rien si l'utilisateur l'a lance lui-meme ou s'il tourne en tache admin).
#[derive(Default)]
pub struct Server(Option<Child>);

impl Server {
    /// Lance OpenRGB s'il ne tourne pas. Renvoie ce qui a ete fait, pour l'affichage.
    pub fn start(&mut self, o: &OpenRgb) -> &'static str {
        if !o.launch {
            return "lancement desactive";
        }
        if let Some(c) = &mut self.0 && matches!(c.try_wait(), Ok(None)) {
            return "lance";
        }
        if system::run_hidden("schtasks", &["/run", "/tn", TASK]) {
            return "tache admin";
        }
        let Some(exe) = find_exe() else { return "OpenRGB introuvable" };
        let child = Command::new(&exe)
            .args(["--server", "--server-port", &o.port.to_string()])
            .current_dir(exe.parent().expect("dossier"))
            .creation_flags(system::NO_WINDOW)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn();
        match child {
            Ok(c) => { self.0 = Some(c); "lance" }
            Err(e) => { crate::warn!("OpenRGB : {e}"); "lancement impossible" }
        }
    }

    /// Arrete l'OpenRGB lance par Lueur. Renvoie faux si ce n'est pas lui qui tourne.
    pub fn stop(&mut self) -> bool {
        let Some(mut c) = self.0.take() else { return false };
        let running = matches!(c.try_wait(), Ok(None));
        if running {
            let _ = c.kill();
            let _ = c.wait();
        }
        running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16 + 1).to_le_bytes());
        out.extend(s.as_bytes());
        out.push(0);
    }

    #[test]
    fn lit_un_appareil() {
        let direct = Mode { name: "Direct".into(), value: 5, flags: 48, brightness: [1, 255, 40], color_mode: 1, colors: vec![7], ..Default::default() };
        let mut d = vec![0; 4];
        d.extend(5u32.to_le_bytes());
        for s in ["Clavier", "Marque", "desc", "1.0", " AB12 ", "hid"] {
            text(&mut d, s);
        }
        d.extend(1u16.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        direct.write(&mut d);
        d.extend(1u16.to_le_bytes());
        text(&mut d, "Touches");
        for v in [2u32, 0, 9, 3] { d.extend(v.to_le_bytes()); }
        d.extend(24u16.to_le_bytes());
        for v in [2u32, 2, 0, 1, u32::MAX, 2] { d.extend(v.to_le_bytes()); }
        d.extend(0u16.to_le_bytes());
        d.extend(3u16.to_le_bytes());
        for i in 0..3u32 { text(&mut d, "LED"); d.extend(i.to_le_bytes()); }
        let c = Reader(&d).controller().unwrap();
        assert_eq!((c.kind, c.name.as_str(), c.serial.as_str(), c.leds), ("keyboard", "Clavier", "AB12", 3));
        assert_eq!(c.modes, [direct]);
        assert_eq!(c.zones, [(3, Some(vec![vec![Some(0), Some(1)], vec![None, Some(2)]]))]);
        assert!(Reader(&d[..40]).controller().is_err());
    }
}
