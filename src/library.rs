use std::{fs, path::PathBuf};

#[derive(Clone)]
pub struct Item { pub path: PathBuf, pub name: String, pub focus: f32, pub accent: u32 }

pub fn dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    for d in exe.ancestors().skip(1) {
        let l = d.join("library");
        if l.is_dir() { return l; }
    }
    let l = exe.parent().map(|p| p.join("library")).unwrap_or_default(); let _ = fs::create_dir_all(&l); l
}

pub fn is_picture(p: &std::path::Path) -> bool { matches!(p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp") }

pub fn crop(w: u32, h: u32, aw: u32, ah: u32) -> windows::Win32::Graphics::Imaging::WICRect {
    let (cw, ch) = if w as u64 * ah as u64 > h as u64 * aw as u64 { ((h as u64 * aw as u64 / ah as u64) as u32, h) } else { (w, (w as u64 * ah as u64 / aw as u64) as u32) };
    windows::Win32::Graphics::Imaging::WICRect { X: ((w - cw) / 2) as i32, Y: ((h - ch) / 2) as i32, Width: cw.max(1) as i32, Height: ch.max(1) as i32 }
}

pub fn load() -> Vec<Item> {
    let d = dir();
    let mut out: Vec<Item> = vec![];
    for line in fs::read_to_string(d.join("library.txt")).unwrap_or_default().lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let p: Vec<&str> = line.split('|').map(str::trim).collect();
        let path = d.join(p[0]);
        if path.is_file() {
            out.push(Item {
                path,
                name: p.get(1).unwrap_or(&p[0]).to_string(),
                focus: p.get(2).and_then(|f| f.parse().ok()).unwrap_or(0.5),
                accent: p.get(3).and_then(|c| u32::from_str_radix(c, 16).ok()).unwrap_or(0),
            });
        }
    }
    if let Ok(rd) = fs::read_dir(&d) {
        for e in rd.flatten() {
            let path = e.path();
            let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            let video = matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "wmv");
            let alone = is_picture(&path) && !["mp4", "mkv", "mov", "wmv"].iter().any(|e| path.with_extension(e).is_file());
            if (video || alone) && !out.iter().any(|i| i.path == path) {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().replace(['-', '_'], " ");
                out.push(Item { path, name, focus: 0.5, accent: 0 });
            }
        }
    }
    out
}

pub fn add() -> windows::core::Result<()> {
    use windows::{core::*, Win32::{System::Com::*, UI::Shell::{Common::COMDLG_FILTERSPEC, *}}};
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
        d.SetTitle(w!("Add a wallpaper"))?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Videos and pictures"), pszSpec: w!("*.mp4;*.mkv;*.mov;*.wmv;*.jpg;*.jpeg;*.png;*.webp;*.bmp") }])?;
        if d.Show(None).is_ok() {
            let r = d.GetResults()?;
            for i in 0..r.GetCount()? {
                let p = r.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?; let from = PathBuf::from(p.to_string().unwrap_or_default()); CoTaskMemFree(Some(p.0 as _));
                let Some(name) = from.file_name() else { continue };
                let (stem, ext) = (from.file_stem().unwrap_or_default().to_string_lossy().to_string(), from.extension().unwrap_or_default().to_string_lossy().to_string());
                let mut to = dir().join(name); let mut n = 2;
                while to.exists() && to != from { to = dir().join(format!("{stem} {n}.{ext}")); n += 1; }
                if to != from { if let Err(e) = fs::copy(&from, &to) { return Err(Error::new(windows::Win32::Foundation::E_FAIL, format!("That file couldn't be copied: {e}"))); } }
                let _ = set_current(&to);
            }
        }
        Ok(())
    }
}

pub fn colour(path: &std::path::Path) -> u32 {
    use windows::{core::*, Win32::{Foundation::SIZE, Graphics::{Gdi::*, Imaging::*}, System::Com::*, UI::Shell::*}};
    (|| -> Result<u32> { unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        let b = f.GetImage(SIZE { cx: 96, cy: 96 }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY)?;
        let src = wic.CreateBitmapFromHBITMAP(b, Default::default(), WICBitmapIgnoreAlpha); let _ = DeleteObject(b.into()); let src = src?;
        let c = wic.CreateFormatConverter()?; c.Initialize(&src, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0); c.GetSize(&mut w, &mut h)?; let mut px = vec![0u8; (w * h * 4) as usize]; c.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        let mut bins = [[0f32; 4]; 12];
        for p in px.chunks_exact(4) { let (r, g, b) = (p[2] as f32, p[1] as f32, p[0] as f32); let (hi, lo) = (r.max(g).max(b), r.min(g).min(b)); let d = hi - lo; if d < 24. { continue; }
            let hue = if hi == r { ((g - b) / d).rem_euclid(6.) } else if hi == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
            let v = d * hi / 65025.; let k = &mut bins[(hue * 2.) as usize % 12]; k[0] += r * v; k[1] += g * v; k[2] += b * v; k[3] += v; }
        let k = bins.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap(); if k[3] < (w * h) as f32 * 0.002 { return Ok(0x8FA3B8); }
        let c = [k[0] / k[3], k[1] / k[3], k[2] / k[3]]; let z = (200. / c.iter().cloned().fold(1., f32::max)).max(0.8);
        Ok(c.iter().fold(0, |a, x| a << 8 | (x * z).min(255.) as u32))
    } })().unwrap_or(0x8FA3B8)
}

pub fn current() -> Option<PathBuf> {
    let name = fs::read_to_string(dir().join("current.txt")).ok()?;
    let p = dir().join(name.trim());
    p.is_file().then_some(p)
}

pub fn set_current(p: &std::path::Path) -> std::io::Result<()> {
    fs::write(dir().join("current.txt"), p.file_name().unwrap_or_default().to_string_lossy().as_bytes())
}
