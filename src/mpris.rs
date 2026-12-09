//! MPRIS (`org.mpris.MediaPlayer2.loop`) pour les touches multimédia, Waybar et playerctl.
//!
//! Les événements D-Bus arrivent sur un canal. Le fil de l'interface les lit,
//! pour ne jamais rappeler Slint depuis le fil du bus.

use std::sync::mpsc;
use std::time::Duration;

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};

pub fn attach(tx: mpsc::Sender<MediaControlEvent>) -> Result<MediaControls, String> {
    let mut controls = MediaControls::new(PlatformConfig {
        dbus_name: "loop",
        display_name: "Loop",
        hwnd: None,
    })
    .map_err(|err| format!("MPRIS indisponible ({err:?})."))?;
    controls
        .attach(move |event| {
            let _ = tx.send(event);
        })
        .map_err(|err| format!("MPRIS indisponible ({err:?})."))?;
    Ok(controls)
}

pub struct NowPlaying<'a> {
    pub title: &'a str,
    pub album: &'a str,
    pub artist: &'a str,
    pub cover: &'a str,
    pub duration: Option<Duration>,
    pub playing: bool,
    pub position: Duration,
    pub volume: f64,
}

pub fn push(controls: &mut MediaControls, now: NowPlaying<'_>) {
    let cover_url = if now.cover.is_empty() {
        None
    } else {
        Some(now.cover)
    };
    let _ = controls.set_metadata(MediaMetadata {
        title: if now.title.is_empty() {
            None
        } else {
            Some(now.title)
        },
        album: if now.album.is_empty() {
            None
        } else {
            Some(now.album)
        },
        artist: if now.artist.is_empty() {
            None
        } else {
            Some(now.artist)
        },
        cover_url,
        duration: now.duration,
    });
    let progress = Some(MediaPosition(now.position));
    let playback = if now.duration.is_none() {
        MediaPlayback::Stopped
    } else if now.playing {
        MediaPlayback::Playing { progress }
    } else {
        MediaPlayback::Paused { progress }
    };
    let _ = controls.set_playback(playback);
    let _ = controls.set_volume(now.volume.clamp(0.0, 1.0));
}
