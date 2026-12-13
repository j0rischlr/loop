//! Cœur de Loop : client Subsonic, cache, lecture audio et serveur de démonstration.
//!
//! Le mot de passe n'est jamais journalisé. Le jeton d'authentification est
//! `md5(mot de passe + sel)` ; le sel voyage dans le paramètre `s`, jamais
//! concaténé au jeton.

#![forbid(unsafe_code)]

pub mod audio;
pub mod auth;
pub mod client;
pub mod config;
pub mod covers;
pub mod eq;
pub mod error;
pub mod keystore;
pub mod mock;
pub mod models;
pub mod parse;
pub mod playback;
pub mod synth;

pub use auth::token;
pub use client::SubsonicClient;
pub use config::Config;
pub use error::Error;
pub use models::{Album, Artist, Playlist, SearchResult, Track};
pub use playback::{should_scrobble, RepeatMode};
