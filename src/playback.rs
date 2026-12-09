use crate::models::Track;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::All => 1,
            Self::One => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Non",
            Self::All => "Tout",
            Self::One => "1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrevAction {
    Restart,
    Jump(usize),
}

/// Règle Subsonic : ne pas scrobbler en dessous de 30 s.
/// Au-delà, soumettre à 50 % de la durée ou à 4 minutes, le premier des deux.
pub fn should_scrobble(position_secs: u32, duration_secs: u32) -> bool {
    if duration_secs < 30 {
        return false;
    }
    let threshold = (duration_secs / 2).min(240);
    position_secs >= threshold
}

pub fn next_track(index: usize, len: usize, repeat: RepeatMode) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let index = index.min(len - 1);
    match repeat {
        RepeatMode::One => Some(index),
        RepeatMode::All => Some((index + 1) % len),
        RepeatMode::Off => {
            if index + 1 < len {
                Some(index + 1)
            } else {
                None
            }
        }
    }
}

pub fn prev_track(index: usize, len: usize, position_secs: f64, repeat: RepeatMode) -> PrevAction {
    if len == 0 || position_secs > 3.0 {
        return PrevAction::Restart;
    }
    let index = index.min(len - 1);
    if index > 0 {
        PrevAction::Jump(index - 1)
    } else if repeat == RepeatMode::All {
        PrevAction::Jump(len - 1)
    } else {
        PrevAction::Restart
    }
}

pub fn format_duration(secs: u32) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn track_count_label(count: u32) -> String {
    if count <= 1 {
        format!("{count} titre")
    } else {
        format!("{count} titres")
    }
}

pub fn album_meta(album: &crate::models::Album) -> String {
    let mut parts = Vec::new();
    if !album.artist.is_empty() {
        parts.push(album.artist.clone());
    }
    if album.year > 0 {
        parts.push(album.year.to_string());
    }
    if album.song_count > 0 {
        parts.push(track_count_label(album.song_count));
    }
    parts.join(" · ")
}

/// Place la piste de départ en tête puis mélange le reste si demandé.
pub fn queue_from(tracks: Vec<Track>, start: usize, shuffle: bool) -> (Vec<Track>, usize) {
    if tracks.is_empty() {
        return (tracks, 0);
    }
    let start = start.min(tracks.len() - 1);
    if !shuffle {
        return (tracks, start);
    }
    let current = tracks[start].clone();
    let mut rest: Vec<Track> = tracks
        .into_iter()
        .enumerate()
        .filter(|(index, _)| *index != start)
        .map(|(_, track)| track)
        .collect();
    shuffle_in_place(&mut rest);
    let mut queued = Vec::with_capacity(rest.len() + 1);
    queued.push(current);
    queued.extend(rest);
    (queued, 0)
}

pub fn index_of(tracks: &[Track], id: &str) -> usize {
    tracks.iter().position(|track| track.id == id).unwrap_or(0)
}

fn shuffle_in_place<T>(items: &mut [T]) {
    if items.len() < 2 {
        return;
    }
    let mut bytes = [0u8; 8];
    for index in (1..items.len()).rev() {
        let choice = if getrandom::getrandom(&mut bytes).is_ok() {
            u64::from_le_bytes(bytes)
        } else {
            index as u64
        };
        let swap = (choice as usize) % (index + 1);
        items.swap(index, swap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrobble_threshold_follows_subsonic_rules() {
        assert!(!should_scrobble(20, 29));
        assert!(!should_scrobble(10, 40));
        assert!(should_scrobble(20, 40));
        assert!(!should_scrobble(200, 600));
        assert!(should_scrobble(240, 600));
        assert!(should_scrobble(30, 30));
    }

    #[test]
    fn next_and_previous_respect_repeat() {
        assert_eq!(next_track(0, 3, RepeatMode::Off), Some(1));
        assert_eq!(next_track(2, 3, RepeatMode::Off), None);
        assert_eq!(next_track(2, 3, RepeatMode::All), Some(0));
        assert_eq!(next_track(1, 3, RepeatMode::One), Some(1));
        assert_eq!(prev_track(1, 3, 10.0, RepeatMode::Off), PrevAction::Restart);
        assert_eq!(prev_track(1, 3, 1.0, RepeatMode::Off), PrevAction::Jump(0));
        assert_eq!(prev_track(0, 3, 1.0, RepeatMode::All), PrevAction::Jump(2));
        assert_eq!(prev_track(0, 3, 0.2, RepeatMode::Off), PrevAction::Restart);
    }

    #[test]
    fn duration_format_and_queue_order() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_duration(3661), "1:01:01");
        let tracks = vec![sample("a"), sample("b"), sample("c")];
        let (queue, index) = queue_from(tracks.clone(), 1, false);
        assert_eq!(index, 1);
        assert_eq!(queue[1].id, "b");
        let (shuffled, index) = queue_from(tracks, 2, true);
        assert_eq!(index, 0);
        assert_eq!(shuffled[0].id, "c");
        assert_eq!(shuffled.len(), 3);
    }

    fn sample(id: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            album: String::new(),
            artist: String::new(),
            album_id: String::new(),
            cover_art: String::new(),
            track: 1,
            duration: 40,
            suffix: "wav".into(),
            content_type: String::new(),
        }
    }
}
