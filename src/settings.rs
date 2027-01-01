use crate::{library, player};
use std::{collections::BTreeMap, fs, path::PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const GROUPS: [&str; 6] = ["Everything", "Wallpaper", "Colour", "Taskbar", "Widgets", "System"];

pub struct Opt { pub id: &'static str, pub label: &'static str, pub group: usize, pub values: Vec<String>, pub words: &'static str }

pub const ACCENTS: [(&str, u32); 12] = [
    ("Match wallpaper", 0), ("Crimson", 0xD3122E), ("Ember", 0xE2552B), ("Amber", 0xE09A1A), ("Moss", 0x5E8C3A), ("Jade", 0x1E9E74),
    ("Teal", 0x1FB5BC), ("Sky", 0x3A8DDE), ("Cobalt", 0x2F55D4), ("Violet", 0x7A5CFF), ("Orchid", 0xC04FC4), ("Silver", 0x8FA3B8)];

const MOODS: [(&str, usize, usize, usize); 8] = [("Plain", 0, 0, 0), ("Downpour", 0, 1, 0), ("First snow", 4, 2, 0), ("Ink", 1, 0, 4), ("Embers", 3, 3, 0), ("Spring", 0, 4, 1), ("Late night", 2, 5, 0), ("Faded", 6, 0, 1)];

const ADV: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const PERS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const DWM: &str = "Software\\Microsoft\\Windows\\DWM";
const ACC: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";
const SEARCH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Search";
const CUR: &str = "Control Panel\\Cursors";

fn v(a: &[&str]) -> Vec<String> { a.iter().map(|s| s.to_string()).collect() }

pub fn all(items: &[library::Item]) -> Vec<Opt> {
    let o = |id, label, group, values: Vec<String>, words| Opt { id, label, group, values, words };
    let mut out = vec![
        o("theme", "Theme", 1, MOODS.iter().map(|m| m.0.to_string()).collect(), "set everything look mood"),
        o("wallpaper", "Wallpaper", 1, items.iter().map(|i| i.name.clone()).collect(), "video background"),
        o("add", "Add a wallpaper", 1, v(&["Choose a file"]), "new import video picture open browse"),
        o("filter", "Filter", 1, v(&["None", "Ink", "Dim", "Warm", "Cold", "Crimson", "Faded", "Vivid"]), "black white mono colour grade"),
        o("weather", "Weather", 1, v(&["None", "Rain", "Snow", "Embers", "Petals", "Fireflies"]), "effect particles"),
        o("speed", "Speed", 1, v(&["Normal", "Slow", "Slower", "Still"]), "pause slow motion"),
        o("shuffle", "Change by itself", 1, v(&["Never", "Every 10 minutes", "Every hour", "Every day"]), "shuffle rotate random"),
        o("accent", "Accent", 2, ACCENTS.iter().map(|a| a.0.to_string()).collect(), "colour color red blue green purple"),
        o("mode", "Windows mode", 2, v(&["Dark", "Light"]), "black white theme"),
        o("glass", "See-through windows", 2, v(&["On", "Off"]), "transparency blur mica"),
        o("titles", "Accent on title bars", 2, v(&["Off", "On"]), "window border colour"),
        o("bar", "Taskbar", 3, v(&["Clear", "Blur", "Acrylic", "Accent tint", "Black", "Windows default"]), "transparent translucent style"),
        o("align", "Taskbar icons", 3, v(&["Centre", "Left"]), "alignment position"),
        o("small", "Taskbar icon size", 3, v(&["Normal", "Small", "Small when full"]), "compact"),
        o("search", "Search box", 3, v(&["Hidden", "Icon", "Box", "Icon and label"]), "taskbar"),
        o("seconds", "Seconds on the clock", 3, v(&["Off", "On"]), "taskbar time"),
        o("clock", "Desktop clock", 4, v(&["Off", "Slant", "Stacked", "Thin", "Words", "Kanji"]), "time widget"),
        o("depth", "Clock behind character", 4, v(&["On", "Off"]), "depth in front layer"),
        o("place", "Clock position", 4, v(&["Best spot", "Top left", "Top", "Top right", "Middle", "Bottom left", "Bottom right"]), "corner move widget"),
        o("size", "Clock size", 4, v(&["Medium", "Small", "Large"]), "scale big"),
        o("date", "Date", 4, v(&["On", "Off"]), "day month"),
        o("music", "Music", 4, v(&["Off", "Card", "Poster", "Vinyl", "Words only"]), "spotify now playing song album art record media"),
        o("mplace", "Music position", 4, v(&["Bottom left", "Bottom", "Bottom right", "Top left", "Top right", "Middle"]), "spotify corner move"),
        o("stats", "Processor, memory, battery", 4, v(&["Off", "On"]), "cpu ram stats usage"),
        o("icons", "Desktop icons", 5, v(&["Shown", "Hidden"]), "clean hide shortcuts"),
        o("cursor", "Mouse pointer", 5, v(&["Windows", "Large", "Extra large", "Black", "Black, large"]), "cursor"),
        o("power", "Power", 5, v(&["Balanced", "Best performance", "Best battery"]), "fast speed battery"),
        o("boot", "Start with Windows", 5, v(&["Off", "On"]), "startup autostart"),
        o("undo", "Windows settings", 5, v(&["As they are now", "Put back what I had"]), "reset undo restore original"),
    ];
    if items.is_empty() { out.retain(|x| x.id != "wallpaper"); if let Some(i) = out.iter().position(|x| x.id == "add") { let a = out.remove(i); out.insert(0, a); } }
    if !tb_path().is_file() { out.retain(|x| x.id != "bar"); }
    out
}

fn file() -> PathBuf { library::dir().join("settings.txt") }
fn read(p: PathBuf) -> BTreeMap<String, String> {
    fs::read_to_string(p).unwrap_or_default().lines().filter_map(|l| l.split_once('=')).map(|(a, b)| (a.trim().into(), b.trim().into())).collect()
}
fn write(p: PathBuf, m: &BTreeMap<String, String>) { let _ = fs::write(p, m.iter().map(|(a, b)| format!("{a}={b}\n")).collect::<String>()); }
fn own(id: &str) -> usize { read(file()).get(id).and_then(|s| s.parse().ok()).unwrap_or(0) }
fn set_own(id: &str, i: usize) { let mut m = read(file()); m.insert(id.into(), i.to_string()); write(file(), &m); player::tell(player::WM_LOOK); }

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Look { pub filter: usize, pub weather: usize, pub speed: usize, pub shuffle: usize, pub clock: usize, pub place: usize, pub size: usize, pub date: usize, pub music: usize, pub mplace: usize, pub depth: usize, pub stats: usize }
impl Look {
    pub fn load() -> Look {
        let m = read(file());
        let g = |k: &str| m.get(k).and_then(|s| s.parse().ok()).unwrap_or(0);
        Look { filter: g("filter"), weather: g("weather"), speed: g("speed"), shuffle: g("shuffle"), clock: g("clock"), place: g("place"), size: g("size"), date: g("date"), music: g("music"), mplace: g("mplace"), depth: g("depth"), stats: g("stats") }
    }
    pub fn plain(&self) -> bool { self.filter == 0 && self.weather == 0 && self.music == 0 && !self.widgets() }
    pub fn widgets(&self) -> bool { self.clock > 0 || self.stats > 0 }
}

fn dw(k: &str, n: &str) -> Option<u32> {
    let (mut x, mut s) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(k), &HSTRING::from(n), RRF_RT_REG_DWORD, None, Some(&mut x as *mut _ as _), Some(&mut s)).is_ok().then_some(x) }
}
fn set_dw(k: &str, n: &str, x: u32) { unsafe { let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(k), &HSTRING::from(n), REG_DWORD.0, Some(&x as *const _ as _), 4); } }
fn sz(k: &str, n: &str) -> String {
    let mut b = [0u16; 520]; let mut s = 1040u32;
    unsafe { let _ = RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(k), &HSTRING::from(n), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut s)); }
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
}
fn set_sz(k: &str, n: &str, x: &str) { let b: Vec<u16> = x.encode_utf16().chain([0]).collect(); unsafe { let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(k), &HSTRING::from(n), REG_EXPAND_SZ.0, Some(b.as_ptr() as _), b.len() as u32 * 2); } }
fn announce(what: PCWSTR) { unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.0 as isize), SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 60, None); } }

fn abgr(c: u32) -> u32 { 0xFF000000 | (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF) }
fn mix(c: u32, to: f32, t: f32) -> u32 { (0..3).map(|i| { let x = (c >> (i * 8) & 0xFF) as f32; ((x + (to - x) * t) as u32) << (i * 8) }).sum() }
fn accent_now() -> u32 { dw(DWM, "AccentColor").map(|c| abgr(c) & 0xFFFFFF).unwrap_or(0) }
fn set_accent(c: u32) {
    let shades = [mix(c, 255., 0.65), mix(c, 255., 0.45), mix(c, 255., 0.22), c, mix(c, 0., 0.2), mix(c, 0., 0.4), mix(c, 0., 0.6), 0xF7630C];
    let mut b = [0u8; 32];
    for (i, s) in shades.iter().enumerate() { b[i * 4] = (s >> 16) as u8; b[i * 4 + 1] = (s >> 8) as u8; b[i * 4 + 2] = *s as u8; b[i * 4 + 3] = if i == 7 { 0 } else { 255 }; }
    unsafe { let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(ACC), w!("AccentPalette"), REG_BINARY.0, Some(b.as_ptr() as _), 32); }
    set_dw(ACC, "AccentColorMenu", abgr(c)); set_dw(ACC, "StartColorMenu", abgr(shades[4]));
    set_dw(DWM, "AccentColor", abgr(c)); set_dw(DWM, "ColorizationColor", 0xC4000000 | c); set_dw(DWM, "ColorizationAfterglow", 0xC4000000 | c);
    announce(w!("ImmersiveColorSet"));
}
fn tb_path() -> PathBuf { PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Packages\\28017CharlesMilette.TranslucentTB_v826wp6bftszj\\RoamingState\\settings.json") }
fn tb_field(s: &str, name: &str) -> Option<(usize, usize)> {
    let a = s.find("\"desktop_appearance\"")?; let k = a + s[a..].find(&format!("\"{name}\""))?;
    let c = k + s[k..].find(':')?; let q = c + s[c..].find('"')? + 1; Some((q, q + s[q..].find('"')?))
}
fn bar_now() -> (String, String) {
    let s = fs::read_to_string(tb_path()).unwrap_or_default();
    let g = |n| tb_field(&s, n).map(|(a, b)| s[a..b].to_string()).unwrap_or_default(); (g("accent"), g("color"))
}
fn set_bar(accent: &str, color: &str) {
    let Ok(mut s) = fs::read_to_string(tb_path()) else { return };
    for (n, x) in [("accent", accent), ("color", color)] { if let Some((a, b)) = tb_field(&s, n) { s.replace_range(a..b, x); } else { return; } }
    let _ = fs::write(tb_path(), s);
}
fn icons_view() -> Option<(HWND, HWND)> {
    unsafe {
        let p = FindWindowW(w!("Progman"), None).ok()?;
        let mut d = FindWindowExW(Some(p), None, w!("SHELLDLL_DefView"), None).ok();
        let mut w = None;
        while d.is_none() { w = Some(FindWindowExW(None, w, w!("WorkerW"), None).ok()?); d = FindWindowExW(w, None, w!("SHELLDLL_DefView"), None).ok(); }
        let d = d?; Some((d, FindWindowExW(Some(d), None, w!("SysListView32"), None).ok()?))
    }
}
const CURSORS: [(&str, &str, &str); 14] = [("Arrow", "aero_arrow", "arrow"), ("Help", "aero_helpsel", "help"), ("AppStarting", "aero_working", "wait"), ("Wait", "aero_busy", "busy"),
    ("Crosshair", "", "cross"), ("IBeam", "", "beam"), ("No", "aero_unavail", "no"), ("SizeNS", "aero_ns", "size4"), ("SizeWE", "aero_ew", "size3"), ("SizeNWSE", "aero_nwse", "size2"),
    ("SizeNESW", "aero_nesw", "size1"), ("SizeAll", "aero_move", "move"), ("UpArrow", "aero_up", "up"), ("Hand", "aero_link", "")];
fn set_cursor(i: usize) {
    let root = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    for (name, aero, black) in CURSORS {
        let base = match i { 0 => aero.into(), 1 => format!("{aero}_l"), 2 => format!("{aero}_xl"), 3 => format!("{black}_r"), _ => format!("{black}_rl") };
        let hit = ["cur", "ani"].iter().map(|e| format!("{base}.{e}")).find(|f| !base.starts_with('_') && !base.is_empty() && PathBuf::from(&root).join("Cursors").join(f).is_file());
        set_sz(CUR, name, &hit.map(|f| format!("%SystemRoot%\\cursors\\{f}")).unwrap_or_default());
    }
    unsafe { let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); }
}
fn cursor_now() -> usize {
    let a = sz(CUR, "Arrow").to_lowercase();
    if a.contains("arrow_rl") { 4 } else if a.contains("arrow_r.") { 3 } else if a.contains("_xl") { 2 } else if a.contains("_l.") { 1 } else { 0 }
}
const PLANS: [GUID; 3] = [GUID::zeroed(), GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238), GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a)];
fn power(set: Option<usize>) -> usize {
    unsafe {
        let Ok(m) = LoadLibraryW(w!("powrprof.dll")) else { return 0 };
        if let Some(i) = set { for n in [s!("PowerSetUserConfiguredACPowerMode"), s!("PowerSetUserConfiguredDCPowerMode")] {
            if let Some(f) = GetProcAddress(m, n) { let f: extern "system" fn(*const GUID) -> u32 = std::mem::transmute(f); f(&PLANS[i.min(2)]); }
        } }
        let mut g = GUID::zeroed();
        if let Some(f) = GetProcAddress(m, s!("PowerGetUserConfiguredACPowerMode")) { let f: extern "system" fn(*mut GUID) -> u32 = std::mem::transmute(f); f(&mut g); }
        PLANS.iter().position(|p| *p == g).unwrap_or(0)
    }
}

pub fn get(id: &str, items: &[library::Item]) -> usize {
    let cur = || library::current().and_then(|c| items.iter().position(|i| i.path == c)).unwrap_or(0);
    match id {
        "wallpaper" => cur(),
        "theme" => own("theme"),
        "accent" => { let now = accent_now(); if own("match") == 1 { 0 } else { ACCENTS.iter().position(|a| a.1 == now && a.1 != 0).unwrap_or(0) } }
        "mode" => dw(PERS, "AppsUseLightTheme").unwrap_or(1) as usize,
        "glass" => 1 - dw(PERS, "EnableTransparency").unwrap_or(1).min(1) as usize,
        "titles" => dw(DWM, "ColorPrevalence").unwrap_or(0).min(1) as usize,
        "bar" => { let (a, c) = bar_now(); match a.as_str() { "clear" if c.ends_with("00") => 0, "blur" => 1, "acrylic" => 2, "clear" => 3, "opaque" => 4, _ => 5 } }
        "align" => 1 - dw(ADV, "TaskbarAl").unwrap_or(1).min(1) as usize,
        "small" => match dw(ADV, "IconSizePreference") { Some(0) => 1, Some(2) | None => 2, _ => 0 },
        "search" => dw(SEARCH, "SearchboxTaskbarMode").unwrap_or(2).min(3) as usize,
        "seconds" => dw(ADV, "ShowSecondsInSystemClock").unwrap_or(0).min(1) as usize,
        "icons" => icons_view().map(|(_, l)| unsafe { !IsWindowVisible(l).as_bool() } as usize).unwrap_or(0),
        "cursor" => cursor_now(),
        "power" => power(None),
        "boot" => player::autostart(None) as usize,
        "undo" | "add" => 0,
        _ => own(id),
    }
}

fn remember(id: &str) {
    let p = library::dir().join("before-noren.txt");
    let mut m = read(p.clone());
    if m.contains_key(id) { return; }
    let x = match id {
        "accent" => accent_now().to_string(),
        "bar" => { let (a, c) = bar_now(); format!("{a},{c}") }
        "cursor" => CURSORS.iter().map(|c| sz(CUR, c.0)).collect::<Vec<_>>().join(","),
        _ => get(id, &[]).to_string(),
    };
    m.insert(id.into(), x); write(p, &m);
}

fn tint(it: &library::Item) -> u32 { if it.accent != 0 { it.accent } else { library::colour(&it.path) } }

pub fn set(id: &str, i: usize, items: &[library::Item]) {
    if ["accent", "mode", "glass", "titles", "bar", "align", "small", "search", "seconds", "icons", "cursor", "power"].contains(&id) { remember(id); }
    let x = i as u32;
    match id {
        "wallpaper" => if let Some(it) = items.get(i) {
            let _ = library::set_current(&it.path);
            player::tell(player::WM_CHANGED);
            if own("match") == 1 { remember("accent"); set_accent(tint(it)); }
        },
        "theme" => {
            let Some(&(_, filter, weather, bar)) = MOODS.get(i) else { return };
            let mut m = read(file());
            for (k, x) in [("filter", filter), ("weather", weather), ("theme", i)] { m.insert(k.into(), x.to_string()); }
            write(file(), &m);
            player::tell(player::WM_LOOK);
            if tb_path().is_file() { set("bar", bar, items); }
        }
        "accent" => { set_own("match", (i == 0) as usize); set_accent(if i == 0 { items.get(get("wallpaper", items)).map(tint).unwrap_or(0x8FA3B8) } else { ACCENTS[i].1 }); }
        "mode" => { set_dw(PERS, "AppsUseLightTheme", x); set_dw(PERS, "SystemUsesLightTheme", x); announce(w!("ImmersiveColorSet")); }
        "glass" => { set_dw(PERS, "EnableTransparency", 1 - x); announce(w!("ImmersiveColorSet")); }
        "titles" => { set_dw(DWM, "ColorPrevalence", x); announce(w!("ImmersiveColorSet")); }
        "bar" => { let a = accent_now(); match i { 0 => set_bar("clear", "#00000000"), 1 => set_bar("blur", "#00000040"), 2 => set_bar("acrylic", "#10101480"), 3 => set_bar("clear", &format!("#{a:06X}66")), 4 => set_bar("opaque", "#000000FF"), _ => set_bar("normal", "#00000000") } }
        "align" => { set_dw(ADV, "TaskbarAl", 1 - x); announce(w!("TraySettings")); }
        "small" => { set_dw(ADV, "IconSizePreference", [1, 0, 2][i.min(2)]); announce(w!("TraySettings")); }
        "search" => { set_dw(SEARCH, "SearchboxTaskbarMode", x); announce(w!("TraySettings")); }
        "seconds" => { set_dw(ADV, "ShowSecondsInSystemClock", x); announce(w!("TraySettings")); }
        "icons" => if get("icons", items) != i { if let Some((d, _)) = icons_view() { unsafe { SendMessageTimeoutW(d, WM_COMMAND, WPARAM(0x7402), LPARAM(0), SMTO_ABORTIFHUNG, 500, None); } } },
        "cursor" => set_cursor(i),
        "power" => { power(Some(i)); }
        "boot" => { player::autostart(Some(i == 1)); }
        "add" => if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).arg("--add").spawn(); },
        "undo" => if i == 1 {
            let p = library::dir().join("before-noren.txt");
            for (k, x) in read(p.clone()) {
                match k.as_str() {
                    "accent" => { set_own("match", 0); set_accent(x.parse().unwrap_or(0)) }
                    "bar" => if let Some((a, c)) = x.split_once(',') { set_bar(a, c) },
                    "cursor" => { for (c, f) in CURSORS.iter().zip(x.split(',')) { set_sz(CUR, c.0, f); } unsafe { let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); } }
                    _ => set(&k, x.parse().unwrap_or(0), items),
                }
            }
            let _ = fs::remove_file(p);
        },
        _ => set_own(id, i),
    }
}
