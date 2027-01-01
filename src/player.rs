use crate::{cut, library, mask::Mask, scene::{Draw, Scene}, settings::Look, video::{self, Video}};
use std::{cell::RefCell, time::Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("NorenPlayer");
const WALL: PCWSTR = w!("NorenWallpaper");
pub const WM_CHANGED: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
pub const WM_LOOK: u32 = WM_APP + 3;
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

#[derive(Default)]
struct State { click: Option<POINT>, changed: bool, look: bool, paused: bool, taskbar: u32 }
thread_local!(static ST: RefCell<State> = RefCell::new(State::default()));

pub fn tell(msg: u32) {
    unsafe { if let Ok(h) = FindWindowW(CLASS, None) { let _ = PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0)); } }
}

fn spawn(arg: &str) {
    if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).arg(arg).spawn(); }
}

unsafe fn desktop() -> Result<(HWND, Option<HWND>)> {
    let progman = FindWindowW(w!("Progman"), None)?;
    SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
    // Windows 11 24H2 and later: icons and wallpaper are children of Progman.
    if GetWindowLongW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0 {
        return Ok((progman, FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).ok()));
    }
    // Before 24H2: a WorkerW sits behind the one holding the icons.
    let mut prev = None;
    while let Ok(w) = FindWindowExW(None, prev, w!("WorkerW"), None) {
        if FindWindowExW(Some(w), None, w!("SHELLDLL_DefView"), None).is_ok() {
            if let Ok(behind) = FindWindowExW(None, Some(w), w!("WorkerW"), None) { return Ok((behind, None)); }
        }
        prev = Some(w);
    }
    Ok((progman, None))
}

unsafe extern "system" fn covers(h: HWND, out: LPARAM) -> BOOL {
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() { return true.into(); }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
    if cloaked != 0 { return true.into(); }
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    if ex & (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOREDIRECTIONBITMAP.0) != 0 && !IsZoomed(h).as_bool() { return true.into(); }
    let mut name = [0u16; 32];
    let n = GetClassNameW(h, &mut name) as usize;
    if matches!(String::from_utf16_lossy(&name[..n]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") { return true.into(); }
    let mut r = RECT::default();
    let _ = GetWindowRect(h, &mut r);
    let (w, hh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let on_main = r.left < w / 2 && r.right > w / 2 && r.top < hh / 2 && r.bottom > hh / 2;
    let full = r.left <= 0 && r.top <= 0 && r.right >= w && r.bottom >= hh;
    if on_main && (full || IsZoomed(h).as_bool()) { *(out.0 as *mut bool) = true; return false.into(); }
    true.into()
}

fn on_desktop(p: POINT) -> bool {
    unsafe {
        let mut name = [0u16; 32]; let n = GetClassNameW(WindowFromPoint(p), &mut name) as usize;
        matches!(String::from_utf16_lossy(&name[..n]).as_str(), "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW" | "NorenWallpaper")
    }
}

fn should_rest() -> bool {
    if std::env::var_os("NOREN_AWAKE").is_some() { return false; }
    unsafe {
        let mut p = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut p).is_ok() && p.SystemStatusFlag == 1 { return true; }
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(d) => { let _ = CloseDesktop(d); }
            Err(_) => return true,
        }
        let mut hidden = false;
        let _ = EnumWindows(Some(covers), LPARAM(&mut hidden as *mut _ as isize));
        hidden
    }
}

pub fn autostart(set: Option<bool>) -> bool {
    unsafe {
        if let Some(on) = set {
            if on {
                let cmd: Vec<u16> = format!("\"{}\"\0", std::env::current_exe().unwrap_or_default().display()).encode_utf16().collect();
                let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Noren"), REG_SZ.0, Some(cmd.as_ptr() as _), cmd.len() as u32 * 2);
            } else { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Noren")); }
        }
        RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Noren"), RRF_RT_REG_SZ, None, None, None).is_ok()
    }
}

unsafe fn tray(h: HWND, add: bool) {
    let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() };
    if add {
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = icon();
        for (i, c) in "Noren (Ctrl+Alt+N)".encode_utf16().enumerate() { d.szTip[i] = c; }
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
    } else { let _ = Shell_NotifyIconW(NIM_DELETE, &d); }
}

unsafe fn icon() -> HICON {
    const N: i32 = 32;
    let (mut and, mut px) = (vec![0u8; (N * N / 8) as usize], vec![0u32; (N * N) as usize]);
    and.fill(0);
    for y in 0..N { for x in 0..N {
        let mut hit = 0;
        for s in 0..16 {
            let (fx, fy) = (x as f32 + (s % 4) as f32 / 4.0 + 0.125, y as f32 + (s / 4) as f32 / 4.0 + 0.125);
            let u = fx + (fy - 16.0) * 0.27;
            if (4.0..28.0).contains(&fy) && [(3.5, 7.5), (10.0, 22.0), (24.5, 28.5)].iter().any(|(a, b)| u >= *a && u < *b) { hit += 1; }
        }
        px[(y * N + x) as usize] = ((hit * 255 / 16) << 24) | 0xFFFFFF;
    } }
    CreateIcon(None, N, N, 1, 32, and.as_ptr(), px.as_ptr() as _).unwrap_or_default()
}

unsafe fn menu(h: HWND) {
    let Ok(m) = CreatePopupMenu() else { return };
    let paused = ST.with_borrow(|s| s.paused);
    let _ = AppendMenuW(m, MF_STRING, 1, w!("Open Noren\tCtrl+Alt+N"));
    let _ = AppendMenuW(m, MF_STRING, 2, if paused { w!("Play") } else { w!("Pause") });
    let _ = AppendMenuW(m, if autostart(None) { MF_CHECKED } else { MF_STRING }, 3, w!("Start with Windows"));
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(m, MF_STRING, 4, w!("Quit Noren"));
    let _ = SetMenuDefaultItem(m, 1, 0);
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let _ = SetForegroundWindow(h);
    let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, h, None);
    let _ = DestroyMenu(m);
    match c.0 {
        1 => spawn("--pick"),
        2 => ST.with_borrow_mut(|s| s.paused = !s.paused),
        3 => { autostart(Some(!autostart(None))); }
        4 => { let _ = DestroyWindow(h); }
        _ => {}
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_CHANGED => ST.with_borrow_mut(|s| { s.changed = true; s.paused = false; }),
        WM_LOOK => ST.with_borrow_mut(|s| s.look = true),
        WM_INPUT => {
            let (mut r, mut n) = (RAWINPUT::default(), size_of::<RAWINPUT>() as u32);
            if GetRawInputData(HRAWINPUT(l.0 as _), RID_INPUT, Some(&mut r as *mut _ as _), &mut n, size_of::<RAWINPUTHEADER>() as u32) != u32::MAX && r.header.dwType == RIM_TYPEMOUSE.0 && r.data.mouse.Anonymous.Anonymous.usButtonFlags & RI_MOUSE_LEFT_BUTTON_DOWN as u16 != 0 {
                let mut p = POINT::default(); let _ = GetCursorPos(&mut p); let on = on_desktop(p);
                if on { ST.with_borrow_mut(|s| s.click = Some(p)); }
            }
            return DefWindowProcW(h, msg, w, l);
        }
        WM_HOTKEY => spawn("--pick"),
        WM_TRAY => match l.0 as u32 & 0xFFFF { WM_LBUTTONUP => spawn("--pick"), WM_RBUTTONUP => menu(h), _ => {} },
        WM_DESTROY => { tray(h, false); PostQuitMessage(0); }
        WM_DISPLAYCHANGE => { spawn("--restart"); let _ = DestroyWindow(h); }
        m if m != 0 && m == ST.with_borrow(|s| s.taskbar) => { spawn("--restart"); let _ = DestroyWindow(h); }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    LRESULT(0)
}

pub fn run(restart: bool) -> Result<()> {
    unsafe {
        let lock = CreateMutexW(None, false, w!("Local\\NorenPlayer"))?;
        let got = WaitForSingleObject(lock, if restart { 8000 } else { 0 });
        if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED { spawn("--pick"); return Ok(()); }

        let inst = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: CLASS, ..Default::default() });
        unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: inst, lpszClassName: WALL, ..Default::default() });
        ST.with_borrow_mut(|s| s.taskbar = RegisterWindowMessageW(w!("TaskbarCreated")));
        let ctl = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("Noren"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;
        tray(ctl, true);
        let _ = RegisterHotKey(Some(ctl), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'N' as u32);

        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let mut host = desktop();
        for _ in 0..20 { if host.is_ok() { break; } Sleep(500); host = desktop(); }
        let (parent, above) = host?;
        let wall = CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, WALL, None, WS_POPUP, 0, 0, w, h, None, None, Some(inst), None)?;
        SetLayeredWindowAttributes(wall, COLORREF(0), 255, LWA_ALPHA)?;
        SetWindowLongW(wall, GWL_STYLE, WS_CHILD.0 as i32);
        SetParent(wall, Some(parent))?;
        let mut pr = RECT::default();
        GetWindowRect(parent, &mut pr)?;
        SetWindowPos(wall, above.or(Some(HWND_TOP)), -pr.left, -pr.top, w, h, SWP_NOACTIVATE)?;

        let dev = video::device()?;
        let factory: IDXGIFactory2 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
        let sc = factory.CreateSwapChainForHwnd(&dev, wall, &DXGI_SWAP_CHAIN_DESC1 {
            Width: w as u32, Height: h as u32, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, AlphaMode: DXGI_ALPHA_MODE_IGNORE, ..Default::default()
        }, None, None)?;
        let ctx = dev.GetImmediateContext()?;

        let pick = || library::current().or_else(|| library::load().first().map(|i| i.path.clone()));
        let mut vid = pick().and_then(|p| Video::open(&dev, &p).ok());
        if vid.is_none() {
            for i in library::load() { if let Ok(v) = Video::open(&dev, &i.path) { let _ = library::set_current(&i.path); vid = Some(v); break; } }
        }
        if vid.is_none() { spawn("--pick"); }
        let mut next: Option<Video> = None;
        let mut look = Look::load();
        let mut asked: Vec<std::path::PathBuf> = vec![];
        let (mut which, mut masked) = (pick(), None::<std::path::PathBuf>);
        let mut stage: Option<(Draw, Scene, ID3D11Texture2D)> = None;
        const SPEEDS: [f64; 4] = [1.0, 0.6, 0.35, 1.0];
        if let Some(v) = &mut vid { v.speed(SPEEDS[look.speed.min(3)]); }
        let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?;
        let (mut shown, mut playing, mut hearing) = (false, true, false);
        let born = Instant::now(); let mut timing = std::env::var_os("NOREN_FPS").map(|_| Vec::<f32>::new());
        let (mut checked, mut turned) = (Instant::now(), Instant::now());
        loop {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT { return Ok(()); }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let (mut changed, relook, paused) = ST.with_borrow_mut(|s| (std::mem::take(&mut s.changed), std::mem::take(&mut s.look), s.paused));
            if relook { look = Look::load(); if let Some(v) = &mut vid { v.speed(SPEEDS[look.speed.min(3)]); } }
            let hear = matches!(look.music, 1..=3);
            if hear != hearing { hearing = hear; let _ = RegisterRawInputDevices(&[RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: if hear { RIDEV_INPUTSINK } else { RIDEV_REMOVE }, hwndTarget: if hear { ctl } else { HWND::default() } }], size_of::<RAWINPUTDEVICE>() as u32); }
            if relook { masked = None; }
            if let (true, Some(p)) = (look.clock > 0 && look.depth == 0, &which) { if !asked.contains(p) && cut::wanted(p) { asked.push(p.clone()); if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).arg("--cut").arg(p).spawn(); } } }
            if changed { turned = Instant::now(); }
            let every = [0, 600, 3600, 86400][look.shuffle.min(3)];
            if every > 0 && turned.elapsed().as_secs() >= every {
                turned = Instant::now(); changed = true;
                let all = library::load();
                let at = library::current().and_then(|c| all.iter().position(|i| i.path == c)).unwrap_or(0);
                if let Some(n) = all.get((at + 1) % all.len().max(1)) { let _ = library::set_current(&n.path); }
            }
            if changed { which = pick(); next = which.clone().and_then(|p| Video::open(&dev, &p).ok()); if let Some(v) = &mut next { v.speed(SPEEDS[look.speed.min(3)]); } }
            if checked.elapsed().as_millis() > 400 || changed || relook {
                checked = Instant::now();
                let want = !paused && !should_rest() && look.speed != 3;
                if want != playing { playing = want; if let Some(v) = &mut vid { v.play(playing); } }
            }
            let mut wait = 400;
            if playing || next.is_some() || !shown || relook {
                wait = 4;
                let back: ID3D11Texture2D = sc.GetBuffer(0)?;
                if look.plain() { if stage.is_some() { stage = None; masked = None; ctx.ClearState(); ctx.Flush(); } }
                else if stage.is_none() { stage = Some((Draw::new(&dev)?, Scene::new(), video::texture(&dev, w as u32, h as u32)?)); }
                let into = stage.as_ref().map(|s| s.2.clone()).unwrap_or_else(|| back.clone());
                let mut drew = false;
                if let Some(n) = &mut next {
                    if n.draw(&into, w as u32, h as u32).unwrap_or(false) { vid = next.take(); drew = true; if !playing { if let Some(v) = &mut vid { v.play(false); } } }
                    else if n.failed() { next = None; }
                }
                if !drew { if let Some(v) = &mut vid {
                    if relook { v.again(); }
                    v.pace(if look.weather > 0 || look.music == 3 { 33 } else if look.music > 0 { 60 } else if look.clock > 0 || look.stats > 0 { 500 } else { 0 });
                    drew = v.draw(&into, w as u32, h as u32).unwrap_or(false);
                    wait = if v.interval_ms == 0 { 400 } else if v.interval_ms > 3 { v.interval_ms - 3 } else { 1 };
                    if v.failed() { vid = None; }
                } else if next.is_none() { wait = 400; } }
                if drew {
                    if let Some((d, scene, tex)) = &mut stage {
                        let (src, dst) = (d.wrap(tex, false)?, d.wrap(&back, true)?);
                        d.dc.SetTarget(&dst);
                        d.dc.BeginDraw();
                        let wants = if look.clock > 0 && look.depth == 0 && next.is_none() { which.clone() } else if next.is_some() { masked.clone() } else { None };
                        if wants != masked || (wants.is_none() && scene.mask.is_some()) { scene.mask = wants.as_deref().and_then(Mask::open); masked = wants; }
                        scene.secs = vid.as_ref().map(|v| v.secs()).unwrap_or(0.);
                        if let Some(p) = ST.with_borrow_mut(|s| s.click.take()) { scene.poke(p.x as f32, p.y as f32); }
                        scene.compose(d, &src, &look, w as f32, h as f32)?;
                        d.dc.EndDraw(None, None)?;
                        d.dc.SetTarget(None);
                    }
                    sc.Present(1, DXGI_PRESENT(0)).ok()?;
                    if let Some(t) = &mut timing { t.push(born.elapsed().as_secs_f32() * 1000.); if born.elapsed().as_secs() > 14 {
                        let v: Vec<f32> = t.windows(2).filter(|p| p[0] > 4000.).map(|p| p[1] - p[0]).collect(); let mut o = v.clone(); o.sort_by(f32::total_cmp); let n = o.len().max(1);
                        let _ = std::fs::write(library::dir().join("frames.txt"), format!("{:.1} a second, usual gap {:.1} ms, slowest 1 in 20 {:.1} ms, worst {:.1} ms, gaps over 1.5x usual {}\n", 1000. * n as f32 / v.iter().sum::<f32>(), o.get(n / 2).unwrap_or(&0.), o.get(n * 95 / 100).unwrap_or(&0.), o.last().unwrap_or(&0.), v.iter().filter(|g| **g > o[n / 2] * 1.5).count())); timing = None; } }
                    if !shown { shown = true; let _ = ShowWindow(wall, SW_SHOWNA); }
                }
            }
            SetWaitableTimer(timer, &(-(wait as i64) * 10_000), 0, None, None, false)?;
            MsgWaitForMultipleObjectsEx(Some(&[timer]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}
