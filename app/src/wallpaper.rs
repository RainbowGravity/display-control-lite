//! Desktop wallpaper for the monitor picture in the sidebar.
//!
//! The wallpaper of the controlled monitor (`IDesktopWallpaper`; falls back to the primary one) is
//! decoded and shrunk with WIC to a small RGBA buffer on a worker thread, so a 4K/8K
//! wallpaper never sits in memory in full size.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};

/// Size of the decoded picture: about twice the on-screen size of the screen area at 150 %.
pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 270;

/// What the desktop shows: a picture file, or a solid colour (no picture / slideshow off).
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf, Option<SystemTime>),
    Color(u8, u8, u8),
}

/// Find the current wallpaper. Cheap: no decoding, safe to call from a timer.
pub fn current() -> Source {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut found = None;
    let mut color = (0, 0, 0);
    if let Ok(dw) = unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) } {
        let mut paths = Vec::new();
        let count = unsafe { dw.GetMonitorDevicePathCount() }.unwrap_or(0);
        for i in 0..count {
            if let Ok(id) = unsafe { dw.GetMonitorDevicePathAt(i) } {
                let s = unsafe { id.to_string() }.unwrap_or_default();
                unsafe { CoTaskMemFree(Some(id.0 as _)) };
                paths.push(s);
            }
        }
        // the controlled monitor first: its EDID manufacturer id is part of the device path
        paths.sort_by_key(|p| !p.to_ascii_uppercase().contains(&format!("#{}", mc_hid::pnp_id(mc_hid::EDID_VENDOR))));
        for p in &paths {
            let w: Vec<u16> = p.encode_utf16().chain(Some(0)).collect();
            if let Ok(wp) = unsafe { dw.GetWallpaper(PCWSTR(w.as_ptr())) } {
                let s = unsafe { wp.to_string() }.unwrap_or_default();
                unsafe { CoTaskMemFree(Some(wp.0 as _)) };
                if !s.is_empty() && Path::new(&s).is_file() {
                    found = Some(PathBuf::from(s));
                    break;
                }
            }
        }
        if let Ok(c) = unsafe { dw.GetBackgroundColor() } {
            color = ((c.0 & 0xff) as u8, ((c.0 >> 8) & 0xff) as u8, ((c.0 >> 16) & 0xff) as u8);
        }
    }
    // the copy Windows keeps, used when the original file was moved or deleted
    if found.is_none() {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let p = PathBuf::from(appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
            if p.is_file() && has_desktop_picture() {
                found = Some(p);
            }
        }
    }
    match found {
        Some(p) => {
            let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            Source::File(p, mtime)
        }
        None => Source::Color(color.0, color.1, color.2),
    }
}

/// `SPI_GETDESKWALLPAPER` is empty when the desktop is a solid colour.
fn has_desktop_picture() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER};
    let mut buf = [0u16; 520];
    let ok = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, buf.as_mut_ptr().cast(), 0) };
    ok != 0 && buf[0] != 0
}

/// Decode a picture, scaled to cover WIDTH x HEIGHT and cropped to the centre.
pub fn load(path: &Path) -> windows::core::Result<SharedPixelBuffer<Rgba8Pixel>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
        let w: Vec<u16> = path.as_os_str().encode_wide_z();
        let dec = f.CreateDecoderFromFilename(PCWSTR(w.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let (mut sw, mut sh) = (0u32, 0u32);
        frame.GetSize(&mut sw, &mut sh)?;
        if sw == 0 || sh == 0 {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
        }
        let k = f64::max(WIDTH as f64 / sw as f64, HEIGHT as f64 / sh as f64);
        let tw = ((sw as f64 * k).ceil() as u32).max(WIDTH);
        let th = ((sh as f64 * k).ceil() as u32).max(HEIGHT);
        let scaler = f.CreateBitmapScaler()?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)?;
        let clip = f.CreateBitmapClipper()?;
        let rect = WICRect { X: ((tw - WIDTH) / 2) as i32, Y: ((th - HEIGHT) / 2) as i32, Width: WIDTH as i32, Height: HEIGHT as i32 };
        clip.Initialize(&scaler, &rect)?;
        let conv = f.CreateFormatConverter()?;
        conv.Initialize(&clip.cast::<IWICBitmapSource>()?, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(WIDTH, HEIGHT);
        let bytes = buf.make_mut_bytes();
        conv.CopyPixels(std::ptr::null(), WIDTH * 4, bytes)?;
        // the desktop has no transparency
        for px in bytes.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok(buf)
    }
}

trait WideZ {
    fn encode_wide_z(&self) -> Vec<u16>;
}
impl WideZ for std::ffi::OsStr {
    fn encode_wide_z(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(Some(0)).collect()
    }
}
