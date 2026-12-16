//! Client Jellyfin REST API pour la musique.
//!
//! 100 % Rust sûr (`#![forbid(unsafe_code)]`).

use std::time::Duration;

use serde_json::Value;

use crate::auth::normalize_server_url;
use crate::error::{french_network_error, Error};
use crate::models::{
    Album, AlbumDetail, Artist, ArtistDetail, Genre, Playlist, PlaylistDetail, SearchResult,
    StarredResult, Track,
};

#[derive(Clone)]
pub struct JellyfinClient {
    http: reqwest::blocking::Client,
    base: String,
    user: String,
    user_id: String,
    token: String,
}

impl JellyfinClient {
    pub fn connect(
        server: &str,
        user: &str,
        password: &str,
        insecure_tls: bool,
    ) -> Result<Self, Error> {
        let user = user.trim();
        if user.is_empty() {
            return Err(Error::message("Indiquez le nom d'utilisateur."));
        }
        if password.is_empty() {
            return Err(Error::message("Indiquez le mot de passe."));
        }
        let base = normalize_server_url(server)?;
        let http = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("loop/", env!("CARGO_PKG_VERSION")))
            .danger_accept_invalid_certs(insecure_tls)
            .build()
            .map_err(|_| Error::message("Impossible d'initialiser le client HTTP."))?;

        let auth_header = "MediaBrowser Client=\"Loop\", Device=\"Desktop\", DeviceId=\"loop-desktop\", Version=\"0.1.0\"";
        let url = format!("{base}/Users/AuthenticateByName");
        let body = serde_json::json!({
            "Username": user,
            "Pw": password,
        });
        let body_str = serde_json::to_string(&body).map_err(|_| Error::parse())?;
        let resp = http
            .post(&url)
            .header("Authorization", auth_header)
            .header("X-Emby-Authorization", auth_header)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .body(body_str)
            .send()
            .map_err(french_network_error)?;

        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            if code == 401 {
                return Err(Error::message("Identifiants Jellyfin refusés (401)."));
            }
            return Err(Error::message(format!(
                "Le serveur Jellyfin a refusé la connexion (HTTP {code})."
            )));
        }
        let bytes = resp.bytes().map_err(french_network_error)?;
        let val: Value = serde_json::from_slice(&bytes).map_err(|_| Error::parse())?;
        let token = val["AccessToken"]
            .as_str()
            .ok_or_else(Error::parse)?
            .to_string();
        let user_id = val["User"]["Id"]
            .as_str()
            .ok_or_else(Error::parse)?
            .to_string();

        Ok(Self {
            http,
            base,
            user: user.to_string(),
            user_id,
            token,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn username(&self) -> &str {
        &self.user
    }

    fn get_json(&self, path: &str) -> Result<Value, Error> {
        let url = format!("{}{path}", self.base);
        let resp = self
            .http
            .get(&url)
            .header("X-Emby-Token", &self.token)
            .send()
            .map_err(french_network_error)?;
        if !resp.status().is_success() {
            return Err(Error::message("Le serveur Jellyfin a rejeté la requête."));
        }
        let bytes = resp.bytes().map_err(french_network_error)?;
        serde_json::from_slice(&bytes).map_err(|_| Error::parse())
    }

    pub fn album_list(&self, offset: u32, size: u32) -> Result<Vec<Album>, Error> {
        let val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&SortBy=SortName&SortOrder=Ascending&StartIndex={offset}&Limit={size}&Fields=DateCreated,Genres,ProductionYear",
            self.user_id
        ))?;
        Ok(parse_albums(&val))
    }

    pub fn newest_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&SortBy=DateCreated&SortOrder=Descending&Limit={size}&Fields=DateCreated,Genres,ProductionYear",
            self.user_id
        ))?;
        Ok(parse_albums(&val))
    }

    pub fn recent_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&SortBy=DatePlayed&SortOrder=Descending&Filters=IsPlayed&Limit={size}&Fields=DateCreated,Genres,ProductionYear",
            self.user_id
        ))?;
        Ok(parse_albums(&val))
    }

    pub fn random_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&SortBy=Random&Limit={size}&Fields=DateCreated,Genres,ProductionYear",
            self.user_id
        ))?;
        Ok(parse_albums(&val))
    }

    pub fn artists(&self) -> Result<Vec<Artist>, Error> {
        let val = self.get_json(&format!(
            "/Artists/AlbumArtists?UserId={}&SortBy=SortName&SortOrder=Ascending",
            self.user_id
        ))?;
        Ok(val["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_artist)
            .collect())
    }

    pub fn artist(&self, id: &str) -> Result<ArtistDetail, Error> {
        let raw_id = strip_prefix(id);
        let item = self.get_json(&format!("/Users/{}/Items/{raw_id}", self.user_id))?;
        let artist = parse_artist(&item).ok_or_else(Error::parse)?;
        let albs_val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&AlbumArtistIds={raw_id}&Fields=DateCreated,Genres,ProductionYear",
            self.user_id
        ))?;
        Ok(ArtistDetail {
            artist,
            albums: parse_albums(&albs_val),
        })
    }

    pub fn album(&self, id: &str) -> Result<AlbumDetail, Error> {
        let raw_id = strip_prefix(id);
        let item = self.get_json(&format!(
            "/Users/{}/Items/{raw_id}?Fields=DateCreated,Genres,ProductionYear",
            self.user_id
        ))?;
        let album = parse_album(&item).ok_or_else(Error::parse)?;
        let songs_val = self.get_json(&format!(
            "/Users/{}/Items?ParentId={raw_id}&IncludeItemTypes=Audio&SortBy=ParentIndexNumber,IndexNumber,SortName&Fields=Genres,ProductionYear",
            self.user_id
        ))?;
        let songs = songs_val["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_track)
            .collect();
        Ok(AlbumDetail { album, songs })
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>, Error> {
        let val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=Playlist&Recursive=true&Fields=DateCreated",
            self.user_id
        ))?;
        Ok(val["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_playlist)
            .collect())
    }

    pub fn playlist(&self, id: &str) -> Result<PlaylistDetail, Error> {
        let raw_id = strip_prefix(id);
        let item = self.get_json(&format!("/Users/{}/Items/{raw_id}", self.user_id))?;
        let playlist = parse_playlist(&item).ok_or_else(Error::parse)?;
        let songs_val = self.get_json(&format!(
            "/Playlists/{raw_id}/Items?UserId={}&Fields=Genres,ProductionYear",
            self.user_id
        ))?;
        let songs = songs_val["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_track)
            .collect();
        Ok(PlaylistDetail { playlist, songs })
    }

    pub fn genres(&self) -> Result<Vec<Genre>, Error> {
        let val = self.get_json(&format!(
            "/MusicGenres?UserId={}&SortBy=SortName&SortOrder=Ascending",
            self.user_id
        ))?;
        Ok(val["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let name = v["Name"].as_str()?.to_string();
                Some(Genre {
                    value: name,
                    song_count: v["SongCount"].as_u64().unwrap_or(0) as u32,
                    album_count: v["AlbumCount"].as_u64().unwrap_or(0) as u32,
                })
            })
            .collect())
    }

    pub fn all_songs_by_genre(&self, genre: &str) -> Result<Vec<Track>, Error> {
        let val = self.get_json(&format!(
            "/Users/{}/Items?IncludeItemTypes=Audio&Recursive=true&Genres={}&Limit=500&Fields=Genres,ProductionYear",
            self.user_id,
            url_encode(genre)
        ))?;
        Ok(val["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_track)
            .collect())
    }

    pub fn search(&self, query: &str) -> Result<SearchResult, Error> {
        let q = url_encode(query);
        let artists_v = self
            .get_json(&format!(
                "/Artists/AlbumArtists?UserId={}&SearchTerm={q}&Limit=12",
                self.user_id
            ))
            .unwrap_or(Value::Null);
        let albums_v = self
            .get_json(&format!(
                "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&SearchTerm={q}&Limit=16&Fields=DateCreated,Genres,ProductionYear",
                self.user_id
            ))
            .unwrap_or(Value::Null);
        let songs_v = self
            .get_json(&format!(
                "/Users/{}/Items?IncludeItemTypes=Audio&Recursive=true&SearchTerm={q}&Limit=30&Fields=Genres,ProductionYear",
                self.user_id
            ))
            .unwrap_or(Value::Null);

        Ok(SearchResult {
            artists: artists_v["Items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(parse_artist)
                .collect(),
            albums: parse_albums(&albums_v),
            songs: songs_v["Items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(parse_track)
                .collect(),
        })
    }

    pub fn starred(&self) -> Result<StarredResult, Error> {
        let artists_v = self
            .get_json(&format!(
                "/Artists/AlbumArtists?UserId={}&IsFavorite=true",
                self.user_id
            ))
            .unwrap_or(Value::Null);
        let albums_v = self
            .get_json(&format!(
                "/Users/{}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&Filters=IsFavorite&Fields=DateCreated,Genres,ProductionYear",
                self.user_id
            ))
            .unwrap_or(Value::Null);
        let songs_v = self
            .get_json(&format!(
                "/Users/{}/Items?IncludeItemTypes=Audio&Recursive=true&Filters=IsFavorite&Fields=Genres,ProductionYear",
                self.user_id
            ))
            .unwrap_or(Value::Null);
        Ok(StarredResult {
            artists: artists_v["Items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(parse_artist)
                .collect(),
            albums: parse_albums(&albums_v),
            songs: songs_v["Items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(parse_track)
                .collect(),
        })
    }

    pub fn star_item(&self, id: &str, starred: bool) -> Result<(), Error> {
        let raw_id = strip_prefix(id);
        let url = format!("{}/Users/{}/FavoriteItems/{raw_id}", self.base, self.user_id);
        let req = if starred {
            self.http.post(&url)
        } else {
            self.http.delete(&url)
        };
        let resp = req
            .header("X-Emby-Token", &self.token)
            .send()
            .map_err(french_network_error)?;
        if !resp.status().is_success() {
            return Err(Error::message("Impossible de modifier le favori."));
        }
        Ok(())
    }

    pub fn cover(&self, id: &str, size: u32) -> Result<Vec<u8>, Error> {
        let raw_id = strip_prefix(id);
        let url = format!("{}/Items/{raw_id}/Images/Primary?maxWidth={size}", self.base);
        let resp = self
            .http
            .get(&url)
            .header("X-Emby-Token", &self.token)
            .send()
            .map_err(french_network_error)?;
        if !resp.status().is_success() {
            return Err(Error::message("Pochette indisponible."));
        }
        resp.bytes()
            .map(|b| b.to_vec())
            .map_err(|_| Error::message("Pochette indisponible."))
    }

    pub fn stream_url(&self, id: &str) -> String {
        let raw_id = strip_prefix(id);
        format!(
            "{}/Audio/{raw_id}/stream?static=true&api_key={}",
            self.base, self.token
        )
    }

    pub fn genre_mosaic(&self, genre: &str) -> Result<Vec<u8>, Error> {
        let songs = self.all_songs_by_genre(genre)?;
        let mut tiles = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for s in &songs {
            let cid = s.cover_id();
            if cid.is_empty() || !seen.insert(cid.to_string()) {
                continue;
            }
            if let Ok(img) = crate::covers::load_cached_or_fetch(cid, || self.cover(cid, 300)) {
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
            crate::covers::mosaic(&tiles)
        };
        crate::covers::encode_png(&image)
    }

    pub fn playlist_mosaic(&self, id: &str) -> Result<Vec<u8>, Error> {
        let detail = self.playlist(id)?;
        let mut tiles = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for s in &detail.songs {
            let cid = s.cover_id();
            if cid.is_empty() || !seen.insert(cid.to_string()) {
                continue;
            }
            if let Ok(img) = crate::covers::load_cached_or_fetch(cid, || self.cover(cid, 300)) {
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
            crate::covers::mosaic(&tiles)
        };
        crate::covers::encode_png(&image)
    }
}

fn strip_prefix(id: &str) -> &str {
    id.strip_prefix("jf:").unwrap_or(id)
}

fn prefix(id: &str) -> String {
    format!("jf:{id}")
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn ticks_to_secs(ticks: u64) -> u32 {
    (ticks / 10_000_000) as u32
}

fn parse_albums(val: &Value) -> Vec<Album> {
    val["Items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(parse_album)
        .collect()
}

fn parse_album(v: &Value) -> Option<Album> {
    let raw_id = v["Id"].as_str()?;
    let id = prefix(raw_id);
    let artist = v["AlbumArtist"]
        .as_str()
        .or_else(|| v["Artists"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()))
        .unwrap_or("Artiste inconnu")
        .to_string();
    let artist_id = v["AlbumArtists"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|x| x["Id"].as_str())
        .map(prefix)
        .unwrap_or_default();
    let has_img = v["ImageTags"]["Primary"].is_string();
    let genres: Vec<String> = v["Genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g.as_str().map(String::from))
        .collect();
    let starred = if v["UserData"]["IsFavorite"].as_bool().unwrap_or(false) {
        "1".into()
    } else {
        String::new()
    };
    Some(Album {
        id: id.clone(),
        name: v["Name"].as_str().unwrap_or("Album").to_string(),
        artist,
        artist_id,
        cover_art: if has_img { id } else { String::new() },
        song_count: v["ChildCount"].as_u64().unwrap_or(0) as u32,
        duration: ticks_to_secs(v["RunTimeTicks"].as_u64().unwrap_or(0)),
        year: v["ProductionYear"].as_i64().unwrap_or(0) as i32,
        genre: genres.first().cloned().unwrap_or_default(),
        genres,
        play_count: v["UserData"]["PlayCount"].as_u64().unwrap_or(0),
        created: v["DateCreated"].as_str().unwrap_or("").to_string(),
        comment: String::new(),
        starred,
        record_labels: Vec::new(),
        release_types: Vec::new(),
    })
}

fn parse_artist(v: &Value) -> Option<Artist> {
    let raw_id = v["Id"].as_str()?;
    let id = prefix(raw_id);
    let has_img = v["ImageTags"]["Primary"].is_string();
    let starred = if v["UserData"]["IsFavorite"].as_bool().unwrap_or(false) {
        "1".into()
    } else {
        String::new()
    };
    Some(Artist {
        id: id.clone(),
        name: v["Name"].as_str().unwrap_or("Artiste").to_string(),
        album_count: v["AlbumCount"].as_u64().unwrap_or(0) as u32,
        cover_art: if has_img { id } else { String::new() },
        song_count: v["SongCount"].as_u64().map(|n| n as u32),
        play_count: None,
        starred,
    })
}

fn parse_playlist(v: &Value) -> Option<Playlist> {
    let raw_id = v["Id"].as_str()?;
    let id = prefix(raw_id);
    let has_img = v["ImageTags"]["Primary"].is_string();
    let created = v["DateCreated"].as_str().unwrap_or("").to_string();
    Some(Playlist {
        id: id.clone(),
        name: v["Name"].as_str().unwrap_or("Playlist").to_string(),
        song_count: v["ChildCount"].as_u64().unwrap_or(0) as u32,
        duration: ticks_to_secs(v["RunTimeTicks"].as_u64().unwrap_or(0)),
        cover_art: if has_img { id } else { String::new() },
        owner: "Jellyfin".into(),
        comment: String::new(),
        public: Some(false),
        created: created.clone(),
        changed: created,
        play_count: 0,
    })
}

fn parse_track(v: &Value) -> Option<Track> {
    let raw_id = v["Id"].as_str()?;
    let id = prefix(raw_id);
    let album_id = v["AlbumId"].as_str().map(prefix).unwrap_or_default();
    let has_img = v["ImageTags"]["Primary"].is_string() || v["AlbumPrimaryImageTag"].is_string();
    let cover_art = if has_img {
        if !album_id.is_empty() && v["AlbumPrimaryImageTag"].is_string() {
            album_id.clone()
        } else {
            id.clone()
        }
    } else {
        String::new()
    };
    let artist = v["AlbumArtist"]
        .as_str()
        .or_else(|| v["Artists"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string();
    let genres: Vec<String> = v["Genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g.as_str().map(String::from))
        .collect();
    let starred = if v["UserData"]["IsFavorite"].as_bool().unwrap_or(false) {
        "1".into()
    } else {
        String::new()
    };
    Some(Track {
        id,
        title: v["Name"].as_str().unwrap_or("Sans titre").to_string(),
        album: v["Album"].as_str().unwrap_or("").to_string(),
        artist: artist.clone(),
        artist_id: String::new(),
        album_id,
        cover_art,
        track: v["IndexNumber"].as_u64().unwrap_or(0) as u32,
        duration: ticks_to_secs(v["RunTimeTicks"].as_u64().unwrap_or(0)),
        suffix: v["Container"].as_str().unwrap_or("mp3").to_string(),
        content_type: String::new(),
        year: v["ProductionYear"].as_i64().unwrap_or(0) as i32,
        genre: genres.first().cloned().unwrap_or_default(),
        genres,
        bit_rate: 0,
        play_count: v["UserData"]["PlayCount"].as_u64().unwrap_or(0),
        starred,
        disc_number: v["ParentIndexNumber"].as_u64().unwrap_or(1) as u32,
        artists: if artist.is_empty() {
            Vec::new()
        } else {
            vec![artist]
        },
    })
}
