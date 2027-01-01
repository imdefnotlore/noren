use std::{path::Path, sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError}, time::Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn device() -> Result<ID3D11Device> {
    unsafe {
        let mut dev = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION,
            Some(&mut dev), None, None)?;
        let dev = dev.unwrap();
        let _ = dev.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        dev.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?;
        Ok(dev)
    }
}

pub fn texture(dev: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&d, None, Some(&mut t))?; }
    Ok(t.unwrap())
}

struct Frame { at: i64, media: i64, tex: ID3D11Texture2D, sub: u32, _keep: IMFSample }
struct Reader(IMFSourceReader);
// SAFETY: the device is multithread protected and each sample is used by one thread at a time.
unsafe impl Send for Frame {}
unsafe impl Send for Reader {}

struct Movie { rx: Receiver<Frame>, next: Option<Frame>, now: Option<Frame>, dead: bool, dev: ID3D11Device, pass: Option<(ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor, [u32; 4])>, size: (u32, u32), pos: f64, tick: Instant, rate: f64, on: bool, began: bool }
pub struct Video { movie: Option<Movie>, still: Option<(ID3D11Texture2D, Instant)>, redo: bool, pub interval_ms: u32 }

unsafe fn reader(dev: &ID3D11Device, path: &Path) -> Result<(Reader, (u32, u32))> {
    let (mut token, mut mgr) = (0u32, None);
    MFCreateDXGIDeviceManager(&mut token, &mut mgr)?; let mgr = mgr.unwrap(); mgr.ResetDevice(dev, token)?;
    let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32; let mut last = Error::empty();
    for convert in [false, true] {
        let mut a = None; MFCreateAttributes(&mut a, 3)?; let a = a.unwrap();
        a.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &mgr)?; a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        if convert { a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?; }
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &a)?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?; r.SetStreamSelection(v, true)?;
        let t = MFCreateMediaType()?; t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?; t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        match r.SetCurrentMediaType(v, None, &t) {
            Ok(()) => { let s = r.GetNativeMediaType(v, 0)?.GetUINT64(&MF_MT_FRAME_SIZE)?; return Ok((Reader(r), ((s >> 32) as u32, s as u32))); }
            Err(e) => last = e,
        }
    }
    Err(last)
}

unsafe fn read(r: Reader, tx: SyncSender<Frame>) -> Result<()> {
    let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let (mut base, mut end, mut got) = (0i64, 0i64, false);
    loop {
        let (mut fl, mut ts, mut s) = (0u32, 0i64, None);
        r.0.ReadSample(v, 0, None, Some(&mut fl), Some(&mut ts), Some(&mut s))?;
        if fl & MF_SOURCE_READERF_ERROR.0 as u32 != 0 { return Ok(()); }
        if let Some(s) = s {
            let long = s.GetSampleDuration().unwrap_or(333_333).clamp(40_000, 10_000_000);
            let b: IMFDXGIBuffer = s.GetBufferByIndex(0)?.cast()?;
            let mut tex: Option<ID3D11Texture2D> = None; b.GetResource(&ID3D11Texture2D::IID, &mut tex as *mut _ as _)?;
            let f = Frame { at: base + ts, media: ts, tex: tex.unwrap(), sub: b.GetSubresourceIndex()?, _keep: s };
            end = end.max(ts + long); got = true;
            if tx.send(f).is_err() { return Ok(()); }
        }
        if fl & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            if !got { return Ok(()); }
            base += end; end = 0; got = false;
            r.0.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0i64))?;
        }
    }
}

impl Movie {
    unsafe fn open(dev: &ID3D11Device, path: &Path) -> Result<Movie> {
        let (r, size) = reader(dev, path)?;
        let (tx, rx) = sync_channel(3);
        std::thread::spawn(move || { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); let _ = read(r, tx); });
        Ok(Movie { rx, next: None, now: None, dead: false, dev: dev.clone(), pass: None, size, pos: 0., tick: Instant::now(), rate: 1., on: true, began: false })
    }
    fn fill(&mut self) { if self.next.is_none() { match self.rx.try_recv() { Ok(f) => self.next = Some(f), Err(TryRecvError::Disconnected) => self.dead = true, _ => {} } } }
    fn step(&mut self) -> bool {
        let t = Instant::now(); if self.on && self.began { self.pos += (t - self.tick).as_secs_f64() * 1e7 * self.rate; } self.tick = t;
        let mut new = false; self.fill();
        while let Some(f) = &self.next {
            if self.began && !self.on { break; }
            if !self.began || (self.pos - f.at as f64).abs() > 2.5e6 { self.pos = f.at as f64; self.began = true; }
            if f.at as f64 > self.pos + 40_000. { break; }
            self.now = self.next.take(); new = true; self.fill();
        }
        new
    }
    fn due(&self) -> u32 { match &self.next { Some(f) => ((f.at as f64 - self.pos) / 1e4 / self.rate.max(0.05)).clamp(1., 200.) as u32, None => 4 } }
    unsafe fn show(&mut self, dst: &ID3D11Texture2D, w: u32, h: u32) -> Result<()> {
        let Some(f) = &self.now else { return Ok(()) };
        let vd: ID3D11VideoDevice = self.dev.cast()?; let vc: ID3D11VideoContext = self.dev.GetImmediateContext()?.cast()?;
        let mut d = D3D11_TEXTURE2D_DESC::default(); f.tex.GetDesc(&mut d); let key = [d.Width, d.Height, w, h];
        if self.pass.as_ref().map(|p| p.2) != Some(key) {
            let rate = DXGI_RATIONAL { Numerator: 30, Denominator: 1 };
            let e = vd.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC { InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, InputFrameRate: rate, InputWidth: d.Width, InputHeight: d.Height, OutputFrameRate: rate, OutputWidth: w, OutputHeight: h, Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL })?;
            let p = vd.CreateVideoProcessor(&e, 0)?;
            let c = crate::library::crop(self.size.0.min(d.Width), self.size.1.min(d.Height), w, h);
            vc.VideoProcessorSetStreamSourceRect(&p, 0, true, Some(&RECT { left: c.X, top: c.Y, right: c.X + c.Width, bottom: c.Y + c.Height }));
            let all = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            vc.VideoProcessorSetStreamDestRect(&p, 0, true, Some(&all)); vc.VideoProcessorSetOutputTargetRect(&p, true, Some(&all));
            vc.VideoProcessorSetStreamAutoProcessingMode(&p, 0, false);
            if let Ok(c1) = vc.cast::<ID3D11VideoContext1>() { c1.VideoProcessorSetStreamColorSpace1(&p, 0, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709); c1.VideoProcessorSetOutputColorSpace1(&p, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709); }
            self.pass = Some((e, p, key));
        }
        let (e, p, _) = self.pass.as_ref().unwrap();
        let (mut i, mut o) = (None, None);
        vd.CreateVideoProcessorInputView(&f.tex, e, &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: f.sub } } }, Some(&mut i))?;
        vd.CreateVideoProcessorOutputView(dst, e, &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() }, Some(&mut o))?;
        let mut st = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: std::mem::ManuallyDrop::new(i), ..Default::default() };
        let r = vc.VideoProcessorBlt(p, o.as_ref().unwrap(), 0, std::slice::from_ref(&st));
        std::mem::ManuallyDrop::drop(&mut st.pInputSurface); r
    }
}

unsafe fn picture(dev: &ID3D11Device, path: &Path) -> Result<ID3D11Texture2D> {
    let (w, h) = (GetSystemMetrics(SM_CXSCREEN) as u32, GetSystemMetrics(SM_CYSCREEN) as u32);
    let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let d = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
    let c = f.CreateFormatConverter()?; c.Initialize(&d, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
    let (mut iw, mut ih) = (0, 0); c.GetSize(&mut iw, &mut ih)?;
    let k = f.CreateBitmapClipper()?; k.Initialize(&c, &crate::library::crop(iw, ih, w, h))?;
    let z = f.CreateBitmapScaler()?; z.Initialize(&k, w, h, WICBitmapInterpolationModeFant)?;
    let mut b = vec![0u8; (w * h * 4) as usize]; z.CopyPixels(std::ptr::null(), w * 4, &mut b)?;
    for p in b.chunks_exact_mut(4) { p[3] = 255; }
    let t = texture(dev, w, h)?; dev.GetImmediateContext()?.UpdateSubresource(&t, 0, None, b.as_ptr() as _, w * 4, 0);
    Ok(t)
}

impl Video {
    pub fn open(dev: &ID3D11Device, path: &Path) -> Result<Video> {
        unsafe {
            if crate::library::is_picture(path) { return Ok(Video { movie: None, still: Some((picture(dev, path)?, Instant::now())), redo: true, interval_ms: 0 }); }
            Ok(Video { movie: Some(Movie::open(dev, path)?), still: None, redo: false, interval_ms: 4 })
        }
    }
    pub fn draw(&mut self, dst: &ID3D11Texture2D, w: u32, h: u32) -> Result<bool> {
        unsafe {
            if let Some((t, at)) = &mut self.still {
                if !self.redo && (self.interval_ms == 0 || at.elapsed().as_millis() < self.interval_ms as u128) { return Ok(false); }
                self.redo = false; *at = Instant::now();
                let mut a = D3D11_TEXTURE2D_DESC::default(); dst.GetDesc(&mut a); if (a.Width, a.Height) != (w, h) { return Ok(false); }
                dst.GetDevice()?.GetImmediateContext()?.CopyResource(dst, &*t); return Ok(true);
            }
            let Some(m) = &mut self.movie else { return Ok(false) };
            let new = m.step(); self.interval_ms = m.due();
            if !(new || self.redo && m.now.is_some()) { return Ok(false); }
            self.redo = false; m.show(dst, w, h)?;
            Ok(true)
        }
    }
    pub fn secs(&self) -> f64 { self.movie.as_ref().and_then(|m| m.now.as_ref()).map(|f| f.media as f64 / 1e7).unwrap_or(0.) }
    pub fn again(&mut self) { self.redo = true; }
    pub fn speed(&mut self, r: f64) { if let Some(m) = &mut self.movie { m.rate = r; } }
    pub fn pace(&mut self, ms: u32) { if self.still.is_some() { self.interval_ms = ms; } }
    pub fn failed(&self) -> bool { self.movie.as_ref().is_some_and(|m| m.dead && m.next.is_none()) }
    pub fn play(&mut self, on: bool) { if let Some(m) = &mut self.movie { m.on = on; m.tick = Instant::now(); } }
}
