use std::fmt;
use std::io::{self, Read};
use std::time::Duration;

use crate::auth::{normalize_server_url, query_string, random_salt};
use crate::covers;
use crate::error::{french_network_error, Error};
use crate::models::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistInfo, Genre, Playlist, PlaylistDetail,
    SearchResult, StarredResult, Track,
};
use crate::parse;

/// Client Subsonic 1.16.1. Le mot de passe reste en mémoire pour calculer
/// un nouveau sel à chaque requête ; il n'est jamais placé dans l'URL.
#[derive(Clone)]
pub struct SubsonicClient {
    http: reqwest::blocking::Client,
    stream_http: reqwest::blocking::Client,
    base: String,
    user: String,
    password: String,
}

impl fmt::Debug for SubsonicClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubsonicClient")
            .field("base", &self.base)
            .field("user", &self.user)
            .field("password", &"***")
            .finish()
    }
}

impl SubsonicClient {
    pub fn connect(
        server: &str,
        user: &str,
        password: &str,
        insecure_tls: bool,
    ) -> Result<Self, Error> {
        if user.trim().is_empty() {
            return Err(Error::message("Indiquez le nom d'utilisateur."));
        }
        if password.is_empty() {
            return Err(Error::message("Indiquez le mot de passe."));
        }
        let base = normalize_server_url(server)?;
        let client = Self {
            http: build_client(insecure_tls, false)?,
            stream_http: build_client(insecure_tls, true)?,
            base,
            user: user.trim().to_string(),
            password: password.to_string(),
        };
        client.ping()?;
        Ok(client)
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn username(&self) -> &str {
        &self.user
    }

    pub fn ping(&self) -> Result<(), Error> {
        self.get_json("ping", &[]).map(|_| ())
    }

    pub fn album_list(&self, offset: u32, size: u32) -> Result<Vec<Album>, Error> {
        let offset = offset.to_string();
        let size = size.to_string();
        let value = self.get_json(
            "getAlbumList2",
            &[
                ("type", "alphabeticalByName"),
                ("size", &size),
                ("offset", &offset),
            ],
        )?;
        parse::albums_from_value(&value)
    }

    pub fn random_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let size = size.to_string();
        let value = self.get_json(
            "getAlbumList2",
            &[("type", "random"), ("size", &size)],
        )?;
        parse::albums_from_value(&value)
    }

    pub fn newest_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let size = size.to_string();
        let value = self.get_json(
            "getAlbumList2",
            &[("type", "newest"), ("size", &size)],
        )?;
        parse::albums_from_value(&value)
    }

    pub fn recent_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let size = size.to_string();
        let value = self.get_json(
            "getAlbumList2",
            &[("type", "recent"), ("size", &size)],
        )?;
        parse::albums_from_value(&value)
    }

    pub fn artists(&self) -> Result<Vec<Artist>, Error> {
        let value = self.get_json("getArtists", &[])?;
        parse::artists_from_value(&value)
    }

    pub fn artist(&self, id: &str) -> Result<ArtistDetail, Error> {
        let value = self.get_json("getArtist", &[("id", id)])?;
        parse::artist_detail_value(&value)
    }

    pub fn album(&self, id: &str) -> Result<AlbumDetail, Error> {
        let value = self.get_json("getAlbum", &[("id", id)])?;
        parse::album_detail_value(&value)
    }

    pub fn search(&self, query: &str) -> Result<SearchResult, Error> {
        let value = self.get_json(
            "search3",
            &[
                ("query", query),
                ("artistCount", "12"),
                ("albumCount", "16"),
                ("songCount", "30"),
            ],
        )?;
        parse::search_value(&value)
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>, Error> {
        let value = self.get_json("getPlaylists", &[])?;
        parse::playlists_value(&value)
    }

    pub fn playlist(&self, id: &str) -> Result<PlaylistDetail, Error> {
        let value = self.get_json("getPlaylist", &[("id", id)])?;
        parse::playlist_detail_value(&value)
    }

    pub fn genres(&self) -> Result<Vec<Genre>, Error> {
        let value = self.get_json("getGenres", &[])?;
        parse::genres_value(&value)
    }

    pub fn songs_by_genre(&self, genre: &str, count: u32, offset: u32) -> Result<Vec<Track>, Error> {
        let count = count.to_string();
        let offset = offset.to_string();
        let value = self.get_json(
            "getSongsByGenre",
            &[("genre", genre), ("count", &count), ("offset", &offset)],
        )?;
        parse::songs_by_genre_value(&value)
    }

    pub fn all_songs_by_genre(&self, genre: &str) -> Result<Vec<Track>, Error> {
        let mut all = Vec::new();
        let mut offset = 0u32;
        let page = 500u32;
        while offset < 2000 {
            let batch = self.songs_by_genre(genre, page, offset)?;
            let len = batch.len() as u32;
            all.extend(batch);
            if len < page {
                break;
            }
            offset += page;
        }
        Ok(all)
    }

    pub fn genre_mosaic(&self, genre: &str) -> Result<Vec<u8>, Error> {
        let songs = self.songs_by_genre(genre, 24, 0)?;
        let mut tiles = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for song in &songs {
            let cover_id = song.cover_id();
            if cover_id.is_empty() || !seen.insert(cover_id.to_string()) {
                continue;
            }
            if let Ok(image) =
                covers::load_cached_or_fetch(cover_id, || self.cover(cover_id, 300))
            {
                tiles.push(image);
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

    pub fn starred(&self) -> Result<StarredResult, Error> {
        let value = self.get_json("getStarred2", &[])?;
        parse::starred_value(&value)
    }

    pub fn star_song(&self, id: &str, starred: bool) -> Result<(), Error> {
        let method = if starred { "star" } else { "unstar" };
        self.get_json(method, &[("id", id)]).map(|_| ())
    }

    pub fn star_album(&self, id: &str, starred: bool) -> Result<(), Error> {
        let method = if starred { "star" } else { "unstar" };
        self.get_json(method, &[("albumId", id)]).map(|_| ())
    }

    pub fn star_artist(&self, id: &str, starred: bool) -> Result<(), Error> {
        let method = if starred { "star" } else { "unstar" };
        self.get_json(method, &[("artistId", id)]).map(|_| ())
    }

    pub fn cover(&self, id: &str, size: u32) -> Result<Vec<u8>, Error> {
        let size = size.to_string();
        let url = self.endpoint("getCoverArt", &[("id", id), ("size", &size)], false);
        let response = self.http.get(&url).send().map_err(french_network_error)?;
        read_binary(response, "Pochette indisponible.")
    }

    pub fn artist_info(&self, id: &str) -> Result<ArtistInfo, Error> {
        let value = self.get_json("getArtistInfo2", &[("id", id)])?;
        parse::artist_info_value(&value)
    }

    /// Portrait d'artiste : `coverArt` via getCoverArt, sinon l'URL de getArtistInfo2.
    /// Le résultat est un PNG dont le grand côté tient dans 480 px.
    pub fn artist_portrait(&self, artist: &Artist) -> Result<Vec<u8>, Error> {
        let bytes = self.artist_portrait_bytes(artist)?;
        let image = covers::decode_image(&bytes)?;
        covers::encode_png(&covers::fit_within(image, 480))
    }

    fn artist_portrait_bytes(&self, artist: &Artist) -> Result<Vec<u8>, Error> {
        if !artist.cover_art.is_empty() {
            if let Ok(bytes) = self.cover(&artist.cover_art, 480) {
                if covers::decode_image(&bytes).is_ok() {
                    return Ok(bytes);
                }
            }
        }
        let info = self.artist_info(&artist.id)?;
        let Some(url) = info.image_url() else {
            return Err(Error::message("Portrait indisponible."));
        };
        let response = self.http.get(url).send().map_err(french_network_error)?;
        read_binary(response, "Portrait indisponible.")
    }

    /// Pochette de playlist : `coverArt` si elle existe, sinon une mosaïque
    /// des quatre premières pochettes distinctes de ses titres.
    pub fn playlist_cover(&self, playlist: &Playlist) -> Result<Vec<u8>, Error> {
        if !playlist.cover_art.is_empty() {
            let bytes = self.cover(&playlist.cover_art, 480)?;
            let image = covers::decode_image(&bytes)?;
            return covers::encode_png(&covers::fit_within(image, 480));
        }
        self.playlist_mosaic(&playlist.id)
    }

    /// Jusqu'à quatre pochettes distinctes, déjà en cache quand c'est possible.
    pub fn playlist_mosaic(&self, id: &str) -> Result<Vec<u8>, Error> {
        let detail = self.playlist(id)?;
        let mut tiles = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for song in &detail.songs {
            let cover_id = song.cover_id();
            if cover_id.is_empty() || !seen.insert(cover_id.to_string()) {
                continue;
            }
            if let Ok(image) =
                covers::load_cached_or_fetch(cover_id, || self.cover(cover_id, 300))
            {
                tiles.push(image);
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

    pub fn stream_url(&self, id: &str) -> String {
        self.endpoint("stream", &[("id", id)], false)
    }

    pub fn open_stream(&self, id: &str) -> Result<AudioStream, Error> {
        let url = self.stream_url(id);
        let response = self
            .stream_http
            .get(&url)
            .send()
            .map_err(french_network_error)?;
        let status = response.status();
        let content_type = content_type_of(&response);
        if !status.is_success() || content_type.contains("json") || content_type.contains("xml") {
            return Err(Error::message("Le flux audio a été refusé par le serveur."));
        }
        Ok(AudioStream { response })
    }

    /// `submission = false` signale « en cours de lecture », `true` valide l'écoute.
    pub fn scrobble(&self, id: &str, submission: bool) -> Result<(), Error> {
        let flag = if submission { "true" } else { "false" };
        self.get_json("scrobble", &[("id", id), ("submission", flag)])
            .map(|_| ())
    }

    fn get_json(&self, method: &str, extra: &[(&str, &str)]) -> Result<serde_json::Value, Error> {
        let url = self.endpoint(method, extra, true);
        let response = self.http.get(&url).send().map_err(french_network_error)?;
        let status = response.status();
        let bytes = response.bytes().map_err(french_network_error)?;
        let text = String::from_utf8_lossy(&bytes);
        if text.trim_start().starts_with('{') {
            return parse::envelope(&text);
        }
        if !status.is_success() {
            return Err(Error::message("Le serveur a rejeté la requête."));
        }
        Err(Error::parse())
    }

    fn endpoint(&self, method: &str, extra: &[(&str, &str)], json: bool) -> String {
        let salt = random_salt();
        let query = query_string(&self.user, &self.password, &salt, extra, json);
        format!("{}/rest/{method}.view?{query}", self.base)
    }
}

pub struct AudioStream {
    response: reqwest::blocking::Response,
}

impl Read for AudioStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.response.read(buf)
    }
}

fn build_client(insecure_tls: bool, streaming: bool) -> Result<reqwest::blocking::Client, Error> {
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("loop/", env!("CARGO_PKG_VERSION")))
        .danger_accept_invalid_certs(insecure_tls);
    if !streaming {
        builder = builder.timeout(Duration::from_secs(30));
    }
    builder
        .build()
        .map_err(|_| Error::message("Impossible de préparer le client HTTP."))
}

fn content_type_of(response: &reqwest::blocking::Response) -> String {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn read_binary(response: reqwest::blocking::Response, fallback: &str) -> Result<Vec<u8>, Error> {
    let status = response.status();
    let content_type = content_type_of(&response);
    let bytes = response.bytes().map_err(french_network_error)?.to_vec();
    if content_type.contains("json") || bytes.first() == Some(&b'{') {
        let text = String::from_utf8_lossy(&bytes);
        return match parse::envelope(&text) {
            Err(err) => Err(err),
            Ok(_) => Err(Error::message(fallback)),
        };
    }
    if !status.is_success() || bytes.is_empty() {
        return Err(Error::message(fallback));
    }
    Ok(bytes)
}
