//! Retour micro (sidetone) du HyperX Cloud III : rapport HID « feature » 0x20
//! (même commande que HeadsetControl pour le Cloud 3 filaire : marche/arrêt).

use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

const MSG_SIZE: usize = 62;

pub enum Error { NotFound, NoAccess, Other(String) }

impl Error {
    pub fn text(&self) -> String {
        match self {
            Error::NotFound => "Casque introuvable : branche-le.".into(),
            Error::NoAccess => "Hyper Ouie n'a pas encore l'autorisation d'accéder au casque.".into(),
            Error::Other(e) => format!("Le casque a refusé la commande ({e})."),
        }
    }
}

/// /dev/hidrawN du casque, lu dans /sys/class/hidraw/*/device/uevent.
pub fn find() -> Option<PathBuf> {
    let dir = std::fs::read_dir("/sys/class/hidraw").ok()?;
    let mut found: Vec<String> = dir.flatten().filter_map(|e| {
        let ue = std::fs::read_to_string(e.path().join("device/uevent")).ok()?;
        let id = ue.lines().find_map(|l| l.strip_prefix("HID_ID="))?.to_ascii_lowercase();
        let ok = crate::audio::PRODUCTS.iter().any(|p| id.ends_with(&format!(":000003f0:0000{p}")));
        ok.then(|| e.file_name().to_string_lossy().to_string())
    }).collect();
    found.sort();
    found.first().map(|n| PathBuf::from("/dev").join(n))
}

pub fn set_sidetone(on: bool) -> Result<(), Error> {
    let path = find().ok_or(Error::NotFound)?;
    let f = OpenOptions::new().read(true).write(true).open(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => Error::NoAccess,
        _ => Error::Other(e.to_string()),
    })?;
    let mut buf = [0u8; MSG_SIZE];
    buf[0] = 0x20;
    buf[1] = 0x86;
    buf[2] = on as u8;
    // HIDIOCSFEATURE(len) = _IOC(_IOC_WRITE | _IOC_READ, 'H', 0x06, len)
    let req: libc::c_ulong = (3 << 30) | ((MSG_SIZE as libc::c_ulong) << 16) | ((b'H' as libc::c_ulong) << 8) | 0x06;
    let r = unsafe { libc::ioctl(f.as_raw_fd(), req as _, buf.as_mut_ptr()) };
    if r < 0 { Err(Error::Other(std::io::Error::last_os_error().to_string())) } else { Ok(()) }
}
