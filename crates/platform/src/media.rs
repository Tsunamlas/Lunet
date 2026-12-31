//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::Post;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Instant;
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Debug)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    /// How many apps offer something to play.
    pub sources: usize,
}
impl Track {
    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.can_next, self.can_prev, self.can_seek, self.sources)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.can_next, o.can_prev, o.can_seek, o.sources)
            && (self.now() - o.now()).abs() < 1.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    /// Sessions came or went; look again.
    Sessions,
    /// Something about the current one changed.
    Changed,
    /// Title or cover changed.
    Song,
    Metadata,
    Artwork,
    Probe,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Jump(i32),
    /// Follow the next app that has something to play.
    Other,
    Players,
    Preview(u64, Button),
}

/// Only merge notifications when the resulting command performs all required
/// reads. User actions and queued metadata/artwork each need their own turn.
fn merge_notice(a: Cmd, b: Cmd) -> Option<Cmd> {
    use Cmd::*;
    match (a,b) {
        (Sessions,Sessions) => Some(Sessions),
        (Song,Song | Changed | Players) | (Changed | Players,Song) => Some(Song),
        (Changed,Changed) => Some(Changed),
        (Players,Players | Changed) | (Changed,Players) => Some(Players),
        _ => None,
    }
}

#[test]
fn notifications_can_merge_but_transport_and_cover_messages_cannot() {
    use Cmd::*;
    assert_eq!(merge_notice(Changed,Players),Some(Players));
    assert_eq!(merge_notice(Players,Song),Some(Song));
    for next in [Next,Prev,Toggle,Seek(12.),Jump(-10),Metadata,Artwork] {
        assert_eq!(merge_notice(Changed,next),None);
        assert_eq!(merge_notice(next,Players),None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Jump(i32),
    Previous,
    Play,
    Pause,
    Next,
}

/// Window previews need only the transport state, even for players that are not current.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

struct Transport {
    key: u64,
    app: String,
    session: Session,
    token: i64,
}
impl Transport {
    fn new(key: u64, session: Session, tx: &Sender<Cmd>) -> Result<Self> {
        let app = session.SourceAppUserModelId()?.to_string();
        let tx = tx.clone();
        let token = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Cmd::Players);
            Ok(())
        }))?;
        Ok(Self { key, app, session, token })
    }

    fn state(&self) -> Result<Player> {
        let info = self.session.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        Ok(Player {
            key: self.key,
            app: self.app.clone(),
            playing,
            can_seek: c.IsPlaybackPositionEnabled().unwrap_or(false),
            can_play_pause: c.IsPlayPauseToggleEnabled()? || if playing { c.IsPauseEnabled()? } else { c.IsPlayEnabled()? },
            can_prev: c.IsPreviousEnabled()?,
            can_next: c.IsNextEnabled()?,
        })
    }

    fn press(&self, button: Button) -> Result<()> {
        let s = &self.session;
        let info = s.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        match button {
            Button::Jump(delta) => jump(s, delta)?,
            Button::Previous if c.IsPreviousEnabled()? => {
                s.TrySkipPreviousAsync()?;
            }
            Button::Next if c.IsNextEnabled()? => {
                s.TrySkipNextAsync()?;
            }
            Button::Pause if playing && c.IsPauseEnabled()? => {
                s.TryPauseAsync()?;
            }
            Button::Play if !playing && c.IsPlayEnabled()? => {
                s.TryPlayAsync()?;
            }
            Button::Play | Button::Pause if playing == (button == Button::Pause) && c.IsPlayPauseToggleEnabled()? => {
                s.TryTogglePlayPauseAsync()?;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.token);
    }
}

const TICKS: f64 = 1e7;

fn jump_target(position: f64, delta: i32, duration: f64) -> f64 {
    (position + f64::from(delta)).clamp(0.0, duration.max(0.0))
}

fn jump(s: &Session, delta: i32) -> Result<()> {
    // Read the owning session on click, even if another app is the system player.
    let t = read(s, &Default::default(), 1)?;
    if t.can_seek {
        let target = jump_target(t.now(),delta,t.duration);
        s.TryChangePlaybackPositionAsync((target * TICKS) as i64)?;
    }
    Ok(())
}

#[test]
fn seeks_stay_inside_the_track() {
    assert_eq!(jump_target(3.0,-10,200.0),0.0);
    assert_eq!(jump_target(195.0,10,200.0),200.0);
    assert_eq!(jump_target(75.5,-10,200.0),65.5);
}


fn cover(r: &IRandomAccessStreamReference) -> Option<Pixels> {
    let s = r.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok()?;
    if n == 0 || n > 20_000_000 {
        return None;
    }
    let rd = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    rd.LoadAsync(n as u32).ok()?.join().ok()?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b).ok()?;
    image::decode(&b, 400).ok()
}

struct Watch {
    session: Session,
    tokens: [i64; 3],
}
impl Watch {
    fn new(session: Session, tx: &Sender<Cmd>) -> Result<Watch> {
        let send = |c: Cmd| {
            let tx = tx.clone();
            move || {
                let _ = tx.send(c);
                Ok(())
            }
        };
        let (a, b, c) = (send(Cmd::Song), send(Cmd::Changed), send(Cmd::Changed));
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| a()))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| b()))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| c()))?,
        ];
        Ok(Watch { session, tokens })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn read(s: &Session, song: &(String, String, Option<Arc<Pixels>>), sources: usize) -> Result<Track> {
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let t = s.GetTimelineProperties()?;
    let playing = i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let end = t.EndTime()?.Duration as f64 / TICKS - t.StartTime()?.Duration as f64 / TICKS;
    // The position is as old as its timestamp says.
    let stamp = t.LastUpdatedTime()?.UniversalTime as f64 / TICKS - 11_644_473_600.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if playing && stamp > 1e9 { (now - stamp).clamp(0.0, 6.0 * 3600.0) } else { 0.0 };
    Ok(Track {
        app: s.SourceAppUserModelId()?.to_string(),
        title: song.0.clone(),
        artist: song.1.clone(),
        cover: song.2.clone(),
        playing,
        position: (t.Position()?.Duration as f64 / TICKS + age).max(0.0),
        duration: end.max(0.0),
        at: Instant::now(),
        can_next: c.IsNextEnabled()?,
        can_prev: c.IsPreviousEnabled()?,
        can_seek: c.IsPlaybackPositionEnabled()? && end > 0.0,
        sources,
    })
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
        let Ok(m) = Manager::RequestAsync().and_then(|a| a.join()) else { return };
        let send = own.clone();
        let _ = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let send = own.clone();
        let _ = m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        // Neither a remote thumbnail nor a slow player should block transport commands.
        let (request, requests) = channel::<(u64, Session, bool)>();
        let (meta, metadata) = channel();
        let (art, artwork) = channel();
        let (decode, images) = channel::<(u64, GlobalSystemMediaTransportControlsSessionMediaProperties)>();
        let wake = own.clone();
        crate::util::thread("track-title", move || {
            while let Ok(mut job) = requests.recv() {
                while let Ok(next) = requests.try_recv() {
                    job = (next.0, next.1, next.2 || job.2);
                }
                let (id, s, force) = job;
                if let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|a| a.join()) {
                    let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                    let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                    let _ = meta.send((id, title, artist, p, force));
                    let _ = wake.send(Cmd::Metadata);
                }
            }
        });
        let wake = own.clone();
        crate::util::thread("track-cover", move || {
            while let Ok(mut job) = images.recv() {
                while let Ok(next) = images.try_recv() { job = next; }
                let _ = art.send((job.0, job.1.Thumbnail().ok().and_then(|t| cover(&t)).map(Arc::new)));
                let _ = wake.send(Cmd::Artwork);
            }
        });
        let mut session_id = 0;
        let mut image_id = 0;
        let mut probe = Instant::now();
        let mut retries = 0;
        let mut watch: Option<Watch> = None;
        let mut picked: Option<String> = None;
        let mut song = (String::new(), String::new(), None);
        let mut last: Option<Track> = None;
        let mut seeking: Option<(Instant,f64)> = None;
        let mut cmd = Cmd::Sessions;
        let mut transports = Vec::new();
        let mut players = Vec::new();
        let mut sequence = 0;
        let mut all: Vec<Session> = vec![];
        let mut pending = None;
        loop {
            if cmd == Cmd::Sessions {
                let sessions: Vec<_> = m.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default();
                // A stale preview click must never control a replacement session.
                if sessions != all || transports.len() != sessions.len() {
                    all = sessions;
                    transports = all.iter().filter_map(|s| {
                        sequence += 1;
                        Transport::new(sequence, s.clone(), &own).ok()
                    }).collect();
                }
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = p.press(button);
                }
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Players | Cmd::Song) {
                let next: Vec<_> = transports.iter().filter_map(|p| p.state().ok()).collect();
                if players != next {
                    players = next;
                    post_players(players.clone());
                }
            }
            let name = |s: &Session| s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
            if cmd == Cmd::Other && all.len() > 1 {
                let at = watch.as_ref().and_then(|w| all.iter().position(|s| name(s) == name(&w.session))).unwrap_or(0);
                picked = Some(name(&all[(at + 1) % all.len()]));
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Other) || watch.is_none() {
                let chosen = picked.as_ref().and_then(|p| all.iter().find(|s| name(s) == *p).cloned()).or_else(|| m.GetCurrentSession().ok());
                let same = matches!((&watch, &chosen), (Some(w), Some(c)) if w.session == *c);
                if !same {
                    session_id += 1;
                    image_id += 1;
                    song = Default::default();
                    watch = chosen.and_then(|c| Watch::new(c, &own).ok());
                    cmd = Cmd::Song;
                }
            }
            if matches!(cmd,Cmd::Next | Cmd::Prev | Cmd::Other) || watch.is_none() { seeking = None; }
            // The probe already read the timeline. Its asynchronous answer
            // only warrants a second read if it actually changes the track.
            let mut refresh = !matches!(cmd, Cmd::Metadata | Cmd::Artwork)
                || watch.is_none() || last.is_none() || seeking.is_some();
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match cmd {
                    Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
                    Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                    Cmd::Jump(delta) => jump(s,delta),
                    Cmd::Seek(t) => {
                        seeking = Some((Instant::now(),t));
                        s.TryChangePlaybackPositionAsync((t * TICKS) as i64).map(|_| ())
                    },
                    _ => Ok(()),
                };
                use std::time::Duration;
                if matches!(cmd, Cmd::Next | Cmd::Prev | Cmd::Preview(_, Button::Previous | Button::Next)) {
                    retries = 3;
                    probe = Instant::now() + Duration::from_millis(160);
                }
                if cmd == Cmd::Song || Instant::now() >= probe {
                    let _ = request.send((session_id, s.clone(), cmd == Cmd::Song));
                    let ms = if retries > 0 { retries -= 1; 300 } else { 3000 };
                    probe = Instant::now() + Duration::from_millis(ms);
                }
                if cmd == Cmd::Metadata {
                    if let Ok((id, title, artist, props, force)) = metadata.try_recv() {
                        if id == session_id && (force || title != song.0 || artist != song.1) {
                            image_id += 1;
                            if title != song.0 || artist != song.1 {
                                song = (title, artist, None);
                                refresh = true;
                            }
                            let _ = decode.send((image_id, props));
                        }
                    }
                }
                if cmd == Cmd::Artwork {
                    if let Ok((id, cover)) = artwork.try_recv() {
                        if id == image_id && song.2 != cover {
                            song.2 = cover;
                            refresh = true;
                        }
                    }
                }
            } else {
                song = Default::default();
            }
            if refresh {
                let now = watch.as_ref().and_then(|w| read(&w.session, &song, all.len()).ok()).filter(|t| !t.title.is_empty());
                // Ignore stale timeline events after a seek, even for paused players.
                // Re-read just the timeline, without requesting new artwork.
                let mut sync = false;
                if let Some((at,target)) = seeking {
                    let same = now.as_ref().zip(last.as_ref()).is_some_and(|(n,l)|
                        n.app == l.app && n.title == l.title && n.artist == l.artist);
                    let elapsed = at.elapsed().as_secs_f64();
                    let confirmed = now.as_ref().is_some_and(|t| {
                        let expected = (target + if t.playing { elapsed } else { 0.0 }).min(t.duration);
                        (t.now()-expected).abs() < 0.85
                    });
                    if !same || confirmed || elapsed >= 2.5 {
                        seeking = None;
                        sync = true;
                    }
                }
                if sync || (seeking.is_none() && now != last) {
                    last = now.clone();
                    post(now);
                }
            }
            let wake = if seeking.is_some() { probe.min(Instant::now()+std::time::Duration::from_millis(100)) } else { probe };
            cmd = if let Some(next) = pending.take() { next } else if watch.is_some() {
                match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
                    Ok(c) => c,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Cmd::Probe,
                    Err(_) => break,
                }
            } else { match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            }};
            // Players announce every change several times over.
            while matches!(cmd, Cmd::Changed | Cmd::Players | Cmd::Song | Cmd::Sessions) {
                let Ok(next) = rx.try_recv() else { break };
                if let Some(combined) = merge_notice(cmd,next) {
                    cmd = combined;
                } else if cmd == Cmd::Changed && !matches!(next, Cmd::Metadata | Cmd::Artwork) {
                    // An action already reads the timeline. Dispatch it first.
                    cmd = next;
                    break;
                } else {
                    pending = Some(next);
                    break;
                }
            }
        }
    });
    tx
}
