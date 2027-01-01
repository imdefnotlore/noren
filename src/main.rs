#![windows_subsystem = "windows"]
mod cut;
mod library;
mod mask;
mod music;
mod picker;
mod player;
mod scene;
mod settings;
mod video;

use windows::core::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let r = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()
            .and_then(|_| MFStartup(MF_VERSION, MFSTARTUP_LITE))
            .and_then(|_| match arg.as_str() {
                "--pick" => picker::run(None),
                "--shot" => picker::run(Some(std::env::args().skip(2).collect())),
                "--set" => { let a: Vec<String> = std::env::args().skip(2).collect(); let items = library::load();
                    if let (Some(k), Some(v)) = (a.first(), a.get(1).and_then(|v| v.parse().ok())) { if settings::all(&items).iter().any(|o| o.id == k && v < o.values.len()) { settings::set(k, v, &items); } } Ok(()) }
                "--list" => { let items = library::load(); let t: String = settings::all(&items).iter().map(|o| format!("{}|{}|{}|{}\n", o.id, settings::get(o.id, &items), o.values.len(), o.label)).collect();
                    if let Some(f) = std::env::args().nth(2) { let _ = std::fs::write(f, t); } Ok(()) }
                "--song" => { let m = music::Music::listen(); let mut t = String::new(); for _ in 0..5 { std::thread::sleep(std::time::Duration::from_millis(1000)); let s = m.song(); t += &format!("{} | {} | playing {} | {:.1} of {:.1} | cover {} bytes\n", s.title, s.artist, s.playing, s.now(), s.len, s.art.len()); }
                    if let Some(f) = std::env::args().nth(2) { let _ = std::fs::write(f, t); } Ok(()) }
                "--cut" => cut::run(std::env::args().nth(2).unwrap_or_default().into()),
                "--add" => { let r = library::add(); player::tell(player::WM_CHANGED); if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).arg("--pick").spawn(); } r }
                "--quit" => { player::tell(WM_CLOSE); Ok(()) }
                _ => player::run(arg == "--restart"),
            })
    };
    if let Err(e) = r {
        if arg == "--cut" { std::process::exit(1); }
        let text = HSTRING::from(format!("{}\n\n{}", if arg == "--add" { "That wallpaper couldn't be added." } else { "Noren couldn't start." }, e.message()));
        unsafe { MessageBoxW(None, &text, w!("Noren"), MB_ICONERROR); }
        std::process::exit(1);
    }
}
