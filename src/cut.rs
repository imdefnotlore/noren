use crate::library;
use std::{fs, io::Write, path::{Path, PathBuf}};
use windows::core::*;
use windows::AI::MachineLearning::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

const N: usize = 1024;
const W: usize = 480;
const H: usize = 300;

pub fn model() -> Option<PathBuf> { let p = library::dir().parent()?.join("model").join("isnet-anime.onnx"); p.is_file().then_some(p) }
pub fn wanted(p: &Path) -> bool { !p.with_extension("mask").is_file() && model().is_some() }

struct Net { s: LearningModelSession, i: HSTRING, o: HSTRING, x: Vec<f32>, y: Vec<f32> }
impl Net {
    fn open(kind: LearningModelDeviceKind) -> Result<Net> {
        let p = model().ok_or_else(Error::empty)?;
        let m = LearningModel::LoadFromFilePath(&HSTRING::from(p.as_os_str()))?;
        let s = LearningModelSession::CreateFromModelOnDevice(&m, &LearningModelDevice::Create(kind)?)?;
        Ok(Net { i: m.InputFeatures()?.GetAt(0)?.Name()?, o: m.OutputFeatures()?.GetAt(0)?.Name()?, s, x: vec![0.; 3 * N * N], y: vec![0.; N * N] })
    }
    fn run(&mut self, px: &[u8], flip: bool) -> Result<Vec<f32>> {
        let lut: Vec<f32> = (0..256).map(|v| { let v = v as f32 / 255.; if flip { 1. - v.sqrt() } else { v } }).collect();
        for c in 0..3 { let mean = [0.485, 0.456, 0.406][c]; for (d, p) in self.x[c * N * N..(c + 1) * N * N].iter_mut().zip(px.chunks_exact(4)) { *d = lut[p[2 - c] as usize] - mean; } }
        let t = TensorFloat::CreateFromShapeArrayAndDataArray(&[1, 3, N as i64, N as i64], &self.x)?;
        let b = LearningModelBinding::CreateFromSession(&self.s)?;
        b.Bind(&self.i, &t)?;
        let r = self.s.Evaluate(&b, h!(""))?;
        let o: TensorFloat = r.Outputs()?.Lookup(&self.o)?.cast()?;
        o.GetAsVectorView()?.GetMany(0, &mut self.y)?;
        let mut m = vec![0f32; W * H];
        for y in 0..H { let (a, b) = (y * N / H, ((y + 1) * N / H).max(y * N / H + 1)); for x in 0..W { let (c, d) = (x * N / W, ((x + 1) * N / W).max(x * N / W + 1));
            let mut s = 0.; for v in a..b { for u in c..d { s += self.y[v * N + u]; } } m[y * W + x] = (s / ((b - a) * (d - c)) as f32).clamp(0., 1.); } }
        Ok(m)
    }
}

unsafe fn frames(path: &Path, fps: f64, mut f: impl FnMut(&[u8]) -> Result<bool>) -> Result<()> {
    if library::is_picture(path) {
        let w: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let d = w.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let c = w.CreateFormatConverter()?; c.Initialize(&d, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
        let (mut iw, mut ih) = (0, 0); c.GetSize(&mut iw, &mut ih)?;
        let k = w.CreateBitmapClipper()?; k.Initialize(&c, &library::crop(iw, ih, 16, 10))?;
        let z = w.CreateBitmapScaler()?; z.Initialize(&k, N as u32, N as u32, WICBitmapInterpolationModeFant)?;
        let mut b = vec![0u8; N * N * 4]; z.CopyPixels(std::ptr::null(), N as u32 * 4, &mut b)?;
        f(&b)?; return Ok(());
    }
    let mut a = None; MFCreateAttributes(&mut a, 1)?; let a = a.unwrap();
    a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
    let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &a)?;
    let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?; r.SetStreamSelection(v, true)?;
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?; t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
    r.SetCurrentMediaType(v, None, &t)?;
    let size = r.GetCurrentMediaType(v)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
    let (iw, ih) = ((size >> 32) as u32, size as u32);
    let stride = r.GetCurrentMediaType(v)?.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(iw as i32 * 4);
    let k = library::crop(iw, ih, 16, 10);
    let (mut next, mut b) = (0f64, vec![0u8; N * N * 4]);
    loop {
        let (mut fl, mut ts, mut s) = (0u32, 0i64, None);
        r.ReadSample(v, 0, None, Some(&mut fl), Some(&mut ts), Some(&mut s))?;
        if fl & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 { return Ok(()); }
        let Some(s) = s else { continue };
        if (ts as f64) / 1e7 + 0.002 < next { continue; }
        next += 1. / fps;
        let buf = s.ConvertToContiguousBuffer()?; let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
        buf.Lock(&mut p, None, Some(&mut len))?;
        let src = std::slice::from_raw_parts(p, len as usize); let st = stride.unsigned_abs() as usize;
        for y in 0..N { let sy = k.Y as usize + y * k.Height as usize / N; let row = if stride < 0 { ih as usize - 1 - sy } else { sy } * st;
            for x in 0..N { let q = row + (k.X as usize + x * k.Width as usize / N) * 4; if q + 4 <= src.len() { let o = (y * N + x) * 4; b[o..o + 4].copy_from_slice(&src[q..q + 4]); } } }
        buf.Unlock()?;
        if !f(&b)? { return Ok(()); }
    }
}

fn pack(m: &[f32], out: &mut Vec<u8>) {
    let q = |v: f32| ((v * 15.).round() as u8).min(15) * 17;
    let (mut v, mut n) = (q(m[0]), 0u8);
    for &x in m { let x = q(x); if x == v && n < 255 { n += 1 } else { out.extend([n, v]); v = x; n = 1 } }
    out.extend([n, v]);
}

pub fn run(path: PathBuf) -> Result<()> {
    unsafe {
        let Ok(lock) = CreateMutexW(None, false, w!("Local\\NorenCut")) else { return Ok(()) };
        WaitForSingleObject(lock, 3_600_000);
        if path.with_extension("mask").is_file() { return Ok(()); }
        let _ = SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS);
        let t0 = std::time::Instant::now();
        let (mut net, on) = match Net::open(LearningModelDeviceKind::DirectXHighPerformance) { Ok(n) => (n, "graphics"), Err(_) => (Net::open(LearningModelDeviceKind::Cpu)?, "processor") };
        let mut few = vec![]; frames(&path, 0.7, |p| { few.push(p.to_vec()); Ok(few.len() < 3) })?;
        let mut cover = [0f32; 2];
        for (i, flip) in [false, true].into_iter().enumerate() { for p in &few { cover[i] += net.run(p, flip)?.iter().filter(|v| **v > 0.5).count() as f32 / (W * H * few.len()) as f32; } if cover[0] > 0.02 { break; } }
        let flip = cover[0] <= 0.02; let good = if flip { (0.04..0.75).contains(&cover[1]) } else { cover[0] < 0.95 };
        let (lo, sp) = if flip { (0.5, 0.4) } else { (0.28, 0.42) };
        let mut ms: Vec<Vec<f32>> = vec![]; let mut fps = 10f64;
        if !good { ms.push(vec![0.; W * H]); }
        else {
            if length(&path) > 30. { fps = 5.; }
            frames(&path, fps, |p| { let mut m = net.run(p, flip)?; for v in &mut m { let t = ((*v - lo) / sp).clamp(0., 1.); *v = t * t * (3. - 2. * t); } ms.push(m); Ok(ms.len() < 3000) })?;
        }
        let n = ms.len(); let (mut data, mut off) = (vec![], vec![0u32]);
        for i in 0..n { let (a, b, c) = (&ms[(i + n - 1) % n], &ms[i], &ms[(i + 1) % n]); let m: Vec<f32> = (0..W * H).map(|k| a[k] * 0.25 + b[k] * 0.5 + c[k] * 0.25).collect(); pack(&m, &mut data); off.push(data.len() as u32); }
        let tmp = path.with_extension("mask-tmp");
        let save = || -> std::io::Result<()> { let mut f = fs::File::create(&tmp)?; f.write_all(b"NMSK")?; f.write_all(&(W as u16).to_le_bytes())?; f.write_all(&(H as u16).to_le_bytes())?; f.write_all(&(fps as f32).to_le_bytes())?; f.write_all(&(n as u32).to_le_bytes())?;
            for o in &off { f.write_all(&o.to_le_bytes())?; } f.write_all(&data)?; drop(f); fs::rename(&tmp, path.with_extension("mask")) };
        let ok = save().is_ok();
        if std::env::var_os("NOREN_TIME").is_some() { let _ = fs::write(library::dir().join("cut-log.txt"), format!("{} on {on}: {n} frames, flip {flip}, cover {cover:?}, {:.1}s, saved {ok}\n", path.display(), t0.elapsed().as_secs_f32())); }
        crate::player::tell(crate::player::WM_LOOK);
        Ok(())
    }
}

unsafe fn length(p: &Path) -> f64 {
    (|| -> Result<f64> { let r = MFCreateSourceReaderFromURL(&HSTRING::from(p.as_os_str()), None)?; let v = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?; Ok(windows::Win32::System::Com::StructuredStorage::PropVariantToUInt64(&v)? as f64 / 1e7) })().unwrap_or(0.)
}
