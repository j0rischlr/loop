//! Relie l'interface Slint au client Subsonic et au lecteur.
//! Le fil de l'interface ne bloque ni sur le réseau ni sur l'audio :
//! il envoie des commandes et lit des canaux.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use image::RgbaImage;
use crate::HomeCardItem;
use loop_core::audio::{Player, Snapshot};
use loop_core::config::{self, Config};
use loop_core::covers::{self};
use loop_core::keystore;
use loop_core::models::{Album, Artist, Genre, Playlist, StarredResult, Track};
use loop_core::playback::{self, PrevAction, RepeatMode};
use loop_core::local::{LocalLibrary, LocalStars};
use loop_core::{JellyfinClient, MusicSource, SubsonicClient};
use slint::{ComponentHandle, Model, VecModel};
use souvlaki::{MediaControlEvent, SeekDirection};

use crate::{AlbumItem, AppWindow, ArtistItem, GenreItem, HomeSpot, PlaylistItem, Theme, TrackItem};

const PAGE_SIZE: u32 = 60;

enum PlayIntent {
    View,
    Play,
}

enum RecentAdded {
    Album(Album),
    Playlist(Playlist),
}

enum UiEvent {
    AutoRestore {
        navidrome: Option<SubsonicClient>,
        jellyfin: Option<JellyfinClient>,
        local: Option<Arc<LocalLibrary>>,
        note: Option<String>,
    },
    JellyfinValidated {
        client: JellyfinClient,
    },
    JellyfinFailed(String),
    NavidromeValidated {
        client: SubsonicClient,
        note: Option<String>,
    },
    NavidromeFailed(String),
    LocalValidated {
        library: Arc<LocalLibrary>,
        path: String,
        summary: String,
    },
    LocalFailed(String),
    Albums {
        token: u64,
        append: bool,
        result: Result<Vec<Album>, String>,
    },
    Artists {
        token: u64,
        result: Result<Vec<Artist>, String>,
    },
    Playlists {
        token: u64,
        result: Result<Vec<Playlist>, String>,
    },
    Album {
        token: u64,
        intent: PlayIntent,
        result: Result<loop_core::models::AlbumDetail, String>,
    },
    Artist {
        token: u64,
        result: Result<loop_core::models::ArtistDetail, String>,
    },
    ArtistTracks {
        token: u64,
        songs: Vec<Track>,
        playlists: Vec<Playlist>,
        fetched_playlists: Vec<(String, Vec<Track>)>,
    },
    Playlist {
        token: u64,
        intent: PlayIntent,
        result: Result<loop_core::models::PlaylistDetail, String>,
    },
    Search {
        token: u64,
        result: Result<loop_core::models::SearchResult, String>,
    },
    Home {
        token: u64,
        artist: Option<Artist>,
        album: Option<Album>,
        playlist: Option<Playlist>,
        genre: Option<Genre>,
        recent_added: Vec<RecentAdded>,
        recent_tracks_seed: Vec<Track>,
        artists_cache: Option<Vec<Artist>>,
        playlists_cache: Option<Vec<Playlist>>,
        genres_cache: Option<Vec<Genre>>,
    },
    Genres {
        token: u64,
        result: Result<Vec<Genre>, String>,
    },
    GenreDetail {
        token: u64,
        name: String,
        result: Result<Vec<Track>, String>,
    },
    Favorites {
        token: u64,
        result: Result<StarredResult, String>,
    },
}

enum CoverKind {
    Cover,
    Artist(Artist),
    /// Mosaïque des pochettes de titres, quand la playlist n'a pas de coverArt.
    Mosaic(String),
    GenreMosaic(String),
}

struct CoverJob {
    client: MusicSource,
    id: String,
    generation: u64,
    kind: CoverKind,
}

struct CoverReady {
    id: String,
    generation: u64,
    image: RgbaImage,
}

struct Session {
    tx: std::sync::mpsc::Sender<UiEvent>,
    client: Option<MusicSource>,
    pending_navidrome: Option<SubsonicClient>,
    pending_jellyfin: Option<JellyfinClient>,
    pending_local: Option<Arc<LocalLibrary>>,
    jellyfin_url: String,
    jellyfin_user: String,
    jellyfin_insecure: bool,
    local_music_dir: String,
    local_starred_songs: HashSet<String>,
    local_starred_albums: HashSet<String>,
    local_starred_artists: HashSet<String>,
    player: Player,
    insecure: bool,
    volume: f32,
    artist_grid: bool,
    playlist_grid: bool,
    volume_dirty: bool,
    last_save: Instant,
    server_url: String,
    username: String,
    library: Vec<Album>,
    has_more: bool,
    artists: Vec<Artist>,
    playlists: Vec<Playlist>,
    genres: Vec<Genre>,
    artist_name: String,
    artist_albums: Vec<Album>,
    artist_singles: Vec<Album>,
    artist_playlists: Vec<Playlist>,
    artist_tracks: Vec<Track>,
    playlist_tracks_cache: HashMap<String, Vec<Track>>,
    fav_tracks: Vec<Track>,
    starred_albums: HashSet<String>,
    starred_artists: HashSet<String>,
    starred_tracks: HashSet<String>,
    starred_playlists: HashSet<String>,
    detail_kind_key: String,
    detail_entity_id: String,
    detail_tracks: Vec<Track>,
    detail_source: Vec<Track>,
    detail_sort: playback::DetailSort,
    detail_positions: bool,
    detail_cover_id: String,
    search_tracks: Vec<Track>,
    queue: Vec<Track>,
    queue_origin: Vec<Track>,
    queue_index: usize,
    shuffle: bool,
    repeat: RepeatMode,
    page: i32,
    back_page: i32,
    pending: i32,
    token_albums: u64,
    token_artists: u64,
    token_playlists: u64,
    token_genres: u64,
    token_favorites: u64,
    token_detail: u64,
    token_artist: u64,
    token_playlist: u64,
    token_search: u64,
    token_home: u64,
    home_loaded: bool,
    home_artist_key: String,
    home_album_key: String,
    home_playlist_key: String,
    home_genre_key: String,
    cover_gen: u64,
    asked: HashSet<String>,
    images: HashMap<String, slint::Image>,
    backdrops: HashMap<String, slint::Image>,
    cover_accents: HashMap<String, ((u8, u8, u8), (u8, u8, u8))>,
    light_mode: bool,
    accent_id: String,
    dynamic_accent: bool,
    eq_enabled: bool,
    eq_preset: String,
    eq_bands: [f32; 10],
    cover_queue: Arc<Mutex<VecDeque<CoverJob>>>,
    cover_cv: Arc<Condvar>,
    now_cover_id: String,
    now_cover_url: String,
    current: Option<Track>,
    recent_tracks: Vec<Track>,
    recent_tracks_model: Rc<VecModel<HomeCardItem>>,
    scrobbled: bool,
    now_sent: bool,
    arm_gen: u64,
    finish_armed: bool,
    handled_gen: u64,
    seek_until: Instant,
    mpris: Option<souvlaki::MediaControls>,
    mpris_dirty: bool,
    mpris_tick: u32,
    login_started: bool,
}

struct Models {
    albums: Rc<VecModel<AlbumItem>>,
    artist_singles: Rc<VecModel<AlbumItem>>,
    artist_albums: Rc<VecModel<AlbumItem>>,
    artist_playlists: Rc<VecModel<PlaylistItem>>,
    artist_genres: Rc<VecModel<slint::SharedString>>,
    artists: Rc<VecModel<ArtistItem>>,
    tracks: Rc<VecModel<TrackItem>>,
    playlists: Rc<VecModel<PlaylistItem>>,
    genres: Rc<VecModel<GenreItem>>,
    fav_singles: Rc<VecModel<AlbumItem>>,
    fav_albums: Rc<VecModel<AlbumItem>>,
    fav_artists: Rc<VecModel<ArtistItem>>,
    fav_playlists: Rc<VecModel<PlaylistItem>>,
    fav_tracks: Rc<VecModel<TrackItem>>,
    search_albums: Rc<VecModel<AlbumItem>>,
    search_artists: Rc<VecModel<ArtistItem>>,
    search_tracks: Rc<VecModel<TrackItem>>,
    queue: Rc<VecModel<TrackItem>>,
    home_recent_added: Rc<VecModel<HomeCardItem>>,
    home_recent_tracks: Rc<VecModel<HomeCardItem>>,
}

pub fn run() -> Result<(), String> {
    let mut shots: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshots" => {
                let dir = args
                    .next()
                    .ok_or_else(|| "Indiquez un dossier après --screenshots.".to_string())?;
                shots = Some(PathBuf::from(dir));
            }
            "--help" | "-h" => {
                println!("loop — client musical pour Navidrome\n\nUsage :\n  loop\n  loop --screenshots DOSSIER");
                return Ok(());
            }
            other => return Err(format!("Option inconnue : {other}")),
        }
    }
    if let Some(dir) = shots {
        // Le moteur logiciel se choisit avant la première fenêtre.
        std::env::set_var("SLINT_BACKEND", "winit-software");
        return capture(&dir);
    }
    launch()
}

fn launch() -> Result<(), String> {
    let ui = AppWindow::new().map_err(|err| err.to_string())?;
    let config = config::load_config();
    ui.set_server_url(config.server_url.clone().into());
    ui.set_username(config.username.clone().into());
    ui.set_volume(config.volume);
    ui.set_insecure_tls(config.insecure_tls);
    ui.set_artist_grid(config::view_is_grid(&config.artist_view));
    ui.set_playlist_grid(config::view_is_grid(&config.playlist_view));
    let light_mode = config::theme_is_light(&config.theme);
    let accent_id = config.accent.clone();
    let dynamic_accent = config.dynamic_accent;
    let eq_enabled = config.eq_enabled;
    let eq_preset = config.eq_preset.clone();
    let eq_bands = config.eq_bands;
    let local_music_dir = config.local_music_dir.clone();
    let local_starred_songs: HashSet<String> = config.local_starred_songs.iter().cloned().collect();
    let local_starred_albums: HashSet<String> = config.local_starred_albums.iter().cloned().collect();
    let local_starred_artists: HashSet<String> = config.local_starred_artists.iter().cloned().collect();
    let jellyfin_url = config.jellyfin_url.clone();
    let jellyfin_user = config.jellyfin_user.clone();
    let jellyfin_insecure = config.jellyfin_insecure_tls;
    ui.set_local_path(local_music_dir.clone().into());
    ui.set_jellyfin_url(jellyfin_url.clone().into());
    ui.set_jellyfin_user(jellyfin_user.clone().into());
    ui.set_jellyfin_insecure_tls(jellyfin_insecure);
    ui.set_light_mode(light_mode);
    ui.set_accent_id(accent_id.clone().into());
    ui.set_dynamic_accent(dynamic_accent);
    ui.set_eq_enabled(eq_enabled);
    ui.set_eq_preset(eq_preset.clone().into());
    ui.set_eq_bands(slint::ModelRc::new(slint::VecModel::from(
        eq_bands.to_vec(),
    )));
    ui.set_repeat_mode(0);

    let (tx, events) = std::sync::mpsc::channel();
    let (cover_tx, covers) = std::sync::mpsc::channel();
    let (mpris_tx, mpris_rx) = std::sync::mpsc::channel();
    let cover_queue = Arc::new(Mutex::new(VecDeque::new()));
    let cover_cv = Arc::new(Condvar::new());
    spawn_cover_workers(cover_queue.clone(), cover_cv.clone(), cover_tx);

    let player = Player::spawn();
    player.shared().set_eq_enabled(eq_enabled);
    player.shared().set_eq_bands(eq_bands);
    player.set_volume(config.volume);
    let mpris = start_mpris(mpris_tx);

    let recent_tracks = config::load_recent_tracks();
    let home_recent_added = Rc::new(VecModel::from(Vec::new()));
    let home_recent_tracks = Rc::new(VecModel::from(recent_track_cards(
        &recent_tracks,
        &HashMap::new(),
    )));

    let session = Rc::new(RefCell::new(Session {
        tx,
        client: None,
        pending_navidrome: None,
        pending_jellyfin: None,
        pending_local: None,
        jellyfin_url,
        jellyfin_user,
        jellyfin_insecure,
        local_music_dir,
        local_starred_songs,
        local_starred_albums,
        local_starred_artists,
        player,
        insecure: config.insecure_tls,
        volume: config.volume,
        artist_grid: config::view_is_grid(&config.artist_view),
        playlist_grid: config::view_is_grid(&config.playlist_view),
        volume_dirty: false,
        last_save: Instant::now(),
        server_url: config.server_url.clone(),
        username: config.username.clone(),
        library: Vec::new(),
        has_more: false,
        artists: Vec::new(),
        playlists: Vec::new(),
        genres: Vec::new(),
        artist_name: String::new(),
        artist_albums: Vec::new(),
        artist_singles: Vec::new(),
        artist_playlists: Vec::new(),
        artist_tracks: Vec::new(),
        playlist_tracks_cache: HashMap::new(),
        fav_tracks: Vec::new(),
        starred_albums: HashSet::new(),
        starred_artists: HashSet::new(),
        starred_tracks: HashSet::new(),
        starred_playlists: config.starred_playlists.iter().cloned().collect(),
        detail_kind_key: String::new(),
        detail_entity_id: String::new(),
        detail_tracks: Vec::new(),
        detail_source: Vec::new(),
        detail_sort: playback::DetailSort::default(),
        detail_positions: false,
        detail_cover_id: String::new(),
        search_tracks: Vec::new(),
        queue: Vec::new(),
        queue_origin: Vec::new(),
        queue_index: 0,
        shuffle: false,
        repeat: RepeatMode::Off,
        page: 0,
        back_page: 0,
        pending: 0,
        token_albums: 0,
        token_artists: 0,
        token_playlists: 0,
        token_genres: 0,
        token_favorites: 0,
        token_detail: 0,
        token_artist: 0,
        token_playlist: 0,
        token_search: 0,
        token_home: 0,
        home_loaded: false,
        home_artist_key: String::new(),
        home_album_key: String::new(),
        home_playlist_key: String::new(),
        home_genre_key: String::new(),
        cover_gen: 1,
        asked: HashSet::new(),
        images: HashMap::new(),
        backdrops: HashMap::new(),
        cover_accents: HashMap::new(),
        light_mode,
        accent_id,
        dynamic_accent,
        eq_enabled,
        eq_preset,
        eq_bands,
        cover_queue,
        cover_cv,
        now_cover_id: String::new(),
        now_cover_url: String::new(),
        current: None,
        recent_tracks,
        recent_tracks_model: home_recent_tracks.clone(),
        scrobbled: false,
        now_sent: false,
        arm_gen: 0,
        finish_armed: false,
        handled_gen: 0,
        seek_until: Instant::now(),
        mpris,
        mpris_dirty: false,
        mpris_tick: 0,
        login_started: false,
    }));

    let models = Rc::new(Models {
        albums: Rc::new(VecModel::from(Vec::new())),
        artist_singles: Rc::new(VecModel::from(Vec::new())),
        artist_albums: Rc::new(VecModel::from(Vec::new())),
        artist_playlists: Rc::new(VecModel::from(Vec::new())),
        artist_genres: Rc::new(VecModel::from(Vec::new())),
        artists: Rc::new(VecModel::from(Vec::new())),
        tracks: Rc::new(VecModel::from(Vec::new())),
        playlists: Rc::new(VecModel::from(Vec::new())),
        genres: Rc::new(VecModel::from(Vec::new())),
        fav_singles: Rc::new(VecModel::from(Vec::new())),
        fav_albums: Rc::new(VecModel::from(Vec::new())),
        fav_artists: Rc::new(VecModel::from(Vec::new())),
        fav_playlists: Rc::new(VecModel::from(Vec::new())),
        fav_tracks: Rc::new(VecModel::from(Vec::new())),
        search_albums: Rc::new(VecModel::from(Vec::new())),
        search_artists: Rc::new(VecModel::from(Vec::new())),
        search_tracks: Rc::new(VecModel::from(Vec::new())),
        queue: Rc::new(VecModel::from(Vec::new())),
        home_recent_added,
        home_recent_tracks,
    });
    ui.set_albums(models.albums.clone().into());
    ui.set_artist_singles(models.artist_singles.clone().into());
    ui.set_artist_albums(models.artist_albums.clone().into());
    ui.set_artist_playlists(models.artist_playlists.clone().into());
    ui.set_artist_genres(models.artist_genres.clone().into());
    ui.set_artists(models.artists.clone().into());
    ui.set_tracks(models.tracks.clone().into());
    ui.set_playlists(models.playlists.clone().into());
    ui.set_genres(models.genres.clone().into());
    ui.set_fav_singles(models.fav_singles.clone().into());
    ui.set_fav_albums(models.fav_albums.clone().into());
    ui.set_fav_artists(models.fav_artists.clone().into());
    ui.set_fav_playlists(models.fav_playlists.clone().into());
    ui.set_fav_tracks(models.fav_tracks.clone().into());
    ui.set_search_albums(models.search_albums.clone().into());
    ui.set_search_artists(models.search_artists.clone().into());
    ui.set_search_tracks(models.search_tracks.clone().into());
    ui.set_queue(models.queue.clone().into());
    ui.set_home_recent_added(models.home_recent_added.clone().into());
    ui.set_home_recent_tracks(models.home_recent_tracks.clone().into());

    wire(&ui, &session, &models);
    apply_theme(&ui, &session.borrow());
    if (!config.username.is_empty() && !config.server_url.is_empty())
        || (!config.jellyfin_user.is_empty() && !config.jellyfin_url.is_empty())
        || !config.local_music_dir.is_empty()
    {
        ui.set_checking_auth(true);
        let tx = session.borrow().tx.clone();
        let url = config.server_url.clone();
        let user = config.username.clone();
        let insecure = config.insecure_tls;
        let jf_url = config.jellyfin_url.clone();
        let jf_user = config.jellyfin_user.clone();
        let jf_insecure = config.jellyfin_insecure_tls;
        let local_dir = config.local_music_dir.clone();
        let stars = LocalStars {
            songs: config.local_starred_songs.iter().cloned().collect(),
            albums: config.local_starred_albums.iter().cloned().collect(),
            artists: config.local_starred_artists.iter().cloned().collect(),
        };
        thread::spawn(move || {
            let navidrome = if !user.is_empty() && !url.is_empty() {
                keystore::load_password(&user)
                    .ok()
                    .and_then(|pw| SubsonicClient::connect(&url, &user, &pw, insecure).ok())
            } else {
                None
            };
            let jellyfin = if !jf_user.is_empty() && !jf_url.is_empty() {
                keystore::load_password(&format!("jellyfin:{jf_user}"))
                    .ok()
                    .and_then(|pw| JellyfinClient::connect(&jf_url, &jf_user, &pw, jf_insecure).ok())
            } else {
                None
            };
            let local = if !local_dir.is_empty() {
                LocalLibrary::scan(&local_dir, stars).ok().map(Arc::new)
            } else {
                None
            };
            let _ = tx.send(UiEvent::AutoRestore {
                navidrome,
                jellyfin,
                local,
                note: None,
            });
        });
    }

    let ui_tick = ui.clone_strong();
    let session_tick = session.clone();
    let models_tick = models.clone();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(250),
        move || {
            drain(
                &ui_tick,
                &session_tick,
                &models_tick,
                &events,
                &covers,
                &mpris_rx,
            );
        },
    );

    let ui_audio = ui.clone_strong();
    let session_audio = session.clone();
    let audio_timer = slint::Timer::default();
    audio_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(40),
        move || {
            let expanded = ui_audio.get_player_expanded();
            let in_settings = ui_audio.get_page() == 8;
            if expanded || in_settings {
                let snap = session_audio.borrow().player.shared().snapshot();
                if expanded {
                    ui_audio.set_audio_energy(snap.energy);
                    ui_audio.set_audio_pulse(snap.beat_pulse);
                }
                if in_settings {
                    ui_audio.set_eq_spectrum(slint::ModelRc::new(slint::VecModel::from(
                        snap.eq_spectrum.to_vec(),
                    )));
                    ui_audio.set_eq_peaks(slint::ModelRc::new(slint::VecModel::from(
                        snap.eq_peaks.to_vec(),
                    )));
                }
            }
        },
    );

    ui.run().map_err(|err| err.to_string())?;
    flush_config(&mut session.borrow_mut());
    Ok(())
}

fn start_mpris(tx: std::sync::mpsc::Sender<MediaControlEvent>) -> Option<souvlaki::MediaControls> {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        eprintln!("loop : pas de bus de session D-Bus. Les touches multimédia sont désactivées.");
        return None;
    }
    match crate::mpris::attach(tx) {
        Ok(controls) => Some(controls),
        Err(err) => {
            eprintln!("loop : {err} Les touches multimédia sont désactivées.");
            None
        }
    }
}

fn spawn_cover_workers(
    queue: Arc<Mutex<VecDeque<CoverJob>>>,
    cv: Arc<Condvar>,
    tx: std::sync::mpsc::Sender<CoverReady>,
) {
    for _ in 0..4 {
        let queue = queue.clone();
        let cv = cv.clone();
        let tx = tx.clone();
        thread::spawn(move || loop {
            let job = {
                let mut guard = queue.lock().expect("file des pochettes");
                loop {
                    if let Some(job) = guard.pop_front() {
                        break job;
                    }
                    guard = cv.wait(guard).expect("file des pochettes");
                }
            };
            let CoverJob {
                client,
                id,
                generation,
                kind,
            } = job;
            // Réseau et décodage restent sur ce fil : l'interface ne fait que peindre.
            let fetched = match kind {
                CoverKind::Artist(artist) => {
                    covers::load_cached_or_fetch(&id, || client.artist_portrait(&artist))
                }
                CoverKind::Mosaic(playlist_id) => {
                    covers::load_cached_or_fetch(&id, || client.playlist_mosaic(&playlist_id))
                }
                CoverKind::GenreMosaic(genre) => {
                    covers::load_cached_or_fetch(&id, || client.genre_mosaic(&genre))
                }
                CoverKind::Cover => covers::load_cached_or_fetch(&id, || client.cover(&id, 600)),
            };
            if let Ok(image) = fetched {
                let _ = tx.send(CoverReady {
                    id,
                    generation,
                    image,
                });
            }
        });
    }
}

fn wire(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Rc<Models>) {
    let ui_login = ui.clone_strong();
    let session_login = session.clone();
    ui.on_login(move || {
        let url = ui_login.get_server_url().to_string();
        let user = ui_login.get_username().to_string();
        let typed = ui_login.get_password().to_string();
        let insecure = ui_login.get_insecure_tls();
        let password = if !typed.is_empty() {
            typed
        } else if let Ok(saved) = keystore::load_password(&user) {
            saved
        } else {
            ui_login.set_error("Indiquez le mot de passe.".into());
            return;
        };
        begin_login(&ui_login, &session_login, url, user, password, insecure);
    });

    let ui_out = ui.clone_strong();
    let session_out = session.clone();
    let models_out = models.clone();
    ui.on_logout(move || logout(&ui_out, &session_out, &models_out));

    let ui_local = ui.clone_strong();
    let session_local = session.clone();
    ui.on_validate_local(move || {
        let path = ui_local.get_local_path().trim().to_string();
        let (tx, stars) = {
            let s = session_local.borrow();
            (
                s.tx.clone(),
                LocalStars {
                    songs: s.local_starred_songs.clone(),
                    albums: s.local_starred_albums.clone(),
                    artists: s.local_starred_artists.clone(),
                },
            )
        };
        ui_local.set_local_busy(true);
        ui_local.set_local_error("".into());
        thread::spawn(move || match LocalLibrary::scan(&path, stars) {
            Ok(lib) => {
                let summary = format!(
                    "{} titres · {} albums",
                    lib.track_count(),
                    lib.album_count()
                );
                let _ = tx.send(UiEvent::LocalValidated {
                    library: Arc::new(lib),
                    path,
                    summary,
                });
            }
            Err(err) => {
                let _ = tx.send(UiEvent::LocalFailed(err.to_string()));
            }
        });
    });

    let ui_jf = ui.clone_strong();
    let session_jf = session.clone();
    ui.on_connect_jellyfin(move || {
        let url = ui_jf.get_jellyfin_url().trim().to_string();
        let user = ui_jf.get_jellyfin_user().trim().to_string();
        let pw = ui_jf.get_jellyfin_password().to_string();
        let insecure = ui_jf.get_jellyfin_insecure_tls();
        let tx = {
            let mut s = session_jf.borrow_mut();
            s.jellyfin_url = url.clone();
            s.jellyfin_user = user.clone();
            s.jellyfin_insecure = insecure;
            s.tx.clone()
        };
        ui_jf.set_jellyfin_busy(true);
        ui_jf.set_jellyfin_error("".into());
        thread::spawn(move || match JellyfinClient::connect(&url, &user, &pw, insecure) {
            Ok(client) => {
                let _ = keystore::store_password(&format!("jellyfin:{user}"), &pw);
                let _ = tx.send(UiEvent::JellyfinValidated { client });
            }
            Err(err) => {
                let _ = tx.send(UiEvent::JellyfinFailed(err.to_string()));
            }
        });
    });

    let ui_enter = ui.clone_strong();
    let session_enter = session.clone();
    let models_enter = models.clone();
    ui.on_enter_library(move || {
        let (nav, jf, loc) = {
            let s = session_enter.borrow();
            (
                s.pending_navidrome.clone(),
                s.pending_jellyfin.clone(),
                s.pending_local.clone(),
            )
        };
        if nav.is_none() && jf.is_none() && loc.is_none() {
            return;
        }
        let source = MusicSource::new(nav, jf, loc);
        let username = source.username().to_string();
        {
            let mut s = session_enter.borrow_mut();
            s.client = Some(source);
            s.home_loaded = false;
            s.library.clear();
            s.artists.clear();
            s.playlists.clear();
            s.genres.clear();
        }
        ui_enter.set_logged_in(true);
        ui_enter.set_username(username.into());
        ui_enter.set_error("".into());
        navigate(&ui_enter, &session_enter, &models_enter, 7);
    });

    let ui_sources = ui.clone_strong();
    let session_sources = session.clone();
    ui.on_open_sources(move || {
        let s = session_sources.borrow();
        ui_sources.set_navidrome_ok(s.pending_navidrome.is_some());
        ui_sources.set_jellyfin_ok(s.pending_jellyfin.is_some());
        ui_sources.set_local_ok(s.pending_local.is_some());
        ui_sources.set_local_path(s.local_music_dir.clone().into());
        ui_sources.set_active_source(0);
        ui_sources.set_navidrome_error("".into());
        ui_sources.set_jellyfin_error("".into());
        ui_sources.set_local_error("".into());
        ui_sources.set_logged_in(false);
    });

    let ui_nav = ui.clone_strong();
    let session_nav = session.clone();
    let models_nav = models.clone();
    ui.on_navigate(move |page| navigate(&ui_nav, &session_nav, &models_nav, page));

    let ui_home = ui.clone_strong();
    let session_home = session.clone();
    ui.on_refresh_home(move || {
        {
            let mut session = session_home.borrow_mut();
            session.page = 7;
        }
        ui_home.set_page(7);
        ui_home.set_page_title("Accueil".into());
        ui_home.set_error("".into());
        request_home(&ui_home, &session_home);
    });

    let ui_theme = ui.clone_strong();
    let session_theme = session.clone();
    ui.on_theme_changed(move |light| {
        let mut session = session_theme.borrow_mut();
        session.light_mode = light;
        apply_theme(&ui_theme, &session);
        flush_config(&mut session);
    });

    let ui_accent = ui.clone_strong();
    let session_accent = session.clone();
    ui.on_accent_changed(move |id| {
        let mut session = session_accent.borrow_mut();
        session.accent_id = id.to_string();
        apply_theme(&ui_accent, &session);
        flush_config(&mut session);
    });

    let ui_dyn = ui.clone_strong();
    let session_dyn = session.clone();
    ui.on_dynamic_accent_changed(move |enabled| {
        let mut session = session_dyn.borrow_mut();
        session.dynamic_accent = enabled;
        if enabled && !session.now_cover_id.is_empty() {
            let id = session.now_cover_id.clone();
            ensure_cover_accent(&mut session, &id);
        }
        apply_theme(&ui_dyn, &session);
        flush_config(&mut session);
    });

    let session_eq_en = session.clone();
    ui.on_eq_enabled_changed(move |enabled| {
        let mut session = session_eq_en.borrow_mut();
        session.eq_enabled = enabled;
        session.player.shared().set_eq_enabled(enabled);
        flush_config(&mut session);
    });

    let ui_eq_band = ui.clone_strong();
    let session_eq_band = session.clone();
    ui.on_eq_band_changed(move |index, gain_db, commit| {
        let idx = index as usize;
        if idx >= 10 {
            return;
        }
        let clamped = loop_core::eq::clamp_gain(gain_db);
        let mut session = session_eq_band.borrow_mut();
        session.eq_bands[idx] = clamped;
        session.eq_preset = "custom".into();
        session.player.shared().set_eq_band(idx, clamped);
        ui_eq_band.set_eq_preset("custom".into());
        ui_eq_band.set_eq_bands(slint::ModelRc::new(slint::VecModel::from(
            session.eq_bands.to_vec(),
        )));
        if commit {
            flush_config(&mut session);
        }
    });

    let ui_eq_preset = ui.clone_strong();
    let session_eq_preset = session.clone();
    ui.on_eq_preset_selected(move |id| {
        let id_str = id.to_string();
        if let Some(gains) = loop_core::eq::preset_gains(&id_str) {
            let mut session = session_eq_preset.borrow_mut();
            session.eq_preset = id_str.clone();
            session.eq_bands = gains;
            session.player.shared().set_eq_bands(gains);
            ui_eq_preset.set_eq_preset(id_str.into());
            ui_eq_preset.set_eq_bands(slint::ModelRc::new(slint::VecModel::from(
                gains.to_vec(),
            )));
            flush_config(&mut session);
        }
    });

    let ui_eq_reset = ui.clone_strong();
    let session_eq_reset = session.clone();
    ui.on_eq_reset(move || {
        let gains = [0.0f32; 10];
        let mut session = session_eq_reset.borrow_mut();
        session.eq_preset = "flat".into();
        session.eq_bands = gains;
        session.player.shared().set_eq_bands(gains);
        ui_eq_reset.set_eq_preset("flat".into());
        ui_eq_reset.set_eq_bands(slint::ModelRc::new(slint::VecModel::from(
            gains.to_vec(),
        )));
        flush_config(&mut session);
    });

    let session_view = session.clone();
    ui.on_artist_view_changed(move |grid| {
        let mut session = session_view.borrow_mut();
        session.artist_grid = grid;
        flush_config(&mut session);
    });

    let session_playlist_view = session.clone();
    ui.on_playlist_view_changed(move |grid| {
        let mut session = session_playlist_view.borrow_mut();
        session.playlist_grid = grid;
        flush_config(&mut session);
    });

    let ui_album = ui.clone_strong();
    let session_album = session.clone();
    ui.on_open_album(move |id| {
        open_album(&ui_album, &session_album, id.to_string(), PlayIntent::View)
    });

    let ui_play_album = ui.clone_strong();
    let session_play_album = session.clone();
    ui.on_play_album(move |id| {
        open_album(
            &ui_play_album,
            &session_play_album,
            id.to_string(),
            PlayIntent::Play,
        )
    });

    let ui_artist = ui.clone_strong();
    let session_artist = session.clone();
    ui.on_open_artist(move |id| open_artist(&ui_artist, &session_artist, id.to_string()));

    let ui_playlist = ui.clone_strong();
    let session_playlist = session.clone();
    ui.on_open_playlist(move |id| {
        open_playlist(
            &ui_playlist,
            &session_playlist,
            id.to_string(),
            PlayIntent::View,
        )
    });

    let ui_play_pl = ui.clone_strong();
    let session_play_pl = session.clone();
    ui.on_play_playlist(move |id| {
        open_playlist(
            &ui_play_pl,
            &session_play_pl,
            id.to_string(),
            PlayIntent::Play,
        )
    });

    let ui_rt = ui.clone_strong();
    let session_rt = session.clone();
    let models_rt = models.clone();
    ui.on_play_recent_track(move |index| {
        let tracks = session_rt.borrow().recent_tracks.clone();
        if !tracks.is_empty() && (index as usize) < tracks.len() {
            start_queue(&ui_rt, &session_rt, &models_rt, tracks, index as usize, None);
        }
    });

    let ui_genre = ui.clone_strong();
    let session_genre = session.clone();
    ui.on_open_genre(move |name| open_genre(&ui_genre, &session_genre, name.to_string()));

    let ui_sa = ui.clone_strong();
    let session_sa = session.clone();
    let models_sa = models.clone();
    ui.on_toggle_star_album(move |id| {
        toggle_star_album(&ui_sa, &session_sa, &models_sa, id.to_string());
    });

    let ui_sar = ui.clone_strong();
    let session_sar = session.clone();
    let models_sar = models.clone();
    ui.on_toggle_star_artist(move |id| {
        toggle_star_artist(&ui_sar, &session_sar, &models_sar, id.to_string());
    });

    let ui_sp = ui.clone_strong();
    let session_sp = session.clone();
    let models_sp = models.clone();
    ui.on_toggle_star_playlist(move |id| {
        toggle_star_playlist(&ui_sp, &session_sp, &models_sp, id.to_string());
    });

    let ui_st = ui.clone_strong();
    let session_st = session.clone();
    let models_st = models.clone();
    ui.on_toggle_star_track(move |id| {
        toggle_star_track(&ui_st, &session_st, &models_st, id.to_string());
    });

    let ui_sd = ui.clone_strong();
    let session_sd = session.clone();
    let models_sd = models.clone();
    ui.on_toggle_star_detail(move || {
        let (kind, id) = {
            let s = session_sd.borrow();
            (s.detail_kind_key.clone(), s.detail_entity_id.clone())
        };
        match kind.as_str() {
            "album" => toggle_star_album(&ui_sd, &session_sd, &models_sd, id),
            "artist" => toggle_star_artist(&ui_sd, &session_sd, &models_sd, id),
            "playlist" => toggle_star_playlist(&ui_sd, &session_sd, &models_sd, id),
            _ => {}
        }
    });

    let ui_sn = ui.clone_strong();
    let session_sn = session.clone();
    let models_sn = models.clone();
    ui.on_toggle_star_now(move || {
        let id = session_sn.borrow().current.as_ref().map(|t| t.id.clone());
        if let Some(id) = id {
            toggle_star_track(&ui_sn, &session_sn, &models_sn, id);
        }
    });

    let ui_pf = ui.clone_strong();
    let session_pf = session.clone();
    let models_pf = models.clone();
    ui.on_play_fav_track(move |index| {
        let tracks = session_pf.borrow().fav_tracks.clone();
        if let Ok(idx) = usize::try_from(index) {
            if idx < tracks.len() {
                start_queue(&ui_pf, &session_pf, &models_pf, tracks, idx, None);
            }
        }
    });

    let ui_tracks = ui.clone_strong();
    let session_tracks = session.clone();
    let models_tracks = models.clone();
    ui.on_play_tracks(move |mode| {
        let page = ui_tracks.get_page();
        let tracks = {
            let session = session_tracks.borrow();
            if page == 6 {
                session.artist_tracks.clone()
            } else {
                session.detail_tracks.clone()
            }
        };
        if tracks.is_empty() {
            ui_tracks.set_error(
                if page == 6 {
                    "Les titres de l'artiste sont encore en cours de chargement.".into()
                } else {
                    "Aucun titre à lire.".into()
                },
            );
            return;
        }
        if mode == -2 || mode == -3 {
            enqueue(
                &ui_tracks,
                &session_tracks,
                &models_tracks,
                tracks,
                mode == -2,
            );
            return;
        }
        let shuffle = Some(mode < 0);
        let start = if mode < 0 { 0 } else { mode.max(0) as usize };
        start_queue(
            &ui_tracks,
            &session_tracks,
            &models_tracks,
            tracks,
            start,
            shuffle,
        );
    });

    let ui_sort = ui.clone_strong();
    let session_sort = session.clone();
    let models_sort = models.clone();
    ui.on_detail_column(move |column| {
        let Some(column) = playback::DetailColumn::from_i32(column) else {
            return;
        };
        {
            let mut session = session_sort.borrow_mut();
            session.detail_sort = playback::cycle_column(session.detail_sort, column);
        }
        apply_detail_view(&ui_sort, &session_sort, &models_sort);
    });

    let ui_track = ui.clone_strong();
    let session_track = session.clone();
    let models_track = models.clone();
    ui.on_play_track(move |index| {
        let page = ui_track.get_page();
        let tracks = {
            let session = session_track.borrow();
            if page == 5 {
                session.detail_tracks.clone()
            } else {
                session.search_tracks.clone()
            }
        };
        if tracks.is_empty() {
            return;
        }
        start_queue(
            &ui_track,
            &session_track,
            &models_track,
            tracks,
            index.max(0) as usize,
            None,
        );
    });

    let ui_queue = ui.clone_strong();
    let session_queue = session.clone();
    ui.on_play_queue(move |index| {
        let len = session_queue.borrow().queue.len();
        if (index as usize) < len {
            play_index(&ui_queue, &mut session_queue.borrow_mut(), index as usize);
        }
    });

    let ui_search = ui.clone_strong();
    let session_search = session.clone();
    ui.on_search_submit(move || {
        let query = ui_search.get_search_query().trim().to_string();
        if query.is_empty() {
            ui_search.set_error("Saisissez une recherche.".into());
            return;
        }
        let (client, tx, token) = {
            let mut session = session_search.borrow_mut();
            let Some(client) = session.client.clone() else {
                return;
            };
            session.token_search += 1;
            session.pending += 1;
            (client, session.tx.clone(), session.token_search)
        };
        ui_search.set_busy(true);
        ui_search.set_error("".into());
        thread::spawn(move || {
            let result = client.search(&query).map_err(|err| err.to_string());
            let _ = tx.send(UiEvent::Search { token, result });
        });
    });

    let ui_more = ui.clone_strong();
    let session_more = session.clone();
    ui.on_load_more(move || request_albums(&ui_more, &session_more, true));

    let ui_toggle = ui.clone_strong();
    let session_toggle = session.clone();
    ui.on_toggle_play(move || toggle_play(&ui_toggle, &session_toggle));

    let ui_prev = ui.clone_strong();
    let session_prev = session.clone();
    ui.on_prev(move || previous(&ui_prev, &session_prev));

    let ui_next = ui.clone_strong();
    let session_next = session.clone();
    ui.on_next_track(move || next_track(&ui_next, &session_next));

    let ui_seek = ui.clone_strong();
    let session_seek = session.clone();
    ui.on_seek(move |ratio| seek_ratio(&ui_seek, &mut session_seek.borrow_mut(), ratio));

    let session_by = session.clone();
    let ui_by = ui.clone_strong();
    ui.on_seek_by(move |seconds| {
        let mut session = session_by.borrow_mut();
        let position = session.player.shared().snapshot().position_secs + f64::from(seconds);
        let duration = session
            .current
            .as_ref()
            .map(|track| track.duration)
            .unwrap_or(0) as f64;
        let target = if duration > 0.0 {
            position.clamp(0.0, duration)
        } else {
            position.max(0.0)
        };
        seek_seconds(&ui_by, &mut session, target);
    });

    let ui_volume = ui.clone_strong();
    let session_volume = session.clone();
    ui.on_volume_changed(move |value| {
        set_volume(&ui_volume, &mut session_volume.borrow_mut(), value)
    });

    let ui_shuffle = ui.clone_strong();
    let session_shuffle = session.clone();
    let models_shuffle = models.clone();
    ui.on_toggle_shuffle(move || toggle_shuffle(&ui_shuffle, &session_shuffle, &models_shuffle));

    let ui_repeat = ui.clone_strong();
    let session_repeat = session.clone();
    ui.on_cycle_repeat(move || {
        let mut session = session_repeat.borrow_mut();
        session.repeat = session.repeat.cycle();
        ui_repeat.set_repeat_mode(session.repeat.as_i32());
        session.mpris_dirty = true;
    });

    let ui_back = ui.clone_strong();
    let session_back = session.clone();
    let models_back = models.clone();
    ui.on_back(move || {
        let page = session_back.borrow().back_page;
        navigate(&ui_back, &session_back, &models_back, page);
    });
}

fn begin_login(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    url: String,
    user: String,
    password: String,
    insecure: bool,
) {
    if user.trim().is_empty() {
        ui.set_navidrome_error("Indiquez le nom d'utilisateur.".into());
        return;
    }
    {
        let mut session = session.borrow_mut();
        session.login_started = true;
        session.pending += 1;
        session.insecure = insecure;
        session.server_url = url.clone();
        session.username = user.clone();
    }
    ui.set_navidrome_busy(true);
    ui.set_navidrome_error("".into());
    let tx = session.borrow().tx.clone();
    let volume = session.borrow().volume;
    let artist_grid = session.borrow().artist_grid;
    let playlist_grid = session.borrow().playlist_grid;
    let theme = config::theme_label(session.borrow().light_mode);
    let accent = session.borrow().accent_id.clone();
    let dynamic_accent = session.borrow().dynamic_accent;
    let eq_enabled = session.borrow().eq_enabled;
    let eq_preset = session.borrow().eq_preset.clone();
    let eq_bands = session.borrow().eq_bands;
    let starred_playlists: Vec<String> = session
        .borrow()
        .starred_playlists
        .iter()
        .cloned()
        .collect();
    let local_music_dir = session.borrow().local_music_dir.clone();
    let local_starred_songs: Vec<String> = session
        .borrow()
        .local_starred_songs
        .iter()
        .cloned()
        .collect();
    let local_starred_albums: Vec<String> = session
        .borrow()
        .local_starred_albums
        .iter()
        .cloned()
        .collect();
    let local_starred_artists: Vec<String> = session
        .borrow()
        .local_starred_artists
        .iter()
        .cloned()
        .collect();
    thread::spawn(
        move || match SubsonicClient::connect(&url, &user, &password, insecure) {
            Ok(client) => {
                let note = keystore::store_password(&user, &password)
                    .err()
                    .map(|err| err.to_string());
                let saved = Config {
                    server_url: client.base_url().to_string(),
                    username: client.username().to_string(),
                    volume,
                    insecure_tls: insecure,
                    artist_view: config::view_label(artist_grid),
                    playlist_view: config::view_label(playlist_grid),
                    theme,
                    accent,
                    dynamic_accent,
                    starred_playlists,
                    eq_enabled,
                    eq_preset,
                    eq_bands,
                    local_music_dir,
                    local_starred_songs,
                    local_starred_albums,
                    local_starred_artists,
                    jellyfin_url: String::new(),
                    jellyfin_user: String::new(),
                    jellyfin_insecure_tls: false,
                };
                let _ = config::save_config(&saved);
                let _ = tx.send(UiEvent::NavidromeValidated { client, note });
            }
            Err(err) => {
                let _ = tx.send(UiEvent::NavidromeFailed(err.to_string()));
            }
        },
    );
}

fn logout(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models) {
    let user = {
        let mut session = session.borrow_mut();
        let user = session.username.clone();
        session.client = None;
        session.pending_navidrome = None;
        session.pending_jellyfin = None;
        session.pending_local = None;
        session.local_music_dir.clear();
        session.jellyfin_url.clear();
        session.jellyfin_user.clear();
        session.player.stop();
        session.current = None;
        session.queue.clear();
        session.queue_origin.clear();
        session.library.clear();
        session.playlist_tracks_cache.clear();
        session.artist_albums.clear();
        session.artist_singles.clear();
        session.artist_playlists.clear();
        session.home_loaded = false;
        session.home_artist_key.clear();
        session.home_album_key.clear();
        session.home_playlist_key.clear();
        session.home_genre_key.clear();
        session.genres.clear();
        session.backdrops.clear();
        session.asked.clear();
        session.cover_gen += 1;
        session.finish_armed = false;
        session.now_cover_url.clear();
        session.mpris_dirty = true;
        user
    };
    if !user.is_empty() {
        thread::spawn(move || {
            let _ = keystore::delete_password(&user);
        });
    }
    ui.set_checking_auth(false);
    ui.set_logged_in(false);
    ui.set_navidrome_ok(false);
    ui.set_jellyfin_ok(false);
    ui.set_local_ok(false);
    ui.set_local_path("".into());
    ui.set_local_summary("".into());
    ui.set_active_source(0);
    ui.set_password("".into());
    ui.set_playing(false);
    ui.set_buffering(false);
    ui.set_player_expanded(false);
    ui.set_now_title("Aucune lecture".into());
    ui.set_now_artist("".into());
    ui.set_now_album("".into());
    ui.set_now_has_cover(false);
    ui.set_now_has_backdrop(false);
    ui.set_audio_energy(0.0);
    ui.set_audio_pulse(0.0);
    apply_theme(ui, &session.borrow());
    ui.set_progress(0.0);
    ui.set_current_id("".into());
    ui.set_queue_index(-1);
    ui.set_hint("".into());
    models.queue.set_vec(Vec::new());
    models.home_recent_added.set_vec(Vec::new());
}

fn navigate(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models, page: i32) {
    {
        let mut session = session.borrow_mut();
        session.page = page;
    }
    ui.set_page(page);
    ui.set_error("".into());
    match page {
        0 => {
            ui.set_page_title("Albums".into());
            let (albums, has_more, empty) = {
                let session = session.borrow();
                (
                    session.library.clone(),
                    session.has_more,
                    session.library.is_empty(),
                )
            };
            show_albums(ui, session, models, &albums);
            ui.set_has_more(has_more);
            if empty {
                request_albums(ui, session, false);
            }
        }
        1 => {
            ui.set_page_title("Artistes".into());
            let artists = session.borrow().artists.clone();
            if artists.is_empty() {
                request_artists(ui, session);
            } else {
                let mut session = session.borrow_mut();
                for artist in &artists {
                    request_artist_image(&mut session, artist);
                }
            }
        }
        2 => {
            ui.set_page_title("Playlists".into());
            let playlists = session.borrow().playlists.clone();
            if playlists.is_empty() {
                request_playlists(ui, session);
            } else {
                let mut session = session.borrow_mut();
                for playlist in &playlists {
                    request_playlist_cover(&mut session, playlist);
                }
            }
        }
        3 => ui.set_page_title("Recherche".into()),
        4 => ui.set_page_title("File d'attente".into()),
        6 => {
            let (name, singles, albums, playlists, images) = {
                let session = session.borrow();
                (
                    session.artist_name.clone(),
                    session.artist_singles.clone(),
                    session.artist_albums.clone(),
                    session.artist_playlists.clone(),
                    session.images.clone(),
                )
            };
            ui.set_page_title(name.into());
            ui.set_has_more(false);
            models.artist_singles.set_vec(
                singles
                    .iter()
                    .map(|album| album_item(album, &images))
                    .collect::<Vec<_>>(),
            );
            models.artist_albums.set_vec(
                albums
                    .iter()
                    .map(|album| album_item(album, &images))
                    .collect::<Vec<_>>(),
            );
            models
                .artist_playlists
                .set_vec(playlist_items(&playlists, &images));
        }
        7 => {
            ui.set_page_title("Accueil".into());
            if !session.borrow().home_loaded {
                request_home(ui, session);
            }
        }
        8 => {
            ui.set_page_title("Paramètres".into());
        }
        9 => {
            ui.set_page_title("Genres".into());
            if session.borrow().genres.is_empty() {
                request_genres(ui, session);
            }
        }
        10 => {
            ui.set_page_title("Favoris".into());
            request_favorites(ui, session);
        }
        _ => {}
    }
}

fn request_albums(ui: &AppWindow, session: &Rc<RefCell<Session>>, append: bool) {
    let (client, tx, token, offset) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        session.token_albums += 1;
        session.pending += 1;
        let offset = if append {
            session.library.len() as u32
        } else {
            0
        };
        (client, session.tx.clone(), session.token_albums, offset)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client
            .album_list(offset, PAGE_SIZE)
            .map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Albums {
            token,
            append,
            result,
        });
    });
}

fn request_artists(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        session.token_artists += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_artists)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client.artists().map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Artists { token, result });
    });
}

fn request_playlists(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        session.token_playlists += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_playlists)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client.playlists().map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Playlists { token, result });
    });
}

fn open_album(ui: &AppWindow, session: &Rc<RefCell<Session>>, id: String, intent: PlayIntent) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        if !matches!(intent, PlayIntent::View) || session.page != 5 {
            session.back_page = session.page;
        }
        session.token_detail += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_detail)
    };
    ui.set_busy(true);
    ui.set_error("".into());
    thread::spawn(move || {
        let result = client.album(&id).map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Album {
            token,
            intent,
            result,
        });
    });
}

fn open_artist(ui: &AppWindow, session: &Rc<RefCell<Session>>, id: String) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        if session.page != 6 {
            session.back_page = session.page;
        }
        session.token_artist += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_artist)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client.artist(&id).map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Artist { token, result });
    });
}

fn open_playlist(ui: &AppWindow, session: &Rc<RefCell<Session>>, id: String, intent: PlayIntent) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        if !matches!(intent, PlayIntent::View) || session.page != 5 {
            if matches!(intent, PlayIntent::View) {
                session.back_page = session.page;
            }
        }
        session.token_playlist += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_playlist)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client.playlist(&id).map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Playlist {
            token,
            intent,
            result,
        });
    });
}

fn drain(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    events: &std::sync::mpsc::Receiver<UiEvent>,
    covers: &std::sync::mpsc::Receiver<CoverReady>,
    mpris_rx: &std::sync::mpsc::Receiver<MediaControlEvent>,
) {
    while let Ok(event) = events.try_recv() {
        apply_event(ui, session, models, event);
    }
    while let Ok(ready) = covers.try_recv() {
        apply_cover(ui, session, models, ready);
    }
    let mut controls = Vec::new();
    while let Ok(event) = mpris_rx.try_recv() {
        controls.push(event);
    }
    for event in controls {
        on_media_key(ui, session, models, event);
    }
    tick_player(ui, session);
}

fn apply_event(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models, event: UiEvent) {
    match event {
        UiEvent::AutoRestore {
            navidrome,
            jellyfin,
            local,
            note,
        } => {
            ui.set_checking_auth(false);
            if navidrome.is_some() || jellyfin.is_some() || local.is_some() {
                let nav_ok = navidrome.is_some();
                let jf_ok = jellyfin.is_some();
                let loc_ok = local.is_some();
                let summary = local
                    .as_ref()
                    .map(|l| format!("{} titres · {} albums", l.track_count(), l.album_count()))
                    .unwrap_or_default();
                let source = MusicSource::new(navidrome.clone(), jellyfin.clone(), local.clone());
                let username = source.username().to_string();
                {
                    let mut s = session.borrow_mut();
                    s.pending_navidrome = navidrome;
                    s.pending_jellyfin = jellyfin;
                    s.pending_local = local;
                    s.client = Some(source);
                }
                ui.set_navidrome_ok(nav_ok);
                ui.set_jellyfin_ok(jf_ok);
                ui.set_local_ok(loc_ok);
                ui.set_local_summary(summary.into());
                ui.set_logged_in(true);
                ui.set_username(username.into());
                ui.set_error("".into());
                if let Some(note) = note {
                    ui.set_hint(note.into());
                }
                navigate(ui, session, models, 7);
            }
        }
        UiEvent::JellyfinValidated { client } => {
            ui.set_jellyfin_busy(false);
            ui.set_jellyfin_error("".into());
            {
                let mut s = session.borrow_mut();
                s.jellyfin_url = client.base_url().to_string();
                s.jellyfin_user = client.username().to_string();
                s.pending_jellyfin = Some(client);
                flush_config(&mut s);
            }
            ui.set_jellyfin_password("".into());
            ui.set_jellyfin_ok(true);
            ui.set_active_source(0);
        }
        UiEvent::JellyfinFailed(message) => {
            ui.set_jellyfin_busy(false);
            ui.set_jellyfin_error(message.into());
        }
        UiEvent::NavidromeValidated { client, note } => {
            finish_pending(ui, session);
            ui.set_navidrome_busy(false);
            ui.set_navidrome_error("".into());
            {
                let mut s = session.borrow_mut();
                s.server_url = client.base_url().to_string();
                s.username = client.username().to_string();
                s.pending_navidrome = Some(client);
            }
            ui.set_navidrome_ok(true);
            ui.set_active_source(0);
            if let Some(note) = note {
                ui.set_hint(note.into());
            }
        }
        UiEvent::NavidromeFailed(message) => {
            finish_pending(ui, session);
            ui.set_navidrome_busy(false);
            ui.set_navidrome_error(message.into());
        }
        UiEvent::LocalValidated {
            library,
            path,
            summary,
        } => {
            ui.set_local_busy(false);
            ui.set_local_error("".into());
            {
                let mut s = session.borrow_mut();
                s.local_music_dir = path;
                s.pending_local = Some(library);
                flush_config(&mut s);
            }
            ui.set_local_summary(summary.into());
            ui.set_local_ok(true);
            ui.set_active_source(0);
        }
        UiEvent::LocalFailed(message) => {
            ui.set_local_busy(false);
            ui.set_local_error(message.into());
        }
        UiEvent::Albums {
            token,
            append,
            result,
        } => {
            finish_pending(ui, session);
            if token != session.borrow().token_albums {
                return;
            }
            match result {
                Ok(albums) => {
                    let has_more = albums.len() as u32 == PAGE_SIZE;
                    {
                        let mut session = session.borrow_mut();
                        if append {
                            session.library.extend(albums);
                        } else {
                            session.library = albums;
                        }
                        session.has_more = has_more;
                    }
                    if ui.get_page() == 0 {
                        let library = session.borrow().library.clone();
                        show_albums(ui, session, models, &library);
                        ui.set_has_more(has_more);
                    }
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Artists { token, result } => {
            finish_pending(ui, session);
            if token != session.borrow().token_artists {
                return;
            }
            match result {
                Ok(mut artists) => {
                    artists.sort_by(|left, right| {
                        left.name.to_lowercase().cmp(&right.name.to_lowercase())
                    });
                    let images = session.borrow().images.clone();
                    models.artists.set_vec(artist_items(&artists, &images));
                    let mut session = session.borrow_mut();
                    session.artists = artists.clone();
                    for artist in &artists {
                        request_artist_image(&mut session, artist);
                    }
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Playlists { token, result } => {
            finish_pending(ui, session);
            if token != session.borrow().token_playlists {
                return;
            }
            match result {
                Ok(playlists) => {
                    let images = session.borrow().images.clone();
                    models
                        .playlists
                        .set_vec(playlist_items(&playlists, &images));
                    let mut session = session.borrow_mut();
                    session.playlists = playlists.clone();
                    for playlist in &playlists {
                        request_playlist_cover(&mut session, playlist);
                    }
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Album {
            token,
            intent,
            result,
        } => {
            finish_pending(ui, session);
            if token != session.borrow().token_detail {
                return;
            }
            match result {
                Ok(detail) => {
                    let copy = playback::album_header(&detail.album);
                    {
                        let mut s = session.borrow_mut();
                        s.detail_kind_key = "album".into();
                        s.detail_entity_id = detail.album.id.clone();
                    }
                    ui.set_detail_can_star(true);
                    ui.set_detail_starred(!detail.album.starred.is_empty());
                    show_detail(
                        ui,
                        session,
                        models,
                        &copy,
                        detail.album.cover_id(),
                        detail.songs.clone(),
                        DetailOpen {
                            positions: false,
                            fetch_cover: true,
                        },
                    );
                    match intent {
                        PlayIntent::View => {}
                        PlayIntent::Play => start_queue(ui, session, models, detail.songs, 0, None),
                    }
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Artist { token, result } => {
            finish_pending(ui, session);
            if token != session.borrow().token_artist {
                return;
            }
            match result {
                Ok(detail) => {
                    let songs: u32 = detail.albums.iter().map(|album| album.song_count).sum();
                    let copy = playback::artist_header(&detail.artist.name, detail.albums.len() as u32, songs);
                    publish_header(ui, &copy);
                    let key = detail.artist.portrait_key();
                    let (tint_r, tint_g, tint_b) = covers::tint(&key);
                    ui.set_detail_tint(slint::Color::from_rgb_u8(tint_r, tint_g, tint_b));
                    ui.set_detail_has_backdrop(false);
                    let cached = session.borrow().images.get(&key).cloned();
                    if let Some(image) = cached {
                        ui.set_detail_cover(image);
                        ui.set_detail_has_cover(true);
                        if let Some(path) = covers::cached_cover_path(&key) {
                            if let Ok(bytes) = std::fs::read(&path) {
                                if let Ok(raw) = covers::decode_image(&bytes) {
                                    ui.set_detail_backdrop(rgba_to_slint(&covers::soften(&raw)));
                                    ui.set_detail_has_backdrop(true);
                                }
                            }
                        }
                    } else {
                        ui.set_detail_has_cover(false);
                    }
                    let (singles, albums): (Vec<Album>, Vec<Album>) =
                        detail.albums.iter().cloned().partition(Album::is_single);
                    let genres: Vec<slint::SharedString> =
                        loop_core::models::collect_artist_genres(&detail.albums, &[])
                            .into_iter()
                            .take(8)
                            .map(Into::into)
                            .collect();
                    let images = session.borrow().images.clone();
                    models.artist_singles.set_vec(
                        singles
                            .iter()
                            .map(|album| album_item(album, &images))
                            .collect::<Vec<_>>(),
                    );
                    models.artist_albums.set_vec(
                        albums
                            .iter()
                            .map(|album| album_item(album, &images))
                            .collect::<Vec<_>>(),
                    );
                    models.artist_playlists.set_vec(Vec::new());
                    models.artist_genres.set_vec(genres);

                    ui.set_detail_can_star(true);
                    ui.set_detail_starred(!detail.artist.starred.is_empty());
                    {
                        let mut session = session.borrow_mut();
                        session.artist_name = detail.artist.name.clone();
                        session.detail_kind_key = "artist".into();
                        session.detail_entity_id = detail.artist.id.clone();
                        if !detail.artist.starred.is_empty() {
                            session.starred_artists.insert(detail.artist.id.clone());
                        }
                        session.artist_singles = singles;
                        session.artist_albums = albums;
                        session.artist_playlists.clear();
                        session.artist_tracks.clear();
                        session.page = 6;
                        session.detail_cover_id = key.clone();
                        request_artist_image(&mut session, &detail.artist);
                        for album in &detail.albums {
                            request_cover(&mut session, album.cover_id());
                        }
                        let ids: Vec<String> = detail.albums.iter().map(|album| album.id.clone()).collect();
                        let artist_id = detail.artist.id.clone();
                        let artist_name = detail.artist.name.clone();
                        let known_playlists = session.playlists.clone();
                        let pl_cache = session.playlist_tracks_cache.clone();
                        let client = session.client.clone();
                        let tx = session.tx.clone();
                        let token = session.token_artist;
                        if let Some(client) = client {
                            thread::spawn(move || {
                                let mut songs = Vec::new();
                                for id in ids {
                                    if let Ok(album) = client.album(&id) {
                                        songs.extend(album.songs);
                                    }
                                }
                                let all_playlists = if known_playlists.is_empty() {
                                    client.playlists().unwrap_or_default()
                                } else {
                                    known_playlists
                                };
                                let mut matching_playlists = Vec::new();
                                let mut fetched_playlists = Vec::new();
                                for pl in all_playlists {
                                    let pl_songs = if let Some(cached) = pl_cache.get(&pl.id) {
                                        cached.clone()
                                    } else if let Ok(pl_detail) = client.playlist(&pl.id) {
                                        fetched_playlists.push((pl.id.clone(), pl_detail.songs.clone()));
                                        pl_detail.songs
                                    } else {
                                        Vec::new()
                                    };
                                    if pl_songs
                                        .iter()
                                        .any(|t| t.matches_artist(&artist_id, &artist_name))
                                    {
                                        matching_playlists.push(pl);
                                    }
                                }
                                let _ = tx.send(UiEvent::ArtistTracks {
                                    token,
                                    songs,
                                    playlists: matching_playlists,
                                    fetched_playlists,
                                });
                            });
                        }
                    }
                    ui.set_page(6);
                    ui.set_page_title(detail.artist.name.clone().into());
                    ui.set_has_more(false);
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::ArtistTracks {
            token,
            songs,
            playlists,
            fetched_playlists,
        } => {
            let mut session = session.borrow_mut();
            for (pl_id, pl_songs) in fetched_playlists {
                session.playlist_tracks_cache.insert(pl_id, pl_songs);
            }
            if token == session.token_artist {
                let mut all_albums = session.artist_singles.clone();
                all_albums.extend(session.artist_albums.iter().cloned());
                let genres: Vec<slint::SharedString> =
                    loop_core::models::collect_artist_genres(&all_albums, &songs)
                        .into_iter()
                        .take(8)
                        .map(Into::into)
                        .collect();
                models.artist_genres.set_vec(genres);
                models
                    .artist_playlists
                    .set_vec(playlist_items(&playlists, &session.images));
                for pl in &playlists {
                    request_playlist_cover(&mut session, pl);
                }
                session.artist_tracks = songs;
                session.artist_playlists = playlists;
            }
        }
        UiEvent::Playlist {
            token,
            intent,
            result,
        } => {
            finish_pending(ui, session);
            if token != session.borrow().token_playlist {
                return;
            }
            match result {
                Ok(detail) => match intent {
                    PlayIntent::Play => {
                        start_queue(ui, session, models, detail.songs, 0, None);
                    }
                    PlayIntent::View => {
                        let copy = playback::playlist_header(&detail.playlist);
                        {
                            let mut s = session.borrow_mut();
                            s.detail_kind_key = "playlist".into();
                            s.detail_entity_id = detail.playlist.id.clone();
                        }
                        ui.set_detail_can_star(true);
                        ui.set_detail_starred(
                            session.borrow().starred_playlists.contains(&detail.playlist.id),
                        );
                        let cover = detail.playlist.image_key();
                        let fetch = !detail.playlist.cover_art.is_empty();
                        let playlist = detail.playlist.clone();
                        show_detail(
                            ui,
                            session,
                            models,
                            &copy,
                            &cover,
                            detail.songs,
                            DetailOpen {
                                positions: true,
                                fetch_cover: fetch,
                            },
                        );
                        if playlist.cover_art.is_empty() {
                            let mut session = session.borrow_mut();
                            request_playlist_cover(&mut session, &playlist);
                        }
                    }
                },
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Search { token, result } => {
            finish_pending(ui, session);
            if token != session.borrow().token_search {
                return;
            }
            match result {
                Ok(found) => {
                    let mut artists = found.artists;
                    artists.sort_by(|left, right| {
                        left.name.to_lowercase().cmp(&right.name.to_lowercase())
                    });
                    let images = session.borrow().images.clone();
                    models
                        .search_artists
                        .set_vec(artist_items(&artists, &images));
                    models.search_albums.set_vec(
                        found
                            .albums
                            .iter()
                            .map(|album| album_item(album, &session.borrow().images))
                            .collect::<Vec<_>>(),
                    );
                    models
                        .search_tracks
                        .set_vec(found.songs.iter().map(track_item).collect::<Vec<_>>());
                    for album in &found.albums {
                        request_cover(&mut session.borrow_mut(), album.cover_id());
                    }
                    for artist in &artists {
                        request_artist_image(&mut session.borrow_mut(), artist);
                    }
                    for song in &found.songs {
                        let cover = song.cover_id().to_string();
                        request_cover(&mut session.borrow_mut(), &cover);
                    }
                    session.borrow_mut().search_tracks = found.songs;
                    ui.set_page(3);
                    session.borrow_mut().page = 3;
                    ui.set_page_title("Recherche".into());
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Home {
            token,
            artist,
            album,
            playlist,
            genre,
            recent_added,
            recent_tracks_seed,
            artists_cache,
            playlists_cache,
            genres_cache,
        } => {
            finish_pending(ui, session);
            if token != session.borrow().token_home {
                return;
            }
            let (artist_spot, album_spot, playlist_spot, genre_spot) = {
                let mut session = session.borrow_mut();
                session.home_loaded = true;
                models
                    .home_recent_added
                    .set_vec(recent_added_cards(&recent_added, &session.images));
                for item in &recent_added {
                    match item {
                        RecentAdded::Album(a) => request_cover(&mut session, a.cover_id()),
                        RecentAdded::Playlist(p) => request_playlist_cover(&mut session, p),
                    }
                }
                if session.recent_tracks.is_empty() && !recent_tracks_seed.is_empty() {
                    session.recent_tracks = recent_tracks_seed;
                }
                models
                    .home_recent_tracks
                    .set_vec(recent_track_cards(&session.recent_tracks, &session.images));
                let rt_covers: Vec<String> = session
                    .recent_tracks
                    .iter()
                    .map(|t| t.cover_id().to_string())
                    .collect();
                for c in rt_covers {
                    request_cover(&mut session, &c);
                }
                if let Some(mut artists) = artists_cache {
                    artists.sort_by(|left, right| {
                        left.name.to_lowercase().cmp(&right.name.to_lowercase())
                    });
                    models
                        .artists
                        .set_vec(artist_items(&artists, &session.images));
                    session.artists = artists;
                }
                if let Some(playlists) = playlists_cache {
                    models
                        .playlists
                        .set_vec(playlist_items(&playlists, &session.images));
                    session.playlists = playlists;
                }
                if let Some(mut genres) = genres_cache {
                    genres.sort_by(|a, b| a.value.to_lowercase().cmp(&b.value.to_lowercase()));
                    models.genres.set_vec(genre_items(&genres));
                    session.genres = genres;
                }

                let artist_key = artist.as_ref().map(Artist::portrait_key).unwrap_or_default();
                let album_key = album
                    .as_ref()
                    .map(|a| a.cover_id().to_string())
                    .unwrap_or_default();
                let playlist_key = playlist.as_ref().map(Playlist::image_key).unwrap_or_default();
                let genre_key = genre.as_ref().map(Genre::image_key).unwrap_or_default();

                session.home_artist_key = artist_key.clone();
                session.home_album_key = album_key.clone();
                session.home_playlist_key = playlist_key.clone();
                session.home_genre_key = genre_key.clone();

                let artist_spot = match &artist {
                    Some(a) => {
                        let cover = session.images.get(&artist_key).cloned();
                        let backdrop = if cover.is_some() {
                            cached_backdrop(&mut session, &artist_key)
                        } else {
                            None
                        };
                        if cover.is_none() {
                            request_artist_image(&mut session, a);
                        }
                        let (r, g, b) = covers::tint(&a.id);
                        HomeSpot {
                            id: a.id.clone().into(),
                            kind: "ARTISTE".into(),
                            title: a.name.clone().into(),
                            subtitle: if a.album_count <= 1 {
                                format!("{} album", a.album_count)
                            } else {
                                format!("{} albums", a.album_count)
                            }
                            .into(),
                            meta: "".into(),
                            mark: loop_core::models::artist_initials(&a.name).into(),
                            has_cover: cover.is_some(),
                            cover: cover.unwrap_or_default(),
                            has_backdrop: backdrop.is_some(),
                            backdrop: backdrop.unwrap_or_default(),
                            tint: slint::Color::from_rgb_u8(r, g, b),
                            available: true,
                        }
                    }
                    None => empty_home_spot("ARTISTE", "Aucun artiste disponible"),
                };

                let album_spot = match &album {
                    Some(a) => {
                        let cover = session.images.get(&album_key).cloned();
                        let backdrop = if cover.is_some() {
                            cached_backdrop(&mut session, &album_key)
                        } else {
                            None
                        };
                        if cover.is_none() {
                            request_cover(&mut session, &album_key);
                        }
                        let (r, g, b) = covers::tint(&album_key);
                        HomeSpot {
                            id: a.id.clone().into(),
                            kind: "ALBUM".into(),
                            title: a.name.clone().into(),
                            subtitle: a.artist.clone().into(),
                            meta: card_meta(a).into(),
                            mark: "".into(),
                            has_cover: cover.is_some(),
                            cover: cover.unwrap_or_default(),
                            has_backdrop: backdrop.is_some(),
                            backdrop: backdrop.unwrap_or_default(),
                            tint: slint::Color::from_rgb_u8(r, g, b),
                            available: true,
                        }
                    }
                    None => empty_home_spot("ALBUM", "Aucun album disponible"),
                };

                let playlist_spot = match &playlist {
                    Some(p) => {
                        let cover = session.images.get(&playlist_key).cloned();
                        let backdrop = if cover.is_some() {
                            cached_backdrop(&mut session, &playlist_key)
                        } else {
                            None
                        };
                        if cover.is_none() {
                            request_playlist_cover(&mut session, p);
                        }
                        let (r, g, b) = covers::tint(&p.id);
                        HomeSpot {
                            id: p.id.clone().into(),
                            kind: "PLAYLIST".into(),
                            title: p.name.clone().into(),
                            subtitle: if p.owner.is_empty() {
                                "Playlist".into()
                            } else {
                                p.owner.clone()
                            }
                            .into(),
                            meta: playback::track_count_label(p.song_count).into(),
                            mark: loop_core::models::artist_initials(&p.name).into(),
                            has_cover: cover.is_some(),
                            cover: cover.unwrap_or_default(),
                            has_backdrop: backdrop.is_some(),
                            backdrop: backdrop.unwrap_or_default(),
                            tint: slint::Color::from_rgb_u8(r, g, b),
                            available: true,
                        }
                    }
                    None => empty_home_spot("PLAYLIST", "Aucune playlist disponible"),
                };

                let genre_spot = match &genre {
                    Some(g) => {
                        let cover = session.images.get(&genre_key).cloned();
                        let backdrop = if cover.is_some() {
                            cached_backdrop(&mut session, &genre_key)
                        } else {
                            None
                        };
                        if cover.is_none() {
                            request_genre_cover(&mut session, &g.value);
                        }
                        let (r, g_col, b) = covers::tint(&g.value);
                        HomeSpot {
                            id: g.value.clone().into(),
                            kind: "GENRE".into(),
                            title: g.value.clone().into(),
                            subtitle: genre_meta(g).into(),
                            meta: "".into(),
                            mark: loop_core::models::artist_initials(&g.value).into(),
                            has_cover: cover.is_some(),
                            cover: cover.unwrap_or_default(),
                            has_backdrop: backdrop.is_some(),
                            backdrop: backdrop.unwrap_or_default(),
                            tint: slint::Color::from_rgb_u8(r, g_col, b),
                            available: true,
                        }
                    }
                    None => empty_home_spot("GENRE", "Aucun genre disponible"),
                };

                (artist_spot, album_spot, playlist_spot, genre_spot)
            };
            ui.set_home_artist(artist_spot);
            ui.set_home_album(album_spot);
            ui.set_home_playlist(playlist_spot);
            ui.set_home_genre(genre_spot);
        }
        UiEvent::Genres { token, result } => {
            finish_pending(ui, session);
            if token != session.borrow().token_genres {
                return;
            }
            match result {
                Ok(mut genres) => {
                    genres.sort_by(|a, b| a.value.to_lowercase().cmp(&b.value.to_lowercase()));
                    models.genres.set_vec(genre_items(&genres));
                    session.borrow_mut().genres = genres;
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::GenreDetail {
            token,
            name,
            result,
        } => {
            finish_pending(ui, session);
            if token != session.borrow().token_detail {
                return;
            }
            match result {
                Ok(songs) => {
                    let copy = playback::genre_header(&name, &songs);
                    {
                        let mut s = session.borrow_mut();
                        s.detail_kind_key = "genre".into();
                        s.detail_entity_id = name.clone();
                    }
                    ui.set_detail_can_star(false);
                    ui.set_detail_starred(false);
                    let key = format!("genre-{}", name.to_lowercase());
                    show_detail(
                        ui,
                        session,
                        models,
                        &copy,
                        &key,
                        songs,
                        DetailOpen {
                            positions: true,
                            fetch_cover: false,
                        },
                    );
                    request_genre_cover(&mut session.borrow_mut(), &name);
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
        UiEvent::Favorites { token, result } => {
            finish_pending(ui, session);
            if token != session.borrow().token_favorites {
                return;
            }
            match result {
                Ok(starred) => {
                    let (singles, albums): (Vec<Album>, Vec<Album>) =
                        starred.albums.iter().cloned().partition(Album::is_single);
                    let (images, playlists) = {
                        let mut s = session.borrow_mut();
                        s.starred_albums = starred.albums.iter().map(|a| a.id.clone()).collect();
                        s.starred_artists = starred.artists.iter().map(|a| a.id.clone()).collect();
                        s.starred_tracks = starred.songs.iter().map(|t| t.id.clone()).collect();
                        s.fav_tracks = starred.songs.clone();
                        for a in &starred.albums {
                            request_cover(&mut s, a.cover_id());
                        }
                        for a in &starred.artists {
                            request_artist_image(&mut s, a);
                        }
                        for t in &starred.songs {
                            request_cover(&mut s, t.cover_id());
                        }
                        let fav_pl: Vec<Playlist> = s
                            .playlists
                            .iter()
                            .filter(|p| s.starred_playlists.contains(&p.id))
                            .cloned()
                            .collect();
                        for p in &fav_pl {
                            request_playlist_cover(&mut s, p);
                        }
                        (s.images.clone(), fav_pl)
                    };
                    models.fav_singles.set_vec(
                        singles
                            .iter()
                            .map(|a| {
                                let mut item = album_item(a, &images);
                                item.starred = true;
                                item
                            })
                            .collect::<Vec<_>>(),
                    );
                    models.fav_albums.set_vec(
                        albums
                            .iter()
                            .map(|a| {
                                let mut item = album_item(a, &images);
                                item.starred = true;
                                item
                            })
                            .collect::<Vec<_>>(),
                    );
                    models.fav_artists.set_vec(
                        artist_items(&starred.artists, &images)
                            .into_iter()
                            .map(|mut item| {
                                item.starred = true;
                                item
                            })
                            .collect::<Vec<_>>(),
                    );
                    models.fav_playlists.set_vec(
                        playlist_items(&playlists, &images)
                            .into_iter()
                            .map(|mut item| {
                                item.starred = true;
                                item
                            })
                            .collect::<Vec<_>>(),
                    );
                    models.fav_tracks.set_vec(
                        starred
                            .songs
                            .iter()
                            .map(|t| {
                                let mut item = track_item(t);
                                item.starred = true;
                                if let Some(img) = images.get(t.cover_id()) {
                                    item.cover = img.clone();
                                    item.has_cover = true;
                                }
                                item
                            })
                            .collect::<Vec<_>>(),
                    );
                }
                Err(message) => ui.set_error(message.into()),
            }
        }
    }
}

fn finish_pending(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let pending = {
        let mut session = session.borrow_mut();
        session.pending = (session.pending - 1).max(0);
        session.pending
    };
    ui.set_busy(pending > 0);
}

fn show_albums(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models, albums: &[Album]) {
    let images = session.borrow().images.clone();
    models.albums.set_vec(
        albums
            .iter()
            .map(|album| album_item(album, &images))
            .collect::<Vec<_>>(),
    );
    let mut session = session.borrow_mut();
    for album in albums {
        request_cover(&mut session, album.cover_id());
    }
    let _ = ui;
}

fn publish_header(ui: &AppWindow, copy: &playback::DetailCopy) {
    ui.set_detail_kind(copy.kind.clone().into());
    ui.set_detail_title(copy.title.clone().into());
    ui.set_detail_subtitle(copy.subtitle.clone().into());
    ui.set_detail_facts(copy.facts.clone().into());
    ui.set_detail_extra(copy.extra.clone().into());
    ui.set_detail_comment(copy.comment.clone().into());
    ui.set_detail_mark(loop_core::models::artist_initials(&copy.title).into());
    let section = match copy.kind.as_str() {
        "GENRE" => 3,
        "PLAYLIST" => 2,
        "ARTISTE" => 1,
        _ => 0,
    };
    ui.set_nav_section(section);
}

struct DetailOpen {
    positions: bool,
    fetch_cover: bool,
}

fn show_detail(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    copy: &playback::DetailCopy,
    cover_id: &str,
    songs: Vec<Track>,
    open: DetailOpen,
) {
    let (tint_r, tint_g, tint_b) = covers::tint(if cover_id.is_empty() {
        copy.title.as_str()
    } else {
        cover_id
    });
    publish_header(ui, copy);
    ui.set_page(5);
    ui.set_page_title(copy.title.clone().into());
    ui.set_detail_tint(slint::Color::from_rgb_u8(tint_r, tint_g, tint_b));
    ui.set_detail_sort_column(0);
    ui.set_detail_sort_desc(false);
    let cached = session.borrow().images.get(cover_id).cloned();
    if let Some(image) = cached {
        ui.set_detail_cover(image);
        ui.set_detail_has_cover(true);
    } else {
        ui.set_detail_has_cover(false);
    }
    {
        let mut session = session.borrow_mut();
        session.page = 5;
        session.detail_source = songs;
        session.detail_tracks.clear();
        session.detail_sort = playback::DetailSort::default();
        session.detail_positions = open.positions;
        session.detail_cover_id = cover_id.to_string();
        if open.fetch_cover {
            request_cover(&mut session, cover_id);
        }
    }
    apply_detail_view(ui, session, models);
}

fn apply_detail_view(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models) {
    let (sort, positions, images, source) = {
        let session = session.borrow();
        (
            session.detail_sort,
            session.detail_positions,
            session.images.clone(),
            session.detail_source.clone(),
        )
    };
    let order = playback::sort_indices(&source, sort);
    ui.set_detail_sort_column(sort.column.map(playback::DetailColumn::as_i32).unwrap_or(0));
    ui.set_detail_sort_desc(sort.column.is_some() && sort.dir == playback::SortDir::Desc);
    let mut covers = Vec::new();
    let items = order
        .iter()
        .map(|index| {
            let track = &source[*index];
            let mut item = track_item(track);
            if positions || track.track == 0 {
                item.number = ((*index as i32) + 1).to_string().into();
            }
            let cover_id = track.cover_id().to_string();
            if let Some(image) = images.get(&cover_id) {
                item.cover = image.clone();
                item.has_cover = true;
            } else if !cover_id.is_empty() {
                covers.push(cover_id);
            }
            item
        })
        .collect::<Vec<_>>();
    models.tracks.set_vec(items);
    let mut session = session.borrow_mut();
    session.detail_tracks = order.into_iter().map(|index| source[index].clone()).collect();
    for id in covers {
        request_cover(&mut session, &id);
    }
}

fn enqueue(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    tracks: Vec<Track>,
    after_current: bool,
) {
    if tracks.is_empty() {
        return;
    }
    let empty = session.borrow().queue.is_empty();
    if empty {
        start_queue(ui, session, models, tracks, 0, Some(false));
        return;
    }
    let mut session = session.borrow_mut();
    let at = playback::insert_at(session.queue.len(), session.queue_index, after_current);
    session.queue_origin.extend(tracks.iter().cloned());
    for (offset, track) in tracks.into_iter().enumerate() {
        session.queue.insert(at + offset, track);
    }
    models
        .queue
        .set_vec(session.queue.iter().map(track_item).collect::<Vec<_>>());
}

fn start_queue(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    tracks: Vec<Track>,
    start: usize,
    shuffle: Option<bool>,
) {
    let mut session = session.borrow_mut();
    if let Some(enabled) = shuffle {
        session.shuffle = enabled;
        ui.set_shuffle(enabled);
    }
    let (queue, index) = playback::queue_from(tracks.clone(), start, session.shuffle);
    session.queue_origin = tracks;
    session.queue = queue;
    models
        .queue
        .set_vec(session.queue.iter().map(track_item).collect::<Vec<_>>());
    play_index(ui, &mut session, index);
}

fn play_index(ui: &AppWindow, session: &mut Session, index: usize) {
    if session.queue.is_empty() {
        ui.set_error("La file d'attente est vide.".into());
        return;
    }
    let index = index.min(session.queue.len() - 1);
    let track = session.queue[index].clone();
    let Some(client) = session.client.clone() else {
        ui.set_error("Connectez-vous pour lancer la lecture.".into());
        return;
    };
    session.queue_index = index;
    session.current = Some(track.clone());
    config::record_recent_track(&mut session.recent_tracks, track.clone(), 20);
    let _ = config::save_recent_tracks(&session.recent_tracks);
    session.recent_tracks_model.set_vec(recent_track_cards(
        &session.recent_tracks,
        &session.images,
    ));
    session.scrobbled = false;
    session.now_sent = false;
    session.finish_armed = false;
    session.arm_gen = session.player.shared().snapshot().generation;
    session.seek_until = Instant::now();
    let cover_id = track.cover_id().to_string();
    session.now_cover_id = cover_id.clone();
    ui.set_queue_index(index as i32);
    ui.set_current_id(track.id.clone().into());
    ui.set_now_title(track.title.clone().into());
    ui.set_now_starred(!track.starred.is_empty());
    ui.set_now_album(track.album.clone().into());
    ui.set_now_artist(
        if track.artist.is_empty() {
            track.album.clone()
        } else {
            track.artist.clone()
        }
        .into(),
    );
    ui.set_time_total(playback::format_duration(track.duration).into());
    ui.set_time_current("0:00".into());
    ui.set_progress(0.0);
    ui.set_buffering(true);
    ui.set_playing(false);
    ui.set_error("".into());
    let (r, g, b) = covers::tint(if cover_id.is_empty() {
        &track.id
    } else {
        &cover_id
    });
    ui.set_now_tint(slint::Color::from_rgb_u8(r, g, b));
    if let Some(image) = session.images.get(&cover_id).cloned() {
        ui.set_now_cover(image);
        ui.set_now_has_cover(true);
        session.now_cover_url = mpris_cover_url(&cover_id).unwrap_or_default();
        if let Some(backdrop) = cached_backdrop(session, &cover_id) {
            ui.set_now_backdrop(backdrop);
            ui.set_now_has_backdrop(true);
        } else {
            ui.set_now_has_backdrop(false);
        }
        if session.dynamic_accent {
            ensure_cover_accent(session, &cover_id);
        }
    } else {
        ui.set_now_has_cover(false);
        ui.set_now_has_backdrop(false);
        session.now_cover_url.clear();
        request_cover(session, &cover_id);
    }
    apply_theme(ui, session);
    let suffix = track.suffix.clone();
    session.player.play_stream(
        client.stream_url(&track.id),
        suffix,
        Duration::from_secs(u64::from(track.duration.max(1))),
        session.volume,
        session.insecure,
    );
    session.mpris_dirty = true;
}

fn toggle_play(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let mut session = session.borrow_mut();
    if session.current.is_none() {
        if !session.queue.is_empty() {
            let index = session.queue_index;
            play_index(ui, &mut session, index);
        }
        return;
    }
    let snap = session.player.shared().snapshot();
    if snap.finished {
        let index = session.queue_index;
        play_index(ui, &mut session, index);
        return;
    }
    if snap.playing {
        session.player.pause();
        ui.set_playing(false);
    } else {
        session.player.resume();
        ui.set_playing(true);
    }
    session.mpris_dirty = true;
}

fn previous(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let mut session = session.borrow_mut();
    let position = session.player.shared().snapshot().position_secs;
    match playback::prev_track(
        session.queue_index,
        session.queue.len(),
        position,
        session.repeat,
    ) {
        PrevAction::Restart => seek_seconds(ui, &mut session, 0.0),
        PrevAction::Jump(index) => play_index(ui, &mut session, index),
    }
}

fn next_track(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let mut session = session.borrow_mut();
    let len = session.queue.len();
    let index = session.queue_index;
    let repeat = session.repeat;
    match playback::next_track(index, len, repeat) {
        Some(next) => play_index(ui, &mut session, next),
        None => stop_playback(ui, &mut session),
    }
}

fn stop_playback(ui: &AppWindow, session: &mut Session) {
    session.player.stop();
    session.finish_armed = false;
    ui.set_playing(false);
    ui.set_buffering(false);
    session.mpris_dirty = true;
}

fn seek_ratio(ui: &AppWindow, session: &mut Session, ratio: f32) {
    let duration = session
        .current
        .as_ref()
        .map(|track| track.duration)
        .unwrap_or(0);
    let target = f64::from(ratio.clamp(0.0, 1.0)) * f64::from(duration);
    seek_seconds(ui, session, target);
}

fn seek_seconds(ui: &AppWindow, session: &mut Session, seconds: f64) {
    let seconds = seconds.max(0.0);
    session.player.seek(Duration::from_secs_f64(seconds));
    session.seek_until = Instant::now() + Duration::from_millis(500);
    let duration = session
        .current
        .as_ref()
        .map(|track| track.duration)
        .unwrap_or(0);
    if duration > 0 {
        ui.set_progress((seconds / f64::from(duration)) as f32);
    }
    ui.set_time_current(playback::format_duration(seconds.round() as u32).into());
    session.mpris_dirty = true;
}

fn set_volume(ui: &AppWindow, session: &mut Session, value: f32) {
    session.volume = value.clamp(0.0, 1.0);
    session.player.set_volume(session.volume);
    ui.set_volume(session.volume);
    session.volume_dirty = true;
    session.mpris_dirty = true;
    if session.last_save.elapsed() > Duration::from_millis(600) {
        flush_config(session);
    }
}

fn toggle_shuffle(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models) {
    let mut session = session.borrow_mut();
    session.shuffle = !session.shuffle;
    ui.set_shuffle(session.shuffle);
    if session.queue_origin.is_empty() {
        return;
    }
    let current_id = session
        .queue
        .get(session.queue_index)
        .map(|track| track.id.clone())
        .unwrap_or_default();
    if session.shuffle {
        let start = playback::index_of(&session.queue_origin, &current_id);
        let (queue, index) = playback::queue_from(session.queue_origin.clone(), start, true);
        session.queue = queue;
        session.queue_index = index;
    } else {
        session.queue_index = playback::index_of(&session.queue_origin, &current_id);
        session.queue = session.queue_origin.clone();
    }
    ui.set_queue_index(session.queue_index as i32);
    models
        .queue
        .set_vec(session.queue.iter().map(track_item).collect::<Vec<_>>());
}

fn tick_player(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let mut session = session.borrow_mut();
    if let Some(message) = session.player.shared().take_error() {
        ui.set_error(message.into());
    }
    let snap = session.player.shared().snapshot();
    if !ui.get_scrubbing() && Instant::now() >= session.seek_until {
        publish_progress(ui, &snap);
    }
    if ui.get_playing() != snap.playing {
        ui.set_playing(snap.playing);
    }
    if ui.get_buffering() != snap.buffering {
        ui.set_buffering(snap.buffering);
    }
    if snap.generation != session.arm_gen {
        session.finish_armed = true;
        session.arm_gen = snap.generation;
    }
    if session.finish_armed && snap.finished && session.handled_gen != snap.generation {
        session.handled_gen = snap.generation;
        session.finish_armed = false;
        let len = session.queue.len();
        let index = session.queue_index;
        let repeat = session.repeat;
        match playback::next_track(index, len, repeat) {
            Some(next) => play_index(ui, &mut session, next),
            None => stop_playback(ui, &mut session),
        }
        return;
    }
    maybe_scrobble(&mut session, &snap);
    session.mpris_tick = session.mpris_tick.wrapping_add(1);
    if session.mpris_dirty || session.mpris_tick.is_multiple_of(4) {
        push_mpris(&mut session, &snap);
        session.mpris_dirty = false;
    }
    if session.volume_dirty && session.last_save.elapsed() > Duration::from_millis(600) {
        flush_config(&mut session);
    }
}

fn publish_progress(ui: &AppWindow, snap: &Snapshot) {
    let ratio = if snap.duration_secs > 0.0 {
        (snap.position_secs / snap.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    if (ui.get_progress() - ratio).abs() > 0.004 {
        ui.set_progress(ratio);
    }
    let label = playback::format_duration(snap.position_secs.round().max(0.0) as u32);
    if ui.get_time_current().as_str() != label {
        ui.set_time_current(label.into());
    }
}

fn maybe_scrobble(session: &mut Session, snap: &Snapshot) {
    let Some(track) = session.current.clone() else {
        return;
    };
    if !snap.playing {
        return;
    }
    let position = snap.position_secs.round().max(0.0) as u32;
    let Some(client) = session.client.clone() else {
        return;
    };
    if !session.now_sent && position >= 1 {
        session.now_sent = true;
        let id = track.id.clone();
        thread::spawn(move || {
            let _ = client.scrobble(&id, false);
        });
    }
    if !session.scrobbled && playback::should_scrobble(position, track.duration) {
        session.scrobbled = true;
        let Some(client) = session.client.clone() else {
            return;
        };
        let id = track.id.clone();
        thread::spawn(move || {
            let _ = client.scrobble(&id, true);
        });
    }
}

fn push_mpris(session: &mut Session, snap: &Snapshot) {
    let Some(controls) = session.mpris.as_mut() else {
        return;
    };
    let (title, album, artist, duration) = match &session.current {
        Some(track) => (
            track.title.clone(),
            track.album.clone(),
            track.artist.clone(),
            Some(Duration::from_secs(u64::from(track.duration))),
        ),
        None => (String::new(), String::new(), String::new(), None),
    };
    let cover = session.now_cover_url.clone();
    crate::mpris::push(
        controls,
        crate::mpris::NowPlaying {
            title: &title,
            album: &album,
            artist: &artist,
            cover: &cover,
            duration,
            playing: snap.playing,
            position: Duration::from_secs_f64(snap.position_secs.max(0.0)),
            volume: f64::from(session.volume),
        },
    );
}

fn on_media_key(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    _models: &Models,
    event: MediaControlEvent,
) {
    match event {
        MediaControlEvent::Play => {
            let playing = session.borrow().player.shared().snapshot().playing;
            if !playing {
                toggle_play(ui, session);
            }
        }
        MediaControlEvent::Pause => {
            let mut session = session.borrow_mut();
            session.player.pause();
            ui.set_playing(false);
            session.mpris_dirty = true;
        }
        MediaControlEvent::Toggle => toggle_play(ui, session),
        MediaControlEvent::Next => next_track(ui, session),
        MediaControlEvent::Previous => previous(ui, session),
        MediaControlEvent::Stop => stop_playback(ui, &mut session.borrow_mut()),
        MediaControlEvent::Seek(SeekDirection::Forward) => seek_by(ui, session, 10.0),
        MediaControlEvent::Seek(SeekDirection::Backward) => seek_by(ui, session, -10.0),
        MediaControlEvent::SeekBy(SeekDirection::Forward, delta) => {
            seek_by(ui, session, delta.as_secs_f64())
        }
        MediaControlEvent::SeekBy(SeekDirection::Backward, delta) => {
            seek_by(ui, session, -delta.as_secs_f64())
        }
        MediaControlEvent::SetPosition(souvlaki::MediaPosition(position)) => {
            seek_seconds(ui, &mut session.borrow_mut(), position.as_secs_f64());
        }
        MediaControlEvent::SetVolume(volume) => {
            set_volume(ui, &mut session.borrow_mut(), volume as f32)
        }
        MediaControlEvent::Quit => {
            let _ = slint::quit_event_loop();
        }
        MediaControlEvent::Raise | MediaControlEvent::OpenUri(_) => {}
    }
}

fn seek_by(ui: &AppWindow, session: &Rc<RefCell<Session>>, delta: f64) {
    let mut session = session.borrow_mut();
    let position = session.player.shared().snapshot().position_secs + delta;
    let duration = session
        .current
        .as_ref()
        .map(|track| track.duration)
        .unwrap_or(0) as f64;
    let target = if duration > 0.0 {
        position.clamp(0.0, duration)
    } else {
        position.max(0.0)
    };
    seek_seconds(ui, &mut session, target);
}

fn request_cover(session: &mut Session, id: &str) {
    if id.is_empty() || session.images.contains_key(id) || !session.asked.insert(id.to_string()) {
        return;
    }
    let Some(client) = session.client.clone() else {
        session.asked.remove(id);
        return;
    };
    let job = CoverJob {
        client,
        id: id.to_string(),
        generation: session.cover_gen,
        kind: CoverKind::Cover,
    };
    session
        .cover_queue
        .lock()
        .expect("file des pochettes")
        .push_back(job);
    session.cover_cv.notify_one();
}

fn apply_cover(ui: &AppWindow, session: &Rc<RefCell<Session>>, models: &Models, ready: CoverReady) {
    if ready.generation != session.borrow().cover_gen {
        return;
    }
    let image = rgba_to_slint(&ready.image);
    paint(models, &ready.id, &image);
    let mut session = session.borrow_mut();
    session.images.insert(ready.id.clone(), image.clone());
    if session.detail_cover_id == ready.id {
        ui.set_detail_cover(image.clone());
        ui.set_detail_has_cover(true);
        if ready.id.starts_with("artist-") {
            ui.set_detail_backdrop(rgba_to_slint(&covers::soften(&ready.image)));
            ui.set_detail_has_backdrop(true);
        }
    }
    if session.now_cover_id == ready.id {
        ui.set_now_cover(image.clone());
        ui.set_now_has_cover(true);
        let backdrop = session
            .backdrops
            .entry(ready.id.clone())
            .or_insert_with(|| rgba_to_slint(&covers::soften(&ready.image)))
            .clone();
        ui.set_now_backdrop(backdrop);
        ui.set_now_has_backdrop(true);
        session.now_cover_url = mpris_cover_url(&ready.id).unwrap_or_default();
        session.mpris_dirty = true;
        if let (Some(dark), Some(light)) = (
            covers::dominant_accent(&ready.image, false),
            covers::dominant_accent(&ready.image, true),
        ) {
            session.cover_accents.insert(ready.id.clone(), (dark, light));
        }
        if session.dynamic_accent {
            apply_theme(ui, &session);
        }
    }
    if session.home_artist_key == ready.id
        || session.home_album_key == ready.id
        || session.home_playlist_key == ready.id
        || session.home_genre_key == ready.id
    {
        let backdrop = session
            .backdrops
            .entry(ready.id.clone())
            .or_insert_with(|| rgba_to_slint(&covers::soften(&ready.image)))
            .clone();
        if session.home_artist_key == ready.id {
            let mut spot = ui.get_home_artist();
            spot.cover = image.clone();
            spot.has_cover = true;
            spot.backdrop = backdrop.clone();
            spot.has_backdrop = true;
            ui.set_home_artist(spot);
        }
        if session.home_album_key == ready.id {
            let mut spot = ui.get_home_album();
            spot.cover = image.clone();
            spot.has_cover = true;
            spot.backdrop = backdrop.clone();
            spot.has_backdrop = true;
            ui.set_home_album(spot);
        }
        if session.home_playlist_key == ready.id {
            let mut spot = ui.get_home_playlist();
            spot.cover = image.clone();
            spot.has_cover = true;
            spot.backdrop = backdrop.clone();
            spot.has_backdrop = true;
            ui.set_home_playlist(spot);
        }
        if session.home_genre_key == ready.id {
            let mut spot = ui.get_home_genre();
            spot.cover = image;
            spot.has_cover = true;
            spot.backdrop = backdrop;
            spot.has_backdrop = true;
            ui.set_home_genre(spot);
        }
    }
}

fn request_artist_image(session: &mut Session, artist: &Artist) {
    let id = artist.portrait_key();
    if session.images.contains_key(&id) || !session.asked.insert(id.clone()) {
        return;
    }
    let Some(client) = session.client.clone() else {
        session.asked.remove(&id);
        return;
    };
    session
        .cover_queue
        .lock()
        .expect("file des pochettes")
        .push_back(CoverJob {
            client,
            id,
            generation: session.cover_gen,
            kind: CoverKind::Artist(artist.clone()),
        });
    session.cover_cv.notify_one();
}

fn paint(models: &Models, id: &str, image: &slint::Image) {
    for model in [&models.home_recent_added, &models.home_recent_tracks] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.image_id.as_str() == id {
                    item.cover = image.clone();
                    item.has_cover = true;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    for model in [&models.home_recent_added, &models.home_recent_tracks] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.image_id.as_str() == id {
                    item.cover = image.clone();
                    item.has_cover = true;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    for model in [
        &models.albums,
        &models.search_albums,
        &models.artist_singles,
        &models.artist_albums,
        &models.fav_singles,
        &models.fav_albums,
    ] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.image_id.as_str() == id {
                    item.cover = image.clone();
                    item.has_cover = true;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    for model in [&models.artists, &models.search_artists, &models.fav_artists] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.image_id.as_str() == id {
                    item.cover = image.clone();
                    item.has_cover = true;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    for model in [&models.playlists, &models.artist_playlists, &models.fav_playlists] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.image_id.as_str() == id {
                    item.cover = image.clone();
                    item.has_cover = true;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    for model in [
        &models.tracks,
        &models.search_tracks,
        &models.queue,
        &models.fav_tracks,
    ] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.image_id.as_str() == id {
                    item.cover = image.clone();
                    item.has_cover = true;
                    model.set_row_data(row, item);
                }
            }
        }
    }
}

fn request_playlist_cover(session: &mut Session, playlist: &Playlist) {
    let id = playlist.image_key();
    if session.images.contains_key(&id) || !session.asked.insert(id.clone()) {
        return;
    }
    let Some(client) = session.client.clone() else {
        session.asked.remove(&id);
        return;
    };
    let kind = if playlist.cover_art.is_empty() {
        CoverKind::Mosaic(playlist.id.clone())
    } else {
        CoverKind::Cover
    };
    session
        .cover_queue
        .lock()
        .expect("file des pochettes")
        .push_back(CoverJob {
            client,
            id,
            generation: session.cover_gen,
            kind,
        });
    session.cover_cv.notify_one();
}

fn flush_config(session: &mut Session) {
    if let Some(stars) = session.client.as_ref().and_then(MusicSource::local_stars_snapshot) {
        session.local_starred_songs = stars.songs;
        session.local_starred_albums = stars.albums;
        session.local_starred_artists = stars.artists;
    }
    let config = Config {
        server_url: session.server_url.clone(),
        username: session.username.clone(),
        volume: session.volume,
        insecure_tls: session.insecure,
        artist_view: config::view_label(session.artist_grid),
        playlist_view: config::view_label(session.playlist_grid),
        theme: config::theme_label(session.light_mode),
        accent: session.accent_id.clone(),
        dynamic_accent: session.dynamic_accent,
        starred_playlists: session.starred_playlists.iter().cloned().collect(),
        eq_enabled: session.eq_enabled,
        eq_preset: session.eq_preset.clone(),
        eq_bands: session.eq_bands,
        local_music_dir: session.local_music_dir.clone(),
        local_starred_songs: session.local_starred_songs.iter().cloned().collect(),
        local_starred_albums: session.local_starred_albums.iter().cloned().collect(),
        local_starred_artists: session.local_starred_artists.iter().cloned().collect(),
        jellyfin_url: session.jellyfin_url.clone(),
        jellyfin_user: session.jellyfin_user.clone(),
        jellyfin_insecure_tls: session.jellyfin_insecure,
    };
    let _ = config::save_config(&config);
    session.volume_dirty = false;
    session.last_save = Instant::now();
}

fn ensure_cover_accent(session: &mut Session, id: &str) {
    if id.is_empty() || session.cover_accents.contains_key(id) {
        return;
    }
    if let Some(path) = covers::cached_cover_path(id) {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(raw) = covers::decode_image(&bytes) {
                if let (Some(dark), Some(light)) = (
                    covers::dominant_accent(&raw, false),
                    covers::dominant_accent(&raw, true),
                ) {
                    session.cover_accents.insert(id.to_string(), (dark, light));
                }
            }
        }
    }
}

fn apply_theme(ui: &AppWindow, session: &Session) {
    let (r, g, b) = if session.dynamic_accent && !session.now_cover_id.is_empty() {
        if let Some((dark, light)) = session.cover_accents.get(&session.now_cover_id) {
            if session.light_mode { *light } else { *dark }
        } else {
            config::accent_rgb(&session.accent_id, session.light_mode)
        }
    } else {
        config::accent_rgb(&session.accent_id, session.light_mode)
    };
    let theme = ui.global::<Theme>();
    theme.set_light(session.light_mode);
    theme.set_accent(slint::Color::from_rgb_u8(r, g, b));
}

fn mpris_cover_url(id: &str) -> Option<String> {
    let path = covers::cached_cover_path(id)?;
    let bytes = fs::read(&path).ok()?;
    let ext = if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else {
        return Some(file_url(&path));
    };
    let dest = path.with_extension(ext);
    if !dest.exists() {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&dest)
            .ok()?;
        file.write_all(&bytes).ok()?;
    }
    Some(file_url(&dest))
}

fn file_url(path: &Path) -> String {
    let mut encoded = String::from("file://");
    for ch in path.to_string_lossy().chars() {
        if ch == ' ' {
            encoded.push_str("%20");
        } else {
            encoded.push(ch);
        }
    }
    encoded
}

fn album_item(album: &Album, images: &HashMap<String, slint::Image>) -> AlbumItem {
    let (r, g, b) = covers::tint(album.cover_id());
    let mut item = AlbumItem {
        id: album.id.clone().into(),
        title: album.name.clone().into(),
        artist: album.artist.clone().into(),
        meta: card_meta(album).into(),
        image_id: album.cover_id().into(),
        cover: slint::Image::default(),
        has_cover: false,
        tint: slint::Color::from_rgb_u8(r, g, b),
        starred: !album.starred.is_empty(),
    };
    if let Some(image) = images.get(album.cover_id()) {
        item.cover = image.clone();
        item.has_cover = true;
    }
    item
}

fn card_meta(album: &Album) -> String {
    let mut parts = Vec::new();
    if album.year > 0 {
        parts.push(album.year.to_string());
    }
    if album.song_count > 0 {
        parts.push(playback::track_count_label(album.song_count));
    }
    parts.join(" · ")
}

fn track_item(track: &Track) -> TrackItem {
    let (tint_r, tint_g, tint_b) = covers::tint(track.cover_id());
    TrackItem {
        id: track.id.clone().into(),
        title: track.title.clone().into(),
        artist: track.artists_label().into(),
        album: track.album.clone().into(),
        duration: playback::format_duration(track.duration).into(),
        number: if track.track == 0 {
            String::new()
        } else {
            track.track.to_string()
        }
        .into(),
        genre: track.genre.clone().into(),
        year: if track.year > 0 {
            track.year.to_string()
        } else {
            String::new()
        }
        .into(),
        tech: playback::track_tech(track).into(),
        starred: !track.starred.is_empty(),
        image_id: track.cover_id().into(),
        cover: slint::Image::default(),
        has_cover: false,
        tint: slint::Color::from_rgb_u8(tint_r, tint_g, tint_b),
    }
}

fn artist_items(
    artists: &[Artist],
    images: &HashMap<String, slint::Image>,
) -> Vec<ArtistItem> {
    let mut previous = String::new();
    artists
        .iter()
        .map(|artist| {
            let letter = artist
                .name
                .chars()
                .next()
                .map(|ch| ch.to_uppercase().to_string())
                .unwrap_or_else(|| "#".into());
            let show_letter = letter != previous;
            previous.clone_from(&letter);
            let meta = if artist.album_count <= 1 {
                format!("{} album", artist.album_count)
            } else {
                format!("{} albums", artist.album_count)
            };
            let (r, g, b) = covers::tint(&artist.id);
            let image_id = artist.portrait_key();
            let mut item = ArtistItem {
                id: artist.id.clone().into(),
                name: artist.name.clone().into(),
                meta: meta.into(),
                letter: letter.into(),
                show_letter,
                initials: loop_core::models::artist_initials(&artist.name).into(),
                image_id: image_id.clone().into(),
                cover: slint::Image::default(),
                has_cover: false,
                tint: slint::Color::from_rgb_u8(r, g, b),
                starred: !artist.starred.is_empty(),
                albums: artist.album_count.to_string().into(),
                tracks: artist
                    .song_count
                    .map(|count| count.to_string())
                    .unwrap_or_default()
                    .into(),
                plays: artist
                    .play_count
                    .map(|count| count.to_string())
                    .unwrap_or_default()
                    .into(),
            };
            if let Some(image) = images.get(&image_id) {
                item.cover = image.clone();
                item.has_cover = true;
            }
            item
        })
        .collect()
}

fn artist_items_art(artists: &[Artist]) -> Vec<ArtistItem> {
    let mut items = artist_items(artists, &HashMap::new());
    for (item, artist) in items.iter_mut().zip(artists) {
        let seed = if artist.cover_art.is_empty() {
            artist.id.as_str()
        } else {
            artist.cover_art.as_str()
        };
        item.cover = rgba_to_slint(&covers::artwork(seed));
        item.has_cover = true;
    }
    items
}

fn playlist_items(
    playlists: &[Playlist],
    images: &HashMap<String, slint::Image>,
) -> Vec<PlaylistItem> {
    playlists
        .iter()
        .map(|playlist| {
            let (r, g, b) = covers::tint(&playlist.id);
            let image_id = playlist.image_key();
            let mut item = PlaylistItem {
                id: playlist.id.clone().into(),
                name: playlist.name.clone().into(),
                meta: format!(
                    "{} · {}",
                    playback::track_count_label(playlist.song_count),
                    playback::format_duration(playlist.duration)
                )
                .into(),
                owner: playlist.owner.clone().into(),
                initials: loop_core::models::artist_initials(&playlist.name).into(),
                image_id: image_id.clone().into(),
                cover: slint::Image::default(),
                has_cover: false,
                tint: slint::Color::from_rgb_u8(r, g, b),
                duration: playback::format_duration(playlist.duration).into(),
                tracks: playlist.song_count.to_string().into(),
                starred: false,
            };
            if let Some(image) = images.get(&image_id) {
                item.cover = image.clone();
                item.has_cover = true;
            }
            item
        })
        .collect()
}

fn playlist_items_art(
    playlists: &[Playlist],
    tracks: &HashMap<String, Vec<Track>>,
) -> Vec<PlaylistItem> {
    let mut items = playlist_items(playlists, &HashMap::new());
    for (item, playlist) in items.iter_mut().zip(playlists) {
        let image = if playlist.cover_art.is_empty() {
            let songs = tracks.get(&playlist.id).map(Vec::as_slice).unwrap_or(&[]);
            let mut tiles = Vec::new();
            let mut seen = HashSet::new();
            for song in songs {
                let cover_id = song.cover_id();
                if cover_id.is_empty() || !seen.insert(cover_id.to_string()) {
                    continue;
                }
                tiles.push(covers::artwork(cover_id));
                if tiles.len() == 4 {
                    break;
                }
            }
            if tiles.is_empty() {
                continue;
            }
            if tiles.len() == 1 {
                tiles.remove(0)
            } else {
                covers::mosaic(&tiles)
            }
        } else {
            covers::artwork(&playlist.cover_art)
        };
        item.cover = rgba_to_slint(&image);
        item.has_cover = true;
    }
    items
}

fn rgba_to_slint(image: &RgbaImage) -> slint::Image {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return slint::Image::default();
    }
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, height);
    buffer.make_mut_bytes().copy_from_slice(image.as_raw());
    slint::Image::from_rgba8(buffer)
}

fn capture(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|_| "Impossible de créer le dossier des captures.".to_string())?;
    let ui = AppWindow::new().map_err(|err| err.to_string())?;
    ui.window().set_size(slint::LogicalSize::new(1280.0, 800.0));
    ui.set_server_url("http://127.0.0.1:4533".into());
    ui.set_username("demo".into());
    ui.set_volume(0.7);
    ui.set_insecure_tls(false);

    let catalog = loop_core::mock::screenshot_catalog();
    let albums = catalog.albums;
    let tracks = catalog.tracks;
    let artists = catalog.artists;
    let playlists = catalog.playlists;
    let playlist_tracks = catalog.playlist_tracks;
    let album_model = Rc::new(VecModel::from(
        albums.iter().map(album_item_art).collect::<Vec<_>>(),
    ));
    let artist_model = Rc::new(VecModel::from(artist_items_art(&artists)));
    let playlist_model = Rc::new(VecModel::from(playlist_items_art(
        &playlists,
        &playlist_tracks,
    )));
    ui.set_albums(album_model.into());
    ui.set_artists(artist_model.into());
    ui.set_playlists(playlist_model.into());
    ui.set_search_albums(Rc::new(VecModel::from(Vec::<AlbumItem>::new())).into());
    ui.set_search_artists(Rc::new(VecModel::from(Vec::<ArtistItem>::new())).into());
    ui.set_search_tracks(Rc::new(VecModel::from(Vec::<TrackItem>::new())).into());
    ui.set_tracks(Rc::new(VecModel::from(Vec::<TrackItem>::new())).into());
    ui.set_queue(Rc::new(VecModel::from(Vec::<TrackItem>::new())).into());

    let demo_albums = Rc::new(albums);
    let demo_artists = Rc::new(artists);
    let demo_tracks = Rc::new(tracks);
    let demo_playlists = Rc::new(playlists);
    let demo_playlist_tracks = Rc::new(playlist_tracks);
    let dir = dir.to_path_buf();
    let step = Rc::new(std::cell::Cell::new(0i32));
    let ui_timer = ui.clone_strong();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(480),
        move || {
            let current = step.get();
            let outcome = match current {
                0 => save_view(&ui_timer, &dir, "01-connexion.png"),
                1 => {
                    show_library_shot(&ui_timer, &demo_albums, &demo_tracks);
                    Ok(())
                }
                2 => save_view(&ui_timer, &dir, "02-albums.png"),
                3 => {
                    show_detail_shot(&ui_timer, &demo_albums, &demo_tracks);
                    Ok(())
                }
                4 => save_view(&ui_timer, &dir, "03-album.png"),
                5 => {
                    ui_timer.set_artist_grid(true);
                    ui_timer.set_page(1);
                    ui_timer.set_page_title("Artistes".into());
                    Ok(())
                }
                6 => save_view(&ui_timer, &dir, "04-artistes.png"),
                7 => {
                    ui_timer.set_artist_grid(false);
                    Ok(())
                }
                8 => save_view(&ui_timer, &dir, "04b-artistes-liste.png"),
                9 => {
                    show_search_shot(&ui_timer, &demo_albums, &demo_tracks);
                    Ok(())
                }
                10 => save_view(&ui_timer, &dir, "05-recherche.png"),
                11 => {
                    ui_timer.set_search_query("".into());
                    ui_timer.set_playlist_grid(true);
                    ui_timer.set_page(2);
                    ui_timer.set_page_title("Playlists".into());
                    Ok(())
                }
                12 => save_view(&ui_timer, &dir, "06-playlists.png"),
                13 => {
                    ui_timer.set_playlist_grid(false);
                    Ok(())
                }
                14 => save_view(&ui_timer, &dir, "06b-playlists-liste.png"),
                15 => {
                    show_playlist_shot(&ui_timer, &demo_playlists, &demo_playlist_tracks);
                    Ok(())
                }
                16 => save_view(&ui_timer, &dir, "06c-playlist-detail.png"),
                17 => {
                    show_queue_shot(&ui_timer, &demo_playlists, &demo_playlist_tracks);
                    Ok(())
                }
                18 => save_view(&ui_timer, &dir, "07-file-attente.png"),
                19 => {
                    show_artist_shot(&ui_timer, &demo_albums, &demo_artists);
                    Ok(())
                }
                20 => save_view(&ui_timer, &dir, "08-artiste.png"),
                _ => {
                    let _ = slint::quit_event_loop();
                    Ok(())
                }
            };
            if let Err(err) = outcome {
                eprintln!("loop : {err}");
                let _ = slint::quit_event_loop();
            }
            step.set(current + 1);
        },
    );

    ui.show().map_err(|err| err.to_string())?;
    slint::run_event_loop().map_err(|err| err.to_string())?;
    Ok(())
}

fn show_library_shot(ui: &AppWindow, albums: &[Album], tracks: &HashMap<String, Vec<Track>>) {
    ui.set_logged_in(true);
    ui.set_page(0);
    ui.set_page_title("Albums".into());
    ui.set_username("demo".into());
    ui.set_has_more(false);
    if let Some(album) = albums.first() {
        if let Some(track) = tracks.get(&album.id).and_then(|list| list.first()) {
            paint_now(ui, track, 0.36);
        }
    }
}

fn show_detail_shot(ui: &AppWindow, albums: &[Album], tracks: &HashMap<String, Vec<Track>>) {
    let Some(album) = albums
        .iter()
        .find(|album| album.name == "Marée douce")
        .or_else(|| albums.first())
    else {
        return;
    };
    let songs = tracks.get(&album.id).cloned().unwrap_or_default();
    ui.set_page(5);
    ui.set_page_title(album.name.clone().into());
    publish_header(ui, &playback::album_header(album));
    ui.set_detail_sort_column(0);
    ui.set_detail_sort_desc(false);
    let (r, g, b) = covers::tint(album.cover_id());
    ui.set_detail_tint(slint::Color::from_rgb_u8(r, g, b));
    ui.set_detail_cover(rgba_to_slint(&covers::artwork(album.cover_id())));
    ui.set_detail_has_cover(true);
    ui.set_tracks(Rc::new(VecModel::from(track_items_art(&songs, false))).into());
    if let Some(track) = songs.first() {
        paint_now(ui, track, 0.22);
        ui.set_current_id(track.id.clone().into());
    }
}

fn show_artist_shot(ui: &AppWindow, albums: &[Album], artists: &[Artist]) {
    let Some(artist) = artists
        .iter()
        .find(|artist| artist.name == "Clara Lune")
        .or_else(|| artists.first())
    else {
        return;
    };
    let own: Vec<Album> = albums
        .iter()
        .filter(|album| album.artist == artist.name)
        .cloned()
        .collect();
    let copy = playback::artist_header(
        artist.name.as_str(),
        own.len() as u32,
        own.iter().map(|album| album.song_count).sum(),
    );
    publish_header(ui, &copy);
    ui.set_page(6);
    ui.set_page_title(artist.name.clone().into());
    ui.set_has_more(false);
    let seed = if artist.cover_art.is_empty() {
        artist.id.as_str()
    } else {
        artist.cover_art.as_str()
    };
    let (r, g, b) = covers::tint(seed);
    ui.set_detail_tint(slint::Color::from_rgb_u8(r, g, b));
    let portrait = covers::artwork(seed);
    ui.set_detail_cover(rgba_to_slint(&portrait));
    ui.set_detail_has_cover(true);
    ui.set_detail_backdrop(rgba_to_slint(&covers::soften(&portrait)));
    ui.set_detail_has_backdrop(true);
    ui.set_albums(
        Rc::new(VecModel::from(
            own.iter().map(album_item_art).collect::<Vec<_>>(),
        ))
        .into(),
    );
}

fn show_playlist_shot(
    ui: &AppWindow,
    playlists: &[Playlist],
    playlist_tracks: &HashMap<String, Vec<Track>>,
) {
    let Some(playlist) = playlists
        .iter()
        .find(|playlist| playlist.name == "Soirée calme")
        .or_else(|| playlists.first())
    else {
        return;
    };
    let songs = playlist_tracks
        .get(&playlist.id)
        .cloned()
        .unwrap_or_default();
    ui.set_page(5);
    ui.set_page_title(playlist.name.clone().into());
    publish_header(ui, &playback::playlist_header(playlist));
    let by_title = playback::DetailSort {
        column: Some(playback::DetailColumn::Title),
        dir: playback::SortDir::Asc,
    };
    ui.set_detail_sort_column(playback::DetailColumn::Title.as_i32());
    ui.set_detail_sort_desc(false);
    let key = playlist.image_key();
    let (r, g, b) = covers::tint(&key);
    ui.set_detail_tint(slint::Color::from_rgb_u8(r, g, b));
    ui.set_detail_cover(rgba_to_slint(&covers::artwork(&key)));
    ui.set_detail_has_cover(true);
    let order = playback::sort_indices(&songs, by_title);
    ui.set_tracks(Rc::new(VecModel::from(track_items_ordered(&songs, &order, true))).into());
    if let Some(track) = songs.first() {
        paint_now(ui, track, 0.4);
        ui.set_current_id(track.id.clone().into());
    }
}

fn track_items_art(songs: &[Track], positions: bool) -> Vec<TrackItem> {
    let order: Vec<usize> = (0..songs.len()).collect();
    track_items_ordered(songs, &order, positions)
}

fn track_items_ordered(songs: &[Track], order: &[usize], positions: bool) -> Vec<TrackItem> {
    order
        .iter()
        .map(|index| {
            let track = &songs[*index];
            let mut item = track_item(track);
            if positions {
                item.number = ((*index as i32) + 1).to_string().into();
            }
            let cover_id = track.cover_id();
            if !cover_id.is_empty() {
                item.cover = rgba_to_slint(&covers::artwork(cover_id));
                item.has_cover = true;
            }
            item
        })
        .collect()
}

fn show_search_shot(ui: &AppWindow, albums: &[Album], tracks: &HashMap<String, Vec<Track>>) {
    ui.set_page(3);
    ui.set_page_title("Recherche".into());
    ui.set_search_query("nord".into());
    let found_albums: Vec<_> = albums
        .iter()
        .filter(|album| {
            let name = album.name.to_lowercase();
            let artist = album.artist.to_lowercase();
            name.contains("nord") || artist.contains("nord") || name.contains("marée")
        })
        .cloned()
        .collect();
    let mut found_tracks = Vec::new();
    for songs in tracks.values() {
        for track in songs {
            let title = track.title.to_lowercase();
            if title.contains("nord") || track.artist.to_lowercase().contains("nord") {
                found_tracks.push(track.clone());
            }
        }
    }
    found_tracks.truncate(3);
    let artists = vec![Artist {
        id: "ar-atlas".into(),
        name: "Atlas Nord".into(),
        album_count: 2,
        cover_art: String::new(),
        song_count: Some(8),
        play_count: Some(0),
        starred: String::new(),
    }];
    ui.set_search_albums(
        Rc::new(VecModel::from(
            found_albums.iter().map(album_item_art).collect::<Vec<_>>(),
        ))
        .into(),
    );
    ui.set_search_artists(Rc::new(VecModel::from(artist_items_art(&artists))).into());
    let mut track_cards = found_tracks.iter().map(track_item).collect::<Vec<_>>();
    for (item, track) in track_cards.iter_mut().zip(&found_tracks) {
        item.cover = rgba_to_slint(&covers::artwork(track.cover_id()));
        item.has_cover = true;
    }
    ui.set_search_tracks(Rc::new(VecModel::from(track_cards)).into());
}

fn show_queue_shot(
    ui: &AppWindow,
    playlists: &[Playlist],
    playlist_tracks: &HashMap<String, Vec<Track>>,
) {
    let songs = playlists
        .iter()
        .find(|playlist| playlist.name == "Soirée calme")
        .and_then(|playlist| playlist_tracks.get(&playlist.id))
        .cloned()
        .unwrap_or_default();
    ui.set_page(4);
    ui.set_page_title("File d'attente".into());
    ui.set_search_query("".into());
    ui.set_queue(
        Rc::new(VecModel::from(
            songs.iter().map(track_item).collect::<Vec<_>>(),
        ))
        .into(),
    );
    ui.set_queue_index(0);
    ui.set_shuffle(true);
    ui.set_repeat_mode(1);
    if let Some(track) = songs.first() {
        paint_now(ui, track, 0.58);
        ui.set_current_id(track.id.clone().into());
    }
}

fn paint_now(ui: &AppWindow, track: &Track, progress: f32) {
    ui.set_now_title(track.title.clone().into());
    ui.set_now_starred(!track.starred.is_empty());
    ui.set_now_album(track.album.clone().into());
    ui.set_now_artist(track.artist.clone().into());
    ui.set_playing(true);
    ui.set_buffering(false);
    ui.set_progress(progress);
    ui.set_time_current(
        playback::format_duration((track.duration as f32 * progress) as u32).into(),
    );
    ui.set_time_total(playback::format_duration(track.duration).into());
    ui.set_now_cover(rgba_to_slint(&covers::artwork(track.cover_id())));
    ui.set_now_has_cover(true);
    let (r, g, b) = covers::tint(track.cover_id());
    ui.set_now_tint(slint::Color::from_rgb_u8(r, g, b));
}

fn album_item_art(album: &Album) -> AlbumItem {
    let mut item = album_item(album, &HashMap::new());
    item.cover = rgba_to_slint(&covers::artwork(album.cover_id()));
    item.has_cover = true;
    item
}

fn save_view(ui: &AppWindow, dir: &Path, name: &str) -> Result<(), String> {
    let buffer = ui.window().take_snapshot().map_err(|err| err.to_string())?;
    let path = dir.join(name);
    image::save_buffer(
        &path,
        buffer.as_bytes(),
        buffer.width(),
        buffer.height(),
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_models() -> Models {
        Models {
            albums: Rc::new(VecModel::default()),
            artist_singles: Rc::new(VecModel::default()),
            artist_albums: Rc::new(VecModel::default()),
            artist_playlists: Rc::new(VecModel::default()),
            artist_genres: Rc::new(VecModel::default()),
            artists: Rc::new(VecModel::default()),
            tracks: Rc::new(VecModel::default()),
            playlists: Rc::new(VecModel::default()),
            genres: Rc::new(VecModel::default()),
            fav_singles: Rc::new(VecModel::default()),
            fav_albums: Rc::new(VecModel::default()),
            fav_artists: Rc::new(VecModel::default()),
            fav_playlists: Rc::new(VecModel::default()),
            fav_tracks: Rc::new(VecModel::default()),
            home_recent_added: Rc::new(VecModel::default()),
            home_recent_tracks: Rc::new(VecModel::default()),
            search_albums: Rc::new(VecModel::default()),
            search_artists: Rc::new(VecModel::default()),
            search_tracks: Rc::new(VecModel::default()),
            queue: Rc::new(VecModel::default()),
        }
    }

    #[test]
    fn paint_matches_album_by_cover_id_when_different_from_album_id() {
        let models = test_models();
        let album = Album {
            id: "123".into(),
            name: "Discovery".into(),
            artist: "Daft Punk".into(),
            artist_id: "ar-1".into(),
            cover_art: "al-123".into(),
            song_count: 14,
            duration: 3600,
            year: 2001,
            genre: "Electronic".into(),
            play_count: 0,
            created: String::new(),
            comment: String::new(),
            starred: String::new(),
            record_labels: Vec::new(),
            genres: Vec::new(),
            release_types: Vec::new(),
        };
        models.albums.set_vec(vec![album_item(&album, &HashMap::new())]);
        assert!(!models.albums.row_data(0).unwrap().has_cover);

        let image = rgba_to_slint(&covers::artwork("al-123"));
        paint(&models, "al-123", &image);

        assert!(models.albums.row_data(0).unwrap().has_cover);
    }

    #[test]
    fn pick_random_index_respects_bounds() {
        assert_eq!(pick_random_index(0), None);
        for _ in 0..20 {
            let idx = pick_random_index(5).unwrap();
            assert!(idx < 5);
        }
    }
}

fn empty_home_spot(kind: &str, title: &str) -> HomeSpot {
    HomeSpot {
        id: "".into(),
        kind: kind.into(),
        title: title.into(),
        subtitle: "".into(),
        meta: "".into(),
        mark: "".into(),
        cover: slint::Image::default(),
        has_cover: false,
        backdrop: slint::Image::default(),
        has_backdrop: false,
        tint: slint::Color::from_rgb_u8(35, 40, 58),
        available: false,
    }
}

fn cached_backdrop(session: &mut Session, key: &str) -> Option<slint::Image> {
    if let Some(image) = session.backdrops.get(key) {
        return Some(image.clone());
    }
    let path = covers::cached_cover_path(key)?;
    let bytes = std::fs::read(path).ok()?;
    let raw = covers::decode_image(&bytes).ok()?;
    let backdrop = rgba_to_slint(&covers::soften(&raw));
    session.backdrops.insert(key.to_string(), backdrop.clone());
    Some(backdrop)
}

fn pick_random_index(len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let mut buf = [0u8; 8];
    if getrandom::getrandom(&mut buf).is_err() {
        return Some(0);
    }
    Some((u64::from_le_bytes(buf) as usize) % len)
}

fn request_home(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let (client, tx, token, cached_artists, cached_genres, need_recent_fallback) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        session.token_home += 1;
        session.pending += 1;
        (
            client,
            session.tx.clone(),
            session.token_home,
            if session.artists.is_empty() {
                None
            } else {
                Some(session.artists.clone())
            },
            if session.genres.is_empty() {
                None
            } else {
                Some(session.genres.clone())
            },
            session.recent_tracks.is_empty(),
        )
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let (artist, artists_cache) = match cached_artists {
            Some(list) => {
                let picked = pick_random_index(list.len()).map(|i| list[i].clone());
                (picked, None)
            }
            None => match client.artists() {
                Ok(list) => {
                    let picked = pick_random_index(list.len()).map(|i| list[i].clone());
                    (picked, Some(list))
                }
                Err(_) => (None, None),
            },
        };

        let album = match client.random_albums(1) {
            Ok(mut list) if !list.is_empty() => Some(list.remove(0)),
            _ => match client.album_list(0, 50) {
                Ok(list) => pick_random_index(list.len()).map(|i| list[i].clone()),
                Err(_) => None,
            },
        };

        let playlists_all = client.playlists().ok();
        let playlist = playlists_all
            .as_ref()
            .and_then(|list| pick_random_index(list.len()).map(|i| list[i].clone()));
        let playlists_cache = playlists_all.clone();

        let mut recent_added: Vec<(String, RecentAdded)> = Vec::new();
        if let Ok(newest) = client.newest_albums(16) {
            for a in newest {
                recent_added.push((a.created.clone(), RecentAdded::Album(a)));
            }
        }
        if let Some(pls) = &playlists_all {
            for p in pls {
                let ts = if !p.created.is_empty() {
                    p.created.clone()
                } else {
                    p.changed.clone()
                };
                recent_added.push((ts, RecentAdded::Playlist(p.clone())));
            }
        }
        recent_added.sort_by(|(a, _), (b, _)| b.cmp(a));
        let recent_added: Vec<RecentAdded> = recent_added
            .into_iter()
            .take(16)
            .map(|(_, item)| item)
            .collect();

        let mut recent_tracks_seed = Vec::new();
        if need_recent_fallback {
            if let Ok(recent_albs) = client.recent_albums(6) {
                for alb in recent_albs {
                    if let Ok(detail) = client.album(&alb.id) {
                        for song in detail.songs.into_iter().take(2) {
                            recent_tracks_seed.push(song);
                            if recent_tracks_seed.len() >= 12 {
                                break;
                            }
                        }
                    }
                    if recent_tracks_seed.len() >= 12 {
                        break;
                    }
                }
            }
        }

        let (genre, genres_cache) = match cached_genres {
            Some(list) => {
                let non_empty: Vec<&Genre> = list.iter().filter(|g| g.song_count > 0).collect();
                let picked = if non_empty.is_empty() {
                    pick_random_index(list.len()).map(|i| list[i].clone())
                } else {
                    pick_random_index(non_empty.len()).map(|i| non_empty[i].clone())
                };
                (picked, None)
            }
            None => match client.genres() {
                Ok(list) => {
                    let non_empty: Vec<&Genre> = list.iter().filter(|g| g.song_count > 0).collect();
                    let picked = if non_empty.is_empty() {
                        pick_random_index(list.len()).map(|i| list[i].clone())
                    } else {
                        pick_random_index(non_empty.len()).map(|i| non_empty[i].clone())
                    };
                    (picked, Some(list))
                }
                Err(_) => (None, None),
            },
        };

        let _ = tx.send(UiEvent::Home {
            token,
            artist,
            album,
            playlist,
            genre,
            recent_added,
            recent_tracks_seed,
            artists_cache,
            playlists_cache,
            genres_cache,
        });
    });
}

fn recent_added_cards(items: &[RecentAdded], images: &HashMap<String, slint::Image>) -> Vec<HomeCardItem> {
    items
        .iter()
        .map(|item| match item {
            RecentAdded::Album(a) => {
                let image_id = a.cover_id().to_string();
                let cover = images.get(&image_id).cloned();
                let (r, g, b) = covers::tint(if image_id.is_empty() { &a.id } else { &image_id });
                let is_single = a.is_single();
                HomeCardItem {
                    id: a.id.clone().into(),
                    kind: if is_single { "single" } else { "album" }.into(),
                    badge: if is_single { "Single" } else { "Album" }.into(),
                    title: a.name.clone().into(),
                    subtitle: a.artist.clone().into(),
                    image_id: image_id.into(),
                    cover: cover.clone().unwrap_or_default(),
                    has_cover: cover.is_some(),
                    tint: slint::Color::from_rgb_u8(r, g, b),
                }
            }
            RecentAdded::Playlist(p) => {
                let image_id = p.image_key();
                let cover = images.get(&image_id).cloned();
                let (r, g, b) = covers::tint(&p.id);
                let subtitle = if p.song_count <= 1 {
                    format!("{} titre", p.song_count)
                } else {
                    format!("{} titres", p.song_count)
                };
                HomeCardItem {
                    id: p.id.clone().into(),
                    kind: "playlist".into(),
                    badge: "Playlist".into(),
                    title: p.name.clone().into(),
                    subtitle: subtitle.into(),
                    image_id: image_id.into(),
                    cover: cover.clone().unwrap_or_default(),
                    has_cover: cover.is_some(),
                    tint: slint::Color::from_rgb_u8(r, g, b),
                }
            }
        })
        .collect()
}

fn recent_track_cards(tracks: &[Track], images: &HashMap<String, slint::Image>) -> Vec<HomeCardItem> {
    tracks
        .iter()
        .map(|t| {
            let image_id = t.cover_id().to_string();
            let cover = images.get(&image_id).cloned();
            let (r, g, b) = covers::tint(if image_id.is_empty() { &t.id } else { &image_id });
            HomeCardItem {
                id: t.id.clone().into(),
                kind: "track".into(),
                badge: "".into(),
                title: t.title.clone().into(),
                subtitle: if t.artist.is_empty() {
                    t.album.clone()
                } else {
                    t.artist.clone()
                }
                .into(),
                image_id: image_id.into(),
                cover: cover.clone().unwrap_or_default(),
                has_cover: cover.is_some(),
                tint: slint::Color::from_rgb_u8(r, g, b),
            }
        })
        .collect()
}

fn request_genres(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        session.token_genres += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_genres)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client.genres().map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Genres { token, result });
    });
}

fn open_genre(ui: &AppWindow, session: &Rc<RefCell<Session>>, name: String) {
    if name.trim().is_empty() {
        return;
    }
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        if session.page != 5 {
            session.back_page = session.page;
        }
        session.token_detail += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_detail)
    };
    ui.set_busy(true);
    ui.set_error("".into());
    thread::spawn(move || {
        let result = client
            .all_songs_by_genre(&name)
            .map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::GenreDetail {
            token,
            name,
            result,
        });
    });
}

fn request_genre_cover(session: &mut Session, genre: &str) {
    if genre.trim().is_empty() {
        return;
    }
    let id = format!("genre-{}", genre.to_lowercase());
    if session.images.contains_key(&id) || !session.asked.insert(id.clone()) {
        return;
    }
    let Some(client) = session.client.clone() else {
        session.asked.remove(&id);
        return;
    };
    session
        .cover_queue
        .lock()
        .expect("file des pochettes")
        .push_back(CoverJob {
            client,
            id,
            generation: session.cover_gen,
            kind: CoverKind::GenreMosaic(genre.to_string()),
        });
    session.cover_cv.notify_one();
}

fn request_favorites(ui: &AppWindow, session: &Rc<RefCell<Session>>) {
    let (client, tx, token) = {
        let mut session = session.borrow_mut();
        let Some(client) = session.client.clone() else {
            return;
        };
        session.token_favorites += 1;
        session.pending += 1;
        (client, session.tx.clone(), session.token_favorites)
    };
    ui.set_busy(true);
    thread::spawn(move || {
        let result = client.starred().map_err(|err| err.to_string());
        let _ = tx.send(UiEvent::Favorites { token, result });
    });
}

fn toggle_star_album(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    id: String,
) {
    if id.is_empty() {
        return;
    }
    let (client, starred) = {
        let mut s = session.borrow_mut();
        let now_starred = if s.starred_albums.contains(&id) {
            s.starred_albums.remove(&id);
            false
        } else {
            s.starred_albums.insert(id.clone());
            true
        };
        if s.detail_kind_key == "album" && s.detail_entity_id == id {
            ui.set_detail_starred(now_starred);
        }
        (s.client.clone(), now_starred)
    };
    for model in [
        &models.albums,
        &models.search_albums,
        &models.artist_singles,
        &models.artist_albums,
        &models.fav_singles,
        &models.fav_albums,
    ] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.id.as_str() == id {
                    item.starred = starred;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    if ui.get_page() == 10 {
        request_favorites(ui, session);
    }
    if let Some(client) = client {
        thread::spawn(move || {
            let _ = client.star_album(&id, starred);
        });
    }
}

fn toggle_star_artist(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    id: String,
) {
    if id.is_empty() {
        return;
    }
    let (client, starred) = {
        let mut s = session.borrow_mut();
        let now_starred = if s.starred_artists.contains(&id) {
            s.starred_artists.remove(&id);
            false
        } else {
            s.starred_artists.insert(id.clone());
            true
        };
        if s.detail_kind_key == "artist" && s.detail_entity_id == id {
            ui.set_detail_starred(now_starred);
        }
        (s.client.clone(), now_starred)
    };
    for model in [&models.artists, &models.search_artists, &models.fav_artists] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.id.as_str() == id {
                    item.starred = starred;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    if ui.get_page() == 10 {
        request_favorites(ui, session);
    }
    if let Some(client) = client {
        thread::spawn(move || {
            let _ = client.star_artist(&id, starred);
        });
    }
}

fn toggle_star_playlist(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    id: String,
) {
    if id.is_empty() {
        return;
    }
    let starred = {
        let mut s = session.borrow_mut();
        let now_starred = if s.starred_playlists.contains(&id) {
            s.starred_playlists.remove(&id);
            false
        } else {
            s.starred_playlists.insert(id.clone());
            true
        };
        if s.detail_kind_key == "playlist" && s.detail_entity_id == id {
            ui.set_detail_starred(now_starred);
        }
        flush_config(&mut s);
        now_starred
    };
    for model in [&models.playlists, &models.artist_playlists, &models.fav_playlists] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.id.as_str() == id {
                    item.starred = starred;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    if ui.get_page() == 10 {
        request_favorites(ui, session);
    }
}

fn toggle_star_track(
    ui: &AppWindow,
    session: &Rc<RefCell<Session>>,
    models: &Models,
    id: String,
) {
    if id.is_empty() {
        return;
    }
    let (client, starred) = {
        let mut s = session.borrow_mut();
        let now_starred = if s.starred_tracks.contains(&id) {
            s.starred_tracks.remove(&id);
            false
        } else {
            s.starred_tracks.insert(id.clone());
            true
        };
        if s.current.as_ref().map(|t| t.id.as_str()) == Some(id.as_str()) {
            ui.set_now_starred(now_starred);
        }
        (s.client.clone(), now_starred)
    };
    for model in [
        &models.tracks,
        &models.search_tracks,
        &models.queue,
        &models.fav_tracks,
    ] {
        for row in 0..model.row_count() {
            if let Some(mut item) = model.row_data(row) {
                if item.id.as_str() == id {
                    item.starred = starred;
                    model.set_row_data(row, item);
                }
            }
        }
    }
    if ui.get_page() == 10 {
        request_favorites(ui, session);
    }
    if let Some(client) = client {
        thread::spawn(move || {
            let _ = client.star_song(&id, starred);
        });
    }
}

fn genre_meta(genre: &Genre) -> String {
    let mut parts = Vec::new();
    if genre.song_count > 0 {
        parts.push(playback::track_count_label(genre.song_count));
    }
    if genre.album_count > 0 {
        let label = if genre.album_count <= 1 {
            format!("{} album", genre.album_count)
        } else {
            format!("{} albums", genre.album_count)
        };
        parts.push(label);
    }
    parts.join(" · ")
}

fn genre_items(genres: &[Genre]) -> Vec<GenreItem> {
    genres
        .iter()
        .map(|g| {
            let (r, gr, b) = covers::tint(&g.value);
            GenreItem {
                name: g.value.clone().into(),
                meta: genre_meta(g).into(),
                initials: loop_core::models::artist_initials(&g.value).into(),
                tint: slint::Color::from_rgb_u8(r, gr, b),
                starred: false,
            }
        })
        .collect()
}
