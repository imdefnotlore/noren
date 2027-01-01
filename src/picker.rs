use crate::{library::{self, Item}, mask::Mask, music::{Music, Song}, scene::{measure, rect, rgb, Draw, Scene}, settings::{self, Look, Opt, ACCENTS, GROUPS}, video::{self, Video}};
use std::{cell::RefCell, time::Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::*;

const SKEW: f32 = 0.19;
const ROW: f32 = 42.;
const SHOW: usize = 7;
const SEG: PCWSTR = w!("Segoe UI Variable Text");

#[derive(Clone, Copy, PartialEq)]
struct Hit { opt: usize, value: Option<usize> }

struct App {
    items: Vec<Item>, opts: Vec<Opt>, vals: Vec<usize>, hits: Vec<Hit>,
    sel: usize, top: f32, typed: String, group: usize, slice: usize, slice_since: Instant, look: Look,
    mouse: (f32, f32), zones: Vec<(D2D_RECT_F, Do)>, quit: bool, asleep: bool, started: Instant,
}
#[derive(Clone, Copy, PartialEq)]
enum Do { Row(usize), Step(i32), Value(usize), Group(usize), Slab }

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

impl App {
    fn filter(&mut self) {
        let q = self.typed.to_lowercase();
        let parts: Vec<&str> = q.split_whitespace().collect();
        self.hits.clear();
        let fits = |t: &str| parts.iter().all(|p| t.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(p)));
        for (i, o) in self.opts.iter().enumerate() {
            if self.group != 0 && o.group != self.group { continue; }
            let head = format!("{} {} {}", o.label, o.words, GROUPS[o.group]).to_lowercase();
            if parts.is_empty() || fits(&head) { self.hits.push(Hit { opt: i, value: None }); }
            else { for (v, t) in o.values.iter().enumerate() { if fits(&format!("{head} {}", t.to_lowercase())) { self.hits.push(Hit { opt: i, value: Some(v) }); } } }
        }
        self.sel = 0; self.top = 0.;
    }
    fn hit(&self) -> Option<Hit> { self.hits.get(self.sel).copied() }
    fn id(&self) -> &'static str { self.hit().map(|h| self.opts[h.opt].id).unwrap_or("") }
    fn slicing(&self) -> bool { matches!(self.id(), "theme" | "wallpaper" | "add" | "") }
    fn apply(&mut self, opt: usize, v: usize) {
        let id = self.opts[opt].id;
        settings::set(id, v, &self.items);
        if id == "undo" || id == "theme" || id == "wallpaper" { self.reread(); } else { self.vals[opt] = v; }
        if id == "undo" { self.vals[opt] = v; }
        self.look = Look::load();
        self.to_current();
    }
    fn reread(&mut self) { self.vals = self.opts.iter().map(|o| settings::get(o.id, &self.items)).collect(); }
    fn to_current(&mut self) {
        if let Some(i) = self.opts.iter().position(|o| o.id == "wallpaper") { let v = self.vals[i]; if v != self.slice { self.slice = v; self.slice_since = Instant::now(); } }
    }
    fn step(&mut self, by: i32) {
        let Some(h) = self.hit() else { return };
        if h.value.is_some() { return self.enter(); }
        let n = self.opts[h.opt].values.len() as i32;
        if n > 0 { self.apply(h.opt, (self.vals[h.opt] as i32 + by).rem_euclid(n) as usize); }
    }
    fn enter(&mut self) {
        match self.hit() { Some(Hit { opt, value: Some(v) }) => self.apply(opt, v), Some(_) => self.step(1), None => {} }
    }
    fn go(&mut self, by: i32) {
        if self.hits.is_empty() { return; }
        self.sel = (self.sel as i32 + by).rem_euclid(self.hits.len() as i32) as usize; self.keep();
    }
    fn keep(&mut self) { let s = self.sel as f32; if s < self.top { self.top = s } if s > self.top + SHOW as f32 - 1. { self.top = s - SHOW as f32 + 1. } }
    fn click(&mut self, slice: Option<usize>) {
        let (x, y) = self.mouse;
        let z = self.zones.iter().rev().find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|z| z.1);
        match z {
            Some(Do::Row(i)) => { let was = self.sel == i; self.sel = i; if was || self.hits[i].value.is_some() { self.enter() } }
            Some(Do::Step(d)) => self.step(d),
            Some(Do::Value(v)) => if let Some(h) = self.hit() { self.apply(h.opt, v) },
            Some(Do::Group(g)) => { self.group = g; self.filter() }
            Some(Do::Slab) => {}
            None => match slice {
                Some(i) => if let Some(o) = self.opts.iter().position(|o| o.id == "wallpaper") {
                    if self.slice == i { self.quit = true } else { self.apply(o, i) } },
                None => self.quit = true,
            },
        }
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let done = APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return false };
        let Some(a) = a.as_mut() else { return false };
        match msg {
            WM_CHAR => match char::from_u32(w.0 as u32) {
                Some('\u{8}') => { if a.typed.pop().is_some() { a.filter() } }
                Some('\u{7f}') => { a.typed.clear(); a.filter() }
                Some(c) if !c.is_control() && a.typed.chars().count() < 28 => { if !(c == ' ' && a.typed.is_empty()) { a.typed.push(c); a.filter() } }
                _ => {}
            },
            WM_KEYDOWN => match VIRTUAL_KEY(w.0 as u16) {
                VK_ESCAPE => if a.typed.is_empty() { a.quit = true } else { a.typed.clear(); a.filter() },
                VK_DOWN => a.go(1), VK_UP => a.go(-1), VK_RIGHT => a.step(1), VK_LEFT => a.step(-1),
                VK_HOME => { a.sel = 0; a.keep() } VK_END => { a.sel = a.hits.len().saturating_sub(1); a.keep() }
                VK_RETURN => a.enter(),
                VK_TAB => { let n = GROUPS.len(); a.group = (a.group + if GetKeyState(VK_SHIFT.0 as i32) < 0 { n - 1 } else { 1 }) % n; a.filter() }
                _ => return false,
            },
            WM_MOUSEMOVE => { let s = scale(); a.mouse = ((l.0 as i16) as f32 / s, ((l.0 >> 16) as i16) as f32 / s) }
            WM_MOUSEWHEEL => { let d = (w.0 >> 16) as i16; let most = (a.hits.len() as f32 - SHOW as f32).max(0.); a.top = (a.top - d as f32 / 60.).clamp(0., most).round() }
            WM_LBUTTONUP => { let s = SLICE.get(); a.click(s) }
            WM_ACTIVATE if std::env::var_os("NOREN_STAY").is_none() && w.0 & 0xFFFF == 0 && a.started.elapsed().as_millis() > 600 => a.asleep = true,
            WM_CLOSE => a.quit = true,
            _ => return false,
        }
        true
    });
    if msg == WM_ERASEBKGND { return LRESULT(1); }
    if done { LRESULT(0) } else { DefWindowProcW(h, msg, w, l) }
}
thread_local!(static SLICE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) }; static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) });
fn scale() -> f32 { SCALE.get() }

unsafe fn still(d: &Draw, wic: &IWICImagingFactory, it: &Item) -> Option<ID2D1Bitmap1> {
    let src: IWICBitmapSource = match wic.CreateDecoderFromFilename(&HSTRING::from(it.path.with_extension("jpg").as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand) {
        Ok(dec) => dec.GetFrame(0).ok()?.cast().ok()?,
        Err(_) => { let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(it.path.as_os_str()), None).ok()?;
            let b = f.GetImage(SIZE { cx: 1152, cy: 720 }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY).ok()?;
            let r = wic.CreateBitmapFromHBITMAP(b, Default::default(), WICBitmapIgnoreAlpha).ok(); let _ = windows::Win32::Graphics::Gdi::DeleteObject(b.into()); r?.cast().ok()? }
    };
    let c = wic.CreateFormatConverter().ok()?;
    c.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom).ok()?;
    d.dc.CreateBitmapFromWicBitmap(&c, None).ok()
}

unsafe fn lens(d: &Draw, w: u32, h: u32, r: f32, rim: f32) -> Result<(ID2D1Bitmap1, ID2D1Bitmap1, f32)> {
    let sd = |x: f32, y: f32, w: f32, h: f32, r: f32| { let (qx, qy) = ((x - w / 2.).abs() - w / 2. + r, (y - h / 2.).abs() - h / 2. + r); let o = (qx.max(0.).powi(2) + qy.max(0.).powi(2)).sqrt() + qx.max(qy).min(0.) - r;
        let (nx, ny) = if qx > 0. && qy > 0. { let l = (qx * qx + qy * qy).sqrt().max(0.001); (qx / l, qy / l) } else if qx > qy { (1., 0.) } else { (0., 1.) };
        (o, nx * (x - w / 2.).signum(), ny * (y - h / 2.).signum()) };
    let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96., ..Default::default() };
    let mut m = vec![0u32; (w * h) as usize];
    for y in 0..h { for x in 0..w {
        let (o, nx, ny) = sd(x as f32 + 0.5, y as f32 + 0.5, w as f32, h as f32, r);
        let t = (1. + o / rim).clamp(0., 1.); let p = t * t * t;
        let (a, b) = ((0.5 - nx * p * 0.5) * 255., (0.5 - ny * p * 0.5) * 255.);
        m[(y * w + x) as usize] = 0xFF000080 | (a.round() as u32) << 16 | (b.round() as u32) << 8;
    } }
    let map = d.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(m.as_ptr() as _), w * 4, &props)?;
    let pad = 72.; let (sw, sh) = (((w as f32 + pad * 2.) / 4.) as u32, ((h as f32 + pad * 2.) / 4.) as u32);
    let mut s = vec![0u32; (sw * sh) as usize];
    for y in 0..sh { for x in 0..sw { let (o, _, _) = sd(x as f32 * 4. - pad, y as f32 * 4. - pad, w as f32, h as f32, r); let t = (1. - (o + 20.) / 84.).clamp(0., 1.); s[(y * sw + x) as usize] = ((t * t * 150.) as u32) << 24; } }
    Ok((map, d.dc.CreateBitmap(D2D_SIZE_U { width: sw, height: sh }, Some(s.as_ptr() as _), sw * 4, &props)?, pad))
}

fn ease(now: &mut f32, to: f32, dt: f32, speed: f32) { *now += (to - *now) * (1. - (-speed * dt).exp()); if (to - *now).abs() < 0.0005 { *now = to } }

pub fn run(shot: Option<Vec<String>>) -> Result<()> {
    unsafe {
        let t0 = Instant::now();
        if shot.is_none() { if let Ok(h) = FindWindowW(w!("NorenPanel"), None) { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); return Ok(()); } }
        let items = library::load();
        let opts = settings::all(&items);
        let vals: Vec<usize> = opts.iter().map(|o| settings::get(o.id, &items)).collect();
        let slice = opts.iter().position(|o| o.id == "wallpaper").map(|i| vals[i]).unwrap_or(0);
        let mut app = App { items, opts, vals, hits: vec![], sel: 0, top: 0., typed: String::new(), group: 0, slice, slice_since: Instant::now(), look: Look::load(), mouse: (-1., -1.), zones: vec![], quit: false, asleep: false, started: t0 };
        app.filter();
        let mut bare = false;
        if let Some(a) = &shot {
            for x in a.iter().skip(1) { match x.split_once('=') {
                Some(("row", v)) => { app.sel = v.parse().unwrap_or(0); app.keep() } Some(("slice", v)) => app.slice = v.parse().unwrap_or(0),
                Some((k, v)) => { let v = v.parse().unwrap_or(0); match k { "filter" => app.look.filter = v, "weather" => app.look.weather = v, "clock" => app.look.clock = v, "place" => app.look.place = v, "size" => app.look.size = v, "music" => app.look.music = v, "mplace" => app.look.mplace = v, "depth" => app.look.depth = v, "stats" => app.look.stats = v, "bare" => bare = v == 1, "group" => { app.group = v; app.filter() } _ => {} }
                    if let Some(i) = app.opts.iter().position(|o| o.id == k) { app.vals[i] = v } }
                None => { app.typed = x.clone(); app.filter() }
            } }
        }
        let inst = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("NorenPanel"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        let mut wa = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut _ as _), Default::default())?;
        let (w, h) = (wa.right - wa.left, wa.bottom - wa.top);
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("NorenPanel"), w!("Noren"), WS_POPUP, wa.left, wa.top, w, h, None, None, Some(inst), None)?;
        let s = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f32 / 96.;
        SCALE.set(s);
        let (lw, lh) = (w as f32 / s, h as f32 / s);

        let dev = video::device()?;
        let fac: IDXGIFactory2 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
        let sc = fac.CreateSwapChainForHwnd(&dev, hwnd, &DXGI_SWAP_CHAIN_DESC1 { Width: w as u32, Height: h as u32, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_IGNORE, ..Default::default() }, None, None)?;
        let d = Draw::new(&dev)?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let mut stills: Vec<Option<ID2D1Bitmap1>> = vec![None; app.items.len()];
        let (pw, ph) = (GetSystemMetrics(SM_CXSCREEN) as u32, GetSystemMetrics(SM_CYSCREEN) as u32);
        let (raw, stage, under) = (video::texture(&dev, pw, ph)?, video::texture(&dev, pw, ph)?, video::texture(&dev, w as u32, h as u32)?);
        let (raw_b, stage_t, stage_b) = (d.wrap(&raw, false)?, d.wrap(&stage, true)?, d.wrap(&stage, false)?);
        let (under_t, under_b) = (d.wrap(&under, true)?, d.wrap(&under, false)?);

        let (gw, gh) = (760f32.min(lw - 32.), 64. + ROW * SHOW as f32 + 52.);
        let (gx, gy) = ((lw - gw) / 2., lh - gh - 24.);
        let (gpw, gph) = ((gw * s).round() as u32, (gh * s).round() as u32);
        let (map, shade, pad) = lens(&d, gpw, gph, 30. * s, 30. * s)?;
        let crop = d.dc.CreateEffect(&CLSID_D2D1Crop)?;
        let blur = d.dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        let sat = d.dc.CreateEffect(&CLSID_D2D1Saturation)?;
        let bend = d.dc.CreateEffect(&CLSID_D2D1DisplacementMap)?;
        let calm = d.dc.CreateEffect(&CLSID_D2D1GammaTransfer)?;
        let mv = d.dc.CreateEffect(&CLSID_D2D12DAffineTransform)?;
        crop.SetInput(0, &under_b, true);
        let (px, py) = ((gx * s).round(), (gy * s).round());
        let num = |e: &ID2D1Effect, i: u32, v: f32| e.SetValue(i, D2D1_PROPERTY_TYPE_FLOAT, &v.to_ne_bytes());
        let m = 60. * s; let r4 = [px - m, py - m, px + gpw as f32 + m, py + gph as f32 + m];
        crop.SetValue(0, D2D1_PROPERTY_TYPE_VECTOR4, std::slice::from_raw_parts(r4.as_ptr() as *const u8, 16))?;
        blur.SetInput(0, &crop.GetOutput()?, true); num(&blur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, 5. * s)?;
        blur.SetValue(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &(D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0 as u32).to_ne_bytes())?;
        sat.SetInput(0, &blur.GetOutput()?, true); num(&sat, 0, 1.5)?;
        let shift = [1f32, 0., 0., 1., -px, -py];
        calm.SetInput(0, &sat.GetOutput()?, true);
        for ch in 0..3u32 { num(&calm, ch * 4, 0.62)?; num(&calm, ch * 4 + 1, 1.15)?; }
        mv.SetInput(0, &calm.GetOutput()?, true); mv.SetValue(D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX.0 as u32, D2D1_PROPERTY_TYPE_MATRIX_3X2, std::slice::from_raw_parts(shift.as_ptr() as *const u8, 24))?;
        bend.SetInput(0, &mv.GetOutput()?, true); bend.SetInput(1, &map, true); num(&bend, D2D1_DISPLACEMENTMAP_PROP_SCALE.0 as u32, 190. * s)?;
        let en = |v: D2D1_CHANNEL_SELECTOR| (v.0 as u32).to_ne_bytes();
        bend.SetValue(D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &en(D2D1_CHANNEL_SELECTOR_R))?;
        bend.SetValue(D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &en(D2D1_CHANNEL_SELECTOR_G))?;
        let body = d.f.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT { rect: rect(0., 0., gw, gh), radiusX: 30., radiusY: 30. })?;
        let stops = |a: &[(f32, u32, f32)], p0: (f32, f32), p1: (f32, f32)| -> Result<ID2D1LinearGradientBrush> {
            let g: Vec<_> = a.iter().map(|x| D2D1_GRADIENT_STOP { position: x.0, color: rgb(x.1, x.2) }).collect();
            let c = d.dc.cast::<ID2D1RenderTarget>()?.CreateGradientStopCollection(&g, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            d.dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: p0.0, Y: p0.1 }, endPoint: Vector2 { X: p1.0, Y: p1.1 } }, None, &c) };
        let edge = stops(&[(0., 0xFFFFFF, 0.85), (0.22, 0xFFFFFF, 0.22), (0.6, 0xFFFFFF, 0.06), (1., 0xFFFFFF, 0.5)], (0., 0.), (gw * 0.55, gh * 1.3))?;
        let gloss = stops(&[(0., 0xFFFFFF, 0.16), (0.28, 0xFFFFFF, 0.02), (1., 0xFFFFFF, 0.)], (0., 0.), (0., gh))?;
        let round = d.f.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, ..Default::default() }, None)?;

        let n = app.items.len().max(1);
        let mut weights = vec![1f32; n];
        let (mut full, mut rise, mut scroll, mut glow) = (if app.slicing() { 0. } else { 1f32 }, 0f32, app.top, app.sel as f32);
        let (mut scene, mut vid, mut live): (Scene, Option<(usize, Video)>, Option<usize>) = (Scene::new(), None, None);
        let mut masked: Option<usize> = None;
        if shot.is_some() { let m = Music::silent(); m.pretend(Song { title: "Test song with a fairly long name".into(), artist: "Test artist".into(), playing: true, at: 83., len: 214., seen: Some(Instant::now()), turn: 1, art: std::sync::Arc::new(std::fs::read(library::dir().join("cover.jpg")).unwrap_or_default()) }); scene.music = Some(m); }
        let mut last = Instant::now(); let mut first = true; let mut frames = 0;
        APP.set(Some(app));
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); }
            let mut guard = APP.with(|a| a.take()).unwrap();
            let a = &mut guard;
            if a.quit || a.asleep { return Ok(()); }
            let dt = last.elapsed().as_secs_f32().min(0.05); last = Instant::now();
            let quick = if first { 1e6 } else { 1. };
            a.slice = a.slice.min(n - 1);

            for i in [a.slice].into_iter().chain(0..a.items.len()) { if i < stills.len() && stills[i].is_none() { stills[i] = still(&d, &wic, &a.items[i]); if !first { break; } } }
            if !a.items.is_empty() && vid.as_ref().map(|v| v.0) != Some(a.slice) && (a.slice_since.elapsed().as_millis() > 160 || first) && !first { vid = Video::open(&dev, &a.items[a.slice].path).ok().map(|v| (a.slice, v)); live = None; }
            if let Some((i, v)) = &mut vid { if *i == a.slice && v.draw(&raw, pw, ph).unwrap_or(false) { live = Some(*i); } }
            let src = if live == Some(a.slice) { Some(&raw_b) } else { stills.get(a.slice).and_then(|x| x.as_ref()) };
            if let Some(src) = src {
                d.dc.SetTarget(&stage_t); d.dc.SetDpi(96., 96.); d.dc.BeginDraw();
                let need = a.look.clock > 0 && a.look.depth == 0;
                if !need { scene.mask = None; masked = None; } else if masked != Some(a.slice) { masked = Some(a.slice); scene.mask = a.items.get(a.slice).and_then(|i| Mask::open(&i.path)); }
                scene.secs = if live == Some(a.slice) { vid.as_ref().map(|v| v.1.secs()).unwrap_or(0.) } else { 2. };
                scene.compose(&d, src, &a.look, pw as f32, ph as f32)?;
                d.dc.EndDraw(None, None)?;
            }

            d.dc.SetTarget(&under_t); d.dc.BeginDraw(); d.dc.SetDpi(96. * s, 96. * s);
            d.dc.Clear(Some(&rgb(0, 1.)));
            ease(&mut full, if a.slicing() { 0. } else { 1. }, dt * quick, 9.);
            for (i, x) in weights.iter_mut().enumerate() { ease(x, if i == a.slice { 1. } else { 0. }, dt * if first { 0. } else { 1. }, 9.); }
            let lean = lh * SKEW; let gap = 5. * (1. - full);
            let thin = ((lw * 0.5) / n as f32).min(112.) * (1. - full);
            let sum: f32 = weights.iter().sum::<f32>().max(0.001);
            let free = lw + lean * (1. + full) - thin * n as f32;
            let mut x = -lean * 0.5 * (1. + full) ;
            let mut under_mouse = None;
            for i in 0..a.items.len() {
                let wd = thin + free * weights[i] / sum; let (x0, x1) = (x, x + wd - gap); x += wd;
                if wd < 1. { continue; }
                let at = |p: f32, y: f32| p + lean * 0.5 - (y / lh) * lean;
                let (mx, my) = a.mouse; if mx >= at(x0, my) && mx < at(x1, my) { under_mouse = Some(i); }
                let Some(pic) = (if i == a.slice && src.is_some() { Some(&stage_b) } else { stills[i].as_ref() }) else { continue };
                let g = d.f.CreatePathGeometry()?; let k = g.Open()?;
                k.BeginFigure(Vector2 { X: at(x0, 0.), Y: 0. }, D2D1_FIGURE_BEGIN_FILLED);
                k.AddLines(&[Vector2 { X: at(x1, 0.), Y: 0. }, Vector2 { X: at(x1, lh), Y: lh }, Vector2 { X: at(x0, lh), Y: lh }]);
                k.EndFigure(D2D1_FIGURE_END_CLOSED); k.Close()?;
                let sz = pic.GetSize();
                let left = (x0 - lean * 0.5).max(0.); let wide = ((x1 + lean * 0.5).min(lw) - left).max(1.);
                let z = (lh / sz.height).max(wide / sz.width);
                let iw = sz.width * z; let f = a.items[i].focus; let f = f + (0.5 - f) * full;
                let ox = (left + wide / 2. - f * iw).clamp((left + wide - iw).min(left), left);
                let b = d.dc.CreateBitmapBrush(pic, Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR }), None)?;
                b.SetTransform(&Matrix3x2 { M11: z, M12: 0., M21: 0., M22: z, M31: ox, M32: (lh - sz.height * z) * 0.3 });
                let hot = under_mouse == Some(i) && a.mouse.1 < gy;
                b.SetOpacity(0.42 + 0.58 * weights[i].max(if hot { 0.45 } else { 0. }));
                d.dc.FillGeometry(&g, &b, None);
            }
            if a.items.is_empty() {
                let (t, u) = (d.text("No wallpapers yet", w!("Segoe UI Variable Display"), 40., 600, DWRITE_FONT_STRETCH_NORMAL, -0.8)?, d.text("Press Enter to add a video or picture.", SEG, 17., 400, DWRITE_FONT_STRETCH_NORMAL, 0.)?);
                let y = gy * 0.42; d.put(&t, (lw - measure(&t).0) / 2., y, rgb(0xFFFFFF, 1.)); d.put(&u, (lw - measure(&u).0) / 2., y + 62., rgb(0xFFFFFF, 0.74));
            }
            SLICE.set(under_mouse);
            d.dc.EndDraw(None, None)?;

            let back: ID3D11Texture2D = sc.GetBuffer(0)?;
            let back_t = d.wrap(&back, true)?;
            ease(&mut rise, 1., dt * if first { 0. } else { 1. }, 11.);
            ease(&mut scroll, a.top, dt * quick, 18.); ease(&mut glow, a.sel as f32, dt * quick, 26.);
            d.dc.SetTarget(&back_t); d.dc.SetDpi(96., 96.); d.dc.BeginDraw();
            d.dc.DrawBitmap(&under_b, None, 1., D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            let drop = ((1. - rise) * 22. * s).round();
            let move_to = |x: f32, y: f32| Matrix3x2 { M11: 1., M12: 0., M21: 0., M22: 1., M31: x, M32: y };
            d.dc.DrawBitmap(&shade, Some(&rect(px - pad, py - pad + 14. * s + drop, gpw as f32 + pad * 2., gph as f32 + pad * 2.)), 1., D2D1_INTERPOLATION_MODE_LINEAR, None, None);
            d.dc.SetDpi(96. * s, 96. * s); d.dc.SetTransform(&move_to(gx, gy + drop / s));
            d.dc.PushLayer(&D2D1_LAYER_PARAMETERS1 { contentBounds: rect(0., 0., gw, gh), geometricMask: std::mem::ManuallyDrop::new(Some(body.cast()?)), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, maskTransform: Matrix3x2::identity(), opacity: 1., opacityBrush: std::mem::ManuallyDrop::new(None), layerOptions: D2D1_LAYER_OPTIONS1_NONE }, None);
            d.dc.SetUnitMode(D2D1_UNIT_MODE_PIXELS); d.dc.SetTransform(&move_to(px, py + drop));
            d.dc.DrawImage(&bend.GetOutput()?, None, Some(&rect(0., 0., gpw as f32, gph as f32)), D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            d.dc.SetUnitMode(D2D1_UNIT_MODE_DIPS); d.dc.SetTransform(&move_to(gx, gy + drop / s));
            d.br.SetColor(&rgb(0x08080A, 0.34)); d.dc.FillGeometry(&body, &d.br, None);
            d.dc.FillGeometry(&body, &gloss, None);
            a.zones.clear(); a.zones.push((rect(gx, gy, gw, gh), Do::Slab));
            let over = |r: D2D_RECT_F| { let (x, y) = (a.mouse.0 - gx, a.mouse.1 - gy); x >= r.left && x < r.right && y >= r.top && y < r.bottom };
            let norm = DWRITE_FONT_STRETCH_NORMAL;
            let pad_x = 28.;

            let typed = if a.typed.is_empty() { "Type what you want to change" } else { &a.typed };
            let l = d.text(typed, SEG, 19., 500, norm, 0.)?;
            d.put(&l, pad_x, 20., rgb(0xFFFFFF, if a.typed.is_empty() { 0.66 } else { 1. }));
            let cx = if a.typed.is_empty() { pad_x - 5. } else { pad_x + measure(&l).0 + 2. };
            if a.started.elapsed().as_millis() % 1060 < 620 || shot.is_some() { d.br.SetColor(&rgb(0xFFFFFF, 1.)); d.dc.FillRectangle(&rect(cx, 22., 2., 21.), &d.br); }

            let list = rect(0., 64., gw, ROW * SHOW as f32);
            d.dc.PushAxisAlignedClip(&list, D2D1_ANTIALIAS_MODE_ALIASED);
            if a.hits.is_empty() { let l = d.text("Nothing matches. Try \"rain\", \"taskbar\" or \"blue\".", SEG, 15., 400, norm, 0.)?; d.put(&l, pad_x, 64. + 11., rgb(0xFFFFFF, 0.8)); }
            else { let y = 64. + (glow - scroll) * ROW; let r = D2D1_ROUNDED_RECT { rect: rect(14., y + 1., gw - 28., ROW - 2.), radiusX: 14., radiusY: 14. };
                d.br.SetColor(&rgb(0xFFFFFF, 0.17)); d.dc.FillRoundedRectangle(&r, &d.br); d.br.SetColor(&rgb(0xFFFFFF, 0.2)); d.dc.DrawRoundedRectangle(&r, &d.br, 1., None); }
            for (i, ht) in a.hits.iter().enumerate() {
                let y = 64. + (i as f32 - scroll) * ROW;
                if y < 64. - ROW || y > 64. + ROW * SHOW as f32 { continue; }
                let o = &a.opts[ht.opt]; let on = i == a.sel; let zone = rect(14., y, gw - 28., ROW);
                if y > 64. - ROW * 0.5 && y < 64. + ROW * (SHOW as f32 - 0.5) { a.zones.push((rect(gx + 14., gy + y, gw - 28., ROW), Do::Row(i))); }
                if over(zone) && !on { d.br.SetColor(&rgb(0xFFFFFF, 0.07)); d.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(14., y + 1., gw - 28., ROW - 2.), radiusX: 14., radiusY: 14. }, &d.br); }
                let l = d.text(o.label, SEG, 15., if on { 600 } else { 400 }, norm, 0.)?;
                d.put(&l, pad_x, y + 10.5, rgb(0xFFFFFF, if on { 1. } else { 0.86 }));
                let now = ht.value.unwrap_or(a.vals[ht.opt]);
                let right = gw - pad_x;
                let text = o.values.get(now).map(|s| s.as_str()).unwrap_or("None yet");
                if o.id == "accent" && ht.value.is_none() && on {
                    for (k, c) in ACCENTS.iter().enumerate() {
                        let cx = right - 12. - (ACCENTS.len() - 1 - k) as f32 * 29.; let e = |r| D2D1_ELLIPSE { point: Vector2 { X: cx, Y: y + ROW / 2. }, radiusX: r, radiusY: r };
                        let col = if k == 0 { a.items.get(a.slice).map(|t| t.accent).unwrap_or(0x888888) } else { c.1 };
                        d.br.SetColor(&rgb(col, 1.)); d.dc.FillEllipse(&e(9.), &d.br);
                        d.br.SetColor(&rgb(0xFFFFFF, if k == now { 1. } else { 0.28 })); d.dc.DrawEllipse(&e(if k == now { 12. } else { 9. }), &d.br, if k == now { 2. } else { 1. }, None);
                        a.zones.push((rect(gx + cx - 14., gy + y, 29., ROW), Do::Value(k)));
                    }
                    let l = d.text(text, SEG, 15., 400, norm, 0.)?; d.put(&l, right - 12. * 29. - 18. - measure(&l).0, y + 10.5, rgb(0xFFFFFF, 0.86));
                    continue;
                }
                let l = d.text(text, SEG, 15., if on { 600 } else { 400 }, norm, 0.)?; let tw = measure(&l).0;
                let many = o.values.len() > 1 && ht.value.is_none();
                let tx = right - tw - if on && many { 26. } else { 0. };
                d.put(&l, tx, y + 10.5, rgb(0xFFFFFF, if on { 1. } else { 0.7 }));
                if on && many { for (cx, dir) in [(tx - 20., -1f32), (right - 6., 1.)] {
                    let z = rect(cx - 15., y, 30., ROW); d.br.SetColor(&rgb(0xFFFFFF, if over(z) { 1. } else { 0.72 }));
                    let c = y + ROW / 2.; let p = |dx: f32, dy: f32| Vector2 { X: cx + dx * dir, Y: c + dy };
                    d.dc.DrawLine(p(-2.5, -5.), p(2.5, 0.), &d.br, 1.8, &round); d.dc.DrawLine(p(2.5, 0.), p(-2.5, 5.), &d.br, 1.8, &round);
                    a.zones.push((rect(gx + z.left, gy + y, 30., ROW), Do::Step(dir as i32)));
                } }
            }
            d.dc.PopAxisAlignedClip();

            let mut tx = pad_x; let ty = 64. + ROW * SHOW as f32 + 14.;
            for (i, g) in GROUPS.iter().enumerate() {
                let l = d.text(g, SEG, 13.5, if i == a.group { 600 } else { 400 }, norm, 0.)?; let tw = measure(&l).0;
                let z = rect(tx - 9., ty - 6., tw + 18., 31.);
                d.put(&l, tx, ty, rgb(0xFFFFFF, if i == a.group || over(z) { 1. } else { 0.66 }));
                if i == a.group { d.br.SetColor(&rgb(0xFFFFFF, 0.95)); d.dc.FillRectangle(&rect(tx, ty + 21., tw, 2.), &d.br); }
                a.zones.push((rect(gx + z.left, gy + z.top, tw + 18., 31.), Do::Group(i))); tx += tw + 24.;
            }
            let l = d.text("Esc closes", SEG, 13.5, 400, norm, 0.)?; d.put(&l, gw - pad_x - measure(&l).0, ty, rgb(0xFFFFFF, 0.66));
            d.dc.PopLayer();
            d.dc.DrawGeometry(&body, &edge, 1.4, None);
            d.dc.SetTransform(&Matrix3x2::identity());
            d.dc.EndDraw(None, None)?;
            d.dc.SetTarget(None);

            frames += 1;
            if let Some(args) = &shot {
                if frames > 90 || (frames > 30 && t0.elapsed().as_secs() > 6) { save(&wic, &dev, if bare { &stage } else { &back }, std::path::Path::new(&args[0]))?; return Ok(()); }
                std::thread::sleep(std::time::Duration::from_millis(12));
                first = false; APP.set(Some(guard)); continue;
            }
            sc.Present(1, DXGI_PRESENT(0)).ok()?;
            if first {
                first = false; let _ = ShowWindow(hwnd, SW_SHOW); let _ = SetForegroundWindow(hwnd);
                if std::env::var_os("NOREN_TIME").is_some() { let _ = std::fs::write(library::dir().join("open-time.txt"), format!("{} ms", t0.elapsed().as_millis())); }
                if FindWindowW(w!("NorenPlayer"), None).is_err() { if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).spawn(); } }
            }
            APP.set(Some(guard));
        }
    }
}

unsafe fn save(wic: &IWICImagingFactory, dev: &ID3D11Device, t: &ID3D11Texture2D, path: &std::path::Path) -> Result<()> {
    let mut ds = D3D11_TEXTURE2D_DESC::default(); t.GetDesc(&mut ds);
    let (w, h) = (ds.Width, ds.Height);
    ds.Usage = D3D11_USAGE_STAGING; ds.BindFlags = 0; ds.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32; ds.MiscFlags = 0;
    let mut c = None; dev.CreateTexture2D(&ds, None, Some(&mut c))?; let c = c.unwrap();
    let ctx = dev.GetImmediateContext()?; ctx.CopyResource(&c, t);
    let mut m = D3D11_MAPPED_SUBRESOURCE::default(); ctx.Map(&c, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    let st = wic.CreateStream()?; st.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
    let e = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?; e.Initialize(&st, WICBitmapEncoderNoCache)?;
    let (mut f, mut p) = (None, None); e.CreateNewFrame(&mut f, &mut p)?; let f = f.unwrap(); f.Initialize(None)?; f.SetSize(w, h)?;
    let mut fmt = GUID_WICPixelFormat32bppBGR; f.SetPixelFormat(&mut fmt)?;
    let bytes = std::slice::from_raw_parts(m.pData as *const u8, (m.RowPitch * h) as usize);
    let b = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, m.RowPitch, bytes)?;
    f.WriteSource(&b, std::ptr::null())?; f.Commit()?; e.Commit()?; ctx.Unmap(&c, 0);
    Ok(())
}
