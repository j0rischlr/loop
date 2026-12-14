//! Serveur Navidrome/Subsonic minimal, pour les tests et la démonstration.
//!
//! Identifiants : `demo` / `demo`. Les flux sont des extraits WAV synthétisés.

use std::collections::HashMap;
use std::io;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{json, Value};
use tiny_http::{Header, Request, Response, Server, StatusCode};

use crate::auth::{token, url_decode};
use crate::covers::{artwork, encode_png};
use crate::error::Error;
use crate::models::{Album, Artist, Playlist, Track};
use crate::synth::synthesize_wav;

pub const DEMO_USER: &str = "demo";
pub const DEMO_PASSWORD: &str = "demo";

#[derive(Clone, Debug)]
pub struct Scrobble {
    pub id: String,
    pub submission: bool,
}

#[derive(Clone)]
struct Library {
    albums: Vec<Album>,
    tracks: HashMap<String, Vec<Track>>,
    artists: Vec<Artist>,
    playlists: Vec<Playlist>,
    playlist_tracks: HashMap<String, Vec<Track>>,
}

pub struct MockServer {
    url: String,
    stop: Arc<AtomicBool>,
    scrobbles: Arc<Mutex<Vec<Scrobble>>>,
    queries: Arc<Mutex<Vec<String>>>,
    join: Option<JoinHandle<()>>,
}

impl MockServer {
    pub fn spawn() -> Result<Self, Error> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|_| Error::message("Impossible d'ouvrir le serveur de démonstration."))?;
        let port = listener
            .local_addr()
            .map_err(|_| Error::message("Impossible de lire le port du serveur de démonstration."))?
            .port();
        let server = Server::from_listener(listener, None)
            .map_err(|_| Error::message("Impossible de démarrer le serveur de démonstration."))?;
        let stop = Arc::new(AtomicBool::new(false));
        let scrobbles = Arc::new(Mutex::new(Vec::new()));
        let queries = Arc::new(Mutex::new(Vec::new()));
        let library = Arc::new(demo_library());
        let stop_flag = stop.clone();
        let scrobbles_flag = scrobbles.clone();
        let queries_flag = queries.clone();
        let public_base = format!("http://127.0.0.1:{port}");
        let join = thread::spawn(move || {
            while !stop_flag.load(Ordering::SeqCst) {
                match server.recv_timeout(Duration::from_millis(80)) {
                    Ok(Some(request)) => {
                        let library = library.clone();
                        let scrobbles = scrobbles_flag.clone();
                        let queries = queries_flag.clone();
                        let public_base = public_base.clone();
                        thread::spawn(move || {
                            dispatch(request, &library, &scrobbles, &queries, &public_base)
                        });
                    }
                    Ok(None) => {}
                    Err(err)
                        if err.kind() == io::ErrorKind::WouldBlock
                            || err.kind() == io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            url: format!("http://127.0.0.1:{port}"),
            stop,
            scrobbles,
            queries,
            join: Some(join),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn scrobbles(&self) -> Vec<Scrobble> {
        self.scrobbles.lock().expect("scrobbles").clone()
    }

    pub fn queries(&self) -> Vec<String> {
        self.queries.lock().expect("requêtes").clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

pub fn serve_forever(port: u16) -> Result<(), Error> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|_| Error::message(format!("Le port {port} est déjà utilisé.")))?;
    let addr = listener
        .local_addr()
        .map_err(|_| Error::message("Impossible de lire l'adresse d'écoute."))?;
    let server = Server::from_listener(listener, None)
        .map_err(|_| Error::message("Impossible de démarrer le serveur de démonstration."))?;
    eprintln!("Serveur de démonstration Loop sur http://{addr}");
    eprintln!("Identifiant : {DEMO_USER}    Mot de passe : {DEMO_PASSWORD}");
    let library = Arc::new(demo_library());
    let scrobbles = Arc::new(Mutex::new(Vec::new()));
    let queries = Arc::new(Mutex::new(Vec::new()));
    let public_base = format!("http://{addr}");
    for request in server.incoming_requests() {
        let library = library.clone();
        let scrobbles = scrobbles.clone();
        let queries = queries.clone();
        let public_base = public_base.clone();
        thread::spawn(move || dispatch(request, &library, &scrobbles, &queries, &public_base));
    }
    Ok(())
}

fn dispatch(
    request: Request,
    library: &Library,
    scrobbles: &Mutex<Vec<Scrobble>>,
    queries: &Mutex<Vec<String>>,
    public_base: &str,
) {
    let url = request.url().to_string();
    let (path, query) = split_query(&url);
    if let Ok(mut guard) = queries.lock() {
        guard.push(url);
    }
    if let Some(id) = portrait_id(&path) {
        let bytes = encode_png(&artwork(id)).unwrap_or_default();
        let header = Header::from_bytes(b"Content-Type", b"image/png").expect("entête");
        let _ = request.respond(
            Response::from_data(bytes)
                .with_status_code(StatusCode(200))
                .with_header(header),
        );
        return;
    }
    let response = if !authorized(&query) {
        json_bytes(json!({
            "subsonic-response": {
                "status": "failed",
                "version": "1.16.1",
                "error": { "code": 40, "message": "Wrong username or password" }
            }
        }))
    } else {
        route(&path, &query, library, scrobbles, public_base)
    };
    let content_type =
        if path.contains("stream.view") && authorized(&query) && response.starts_with(b"RIFF") {
            "audio/wav"
        } else if path.contains("getCoverArt.view")
            && authorized(&query)
            && response.starts_with(b"\x89PNG")
        {
            "image/png"
        } else {
            "application/json; charset=utf-8"
        };
    let header = Header::from_bytes(b"Content-Type", content_type.as_bytes()).expect("entête");
    let _ = request.respond(
        Response::from_data(response)
            .with_status_code(StatusCode(200))
            .with_header(header),
    );
}

fn route(
    path: &str,
    query: &HashMap<String, String>,
    library: &Library,
    scrobbles: &Mutex<Vec<Scrobble>>,
    public_base: &str,
) -> Vec<u8> {
    match path {
        "/rest/ping.view" => ok(json!({})),
        "/rest/getAlbumList2.view" => {
            let offset = query
                .get("offset")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let size = query
                .get("size")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(50);
            let mut albums = library.albums.clone();
            match query.get("type").map(String::as_str) {
                Some("random") => {}
                Some("newest") => {
                    albums.sort_by(|a, b| b.created.cmp(&a.created));
                }
                Some("recent") => {}
                _ => albums.sort_by_key(|album| album.name.to_lowercase()),
            }
            let slice = albums
                .into_iter()
                .skip(offset)
                .take(size)
                .collect::<Vec<_>>();
            ok(json!({ "albumList2": { "album": slice } }))
        }
        "/rest/getArtists.view" => {
            ok(json!({ "artists": { "index": artist_indexes(&library.artists) } }))
        }
        "/rest/getArtist.view" => {
            let id = query.get("id").map(String::as_str).unwrap_or("");
            match library.artists.iter().find(|artist| artist.id == id) {
                Some(artist) => {
                    let albums = library
                        .albums
                        .iter()
                        .filter(|album| album.artist_id == artist.id)
                        .cloned()
                        .collect::<Vec<_>>();
                    ok(json!({ "artist": artist_with_albums(artist, &albums) }))
                }
                None => missing(),
            }
        }
        "/rest/getAlbum.view" => {
            let id = query.get("id").map(String::as_str).unwrap_or("");
            match library.albums.iter().find(|album| album.id == id) {
                Some(album) => {
                    let songs = library.tracks.get(id).cloned().unwrap_or_default();
                    ok(json!({ "album": album_with_songs(album, &songs) }))
                }
                None => missing(),
            }
        }
        "/rest/search3.view" => {
            let q = query
                .get("query")
                .map(|v| v.to_lowercase())
                .unwrap_or_default();
            let artists = library
                .artists
                .iter()
                .filter(|artist| artist.name.to_lowercase().contains(&q))
                .cloned()
                .collect::<Vec<_>>();
            let albums = library
                .albums
                .iter()
                .filter(|album| {
                    album.name.to_lowercase().contains(&q)
                        || album.artist.to_lowercase().contains(&q)
                })
                .cloned()
                .collect::<Vec<_>>();
            let songs = library
                .tracks
                .values()
                .flatten()
                .filter(|track| {
                    track.title.to_lowercase().contains(&q)
                        || track.artist.to_lowercase().contains(&q)
                        || track.album.to_lowercase().contains(&q)
                })
                .cloned()
                .collect::<Vec<_>>();
            ok(json!({ "searchResult3": { "artist": artists, "album": albums, "song": songs } }))
        }
        "/rest/getPlaylists.view" => ok(json!({ "playlists": { "playlist": library.playlists } })),
        "/rest/getGenres.view" => {
            let mut counts: std::collections::BTreeMap<String, (u32, u32)> =
                std::collections::BTreeMap::new();
            for album in &library.albums {
                if !album.genre.is_empty() {
                    let entry = counts.entry(album.genre.clone()).or_insert((0, 0));
                    entry.0 += album.song_count;
                    entry.1 += 1;
                }
            }
            let genres: Vec<Value> = counts
                .into_iter()
                .map(|(value, (song_count, album_count))| {
                    json!({ "value": value, "songCount": song_count, "albumCount": album_count })
                })
                .collect();
            ok(json!({ "genres": { "genre": genres } }))
        }
        "/rest/getSongsByGenre.view" => {
            let genre = query.get("genre").map(String::as_str).unwrap_or("");
            let offset = query
                .get("offset")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let count = query
                .get("count")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(500);
            let songs: Vec<Track> = library
                .tracks
                .values()
                .flatten()
                .filter(|t| t.genre.eq_ignore_ascii_case(genre))
                .skip(offset)
                .take(count)
                .cloned()
                .collect();
            ok(json!({ "songsByGenre": { "song": songs } }))
        }
        "/rest/getStarred2.view" => {
            let artists: Vec<Artist> = library
                .artists
                .iter()
                .filter(|a| !a.starred.is_empty())
                .cloned()
                .collect();
            let albums: Vec<Album> = library
                .albums
                .iter()
                .filter(|a| !a.starred.is_empty())
                .cloned()
                .collect();
            let songs: Vec<Track> = library
                .tracks
                .values()
                .flatten()
                .filter(|t| !t.starred.is_empty())
                .cloned()
                .collect();
            ok(json!({ "starred2": { "artist": artists, "album": albums, "song": songs } }))
        }
        "/rest/star.view" | "/rest/unstar.view" => ok(json!({})),
        "/rest/getPlaylist.view" => {
            let id = query.get("id").map(String::as_str).unwrap_or("");
            match library.playlists.iter().find(|playlist| playlist.id == id) {
                Some(playlist) => {
                    let songs = library.playlist_tracks.get(id).cloned().unwrap_or_default();
                    ok(json!({ "playlist": playlist_with_entries(playlist, &songs) }))
                }
                None => missing(),
            }
        }
        "/rest/stream.view" => {
            let id = query.get("id").map(String::as_str).unwrap_or("");
            match find_track(library, id) {
                Some(track) => synthesize_wav(fnv(id), track.duration as f32, 22_050, 1),
                None => missing(),
            }
        }
        "/rest/getCoverArt.view" => {
            let id = query.get("id").cloned().unwrap_or_else(|| "loop".into());
            encode_png(&artwork(&id)).unwrap_or_else(|_| missing())
        }
        "/rest/getArtistInfo2.view" => {
            let id = query.get("id").map(String::as_str).unwrap_or("");
            if !library.artists.iter().any(|artist| artist.id == id) {
                return missing();
            }
            let image = format!("{public_base}/art/{id}.png");
            ok(json!({
                "artistInfo2": {
                    "biography": "",
                    "largeImageUrl": image,
                    "mediumImageUrl": image,
                    "smallImageUrl": image
                }
            }))
        }
        "/rest/scrobble.view" => {
            let id = query.get("id").cloned().unwrap_or_default();
            let submission = query.get("submission").map(|v| v == "true").unwrap_or(true);
            if let Ok(mut guard) = scrobbles.lock() {
                guard.push(Scrobble { id, submission });
            }
            ok(json!({}))
        }
        _ => missing(),
    }
}

/// `/art/{id}.png` sert le portrait sans authentification : getArtistInfo2
/// peut y pointer, le client le télécharge tel quel.
fn portrait_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/art/")?.strip_suffix(".png")?;
    if id.is_empty() || id.contains('/') {
        None
    } else {
        Some(id)
    }
}

fn authorized(query: &HashMap<String, String>) -> bool {
    let Some(user) = query.get("u") else {
        return false;
    };
    let Some(salt) = query.get("s") else {
        return false;
    };
    let Some(got) = query.get("t") else {
        return false;
    };
    user == DEMO_USER && got == &token(DEMO_PASSWORD, salt) && !query.contains_key("p")
}

fn find_track(library: &Library, id: &str) -> Option<Track> {
    library
        .tracks
        .values()
        .flatten()
        .find(|track| track.id == id)
        .cloned()
        .or_else(|| {
            library
                .playlist_tracks
                .values()
                .flatten()
                .find(|track| track.id == id)
                .cloned()
        })
}

fn ok(mut extra: Value) -> Vec<u8> {
    let response = extra.as_object_mut().cloned().unwrap_or_default();
    let mut body = json!({
        "subsonic-response": { "status": "ok", "version": "1.16.1" }
    });
    if let Some(target) = body["subsonic-response"].as_object_mut() {
        for (key, value) in response {
            target.insert(key, value);
        }
    }
    json_bytes(body)
}

fn missing() -> Vec<u8> {
    json_bytes(json!({
        "subsonic-response": {
            "status": "failed",
            "version": "1.16.1",
            "error": { "code": 70, "message": "Not found" }
        }
    }))
}

fn json_bytes(value: Value) -> Vec<u8> {
    serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec())
}

fn artist_indexes(artists: &[Artist]) -> Vec<Value> {
    let mut groups: Vec<(String, Vec<&Artist>)> = Vec::new();
    for artist in artists {
        let letter = artist
            .name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().to_string())
            .unwrap_or_else(|| "#".into());
        if let Some((_, bucket)) = groups.iter_mut().find(|(name, _)| name == &letter) {
            bucket.push(artist);
        } else {
            groups.push((letter, vec![artist]));
        }
    }
    groups
        .into_iter()
        .map(|(name, bucket)| json!({ "name": name, "artist": bucket }))
        .collect()
}

fn artist_with_albums(artist: &Artist, albums: &[Album]) -> Value {
    json!({
        "id": artist.id,
        "name": artist.name,
        "albumCount": artist.album_count,
        "coverArt": artist.cover_art,
        "album": albums,
    })
}

fn album_with_songs(album: &Album, songs: &[Track]) -> Value {
    json!({
        "id": album.id,
        "name": album.name,
        "artist": album.artist,
        "artistId": album.artist_id,
        "coverArt": album.cover_art,
        "songCount": album.song_count,
        "duration": album.duration,
        "year": album.year,
        "genre": album.genre,
        "song": songs,
    })
}

fn playlist_with_entries(playlist: &Playlist, songs: &[Track]) -> Value {
    json!({
        "id": playlist.id,
        "name": playlist.name,
        "songCount": playlist.song_count,
        "duration": playlist.duration,
        "coverArt": playlist.cover_art,
        "owner": playlist.owner,
        "entry": songs,
    })
}

fn split_query(url: &str) -> (String, HashMap<String, String>) {
    let mut parts = url.splitn(2, '?');
    let path = parts.next().unwrap_or("").to_string();
    let mut map = HashMap::new();
    if let Some(query) = parts.next() {
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let mut bits = pair.splitn(2, '=');
            let key = url_decode(bits.next().unwrap_or(""));
            let value = url_decode(bits.next().unwrap_or(""));
            map.insert(key, value);
        }
    }
    (path, map)
}

fn fnv(seed: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in seed.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

fn demo_library() -> Library {
    let specs = [
        (
            "al-nuit",
            "Nuit claire",
            "ar-clara",
            "Clara Lune",
            2024,
            "Indie",
            &[
                "Premier rayon",
                "Fenêtre entrouverte",
                "Après minuit",
                "Les toits",
                "Dernière lampe",
            ][..],
        ),
        (
            "al-basse",
            "Basse lumière",
            "ar-clara",
            "Clara Lune",
            2022,
            "Folk",
            &["Veilleuse", "Couloir", "Grain", "Retour"][..],
        ),
        (
            "al-maree",
            "Marée douce",
            "ar-rives",
            "Les Rives",
            2023,
            "Pop",
            &["Écume", "Quai nord", "Eau plate", "Marée haute", "Sel fin"][..],
        ),
        (
            "al-sel",
            "Sel",
            "ar-rives",
            "Les Rives",
            2024,
            "Pop",
            &["Blanc", "Digue", "Horizon court", "Reprise"][..],
        ),
        (
            "al-cartes",
            "Cartes muettes",
            "ar-atlas",
            "Atlas Nord",
            2021,
            "Électro",
            &["Parallèle", "Gare vide", "Nord magnétique", "Légende"][..],
        ),
        (
            "al-latitude",
            "Latitude",
            "ar-atlas",
            "Atlas Nord",
            2019,
            "Électro",
            &["68°", "Dérive", "Compas", "Nuit polaire"][..],
        ),
        (
            "al-orage",
            "Après l'orage",
            "ar-mina",
            "Mina Sol",
            2025,
            "Soul",
            &["Toit", "Rue lavée", "Clairière", "Encore un peu", "Fenêtre"][..],
        ),
        (
            "al-bois",
            "Bois dormant",
            "ar-oree",
            "Orée",
            2020,
            "Acoustique",
            &["Sentier", "Mousse", "Sous-bois", "Clairière basse"][..],
        ),
    ];
    let mut albums = Vec::new();
    let mut tracks = HashMap::new();
    for (index, spec) in specs.iter().enumerate() {
        let songs = spec
            .6
            .iter()
            .enumerate()
            .map(|(track_index, title)| {
                let duration = 32 + ((index + track_index) % 5) as u32 * 4;
                Track {
                    id: format!("{}-t{}", spec.0, track_index + 1),
                    title: (*title).to_string(),
                    album: spec.1.to_string(),
                    artist: spec.3.to_string(),
                    artist_id: spec.2.to_string(),
                    album_id: spec.0.to_string(),
                    cover_art: spec.0.to_string(),
                    track: (track_index + 1) as u32,
                    duration,
                    suffix: "mp3".into(),
                    content_type: "audio/mpeg".into(),
                    year: spec.4,
                    genre: spec.5.into(),
                    genres: Vec::new(),
                    bit_rate: 320,
                    play_count: (track_index as u64 + 1) * 2,
                    starred: String::new(),
                    disc_number: 1,
                    artists: Vec::new(),
                }
            })
            .collect::<Vec<_>>();
        let duration = songs.iter().map(|song| song.duration).sum();
        albums.push(Album {
            id: spec.0.into(),
            name: spec.1.into(),
            artist: spec.3.into(),
            artist_id: spec.2.into(),
            cover_art: spec.0.into(),
            song_count: songs.len() as u32,
            duration,
            year: spec.4,
            genre: spec.5.into(),
            play_count: 0,
            created: String::new(),
            comment: String::new(),
            starred: String::new(),
            record_labels: Vec::new(),
            genres: Vec::new(),
            release_types: Vec::new(),
        });
        tracks.insert(spec.0.to_string(), songs);
    }
    if let Some(songs) = tracks.get_mut("al-maree") {
        for (index, song) in songs.iter_mut().enumerate() {
            song.bit_rate = if index == 0 { 896 } else { 320 };
            song.suffix = if index == 0 {
                "flac".into()
            } else {
                "mp3".into()
            };
            if index == 0 {
                song.artists = vec!["Les Rives".into(), "Clara Lune".into()];
                song.starred = "2024-01-02".into();
                song.play_count = 18;
            }
        }
    }
    if let Some(album) = albums.iter_mut().find(|album| album.id == "al-maree") {
        album.comment = "Cinq pièces au bord de l'eau.".into();
        album.play_count = 48;
        album.created = "2023-06-12T10:00:00Z".into();
        album.starred = "2024-03-01".into();
        album.record_labels = vec!["Brume".into()];
    }
    let artists = vec![
        artist("ar-clara", "Clara Lune", 2, 9),
        artist("ar-rives", "Les Rives", 2, 9),
        artist("ar-atlas", "Atlas Nord", 2, 8),
        artist("ar-mina", "Mina Sol", 1, 5),
        artist("ar-oree", "Orée", 1, 4),
    ];
    let mut calm = playlist_from(
        &tracks,
        "pl-calme",
        "Soirée calme",
        &["al-nuit-t1", "al-bois-t2", "al-maree-t1", "al-basse-t1"],
    );
    calm.0.comment = "Pour les soirs trop lumineux.".into();
    calm.0.public = Some(true);
    calm.0.created = "2024-02-01T18:00:00Z".into();
    calm.0.changed = "2024-11-03T09:30:00Z".into();
    calm.0.play_count = 12;
    let mut focus = playlist_from(
        &tracks,
        "pl-focus",
        "Focus",
        &["al-cartes-t1", "al-latitude-t2", "al-orage-t3", "al-sel-t2"],
    );
    // Pas de coverArt : le client compose une mosaïque des pochettes des titres.
    focus.0.cover_art.clear();
    focus.0.public = Some(false);
    focus.0.comment = "Quatre morceaux pour travailler.".into();
    focus.0.created = "2024-08-19T08:00:00Z".into();
    let mut playlist_tracks = HashMap::new();
    playlist_tracks.insert(calm.0.id.clone(), calm.1.clone());
    playlist_tracks.insert(focus.0.id.clone(), focus.1.clone());
    Library {
        albums,
        tracks,
        artists,
        playlists: vec![calm.0, focus.0],
        playlist_tracks,
    }
}

fn artist(id: &str, name: &str, albums: u32, songs: u32) -> Artist {
    Artist {
        id: id.into(),
        name: name.into(),
        album_count: albums,
        cover_art: id.into(),
        song_count: Some(songs),
        play_count: Some(0),
        starred: String::new(),
    }
}

fn playlist_from(
    tracks: &HashMap<String, Vec<Track>>,
    id: &str,
    name: &str,
    ids: &[&str],
) -> (Playlist, Vec<Track>) {
    let songs = ids
        .iter()
        .filter_map(|id| {
            tracks
                .values()
                .flatten()
                .find(|track| track.id == *id)
                .cloned()
        })
        .collect::<Vec<_>>();
    let playlist = Playlist {
        id: id.into(),
        name: name.into(),
        song_count: songs.len() as u32,
        duration: songs.iter().map(|song| song.duration).sum(),
        cover_art: songs
            .first()
            .map(|song| song.cover_art.clone())
            .unwrap_or_default(),
        owner: DEMO_USER.into(),
        comment: String::new(),
        public: None,
        created: String::new(),
        changed: String::new(),
        play_count: 0,
    };
    (playlist, songs)
}

/// Bibliothèque utilisée par les captures d'écran, identique au serveur démo.
pub struct ScreenshotCatalog {
    pub albums: Vec<Album>,
    pub tracks: HashMap<String, Vec<Track>>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub playlist_tracks: HashMap<String, Vec<Track>>,
}

pub fn screenshot_catalog() -> ScreenshotCatalog {
    let library = demo_library();
    ScreenshotCatalog {
        albums: library.albums,
        tracks: library.tracks,
        artists: library.artists,
        playlists: library.playlists,
        playlist_tracks: library.playlist_tracks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::SubsonicClient;

    #[test]
    fn mock_server_rejects_bad_password_and_serves_library() {
        let server = MockServer::spawn().unwrap();
        let bad = SubsonicClient::connect(server.url(), DEMO_USER, "pas-le-bon", false);
        assert!(bad.is_err());
        assert_eq!(
            bad.unwrap_err().to_string(),
            "Identifiant ou mot de passe incorrect."
        );

        let client =
            SubsonicClient::connect(server.url(), DEMO_USER, DEMO_PASSWORD, false).unwrap();
        let albums = client.album_list(0, 10).unwrap();
        assert!(albums.len() >= 8);
        assert!(albums
            .windows(2)
            .all(|pair| pair[0].name.to_lowercase() <= pair[1].name.to_lowercase()));
        let detail = client.album(&albums[0].id).unwrap();
        assert!(!detail.songs.is_empty());
        let artists = client.artists().unwrap();
        assert!(artists.iter().any(|artist| artist.name == "Clara Lune"));
        let found = client.search("marée").unwrap();
        assert!(found.albums.iter().any(|album| album.name == "Marée douce"));
        let playlists = client.playlists().unwrap();
        assert_eq!(playlists.len(), 2);
        let playlist = client.playlist(&playlists[0].id).unwrap();
        assert!(!playlist.songs.is_empty());
        let calm = playlists
            .iter()
            .find(|playlist| playlist.name == "Soirée calme")
            .unwrap();
        assert_eq!(calm.owner, DEMO_USER);
        assert!(!calm.cover_art.is_empty());
        let calm_cover = client.playlist_cover(calm).unwrap();
        assert!(calm_cover.starts_with(b"\x89PNG"));
        let focus = playlists
            .iter()
            .find(|playlist| playlist.cover_art.is_empty())
            .unwrap();
        let mosaic = client.playlist_cover(focus).unwrap();
        assert!(mosaic.starts_with(b"\x89PNG"));
        assert_ne!(mosaic, calm_cover);
        let cover = client.cover(&albums[0].id, 120).unwrap();
        assert!(cover.starts_with(b"\x89PNG"));
        let random = client.random_albums(1).unwrap();
        assert_eq!(random.len(), 1);
        let genres = client.genres().unwrap();
        assert!(!genres.is_empty());
        let genre_songs = client.songs_by_genre(&genres[0].value, 50, 0).unwrap();
        assert!(!genre_songs.is_empty());
        let starred = client.starred().unwrap();
        assert!(!starred.albums.is_empty());
        assert!(!starred.songs.is_empty());
        client.star_album(&albums[0].id, true).unwrap();
        client.star_artist(&artists[0].id, true).unwrap();
        client.star_song(&genre_songs[0].id, true).unwrap();
        let clara = artists
            .iter()
            .find(|artist| artist.name == "Clara Lune")
            .unwrap();
        let portrait = client.artist_portrait(clara).unwrap();
        assert!(portrait.starts_with(b"\x89PNG"));
        let mut bare = clara.clone();
        bare.cover_art.clear();
        let via_info = client.artist_portrait(&bare).unwrap();
        assert!(via_info.starts_with(b"\x89PNG"));
        let info = client.artist_info(&clara.id).unwrap();
        assert!(info
            .large_image_url
            .contains(&format!("/art/{}.png", clara.id)));
        assert_eq!(
            info.image_url(),
            Some(info.large_image_url.as_str())
        );
        let mut stream = client.open_stream(&detail.songs[0].id).unwrap();
        let mut header = [0u8; 12];
        std::io::Read::read_exact(&mut stream, &mut header).unwrap();
        assert_eq!(&header[..4], b"RIFF");
        drop(stream);
        client.scrobble(&detail.songs[0].id, false).unwrap();
        client.scrobble(&detail.songs[0].id, true).unwrap();
        let scrobbles = server.scrobbles();
        assert_eq!(scrobbles.len(), 2);
        assert!(!scrobbles[0].submission && scrobbles[1].submission);

        for query in server.queries() {
            assert!(!query.contains("p="), "{query}");
            assert!(!query.contains(DEMO_PASSWORD) || query.contains("u=demo"));
            if query.contains("t=") {
                assert!(query.contains("s="));
                assert!(query.contains("v=1.16.1"));
                assert!(query.contains("c=loop"));
            }
        }
    }
}
