use crate::{mask::Mask, music::{Music, Press, Song}, settings::Look};
use std::{f32::consts::TAU, time::{Duration, Instant}};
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
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::GetSystemTimes;
use windows_numerics::*;

pub fn rgb(c: u32, a: f32) -> D2D1_COLOR_F { D2D1_COLOR_F { r: (c >> 16 & 255) as f32 / 255., g: (c >> 8 & 255) as f32 / 255., b: (c & 255) as f32 / 255., a } }
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F { D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h } }

pub struct Draw { pub dc: ID2D1DeviceContext, pub f: ID2D1Factory1, pub dw: IDWriteFactory, pub br: ID2D1SolidColorBrush }
impl Draw {
    pub fn new(dev: &ID3D11Device) -> Result<Draw> {
        unsafe {
            let f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d = f.CreateDevice(&dev.cast::<IDXGIDevice>()?)?;
            let dc = d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let br = dc.CreateSolidColorBrush(&rgb(0xFFFFFF, 1.), None)?;
            Ok(Draw { dc, f, dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?, br })
        }
    }
    pub fn wrap(&self, t: &ID3D11Texture2D, target: bool) -> Result<ID2D1Bitmap1> {
        unsafe {
            let p = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96., dpiY: 96.,
                bitmapOptions: if target { D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW } else { D2D1_BITMAP_OPTIONS_NONE }, ..Default::default() };
            self.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>()?, Some(&p))
        }
    }
    pub fn text(&self, s: &str, font: PCWSTR, size: f32, weight: i32, stretch: DWRITE_FONT_STRETCH, track: f32) -> Result<IDWriteTextLayout> {
        unsafe {
            let fm = self.dw.CreateTextFormat(font, None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, stretch, size, w!("en-GB"))?;
            fm.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let u: Vec<u16> = s.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&u, &fm, 4000., 1000.)?;
            if track != 0. { l.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0., track, 0., DWRITE_TEXT_RANGE { startPosition: 0, length: u.len() as u32 })?; }
            Ok(l)
        }
    }
    pub fn put(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: D2D1_COLOR_F) { unsafe { self.br.SetColor(&c); self.dc.DrawTextLayout(Vector2 { X: x, Y: y }, l, &self.br, D2D1_DRAW_TEXT_OPTIONS_NONE); } }
}
pub fn measure(l: &IDWriteTextLayout) -> (f32, f32) { unsafe { let mut m = DWRITE_TEXT_METRICS::default(); let _ = l.GetMetrics(&mut m); (m.widthIncludingTrailingWhitespace, m.height) } }

#[derive(Clone, Copy)]
struct Bit { x: f32, y: f32, z: f32, s: f32 }
pub struct Scene { bits: Vec<Bit>, kind: usize, last: Instant, t: f32, cm: Option<(usize, ID2D1Effect)>, pub music: Option<Music>, pub mask: Option<Mask>, behind: bool, pub secs: f64, art: Option<(u32, Option<ID2D1Bitmap1>, u32)>, keys: [D2D_RECT_F; 3], cpu: (u64, u64), stats: String, looked: Option<Instant> }

fn rnd(s: &mut u32) -> f32 { *s ^= *s << 13; *s ^= *s >> 17; *s ^= *s << 5; (*s % 10000) as f32 / 10000. }

fn grade(i: usize) -> [f32; 20] {
    let sat = |s: f32, r: f32, g: f32, b: f32, o: f32| { let (lr, lg, lb) = (0.2126 * (1. - s), 0.7152 * (1. - s), 0.0722 * (1. - s));
        [(lr + s) * r, lr * g, lr * b, 0., lg * r, (lg + s) * g, lg * b, 0., lb * r, lb * g, (lb + s) * b, 0., 0., 0., 0., 1., o, o, o, 0.] };
    match i { 1 => sat(0., 1.15, 1.15, 1.15, -0.04), 2 => sat(0.9, 0.55, 0.55, 0.55, 0.), 3 => sat(0.9, 1.12, 0.98, 0.8, 0.), 4 => sat(0.75, 0.8, 0.98, 1.15, 0.),
        5 => sat(0., 1.25, 0.12, 0.17, 0.), 6 => sat(0.55, 0.88, 0.88, 0.9, 0.06), _ => sat(1.45, 1.05, 1.05, 1.05, -0.02) }
}

const KANJI: [&str; 10] = ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
struct Cell { left: f32, right: f32, top: f32, bottom: f32 }

unsafe fn face(d: &Draw, style: usize, hour: u16, minute: u16, k: f32) -> Result<Vec<(IDWriteTextLayout, f32, f32)>> {
    let (bahn, seg) = (w!("Bahnschrift"), w!("Segoe UI Variable Display"));
    let (cond, norm) = (DWRITE_FONT_STRETCH_CONDENSED, DWRITE_FONT_STRETCH_NORMAL);
    let (hh, mm) = (format!("{hour:02}"), format!("{minute:02}"));
    let mut rows = vec![];
    match style {
        1 => rows.push((d.text(&format!("{hh}:{mm}"), bahn, 210. * k, 700, cond, -4. * k)?, 0.8, 0.21)),
        2 => for s in [&hh, &mm] { rows.push((d.text(s, bahn, 250. * k, 700, cond, -4. * k)?, 0.74, 0.)); },
        3 => rows.push((d.text(&format!("{hh}:{mm}"), seg, 150. * k, 250, norm, -3. * k)?, 0.92, 0.)),
        4 => for s in words(hour, minute) { rows.push((d.text(&s, seg, 88. * k, 600, norm, -2.5 * k)?, 0.82, 0.)); },
        5 => for s in [format!("{}時", kanji(hour)), format!("{}分", kanji(minute))] { rows.push((d.text(&s, w!("Yu Gothic"), 104. * k, 700, norm, 4. * k)?, 0.72, 0.)); },
        _ => {}
    }
    Ok(rows)
}
fn row_sizes(rows: &[(IDWriteTextLayout, f32, f32)]) -> Vec<(f32, f32)> { rows.iter().map(|r| { let (a, b) = measure(&r.0); (a, b * r.1) }).collect() }
unsafe fn cells(l: &IDWriteTextLayout) -> Vec<Cell> {
    let size = l.cast::<IDWriteTextFormat>().map(|f| f.GetFontSize()).unwrap_or(0.);
    let mut line = [DWRITE_LINE_METRICS::default()]; let mut lines = 0; let _ = l.GetLineMetrics(Some(&mut line), &mut lines);
    let base = line[0].baseline;
    let mut out = vec![];
    for i in 0..line[0].length {
        let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
        if l.HitTestTextPosition(i, false, &mut x, &mut y, &mut m).is_ok() && m.width > size * 0.3 { out.push(Cell { left: m.left + m.width * 0.05, right: m.left + m.width * 0.95, top: base - size * 0.72, bottom: base }); }
    }
    out
}
fn kanji(n: u16) -> String { let (t, o) = (n as usize / 10, n as usize % 10); let mut s = String::new(); if t > 1 { s += KANJI[t]; } if t > 0 { s += "十"; } if o > 0 || t == 0 { s += KANJI[o]; } s }
fn words(h: u16, m: u16) -> [String; 2] {
    const N: [&str; 30] = ["", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "quarter", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "twenty-one", "twenty-two", "twenty-three", "twenty-four", "twenty-five", "twenty-six", "twenty-seven", "twenty-eight", "twenty-nine"];
    let hour = |h: u16| N[match h % 12 { 0 => 12, x => x } as usize].to_string();
    match m { 0 => [hour(h), "o'clock".into()], 30 => ["half past".into(), hour(h)], 1..=29 => [format!("{} past", N[m as usize]), hour(h)], _ => [format!("{} to", N[60 - m as usize]), hour(h + 1)] }
}

fn music_box(look: &Look, w: f32, h: f32) -> D2D_RECT_F {
    let k = h / 1200.; let m = 88. * k;
    let (bw, bh) = match look.music { 1 => (520. * k, 168. * k), 2 => (340. * k, 520. * k), 3 => (330. * k, 452. * k), _ => (620. * k, 74. * k) };
    let low = h - m - bh;
    let (x, y) = match look.mplace { 0 => (m, low), 1 => ((w - bw) / 2., low), 2 => (w - m - bw, low), 3 => (m, m), 4 => (w - m - bw, m), _ => ((w - bw) / 2., (h - bh) / 2.) };
    rect(x, y, bw, bh)
}

impl Scene {
    pub fn new() -> Scene { Scene { bits: vec![], kind: 0, last: Instant::now(), t: 0., cm: None, music: None, mask: None, behind: false, secs: 0., art: None, keys: Default::default(), cpu: (0, 0), stats: String::new(), looked: None } }

    pub fn compose(&mut self, d: &Draw, src: &ID2D1Bitmap1, look: &Look, w: f32, h: f32) -> Result<()> {
        unsafe {
            let dt = self.last.elapsed().as_secs_f32().min(0.1); self.last = Instant::now(); self.t += dt;
            self.picture(d, src, look.filter, w, h)?;
            if look.widgets() { self.widgets(d, look, w, h)?; }
            if look.clock > 0 && look.depth == 0 && self.behind { if let Some(m) = &mut self.mask {
                let pic = m.get(&d.dc, self.secs)?; let z = pic.GetSize();
                let b = d.dc.CreateBitmapBrush(&pic, Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR }), None)?;
                b.SetTransform(&Matrix3x2 { M11: w / z.width, M12: 0., M21: 0., M22: h / z.height, M31: 0., M32: 0. });
                let p = D2D1_LAYER_PARAMETERS1 { contentBounds: rect(0., 0., w, h), maskTransform: Matrix3x2::identity(), opacity: 1., opacityBrush: std::mem::ManuallyDrop::new(Some(b.cast()?)), ..Default::default() };
                d.dc.PushLayer(&p, None);
                let drew = self.picture(d, src, look.filter, w, h);
                d.dc.PopLayer(); let _ = std::mem::ManuallyDrop::into_inner(p.opacityBrush); drew?;
            } }
            self.weather(d, look.weather, w, h, dt);
            if look.music > 0 { self.player(d, look, w, h)?; } else if self.music.is_some() { self.music = None; self.art = None; }
            Ok(())
        }
    }

    unsafe fn picture(&mut self, d: &Draw, src: &ID2D1Bitmap1, filter: usize, w: f32, h: f32) -> Result<()> {
        if filter == 0 { d.dc.DrawBitmap(src, Some(&rect(0., 0., w, h)), 1., D2D1_INTERPOLATION_MODE_LINEAR, None, None); return Ok(()); }
        if self.cm.as_ref().map(|c| c.0) != Some(filter) {
            let e = d.dc.CreateEffect(&CLSID_D2D1ColorMatrix)?;
            let m = grade(filter);
            e.SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32, D2D1_PROPERTY_TYPE_MATRIX_5X4, std::slice::from_raw_parts(m.as_ptr() as *const u8, 80))?;
            e.SetValue(D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT.0 as u32, D2D1_PROPERTY_TYPE_BOOL, &1u32.to_ne_bytes())?;
            self.cm = Some((filter, e));
        }
        let e = &self.cm.as_ref().unwrap().1;
        e.SetInput(0, src, true);
        let s = src.GetSize();
        d.dc.SetTransform(&Matrix3x2 { M11: w / s.width, M12: 0., M21: 0., M22: h / s.height, M31: 0., M32: 0. });
        d.dc.DrawImage(&e.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        d.dc.SetTransform(&Matrix3x2::identity());
        Ok(())
    }

    pub fn poke(&mut self, x: f32, y: f32) {
        if let (Some(m), Some(i)) = (&self.music, self.keys.iter().position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)) { m.press([Press::Back, Press::Toggle, Press::Skip][i]); }
    }

    unsafe fn cover(&mut self, d: &Draw, s: &Song) -> (Option<ID2D1Bitmap1>, u32) {
        if self.art.as_ref().map(|a| a.0) != Some(s.turn) {
            let made = (|| -> Result<(ID2D1Bitmap1, u32)> {
                let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let st = wic.CreateStream()?; st.InitializeFromMemory(&s.art)?;
                let f = wic.CreateDecoderFromStream(&st, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?.GetFrame(0)?;
                let (mut fw, mut fh) = (0, 0); f.GetSize(&mut fw, &mut fh)?; let side = fw.min(fh).max(1);
                let cut = wic.CreateBitmapClipper()?; cut.Initialize(&f, &WICRect { X: ((fw - side) / 2) as i32, Y: ((fh - side) / 2) as i32, Width: side as i32, Height: side as i32 })?;
                let n = side.min(480); let z = wic.CreateBitmapScaler()?; z.Initialize(&cut, n, n, WICBitmapInterpolationModeFant)?;
                let c = wic.CreateFormatConverter()?; c.Initialize(&z, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
                let mut px = vec![0u8; (n * n * 4) as usize]; c.CopyPixels(std::ptr::null(), n * 4, &mut px)?;
                let mut sum = [0f32; 3]; let mut all = 0.001;
                for p in px.chunks_exact(4).step_by(37) { let (hi, lo) = (p[0].max(p[1]).max(p[2]) as f32, p[0].min(p[1]).min(p[2]) as f32); let v = (hi - lo) * hi / 255. + 0.5; for i in 0..3 { sum[i] += p[2 - i] as f32 * v; } all += v; }
                let c3 = sum.map(|x| x / all); let hi = c3.iter().cloned().fold(1., f32::max); let k = (215. / hi).max(1.);
                let col = c3.iter().fold(0u32, |a, x| a << 8 | (x * k).min(255.) as u32);
                let b = d.dc.CreateBitmap(D2D_SIZE_U { width: n, height: n }, Some(px.as_ptr() as _), n * 4, &D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96., ..Default::default() })?;
                Ok((b, col))
            })();
            self.art = Some(match made { Ok((b, c)) => (s.turn, Some(b), c), Err(_) => (s.turn, None, 0xD8D8D8) });
        }
        self.art.as_ref().map(|a| (a.1.clone(), a.2)).unwrap()
    }

    unsafe fn player(&mut self, d: &Draw, look: &Look, w: f32, h: f32) -> Result<()> {
        let s = self.music.get_or_insert_with(Music::listen).song();
        self.keys = Default::default();
        if s.title.is_empty() { return Ok(()); }
        let k = h / 1200.; let (art, col) = self.cover(d, &s);
        let seg = w!("Segoe UI Variable Display"); let norm = DWRITE_FONT_STRETCH_NORMAL;
        let fit = |t: &str, size: f32, weight: i32, max: f32| -> Result<IDWriteTextLayout> { let l = d.text(t, seg, size, weight, norm, 0.)?; l.SetMaxWidth(max)?;
            l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &d.dw.CreateEllipsisTrimmingSign(&l)?)?; Ok(l) };
        let bx = music_box(look, w, h); let (x, y, bw, bh) = (bx.left, bx.top, bx.right - bx.left, bx.bottom - bx.top);
        let fill = |r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F| { d.br.SetColor(&c); d.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &d.br); };
        let image = |r: D2D_RECT_F, rad: f32, turn: f32| -> Result<()> {
            let Some(a) = &art else { fill(r, rad, rgb(0x2A2A2E, 1.)); return Ok(()) };
            let z = (r.right - r.left) / a.GetSize().width; let (cx, cy) = ((r.left + r.right) / 2., (r.top + r.bottom) / 2.); let half = (r.right - r.left) / 2.; let (sn, c) = turn.sin_cos();
            let b = d.dc.CreateBitmapBrush(a, Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR }), None)?;
            b.SetTransform(&Matrix3x2 { M11: z * c, M12: z * sn, M21: -z * sn, M22: z * c, M31: cx - half * c + half * sn, M32: cy - half * sn - half * c });
            d.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &b); Ok(()) };
        let time = |t: f64| format!("{}:{:02}", t as u64 / 60, t as u64 % 60);
        let bar = |x: f32, y: f32, wd: f32, times: bool| -> Result<()> { if s.len > 1. { let t = 4. * k; fill(rect(x, y, wd, t), t / 2., rgb(0xFFFFFF, 0.22)); let p = (s.now() / s.len) as f32; fill(rect(x, y, (wd * p).max(t), t), t / 2., rgb(col, 1.));
            d.br.SetColor(&rgb(0xFFFFFF, 1.)); d.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x + wd * p, Y: y + t / 2. }, radiusX: 5. * k, radiusY: 5. * k }, &d.br);
            if times { let a = d.text(&time(s.now()), seg, 15. * k, 500, norm, 0.)?; let b = d.text(&time(s.len), seg, 15. * k, 500, norm, 0.)?; d.put(&a, x, y + 10. * k, rgb(0xFFFFFF, 0.72)); d.put(&b, x + wd - measure(&b).0, y + 10. * k, rgb(0xFFFFFF, 0.72)); } } Ok(()) };
        let tri = |cx: f32, cy: f32, r: f32, dir: f32| -> Result<()> { let g = d.f.CreatePathGeometry()?; let o = g.Open()?; o.BeginFigure(Vector2 { X: cx - r * 0.8 * dir, Y: cy - r }, D2D1_FIGURE_BEGIN_FILLED);
            o.AddLines(&[Vector2 { X: cx + r * dir, Y: cy }, Vector2 { X: cx - r * 0.8 * dir, Y: cy + r }]); o.EndFigure(D2D1_FIGURE_END_CLOSED); o.Close()?; d.dc.FillGeometry(&g, &d.br, None); Ok(()) };
        let mut keys = [D2D_RECT_F::default(); 3];
        let mut buttons = |cx: f32, cy: f32, gap: f32| -> Result<()> {
            for i in 0..3 { let bx = cx + (i as f32 - 1.) * gap; keys[i] = rect(bx - gap / 2., cy - 24. * k, gap, 48. * k); d.br.SetColor(&rgb(0xFFFFFF, 0.95));
                match i { 0 | 2 => { let dir = i as f32 - 1.; tri(bx - 2. * k * dir, cy, 9. * k, dir)?; d.dc.FillRectangle(&rect(bx + 8. * k * dir - 1.5 * k, cy - 9. * k, 3. * k, 18. * k), &d.br); }
                    _ => if s.playing { for o in [-7., 2.] { fill(rect(bx + o * k, cy - 11. * k, 5. * k, 22. * k), 1.5 * k, rgb(0xFFFFFF, 0.95)); } } else { tri(bx, cy, 12. * k, 1.)?; } } } Ok(()) };
        let shadow = |r: D2D_RECT_F, rad: f32| for i in 0..6 { let g = (6 - i) as f32 * 4. * k; fill(D2D_RECT_F { left: r.left - g, top: r.top - g + 8. * k, right: r.right + g, bottom: r.bottom + g + 8. * k }, rad + g, rgb(0, 0.055)); };
        match look.music {
            1 => {
                let r = rect(x, y, bw, bh); shadow(r, 30. * k); fill(r, 30. * k, rgb(0x0C0C0E, 0.72)); fill(r, 30. * k, rgb(col, 0.13));
                image(rect(x + 16. * k, y + 16. * k, 136. * k, 136. * k), 18. * k, 0.)?;
                let (tx, tw) = (x + 174. * k, bw - 174. * k - 24. * k);
                d.put(&fit(&s.title, 23. * k, 650, tw)?, tx, y + 18. * k, rgb(0xFFFFFF, 1.)); d.put(&fit(&s.artist, 17. * k, 450, tw)?, tx, y + 49. * k, rgb(0xFFFFFF, 0.74));
                buttons(tx + 76. * k, y + 98. * k, 62. * k)?; bar(tx, y + 132. * k, tw, false)?;
            }
            2 => {
                let r = rect(x, y, bw, bh); shadow(r, 26. * k); fill(r, 26. * k, rgb(0x0C0C0E, 0.8)); fill(r, 26. * k, rgb(col, 0.16));
                image(rect(x + 20. * k, y + 20. * k, 300. * k, 300. * k), 12. * k, 0.)?;
                let tw = bw - 40. * k; d.put(&fit(&s.title, 26. * k, 700, tw)?, x + 20. * k, y + 332. * k, rgb(0xFFFFFF, 1.)); d.put(&fit(&s.artist, 18. * k, 450, tw)?, x + 20. * k, y + 367. * k, rgb(0xFFFFFF, 0.74));
                bar(x + 20. * k, y + 408. * k, tw, true)?; buttons(x + bw / 2., y + 472. * k, 84. * k)?;
            }
            3 => {
                let c = Vector2 { X: x + bw / 2., Y: y + bw / 2. }; let disc = |r: f32, col: D2D1_COLOR_F| { d.br.SetColor(&col); d.dc.FillEllipse(&D2D1_ELLIPSE { point: c, radiusX: r, radiusY: r }, &d.br); };
                let full = bw / 2.; shadow(rect(x, y, bw, bw), full); disc(full, rgb(0x0B0B0C, 1.));
                for i in 0..13 { let r = full * (0.96 - i as f32 * 0.034); d.br.SetColor(&rgb(0xFFFFFF, if i % 4 == 0 { 0.11 } else { 0.05 })); d.dc.DrawEllipse(&D2D1_ELLIPSE { point: c, radiusX: r, radiusY: r }, &d.br, 1.2 * k, None); }
                let turn = if s.len > 1. { (s.now() * 1.9) as f32 } else if s.playing { self.t * 1.9 } else { 0. } % TAU;
                for side in [0f32, 1.] { for i in 0..7 { let a = 0.62 + side * std::f32::consts::PI + i as f32 * 0.035; d.br.SetColor(&rgb(0xFFFFFF, 0.045 - (i as f32 - 3.).abs() * 0.01)); let (sn, cs) = a.sin_cos();
                    d.dc.DrawLine(Vector2 { X: c.X + cs * full * 0.5, Y: c.Y + sn * full * 0.5 }, Vector2 { X: c.X + cs * full * 0.97, Y: c.Y + sn * full * 0.97 }, &d.br, 14. * k, None); } }
                let lab = full * 0.49; image(rect(c.X - lab, c.Y - lab, lab * 2., lab * 2.), lab, turn)?; disc(7. * k, rgb(0x0B0B0C, 1.));
                let t = fit(&s.title, 24. * k, 700, bw)?; t.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?; let a = fit(&s.artist, 17. * k, 500, bw)?; a.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                for (l, dy, al) in [(&t, 14., 1.), (&a, 45., 0.85)] { d.put(l, x + 1.5 * k, y + bw + dy * k + 2. * k, rgb(0, 0.5)); d.put(l, x, y + bw + dy * k, rgb(0xFFFFFF, al)); }
                buttons(c.X, y + bw + 96. * k, 70. * k)?;
            }
            _ => { let t = fit(&s.title, 32. * k, 700, bw)?; let a = fit(&s.artist, 20. * k, 500, bw)?; if matches!(look.mplace, 1 | 5) { t.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?; a.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?; } else if matches!(look.mplace, 2 | 4) { t.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?; a.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?; }
                for (l, dy, al) in [(&t, 0., 1.), (&a, 42., 0.85)] { d.put(l, x + 1.5 * k, y + dy * k + 2. * k, rgb(0, 0.5)); d.put(l, x, y + dy * k, rgb(0xFFFFFF, al)); } }
        }
        self.keys = keys;
        Ok(())
    }

    unsafe fn weather(&mut self, d: &Draw, kind: usize, w: f32, h: f32, dt: f32) {
        if kind != self.kind {
            self.kind = kind; let mut s = 0x9E3779B9u32;
            self.bits = (0..[0, 170, 130, 90, 42, 46][kind.min(5)]).map(|_| Bit { x: rnd(&mut s), y: rnd(&mut s), z: 0.25 + 0.75 * rnd(&mut s), s: rnd(&mut s) }).collect();
        }
        let (t, k) = (self.t, h / 1200.);
        for b in &mut self.bits {
            let (vx, vy) = match kind { 1 => (-0.1, 1.5 + b.z), 2 => (0.015 * (t * 0.6 + b.s * TAU).sin(), 0.05 * (0.4 + b.z)), 3 => (0.02 * (t + b.s * TAU).sin(), -0.11 * b.z), 4 => (-0.05 * b.z, 0.07 * (0.5 + b.z)), _ => (0.02 * (t * 0.5 + b.s * TAU).sin(), 0.014 * (t * 0.7 + b.s * 9.).cos()) };
            b.x = (b.x + vx * dt).rem_euclid(1.); b.y = (b.y + vy * dt).rem_euclid(1.);
            let (x, y) = (b.x * (w + 60.) - 30., b.y * (h + 120.) - 60.);
            let dot = |r: f32, c| { d.br.SetColor(&c); d.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r }, &d.br); };
            match kind {
                1 => { d.br.SetColor(&rgb(0xDCE8F2, 0.10 + 0.22 * b.z)); let l = (26. + 44. * b.z) * k; d.dc.DrawLine(Vector2 { X: x, Y: y }, Vector2 { X: x - l * 0.05, Y: y + l }, &d.br, (0.8 + b.z) * k, None); }
                2 => dot((1. + 2.8 * b.z) * k, rgb(0xFFFFFF, 0.25 + 0.5 * b.z)),
                3 => { let a = (0.5 + 0.5 * (t * 5. + b.s * 40.).sin()) * b.y.min(1.); dot((4. + 4. * b.z) * k, rgb(0xFF4A12, 0.10 * a)); dot((1. + 1.6 * b.z) * k, rgb(0xFFB066, 0.35 + 0.6 * a)); }
                4 => { let (a, r) = (t * (0.5 + b.s) + b.s * TAU, (5. + 6. * b.z) * k); let (sn, c) = a.sin_cos(); let f = 0.35 + 0.65 * (t * 1.3 + b.s * 7.).sin().abs();
                    d.br.SetColor(&rgb(0xF3B7C6, 0.45 + 0.4 * b.z)); d.dc.SetTransform(&Matrix3x2 { M11: c, M12: sn, M21: -sn * f, M22: c * f, M31: x, M32: y });
                    d.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: 0., Y: 0. }, radiusX: r, radiusY: r * 0.6 }, &d.br); d.dc.SetTransform(&Matrix3x2::identity()); }
                5 => { let a = (t * 1.1 + b.s * 30.).sin().max(0.); dot(9. * k * b.z, rgb(0xD9F26B, 0.10 * a)); dot((1.4 + b.z) * k, rgb(0xF1FFB0, 0.9 * a)); }
                _ => {}
            }
        }
    }

    fn refresh(&mut self, look: &Look) {
        if self.looked.is_some_and(|l| l.elapsed() < Duration::from_secs(2)) { return; }
        self.looked = Some(Instant::now());
        if look.stats > 0 { unsafe {
            let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
            let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
            let (idle, all) = (n(i), n(k) + n(u)); let (di, da) = (idle - self.cpu.0, all - self.cpu.1); let first = self.cpu.1 == 0; self.cpu = (idle, all);
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() }; let _ = GlobalMemoryStatusEx(&mut m);
            let mut p = SYSTEM_POWER_STATUS::default(); let _ = GetSystemPowerStatus(&mut p);
            self.stats = format!("Processor {}%   Memory {}%", if first || da == 0 { 0 } else { 100 - (di * 100 / da).min(100) }, m.dwMemoryLoad);
            if p.BatteryLifePercent <= 100 { self.stats += &format!("   Battery {}%", p.BatteryLifePercent); }
        } }
    }

    unsafe fn widgets(&mut self, d: &Draw, look: &Look, w: f32, h: f32) -> Result<()> {
        self.refresh(look);
        let n = GetLocalTime();
        let k = h / 1200. * [1., 0.72, 1.35][look.size.min(2)];
        let seg = w!("Segoe UI Variable Display");
        let small = |s: &str| d.text(s, seg, 27. * k, 500, DWRITE_FONT_STRETCH_NORMAL, 0.);
        let under = |rows: &mut Vec<(IDWriteTextLayout, f32, f32)>| -> Result<()> {
            if look.date == 0 && look.clock > 0 {
                const D: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
                const M: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
                rows.push((small(&format!("{} {} {}", D[n.wDayOfWeek as usize % 7], n.wDay, M[(n.wMonth as usize + 11) % 12]))?, 1.15, 0.));
            }
            if look.stats > 0 { rows.push((small(&self.stats)?, 1.15, 0.)); }
            Ok(())
        };
        let mut rows = face(d, look.clock, n.wHour, n.wMinute, k)?;
        under(&mut rows)?;
        let sizes = row_sizes(&rows);
        let tall: f32 = sizes.iter().map(|s| s.1).sum();
        let m = 88. * h / 1200.;
        let low = h - m - 60. * h / 1200. - tall;
        let key = [look.clock, look.size, look.date, look.depth, look.music, look.mplace, look.place, look.stats];
        let (col, mut y, clear) = match self.mask.as_ref().and_then(|k| k.spot).filter(|s| s.0 == key) {
            Some((_, p, clear)) => (p.0, p.1, clear),
            None => {
                let (hour, minute) = match look.clock { 4 => (11, 27), 5 => (23, 59), _ => (0, 0) };
                let mut widest = face(d, look.clock, hour, minute, k)?;
                let clock_rows = widest.len();
                under(&mut widest)?;
                let wide_sizes = row_sizes(&widest); let wide = wide_sizes.iter().map(|s| s.0).fold(0., f32::max);
                let cells: Vec<Vec<Cell>> = widest.iter().take(clock_rows).map(|r| cells(&r.0)).collect();
                let limit = |row: usize, i: usize| match look.clock { 4 => 0.3, 5 => 0.2, _ if row == 0 && i == 0 => 0.34, _ => 0.13 };
                let hidden = |p: (f32, f32)| -> (f32, f32, f32) {
                    let Some(mask) = &self.mask else { return (0., 0., 0.) };
                    let (mut sum, mut count, mut over, mut date, mut y) = (0., 0., 0f32, 0f32, p.1);
                    for (i, (r, s)) in widest.iter().zip(&wide_sizes).enumerate() {
                        let x = m + (w - 2. * m - s.0) * p.0;
                        let Some(list) = cells.get(i) else { date = date.max(mask.covers(x / w, y / h, (x + s.0) / w, (y + s.1) / h)); y += s.1; continue };
                        let top = y - (measure(&r.0).1 - s.1) * 0.55;
                        for (j, c) in list.iter().enumerate() {
                            let bars: [[f32; 4]; 5] = std::array::from_fn(|q| {
                                let (t, b) = (top + c.top + (c.bottom - c.top) * q as f32 / 5., top + c.top + (c.bottom - c.top) * (q + 1) as f32 / 5.);
                                let lean = r.2 * (y + s.1 - (t + b) / 2.);
                                [(x + c.left + lean) / w, t / h, (x + c.right + lean) / w, b / h]
                            });
                            let v = mask.most(&bars); sum += v; count += 1.; over = over.max(v - limit(i, j));
                        }
                        y += s.1;
                    }
                    (sum / f32::max(count, 1.), over, date)
                };
                let p = match look.place {
                    1 => (0., m), 2 => (0.5, m), 3 => (1., m), 4 => (0.5, (h - tall) / 2.), 5 => (0., low), 6 => (1., low),
                    _ => {
                        let want = if look.clock > 0 && look.depth == 0 { 0.085 } else { 0. };
                        let song = music_box(look, w, h); let mut best = (f32::MAX, (0.5, m));
                        for r in 0..14 { for c in 0..=40 {
                            let p = (c as f32 / 40., m + (low - m).max(0.) * r as f32 / 13.); let x = m + (w - 2. * m - wide) * p.0;
                            let (cover, over, date) = hidden(p);
                            let clash = look.music > 0 && x < song.right + 30. && x + wide > song.left - 30. && p.1 < song.bottom + 30. && p.1 + tall > song.top - 30.;
                            let cost = (cover - want).abs() * 2. + over.max(0.) * 8. + date * 0.35 + if clash { 3. } else { 0. } + r as f32 * 0.011 + (p.0 - 0.5).abs() * 0.05;
                            if cost < best.0 { best = (cost, p); }
                        } }
                        best.1
                    }
                };
                let clear = hidden(p).1 < 0.06;
                if let Some(k) = &mut self.mask { k.spot = Some((key, p, clear)); }
                (p.0, p.1, clear)
            }
        };
        self.behind = self.mask.is_some() && clear;
        for (r, s) in rows.iter().zip(&sizes) {
            let x = m + (w - 2. * m - s.0) * col;
            let ty = y - (measure(&r.0).1 - s.1) * 0.55;
            d.dc.SetTransform(&Matrix3x2 { M11: 1., M12: 0., M21: -r.2, M22: 1., M31: r.2 * (y + s.1), M32: 0. });
            let o = 2. * k; d.put(&r.0, x + o * 0.5, ty + o, rgb(0, 0.32)); d.put(&r.0, x, ty, rgb(0xFFFFFF, 0.94));
            y += s.1;
        }
        d.dc.SetTransform(&Matrix3x2::identity());
        Ok(())
    }
}
