//! Indexation et lecture d'un dossier musical local via Symphonia.
//!
//! 100 % Rust sûr (`#![forbid(unsafe_code)]`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use md5::{Digest, Md5};
use symphonia::core::codecs::CODEC_TYPE_NULL;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey, Visual};
use symphonia::core::probe::Hint;

use crate::covers;
use crate::error::Error;
use crate::models::{
    Album, AlbumDetail, Artist, ArtistDetail, Genre, Playlist, PlaylistDetail,
    SearchResult, StarredResult, Track,
};

const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "m4a", "mp4", "aac", "alac", "ogg", "oga", "wav", "aiff", "aif",
];

const COVER_NAMES: &[&str] = &[
    "cover.jpg",
    "cover.jpeg",
    "cover.png",
    "folder.jpg",
    "folder.jpeg",
    "folder.png",
    "front.jpg",
    "front.jpeg",
    "front.png",
    "album.jpg",
    "album.jpeg",
    "album.png",
];

#[derive(Debug, Clone, Default)]
pub struct LocalStars {
    pub songs: HashSet<String>,
    pub albums: HashSet<String>,
    pub artists: HashSet<String>,
}

#[derive(Debug, Clone)]
enum CoverSource {
    File(PathBuf),
    Embedded(PathBuf),
}

pub struct LocalLibrary {
    root: PathBuf,
    tracks: Vec<Track>,
    track_paths: HashMap<String, PathBuf>,
    albums: Vec<Album>,
    album_tracks: HashMap<String, Vec<String>>,
    artists: Vec<Artist>,
    artist_albums: HashMap<String, Vec<String>>,
    playlists: Vec<Playlist>,
    playlist_tracks: HashMap<String, Vec<String>>,
    genres: Vec<Genre>,
    covers: HashMap<String, CoverSource>,
    stars: Mutex<LocalStars>,
}

impl LocalLibrary {
    pub fn scan(raw_path: &str, stars: LocalStars) -> Result<Self, Error> {
        let expanded = expand_tilde(raw_path.trim())?;
        if !expanded.exists() {
            return Err(Error::message("Ce dossier n'existe pas."));
        }
        if !expanded.is_dir() {
            return Err(Error::message("Le chemin indiqué n'est pas un dossier."));
        }
        let root = fs::canonicalize(&expanded).unwrap_or(expanded);

        let mut audio_files = Vec::new();
        let mut playlist_files = Vec::new();
        collect_files(&root, &mut audio_files, &mut playlist_files)?;

        if audio_files.is_empty() {
            return Err(Error::message("Aucun fichier audio trouvé dans ce dossier."));
        }

        let mut tracks = Vec::new();
        let mut track_paths = HashMap::new();
        let mut path_to_track_id = HashMap::new();
        let mut covers: HashMap<String, CoverSource> = HashMap::new();
        let mut album_map: BTreeMap<String, (Album, Vec<String>, SystemTime)> = BTreeMap::new();
        let mut artist_map: BTreeMap<String, Artist> = BTreeMap::new();
        let mut artist_albums: HashMap<String, Vec<String>> = HashMap::new();
        let mut genre_counts: BTreeMap<String, (u32, HashSet<String>)> = BTreeMap::new();

        for path in audio_files {
            let meta = read_audio_metadata(&path);
            let mtime = fs::metadata(&path)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);

            let track_id = short_id("t", &path.to_string_lossy());
            let artist_name = if meta.artist.is_empty() {
                "Artiste inconnu".to_string()
            } else {
                meta.artist
            };
            let album_name = if meta.album.is_empty() {
                path.parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Album inconnu".to_string())
            } else {
                meta.album
            };

            let artist_id = short_id("ar", &artist_name.to_lowercase());
            let album_key = format!("{}::{}", artist_id, album_name.to_lowercase());
            let album_id = short_id("a", &album_key);

            let cover_id = if let Some(folder_cover) = path.parent().and_then(find_folder_cover) {
                let cid = short_id("c", &folder_cover.to_string_lossy());
                covers.entry(cid.clone()).or_insert(CoverSource::File(folder_cover));
                cid
            } else if meta.has_embedded_cover {
                let cid = short_id("c", &album_id);
                covers
                    .entry(cid.clone())
                    .or_insert_with(|| CoverSource::Embedded(path.clone()));
                cid
            } else {
                String::new()
            };

            let suffix = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();

            let track = Track {
                id: track_id.clone(),
                title: meta.title,
                album: album_name.clone(),
                artist: artist_name.clone(),
                artist_id: artist_id.clone(),
                album_id: album_id.clone(),
                cover_art: cover_id.clone(),
                track: meta.track_number,
                duration: meta.duration_secs,
                suffix,
                content_type: String::new(),
                year: meta.year,
                genre: meta.genre.clone(),
                genres: if meta.genre.is_empty() {
                    Vec::new()
                } else {
                    vec![meta.genre.clone()]
                },
                bit_rate: 0,
                play_count: 0,
                starred: if stars.songs.contains(&track_id) {
                    "1".into()
                } else {
                    String::new()
                },
                disc_number: meta.disc_number,
                artists: vec![artist_name.clone()],
            };

            path_to_track_id.insert(path.clone(), track_id.clone());
            track_paths.insert(track_id.clone(), path);
            tracks.push(track.clone());

            let entry = album_map.entry(album_id.clone()).or_insert_with(|| {
                (
                    Album {
                        id: album_id.clone(),
                        name: album_name.clone(),
                        artist: artist_name.clone(),
                        artist_id: artist_id.clone(),
                        cover_art: cover_id.clone(),
                        song_count: 0,
                        duration: 0,
                        year: meta.year,
                        genre: meta.genre.clone(),
                        genres: if meta.genre.is_empty() {
                            Vec::new()
                        } else {
                            vec![meta.genre.clone()]
                        },
                        play_count: 0,
                        created: format_iso_time(mtime),
                        comment: String::new(),
                        starred: if stars.albums.contains(&album_id) {
                            "1".into()
                        } else {
                            String::new()
                        },
                        record_labels: Vec::new(),
                        release_types: Vec::new(),
                    },
                    Vec::new(),
                    mtime,
                )
            });

            entry.0.song_count += 1;
            entry.0.duration += meta.duration_secs;
            if entry.0.cover_art.is_empty() && !cover_id.is_empty() {
                entry.0.cover_art = cover_id.clone();
            }
            if mtime > entry.2 {
                entry.2 = mtime;
                entry.0.created = format_iso_time(mtime);
            }
            entry.1.push(track_id);

            let art_entry = artist_map.entry(artist_id.clone()).or_insert_with(|| Artist {
                id: artist_id.clone(),
                name: artist_name.clone(),
                album_count: 0,
                cover_art: cover_id.clone(),
                song_count: Some(0),
                play_count: Some(0),
                starred: if stars.artists.contains(&artist_id) {
                    "1".into()
                } else {
                    String::new()
                },
            });
            if art_entry.cover_art.is_empty() && !cover_id.is_empty() {
                art_entry.cover_art = cover_id;
            }
            if let Some(sc) = art_entry.song_count.as_mut() {
                *sc += 1;
            }
            let albs = artist_albums.entry(artist_id).or_default();
            if !albs.contains(&album_id) {
                albs.push(album_id.clone());
                art_entry.album_count += 1;
            }

            if !meta.genre.is_empty() {
                let g = genre_counts
                    .entry(meta.genre)
                    .or_insert_with(|| (0, HashSet::new()));
                g.0 += 1;
                g.1.insert(album_id);
            }
        }

        let track_by_id: HashMap<&str, &Track> =
            tracks.iter().map(|t| (t.id.as_str(), t)).collect();

        let mut albums = Vec::with_capacity(album_map.len());
        let mut album_tracks = HashMap::with_capacity(album_map.len());
        for (aid, (mut alb, mut tids, _)) in album_map {
            tids.sort_by_key(|id| {
                track_by_id
                    .get(id.as_str())
                    .map(|t| (t.disc_number, t.track, t.title.to_lowercase()))
                    .unwrap_or((0, 0, String::new()))
            });
            if alb.song_count == 1 {
                alb.release_types.push("single".into());
            }
            album_tracks.insert(aid, tids);
            albums.push(alb);
        }

        let artists: Vec<Artist> = artist_map.into_values().collect();
        let genres: Vec<Genre> = genre_counts
            .into_iter()
            .map(|(value, (song_count, alb_set))| Genre {
                value,
                song_count,
                album_count: alb_set.len() as u32,
            })
            .collect();

        let mut playlists = Vec::new();
        let mut playlist_tracks = HashMap::new();
        for pl_path in playlist_files {
            if let Some((pl, tids)) = parse_m3u(&pl_path, &path_to_track_id, &track_by_id) {
                playlist_tracks.insert(pl.id.clone(), tids);
                playlists.push(pl);
            }
        }

        Ok(Self {
            root,
            tracks,
            track_paths,
            albums,
            album_tracks,
            artists,
            artist_albums,
            playlists,
            playlist_tracks,
            genres,
            covers,
            stars: Mutex::new(stars),
        })
    }

    pub fn root_path(&self) -> &Path {
        &self.root
    }

    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn album_count(&self) -> usize {
        self.albums.len()
    }

    pub fn stars_snapshot(&self) -> LocalStars {
        self.stars.lock().expect("stars").clone()
    }

    pub fn album_list(&self, offset: u32, size: u32) -> Vec<Album> {
        let mut list = self.albums.clone();
        list.sort_by_key(|a| a.name.to_lowercase());
        list.into_iter()
            .skip(offset as usize)
            .take(size as usize)
            .collect()
    }

    pub fn newest_albums(&self, size: u32) -> Vec<Album> {
        let mut list = self.albums.clone();
        list.sort_by(|a, b| b.created.cmp(&a.created));
        list.truncate(size as usize);
        list
    }

    pub fn recent_albums(&self, size: u32) -> Vec<Album> {
        self.newest_albums(size)
    }

    pub fn random_albums(&self, size: u32) -> Vec<Album> {
        let mut list = self.albums.clone();
        if list.is_empty() {
            return list;
        }
        let mut buf = [0u8; 8];
        let seed = if getrandom::getrandom(&mut buf).is_ok() {
            u64::from_le_bytes(buf) as usize
        } else {
            0
        };
        let rot = seed % list.len();
        list.rotate_left(rot);
        list.truncate(size as usize);
        list
    }

    pub fn artists(&self) -> Vec<Artist> {
        self.artists.clone()
    }

    pub fn artist(&self, id: &str) -> Result<ArtistDetail, Error> {
        let artist = self
            .artists
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| Error::message("Artiste introuvable."))?;
        let album_ids = self.artist_albums.get(id).cloned().unwrap_or_default();
        let albums = album_ids
            .iter()
            .filter_map(|aid| self.albums.iter().find(|a| &a.id == aid).cloned())
            .collect();
        Ok(ArtistDetail { artist, albums })
    }

    pub fn album(&self, id: &str) -> Result<AlbumDetail, Error> {
        let album = self
            .albums
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| Error::message("Album introuvable."))?;
        let tids = self.album_tracks.get(id).cloned().unwrap_or_default();
        let songs = tids
            .iter()
            .filter_map(|tid| self.tracks.iter().find(|t| &t.id == tid).cloned())
            .collect();
        Ok(AlbumDetail { album, songs })
    }

    pub fn playlists(&self) -> Vec<Playlist> {
        self.playlists.clone()
    }

    pub fn playlist(&self, id: &str) -> Result<PlaylistDetail, Error> {
        let playlist = self
            .playlists
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| Error::message("Playlist introuvable."))?;
        let tids = self.playlist_tracks.get(id).cloned().unwrap_or_default();
        let songs = tids
            .iter()
            .filter_map(|tid| self.tracks.iter().find(|t| &t.id == tid).cloned())
            .collect();
        Ok(PlaylistDetail { playlist, songs })
    }

    pub fn genres(&self) -> Vec<Genre> {
        self.genres.clone()
    }

    pub fn all_songs_by_genre(&self, genre: &str) -> Vec<Track> {
        self.tracks
            .iter()
            .filter(|t| t.genre.eq_ignore_ascii_case(genre))
            .cloned()
            .collect()
    }

    pub fn search(&self, query: &str) -> SearchResult {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return SearchResult {
                artists: Vec::new(),
                albums: Vec::new(),
                songs: Vec::new(),
            };
        }
        let artists = self
            .artists
            .iter()
            .filter(|a| a.name.to_lowercase().contains(&q))
            .take(12)
            .cloned()
            .collect();
        let albums = self
            .albums
            .iter()
            .filter(|a| {
                a.name.to_lowercase().contains(&q) || a.artist.to_lowercase().contains(&q)
            })
            .take(16)
            .cloned()
            .collect();
        let songs = self
            .tracks
            .iter()
            .filter(|t| {
                t.title.to_lowercase().contains(&q)
                    || t.artist.to_lowercase().contains(&q)
                    || t.album.to_lowercase().contains(&q)
            })
            .take(30)
            .cloned()
            .collect();
        SearchResult {
            artists,
            albums,
            songs,
        }
    }

    pub fn starred(&self) -> StarredResult {
        let stars = self.stars.lock().expect("stars");
        StarredResult {
            artists: self
                .artists
                .iter()
                .filter(|a| stars.artists.contains(&a.id))
                .cloned()
                .collect(),
            albums: self
                .albums
                .iter()
                .filter(|a| stars.albums.contains(&a.id))
                .cloned()
                .collect(),
            songs: self
                .tracks
                .iter()
                .filter(|t| stars.songs.contains(&t.id))
                .cloned()
                .collect(),
        }
    }

    pub fn star_song(&self, id: &str, starred: bool) {
        let mut s = self.stars.lock().expect("stars");
        if starred {
            s.songs.insert(id.to_string());
        } else {
            s.songs.remove(id);
        }
    }

    pub fn star_album(&self, id: &str, starred: bool) {
        let mut s = self.stars.lock().expect("stars");
        if starred {
            s.albums.insert(id.to_string());
        } else {
            s.albums.remove(id);
        }
    }

    pub fn star_artist(&self, id: &str, starred: bool) {
        let mut s = self.stars.lock().expect("stars");
        if starred {
            s.artists.insert(id.to_string());
        } else {
            s.artists.remove(id);
        }
    }

    pub fn cover(&self, id: &str, size: u32) -> Result<Vec<u8>, Error> {
        let Some(src) = self.covers.get(id) else {
            return Err(Error::message("Pochette indisponible."));
        };
        let bytes = match src {
            CoverSource::File(path) => {
                fs::read(path).map_err(|_| Error::message("Pochette indisponible."))?
            }
            CoverSource::Embedded(path) => extract_embedded_cover(path)?,
        };
        let img = covers::decode_image(&bytes)?;
        covers::encode_png(&covers::fit_within(img, size))
    }

    pub fn artist_portrait(&self, artist: &Artist) -> Result<Vec<u8>, Error> {
        if artist.cover_art.is_empty() {
            return Err(Error::message("Portrait indisponible."));
        }
        self.cover(&artist.cover_art, 480)
    }

    pub fn playlist_cover(&self, playlist: &Playlist) -> Result<Vec<u8>, Error> {
        if !playlist.cover_art.is_empty() {
            return self.cover(&playlist.cover_art, 480);
        }
        self.playlist_mosaic(&playlist.id)
    }

    pub fn playlist_mosaic(&self, id: &str) -> Result<Vec<u8>, Error> {
        let detail = self.playlist(id)?;
        mosaic_from_tracks(&detail.songs, |cid| self.cover(cid, 300))
    }

    pub fn genre_mosaic(&self, genre: &str) -> Result<Vec<u8>, Error> {
        let songs = self.all_songs_by_genre(genre);
        mosaic_from_tracks(&songs, |cid| self.cover(cid, 300))
    }

    pub fn stream_url(&self, id: &str) -> String {
        self.track_paths
            .get(id)
            .map(|p| format!("file://{}", p.display()))
            .unwrap_or_default()
    }
}

fn mosaic_from_tracks(
    songs: &[Track],
    fetch: impl Fn(&str) -> Result<Vec<u8>, Error>,
) -> Result<Vec<u8>, Error> {
    let mut tiles = Vec::new();
    let mut seen = HashSet::new();
    for song in songs {
        let cid = song.cover_id();
        if cid.is_empty() || !seen.insert(cid.to_string()) {
            continue;
        }
        if let Ok(img) = covers::load_cached_or_fetch(cid, || fetch(cid)) {
            tiles.push(img);
        }
        if tiles.len() == 4 {
            break;
        }
    }
    if tiles.is_empty() {
        return Err(Error::message("Pochette indisponible."));
    }
    let image = if tiles.len() == 1 {
        tiles.remove(0)
    } else {
        covers::mosaic(&tiles)
    };
    covers::encode_png(&image)
}

fn expand_tilde(raw: &str) -> Result<PathBuf, Error> {
    if raw.is_empty() {
        return Err(Error::message("Indiquez un chemin de dossier."));
    }
    if raw == "~" || raw.starts_with("~/") {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .ok_or_else(|| Error::message("Impossible de résoudre le dossier personnel."))?;
        let rest = raw.strip_prefix("~/").unwrap_or("");
        return Ok(PathBuf::from(home).join(rest));
    }
    Ok(PathBuf::from(raw))
}

fn collect_files(
    dir: &Path,
    audio: &mut Vec<PathBuf>,
    playlists: &mut Vec<PathBuf>,
) -> Result<(), Error> {
    let entries = fs::read_dir(dir)
        .map_err(|_| Error::message("Impossible de lire le dossier musical."))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let _ = collect_files(&path, audio, playlists);
            continue;
        }
        let Some(ext) = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
        else {
            continue;
        };
        if AUDIO_EXTS.contains(&ext.as_str()) {
            audio.push(path);
        } else if ext == "m3u" || ext == "m3u8" {
            playlists.push(path);
        }
    }
    Ok(())
}

fn find_folder_cover(dir: &Path) -> Option<PathBuf> {
    for name in COVER_NAMES {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn short_id(prefix: &str, key: &str) -> String {
    let digest = Md5::digest(key.as_bytes());
    let hex: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("local:{prefix}:{hex}")
}

fn format_iso_time(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{secs:012}")
}

struct AudioMeta {
    title: String,
    artist: String,
    album: String,
    genre: String,
    track_number: u32,
    disc_number: u32,
    year: i32,
    duration_secs: u32,
    has_embedded_cover: bool,
}

fn read_audio_metadata(path: &Path) -> AudioMeta {
    let fallback_title = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Sans titre".into());
    let mut meta = AudioMeta {
        title: fallback_title,
        artist: String::new(),
        album: String::new(),
        genre: String::new(),
        track_number: 0,
        disc_number: 1,
        year: 0,
        duration_secs: 0,
        has_embedded_cover: false,
    };

    let Ok(file) = File::open(path) else {
        return meta;
    };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let Ok(mut probed) = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) else {
        return meta;
    };

    if let Some(track) = probed
        .format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
    {
        if let (Some(frames), Some(rate)) =
            (track.codec_params.n_frames, track.codec_params.sample_rate)
        {
            if rate > 0 {
                meta.duration_secs = (frames / u64::from(rate)) as u32;
            }
        }
    }

    if let Some(rev) = probed.metadata.get().and_then(|m| m.current().cloned()) {
        apply_tags(&mut meta, rev.tags(), rev.visuals());
    }
    if let Some(rev) = probed.format.metadata().current() {
        apply_tags(&mut meta, rev.tags(), rev.visuals());
    }

    meta
}

fn apply_tags(meta: &mut AudioMeta, tags: &[symphonia::core::meta::Tag], visuals: &[Visual]) {
    if !visuals.is_empty() {
        meta.has_embedded_cover = true;
    }
    for tag in tags {
        let val = tag.value.to_string();
        let val = val.trim();
        if val.is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) => meta.title = val.to_string(),
            Some(StandardTagKey::AlbumArtist) => meta.artist = val.to_string(),
            Some(StandardTagKey::Artist) if meta.artist.is_empty() => {
                meta.artist = val.to_string()
            }
            Some(StandardTagKey::Album) => meta.album = val.to_string(),
            Some(StandardTagKey::Genre) => meta.genre = val.to_string(),
            Some(StandardTagKey::TrackNumber) => {
                if let Some(n) = val.split('/').next().and_then(|s| s.parse::<u32>().ok()) {
                    meta.track_number = n;
                }
            }
            Some(StandardTagKey::DiscNumber) => {
                if let Some(n) = val.split('/').next().and_then(|s| s.parse::<u32>().ok()) {
                    meta.disc_number = n;
                }
            }
            Some(StandardTagKey::Date) => {
                if let Some(y) = val.get(..4).and_then(|s| s.parse::<i32>().ok()) {
                    meta.year = y;
                }
            }
            _ => {}
        }
    }
}

fn extract_embedded_cover(path: &Path) -> Result<Vec<u8>, Error> {
    let file = File::open(path).map_err(|_| Error::message("Pochette indisponible."))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| Error::message("Pochette indisponible."))?;
    if let Some(rev) = probed.metadata.get().and_then(|m| m.current().cloned()) {
        if let Some(v) = rev.visuals().first() {
            return Ok(v.data.to_vec());
        }
    }
    if let Some(rev) = probed.format.metadata().current() {
        if let Some(v) = rev.visuals().first() {
            return Ok(v.data.to_vec());
        }
    }
    Err(Error::message("Pochette indisponible."))
}

fn parse_m3u(
    pl_path: &Path,
    path_to_id: &HashMap<PathBuf, String>,
    track_by_id: &HashMap<&str, &Track>,
) -> Option<(Playlist, Vec<String>)> {
    let text = fs::read_to_string(pl_path).ok()?;
    let base_dir = pl_path.parent()?;
    let mut tids = Vec::new();
    let mut duration = 0u32;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let candidate = Path::new(trimmed);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            base_dir.join(candidate)
        };
        let canon = fs::canonicalize(&resolved).unwrap_or(resolved);
        if let Some(tid) = path_to_id.get(&canon) {
            tids.push(tid.clone());
            if let Some(t) = track_by_id.get(tid.as_str()) {
                duration += t.duration;
            }
        }
    }
    if tids.is_empty() {
        return None;
    }
    let name = pl_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Playlist".into());
    let mtime = fs::metadata(pl_path)
        .and_then(|m| m.modified())
        .unwrap_or(UNIX_EPOCH);
    let ts = format_iso_time(mtime);
    let id = short_id("pl", &pl_path.to_string_lossy());
    Some((
        Playlist {
            id,
            name,
            song_count: tids.len() as u32,
            duration,
            cover_art: String::new(),
            owner: "Local".into(),
            comment: String::new(),
            public: Some(false),
            created: ts.clone(),
            changed: ts,
            play_count: 0,
        },
        tids,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_local_wav_and_m3u_and_rejects_empty_dir() {
        let dir = std::env::temp_dir().join(format!("loop-loc-{}-{}", std::process::id(), line!()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        assert!(LocalLibrary::scan(&dir.to_string_lossy(), LocalStars::default()).is_err());
        assert!(LocalLibrary::scan("/chemin/inexistant/loop-test", LocalStars::default()).is_err());

        let alb_dir = dir.join("Mon Album");
        fs::create_dir_all(&alb_dir).unwrap();
        let wav = crate::synth::synthesize_wav(1, 0.5, 8_000, 1);
        fs::write(alb_dir.join("01 - Intro.wav"), &wav).unwrap();
        fs::write(alb_dir.join("02 - Finale.wav"), &wav).unwrap();
        fs::write(
            dir.join("Favoris.m3u"),
            "Mon Album/01 - Intro.wav\nMon Album/02 - Finale.wav\n",
        )
        .unwrap();

        let lib = LocalLibrary::scan(&dir.to_string_lossy(), LocalStars::default()).unwrap();
        assert_eq!(lib.track_count(), 2);
        assert_eq!(lib.album_count(), 1);
        assert_eq!(lib.playlists().len(), 1);

        let albums = lib.album_list(0, 10);
        assert!(albums[0].id.starts_with("local:a:"));
        let detail = lib.album(&albums[0].id).unwrap();
        assert_eq!(detail.songs.len(), 2);
        assert!(lib.stream_url(&detail.songs[0].id).starts_with("file://"));

        let found = lib.search("Intro");
        assert_eq!(found.songs.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
