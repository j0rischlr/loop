use std::cmp::Ordering;

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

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

pub struct DetailCopy {
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub facts: String,
    pub extra: String,
    pub comment: String,
}

pub fn album_header(album: &crate::models::Album) -> DetailCopy {
    let mut facts = Vec::new();
    if album.year > 0 {
        facts.push(album.year.to_string());
    }
    if !album.genre.is_empty() {
        facts.push(album.genre.clone());
    }
    facts.push(track_count_label(album.song_count));
    if album.duration > 0 {
        facts.push(format_duration(album.duration));
    }
    let starred = if album.starred.is_empty() {
        ""
    } else {
        "Favori"
    };
    DetailCopy {
        kind: "ALBUM".into(),
        title: album.name.clone(),
        subtitle: album.artist.clone(),
        facts: join_parts(facts),
        extra: join_parts(extra_parts(
            album.play_count,
            &album.record_labels,
            &album.created,
            "",
            starred,
            None,
        )),
        comment: album.comment.clone(),
    }
}

pub fn playlist_header(playlist: &crate::models::Playlist) -> DetailCopy {
    let mut facts = vec![track_count_label(playlist.song_count)];
    if playlist.duration > 0 {
        facts.push(format_duration(playlist.duration));
    }
    DetailCopy {
        kind: "PLAYLIST".into(),
        title: playlist.name.clone(),
        subtitle: if playlist.owner.is_empty() {
            String::new()
        } else {
            format!("par {}", playlist.owner)
        },
        facts: join_parts(facts),
        extra: join_parts(extra_parts(
            playlist.play_count,
            &[],
            &playlist.created,
            &playlist.changed,
            "",
            playlist.public,
        )),
        comment: playlist.comment.clone(),
    }
}

pub fn artist_header(name: &str, album_count: u32, song_count: u32) -> DetailCopy {
    DetailCopy {
        kind: "ARTISTE".into(),
        title: name.to_string(),
        subtitle: format!(
            "{} · {}",
            track_count_label_kind(album_count, "album", "albums"),
            track_count_label_kind(song_count, "titre", "titres")
        ),
        facts: String::new(),
        extra: String::new(),
        comment: String::new(),
    }
}

pub fn genre_header(name: &str, songs: &[Track]) -> DetailCopy {
    let total: u32 = songs.iter().map(|song| song.duration).sum();
    let facts = [
        track_count_label(songs.len() as u32),
        format_duration(total),
    ]
    .join(" · ");
    DetailCopy {
        kind: "GENRE".into(),
        title: name.into(),
        subtitle: facts.clone(),
        facts,
        extra: String::new(),
        comment: String::new(),
    }
}

fn track_count_label_kind(count: u32, one: &str, many: &str) -> String {
    if count <= 1 {
        format!("{count} {one}")
    } else {
        format!("{count} {many}")
    }
}

/// Ligne technique d'un titre : format, débit, lectures.
pub fn track_tech(track: &Track) -> String {
    let mut parts = Vec::new();
    if !track.suffix.is_empty() {
        parts.push(track.suffix.to_uppercase());
    }
    if track.bit_rate > 0 {
        parts.push(format!("{} kb/s", track.bit_rate));
    }
    if track.play_count > 0 {
        parts.push(play_count_label(track.play_count));
    }
    join_parts(parts)
}

fn extra_parts(
    play_count: u64,
    labels: &[String],
    created: &str,
    changed: &str,
    starred: &str,
    public: Option<bool>,
) -> Vec<String> {
    let mut parts = Vec::new();
    if play_count > 0 {
        parts.push(play_count_label(play_count));
    }
    if !labels.is_empty() {
        parts.push(labels.join(", "));
    }
    if !created.is_empty() {
        parts.push(format!("ajouté le {}", short_date(created)));
    }
    if !changed.is_empty() && short_date(changed) != short_date(created) {
        parts.push(format!("modifié le {}", short_date(changed)));
    }
    if let Some(public) = public {
        parts.push(if public {
            "Publique".into()
        } else {
            "Privée".into()
        });
    }
    if !starred.is_empty() {
        parts.push(starred.to_string());
    }
    parts
}

pub fn play_count_label(count: u64) -> String {
    if count <= 1 {
        format!("{count} lecture")
    } else {
        format!("{count} lectures")
    }
}

fn short_date(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 10 && value.as_bytes().get(4) == Some(&b'-') {
        value[..10].to_string()
    } else {
        value.to_string()
    }
}

fn join_parts(parts: Vec<String>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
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

/// Index d'insertion : juste après le titre en cours, ou à la fin de la file.
pub fn insert_at(len: usize, index: usize, after_current: bool) -> usize {
    if !after_current || len == 0 {
        return len;
    }
    (index + 1).min(len)
}

/// Colonne triable du tableau de titres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailColumn {
    Title = 1,
    Duration = 2,
    Album = 3,
    Genre = 4,
    Year = 5,
}

impl DetailColumn {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            1 => Some(Self::Title),
            2 => Some(Self::Duration),
            3 => Some(Self::Album),
            4 => Some(Self::Genre),
            5 => Some(Self::Year),
            _ => None,
        }
    }

    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

/// `column` absent : ordre d'origine (piste ou playlist).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailSort {
    pub column: Option<DetailColumn>,
    pub dir: SortDir,
}

impl Default for DetailSort {
    fn default() -> Self {
        Self {
            column: None,
            dir: SortDir::Asc,
        }
    }
}

/// Premier clic croissant, deuxième décroissant, troisième retour à l'ordre d'origine.
pub fn cycle_column(sort: DetailSort, column: DetailColumn) -> DetailSort {
    match (sort.column, sort.dir) {
        (Some(current), SortDir::Asc) if current == column => DetailSort {
            column: Some(column),
            dir: SortDir::Desc,
        },
        (Some(current), SortDir::Desc) if current == column => DetailSort::default(),
        _ => DetailSort {
            column: Some(column),
            dir: SortDir::Asc,
        },
    }
}

/// Indices dans l'ordre affiché. Les valeurs manquantes (texte vide, année absente) restent en fin.
pub fn sort_indices(tracks: &[Track], sort: DetailSort) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    let Some(column) = sort.column else {
        return order;
    };
    order.sort_by(|&left, &right| {
        compare_column(&tracks[left], &tracks[right], column, sort.dir).then(left.cmp(&right))
    });
    order
}

fn compare_column(left: &Track, right: &Track, column: DetailColumn, dir: SortDir) -> Ordering {
    match column {
        DetailColumn::Title => cmp_text(&left.title, &right.title, dir),
        DetailColumn::Album => cmp_text(&left.album, &right.album, dir),
        DetailColumn::Genre => cmp_text(&left.genre, &right.genre, dir),
        DetailColumn::Year => cmp_missing(
            left.year <= 0,
            right.year <= 0,
            directed(left.year.cmp(&right.year), dir),
        ),
        DetailColumn::Duration => directed(left.duration.cmp(&right.duration), dir),
    }
}

fn cmp_text(left: &str, right: &str, dir: SortDir) -> Ordering {
    let left_missing = left.trim().is_empty();
    let right_missing = right.trim().is_empty();
    let folded = directed(fold_sort_key(left).cmp(&fold_sort_key(right)), dir);
    let original = directed(left.cmp(right), dir);
    cmp_missing(left_missing, right_missing, folded.then(original))
}

/// Minuscules sans signes diacritiques, pour un tri insensible à la casse et aux accents.
fn fold_sort_key(value: &str) -> String {
    value
        .nfd()
        .filter(|ch| !is_combining_mark(*ch))
        .collect::<String>()
        .to_lowercase()
}

fn directed(ordering: Ordering, dir: SortDir) -> Ordering {
    match dir {
        SortDir::Asc => ordering,
        SortDir::Desc => ordering.reverse(),
    }
}

fn cmp_missing(left_missing: bool, right_missing: bool, present: Ordering) -> Ordering {
    match (left_missing, right_missing) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => present,
    }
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
        assert_eq!(insert_at(4, 1, true), 2);
        assert_eq!(insert_at(4, 1, false), 4);
        assert_eq!(insert_at(0, 0, true), 0);
    }

    #[test]
    fn headers_keep_only_the_metadata_that_exists() {
        let album: crate::models::Album = serde_json::from_str(
            r#"{"id":"a","name":"Marée","artist":"Rives","year":2023,"genre":"Pop","songCount":5,"duration":200,"playCount":48,"comment":"Cinq","recordLabels":[{"name":"Brume"}],"created":"2023-06-12T10:00:00Z","starred":"2024-01-01"}"#,
        )
        .unwrap();
        let header = album_header(&album);
        assert_eq!(header.kind, "ALBUM");
        assert_eq!(header.facts, "2023 · Pop · 5 titres · 3:20");
        assert!(header.extra.contains("48 lectures"));
        assert!(header.extra.contains("Brume"));
        assert!(header.extra.contains("ajouté le 2023-06-12"));
        assert!(header.extra.contains("Favori"));
        assert_eq!(header.comment, "Cinq");

        let playlist: crate::models::Playlist = serde_json::from_str(
            r#"{"id":"p","name":"Soirée","songCount":4,"duration":90,"owner":"demo","public":true,"comment":"Calme","created":"2024-02-01","changed":"2024-11-03"}"#,
        )
        .unwrap();
        let header = playlist_header(&playlist);
        assert_eq!(header.subtitle, "par demo");
        assert!(header.extra.contains("Publique"));
        assert!(header.extra.contains("modifié le 2024-11-03"));
        assert!(!header.extra.contains("0 lecture"));

        let track = Track {
            artists: vec!["Les Rives".into(), "Clara Lune".into()],
            artist: "Les Rives".into(),
            suffix: "flac".into(),
            bit_rate: 896,
            play_count: 3,
            ..sample("t")
        };
        assert_eq!(track.artists_label(), "Les Rives, Clara Lune");
        assert_eq!(track_tech(&track), "FLAC · 896 kb/s · 3 lectures");
    }

    #[test]
    fn column_sort_cycles_and_keeps_missing_values_last() {
        let tracks = vec![
            row("0", "B", "Sel", "Pop", 2020, 10),
            row("1", "a", "Nuit", "", 0, 30),
            row("2", "A", "", "Jazz", 2024, 20),
            row("3", "c", "Bois", "Pop", 2020, 5),
        ];
        let none = DetailSort::default();
        assert_eq!(sort_indices(&tracks, none), vec![0, 1, 2, 3]);

        let title = cycle_column(none, DetailColumn::Title);
        assert_eq!(title.dir, SortDir::Asc);
        assert_eq!(sort_indices(&tracks, title), vec![2, 1, 0, 3]);
        let title = cycle_column(title, DetailColumn::Title);
        assert_eq!(title.dir, SortDir::Desc);
        assert_eq!(sort_indices(&tracks, title), vec![3, 0, 1, 2]);
        let title = cycle_column(title, DetailColumn::Title);
        assert_eq!(title.column, None);
        assert_eq!(sort_indices(&tracks, title), vec![0, 1, 2, 3]);

        let genre = cycle_column(title, DetailColumn::Genre);
        assert_eq!(sort_indices(&tracks, genre), vec![2, 0, 3, 1]);
        let genre = cycle_column(genre, DetailColumn::Genre);
        assert_eq!(sort_indices(&tracks, genre), vec![0, 3, 2, 1]);

        let year = DetailSort {
            column: Some(DetailColumn::Year),
            dir: SortDir::Desc,
        };
        assert_eq!(sort_indices(&tracks, year), vec![2, 0, 3, 1]);
        let duration = DetailSort {
            column: Some(DetailColumn::Duration),
            dir: SortDir::Asc,
        };
        assert_eq!(sort_indices(&tracks, duration), vec![3, 0, 2, 1]);
        let switched = cycle_column(duration, DetailColumn::Album);
        assert_eq!(switched.column, Some(DetailColumn::Album));
        assert_eq!(switched.dir, SortDir::Asc);
        assert_eq!(sort_indices(&tracks, switched), vec![3, 1, 0, 2]);

        let accented = vec![
            row("v", "Veilleuse", "Été", "Soul", 2020, 10),
            row("e1", "Écume", "Sel", "électro", 2021, 20),
            row("e2", "ecume", "été", "Electro", 2022, 30),
        ];
        let by_title = DetailSort {
            column: Some(DetailColumn::Title),
            dir: SortDir::Asc,
        };
        assert_eq!(sort_indices(&accented, by_title), vec![2, 1, 0]);
        let by_title = cycle_column(by_title, DetailColumn::Title);
        assert_eq!(sort_indices(&accented, by_title), vec![0, 1, 2]);
        let by_album = DetailSort {
            column: Some(DetailColumn::Album),
            dir: SortDir::Asc,
        };
        assert_eq!(sort_indices(&accented, by_album), vec![0, 2, 1]);
        let by_genre = DetailSort {
            column: Some(DetailColumn::Genre),
            dir: SortDir::Asc,
        };
        assert_eq!(sort_indices(&accented, by_genre), vec![2, 1, 0]);
        assert_eq!(fold_sort_key("Écume"), fold_sort_key("ecume"));
        assert_eq!(fold_sort_key("Été"), "ete");
    }

    fn row(id: &str, title: &str, album: &str, genre: &str, year: i32, duration: u32) -> Track {
        Track {
            title: title.into(),
            album: album.into(),
            genre: genre.into(),
            year,
            duration,
            ..sample(id)
        }
    }

    fn sample(id: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            album: String::new(),
            artist: String::new(),
            artist_id: String::new(),
            album_id: String::new(),
            cover_art: String::new(),
            track: 1,
            duration: 40,
            suffix: "wav".into(),
            content_type: String::new(),
            year: 0,
            genre: String::new(),
            genres: Vec::new(),
            bit_rate: 0,
            play_count: 0,
            starred: String::new(),
            disc_number: 0,
            artists: Vec::new(),
        }
    }
}
