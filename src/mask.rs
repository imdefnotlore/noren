use std::path::Path;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub struct Mask { data: Vec<u8>, w: u32, h: u32, fps: f32, count: u32, at: u32, buf: Vec<u8>, mean: Vec<f32>, seen: Vec<Vec<u8>>, pub spot: Option<([usize; 8], (f32, f32), bool)>, pic: Option<ID2D1Bitmap1> }

impl Mask {
    pub fn open(video: &Path) -> Option<Mask> {
        let data = std::fs::read(video.with_extension("mask")).ok()?;
        if data.len() < 16 || &data[..4] != b"NMSK" { return None; }
        let (w, h) = (u16::from_le_bytes([data[4], data[5]]) as u32, u16::from_le_bytes([data[6], data[7]]) as u32);
        let fps = f32::from_le_bytes(data[8..12].try_into().ok()?);
        let count = u32::from_le_bytes(data[12..16].try_into().ok()?);
        if count == 0 || w == 0 || h == 0 || !(fps > 0.) || data.len() < 16 + (count as usize + 1) * 4 { return None; }
        let mut m = Mask { data, w, h, fps, count, at: u32::MAX, buf: vec![0; (w * h * 4) as usize], mean: vec![0.; (w * h) as usize], seen: vec![], spot: None, pic: None };
        let n = count.min(8);
        for i in 0..n { m.unpack(i * count / n); m.seen.push(m.buf.chunks_exact(4).map(|p| p[3]).collect()); for (a, p) in m.mean.iter_mut().zip(m.buf.chunks_exact(4)) { *a += p[3] as f32 / 255. / n as f32; } }
        Some(m)
    }
    fn off(&self, i: u32) -> usize { let p = 16 + i as usize * 4; u32::from_le_bytes(self.data[p..p + 4].try_into().unwrap()) as usize }
    fn unpack(&mut self, i: u32) {
        let base = 16 + (self.count as usize + 1) * 4;
        let run = self.data.get(base + self.off(i)..base + self.off(i + 1)).unwrap_or(&[]);
        let mut p = 0;
        for c in run.chunks_exact(2) { let e = (p + c[0] as usize * 4).min(self.buf.len()); self.buf[p..e].fill(c[1]); p = e; }
    }
    pub fn covers(&self, l: f32, t: f32, r: f32, b: f32) -> f32 {
        let at = |v: f32, n: u32| ((v * n as f32) as i32).clamp(0, n as i32 - 1) as usize;
        let (x0, x1, y0, y1) = (at(l, self.w), at(r, self.w), at(t, self.h), at(b, self.h));
        let mut s = 0.; for y in y0..=y1 { s += self.mean[y * self.w as usize + x0..=y * self.w as usize + x1].iter().sum::<f32>(); }
        s / ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32
    }
    pub fn most(&self, bars: &[[f32; 4]]) -> f32 {
        let at = |v: f32, n: u32| ((v * n as f32) as i32).clamp(0, n as i32 - 1) as usize;
        self.seen.iter().map(|s| {
            let (mut sum, mut count) = (0u32, 0u32);
            for b in bars { let (x0, x1) = (at(b[0], self.w), at(b[2], self.w)); for y in at(b[1], self.h)..=at(b[3], self.h) { let row = &s[y * self.w as usize..]; sum += row[x0..=x1].iter().map(|v| *v as u32).sum::<u32>(); count += (x1 - x0 + 1) as u32; } }
            sum as f32 / 255. / count.max(1) as f32
        }).fold(0., f32::max)
    }
    pub unsafe fn get(&mut self, dc: &ID2D1DeviceContext, secs: f64) -> Result<ID2D1Bitmap1> {
        let i = (secs * self.fps as f64) as u32 % self.count;
        if i != self.at || self.pic.is_none() {
            self.at = i;
            self.unpack(i);
            let (w, h) = (self.w, self.h);
            if let Some(b) = &self.pic { b.CopyFromMemory(None, self.buf.as_ptr() as _, w * 4)?; }
            else { self.pic = Some(dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(self.buf.as_ptr() as _), w * 4, &D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96., ..Default::default() })?); }
        }
        Ok(self.pic.clone().unwrap())
    }
}
