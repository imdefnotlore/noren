use std::{sync::{mpsc::{channel, RecvTimeoutError, Sender}, Arc, Mutex}, time::{Duration, Instant}};
use windows::core::*;
use windows::Media::Control::*;
use windows::Storage::Streams::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Default)]
pub struct Song { pub title: String, pub artist: String, pub playing: bool, pub at: f64, pub len: f64, pub seen: Option<Instant>, pub art: Arc<Vec<u8>>, pub turn: u32 }
impl Song {
    pub fn now(&self) -> f64 { let e = if self.playing { self.seen.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.) } else { 0. }; if self.len > 0. { (self.at + e).min(self.len) } else { 0. } }
}
#[derive(Clone, Copy)]
pub enum Press { Back, Toggle, Skip }

pub struct Music { song: Arc<Mutex<Song>>, tx: Sender<Press> }
impl Music {
    pub fn listen() -> Music {
        let song = Arc::new(Mutex::new(Song::default())); let out = Arc::downgrade(&song);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
            let Ok(m) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|a| a.join()) else { return };
            loop {
                let Some(o) = out.upgrade() else { return };
                let old = o.lock().unwrap().clone();
                let new = look(&m, &old).unwrap_or_default();
                *o.lock().unwrap() = new; drop(o);
                match rx.recv_timeout(Duration::from_millis(1000)) {
                    Ok(p) => { if let Ok(s) = m.GetCurrentSession() {
                        let _ = match p { Press::Back => s.TrySkipPreviousAsync(), Press::Toggle => s.TryTogglePlayPauseAsync(), Press::Skip => s.TrySkipNextAsync() }.and_then(|a| a.join());
                    } std::thread::sleep(Duration::from_millis(120)); }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Music { song, tx }
    }
    pub fn song(&self) -> Song { self.song.lock().unwrap().clone() }
    pub fn press(&self, p: Press) { let _ = self.tx.send(p); }
    pub fn pretend(&self, s: Song) { *self.song.lock().unwrap() = s; }
    pub fn silent() -> Music { Music { song: Default::default(), tx: channel().0 } }
}

fn look(m: &GlobalSystemMediaTransportControlsSessionManager, old: &Song) -> Result<Song> {
    let s = m.GetCurrentSession()?;
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (p.Title()?.to_string(), p.Artist()?.to_string());
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let (mut at, mut len) = (0., 0.);
    if let Ok(t) = s.GetTimelineProperties() {
        len = (t.EndTime()?.Duration - t.StartTime()?.Duration) as f64 / 1e7;
        at = t.Position()?.Duration as f64 / 1e7;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.);
        let then = t.LastUpdatedTime()?.UniversalTime as f64 / 1e7 - 11_644_473_600.;
        if playing && then > 0. { at += (now - then).clamp(0., len.max(0.)); }
    }
    let same = old.title == title && old.artist == artist;
    let (mut art, mut turn) = (old.art.clone(), old.turn);
    if !same || art.is_empty() {
        let fresh = (|| -> Result<Vec<u8>> {
            let r = p.Thumbnail()?.OpenReadAsync()?.join()?; let n = r.Size()? as u32;
            if n == 0 || n > 8_000_000 { return Ok(vec![]); }
            let d = DataReader::CreateDataReader(&r)?; d.LoadAsync(n)?.join()?;
            let mut b = vec![0u8; n as usize]; d.ReadBytes(&mut b)?; Ok(b)
        })().unwrap_or_default();
        if !same || !fresh.is_empty() { art = Arc::new(fresh); turn = turn.wrapping_add(1); }
    }
    Ok(Song { title, artist, playing, at, len, seen: Some(Instant::now()), art, turn })
}
