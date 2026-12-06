//! The Touch Bar panel, driven through raw DRM ioctls on the appletbdrm device.
//!
//! The panel is portrait (`width` = 60 px across the bar, `length` = 2008 px along it).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

const fn iowr(nr: u64, size: usize) -> u64 {
    (3 << 30) | ((size as u64) << 16) | ((b'd' as u64) << 8) | nr
}

unsafe fn ioctl<T>(fd: i32, nr: u64, arg: &mut T) -> io::Result<()> {
    if libc::ioctl(fd, iowr(nr, std::mem::size_of::<T>()) as _, arg as *mut T) < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[repr(C)]
#[derive(Default)]
struct Res {
    fbs: u64, crtcs: u64, conns: u64, encs: u64,
    n_fbs: u32, n_crtcs: u32, n_conns: u32, n_encs: u32,
    min_w: u32, max_w: u32, min_h: u32, max_h: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Mode {
    clock: u32,
    hdisplay: u16, hsync_start: u16, hsync_end: u16, htotal: u16, hskew: u16,
    vdisplay: u16, vsync_start: u16, vsync_end: u16, vtotal: u16, vscan: u16,
    vrefresh: u32, flags: u32, typ: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct Conn {
    encs: u64, modes: u64, props: u64, prop_values: u64,
    n_modes: u32, n_props: u32, n_encs: u32,
    enc_id: u32, conn_id: u32, typ: u32, type_id: u32,
    connection: u32, mm_w: u32, mm_h: u32, subpixel: u32, pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct Crtc {
    conns: u64,
    n_conns: u32, crtc_id: u32, fb_id: u32, x: u32, y: u32, gamma_size: u32, mode_valid: u32,
    mode: Mode,
}

#[repr(C)]
#[derive(Default)]
struct Dumb { height: u32, width: u32, bpp: u32, flags: u32, handle: u32, pitch: u32, size: u64 }

#[repr(C)]
#[derive(Default)]
struct MapDumb { handle: u32, pad: u32, offset: u64 }

#[repr(C)]
#[derive(Default)]
struct FbCmd { fb_id: u32, width: u32, height: u32, pitch: u32, bpp: u32, depth: u32, handle: u32 }

#[repr(C)]
struct Clip { x1: u16, y1: u16, x2: u16, y2: u16 }

#[repr(C)]
#[derive(Default)]
struct Dirty { fb_id: u32, flags: u32, color: u32, n_clips: u32, clips: u64 }

pub struct Display {
    file: File,
    pub width: usize,
    pub length: usize,
    pitch: usize,
    fb: u32,
    map: *mut u8,
    size: usize,
    flip: bool,
}

fn find_card() -> io::Result<PathBuf> {
    for entry in fs::read_dir("/sys/class/drm")? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let driver = fs::read_link(entry.path().join("device/driver")).unwrap_or_default();
        if driver.file_name().is_some_and(|d| d == "appletbdrm") {
            return Ok(PathBuf::from("/dev/dri").join(name));
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "Touch Bar display (appletbdrm) not found"))
}

impl Display {
    pub fn open(flip: bool) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(find_card()?)?;
        let fd = file.as_raw_fd();
        unsafe {
            let mut r = Res::default();
            ioctl(fd, 0xA0, &mut r)?;
            let mut crtcs = vec![0u32; r.n_crtcs as usize];
            let mut conns = vec![0u32; r.n_conns as usize];
            let mut encs = vec![0u32; r.n_encs as usize];
            let mut r = Res {
                crtcs: crtcs.as_mut_ptr() as u64, conns: conns.as_mut_ptr() as u64, encs: encs.as_mut_ptr() as u64,
                n_crtcs: r.n_crtcs, n_conns: r.n_conns, n_encs: r.n_encs, ..Default::default()
            };
            ioctl(fd, 0xA0, &mut r)?;

            let mut c = Conn { conn_id: conns[0], ..Default::default() };
            ioctl(fd, 0xA7, &mut c)?;
            let mut modes = vec![Mode::default(); c.n_modes as usize];
            let mut cencs = vec![0u32; c.n_encs as usize];
            let mut c = Conn {
                conn_id: conns[0], modes: modes.as_mut_ptr() as u64, n_modes: c.n_modes,
                encs: cencs.as_mut_ptr() as u64, n_encs: c.n_encs, ..Default::default()
            };
            ioctl(fd, 0xA7, &mut c)?;
            let mode = *modes.first().ok_or_else(|| io::Error::other("Touch Bar has no display mode"))?;
            let (width, length) = (mode.hdisplay as usize, mode.vdisplay as usize);

            let mut d = Dumb { width: width as u32, height: length as u32, bpp: 32, ..Default::default() };
            ioctl(fd, 0xB2, &mut d)?;
            let mut fb = FbCmd {
                width: width as u32, height: length as u32, pitch: d.pitch, bpp: 32, depth: 24,
                handle: d.handle, ..Default::default()
            };
            ioctl(fd, 0xAE, &mut fb)?;
            let mut m = MapDumb { handle: d.handle, ..Default::default() };
            ioctl(fd, 0xB3, &mut m)?;
            let map = libc::mmap(std::ptr::null_mut(), d.size as usize, libc::PROT_READ | libc::PROT_WRITE,
                                 libc::MAP_SHARED, fd, m.offset as libc::off_t);
            if map == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            std::ptr::write_bytes(map as *mut u8, 0, d.size as usize);

            let mut conn_id = conns[0];
            let mut crtc = Crtc {
                conns: &mut conn_id as *mut u32 as u64, n_conns: 1, crtc_id: crtcs[0], fb_id: fb.fb_id,
                mode_valid: 1, mode, ..Default::default()
            };
            ioctl(fd, 0xA2, &mut crtc)?;

            Ok(Display {
                file, width, length, pitch: d.pitch as usize, fb: fb.fb_id,
                map: map as *mut u8, size: d.size as usize, flip,
            })
        }
    }

    /// Copy columns x0..x1 of a landscape RGBA image covering the whole bar
    /// (`length` x `width`, row-major, opaque) onto the panel and push just those rows.
    pub fn present(&mut self, rgba: &[u8], x0: usize, x1: usize) {
        let (w, pitch, len) = (self.width, self.pitch, self.length);
        if x0 >= x1 { return; }
        assert!(rgba.len() >= len * w * 4 && x1 <= len);
        let buf = unsafe { std::slice::from_raw_parts_mut(self.map, self.size) };
        assert!(buf.len() >= len * pitch);
        let base = buf.as_mut_ptr();
        for y in 0..w {
            // Panel column `c` holds image row `y` (column 0 is the bar's bottom edge, top when flipped).
            let c = if self.flip { y } else { w - 1 - y };
            let src = &rgba[y * len * 4 + x0 * 4..y * len * 4 + x1 * 4];
            for (i, px) in src.chunks_exact(4).enumerate() {
                let x = x0 + i;
                let row = if self.flip { len - 1 - x } else { x };
                let v = u32::from_le_bytes([px[2], px[1], px[0], 0]);
                // SAFETY: row < len and c < w, so the offset is inside the mapped buffer (asserted above).
                unsafe { (base.add(row * pitch + c * 4) as *mut u32).write_unaligned(v) };
            }
        }
        let (y1, y2) = if self.flip { (len - x1, len - x0) } else { (x0, x1) };
        let mut clip = Clip { x1: 0, y1: y1 as u16, x2: w as u16, y2: y2 as u16 };
        let mut dirty = Dirty { fb_id: self.fb, n_clips: 1, clips: &mut clip as *mut Clip as u64, ..Default::default() };
        if let Err(e) = unsafe { ioctl(self.file.as_raw_fd(), 0xB1, &mut dirty) } {
            eprintln!("rust-bar: display update failed: {e}");
        }

    }
}
