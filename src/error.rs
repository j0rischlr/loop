use thiserror::Error;

/// Erreur affichable à l'utilisateur. Les messages sont en français.
///
/// Les erreurs réseau de reqwest incluent souvent l'URL complète, donc le jeton
/// d'authentification. On ne les transmet jamais telles quelles.
#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
}

impl Error {
    pub fn message(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }

    pub fn parse() -> Self {
        Self::message("Réponse du serveur illisible.")
    }
}

pub fn french_api_error(code: i64, message: &str) -> String {
    match code {
        40 => "Identifiant ou mot de passe incorrect.".to_string(),
        41 | 42 => "L'authentification par jeton a été refusée.".to_string(),
        50 => "Cet utilisateur n'est pas autorisé.".to_string(),
        70 => "Élément introuvable sur le serveur.".to_string(),
        _ if message.is_empty() => format!("Erreur du serveur (code {code})."),
        _ => format!("Erreur du serveur (code {code}) : {message}"),
    }
}

pub fn french_network_error(err: reqwest::Error) -> Error {
    if err.is_timeout() {
        Error::message("Le serveur met trop de temps à répondre.")
    } else if err.is_connect() {
        Error::message("Impossible de joindre le serveur. Vérifiez l'adresse.")
    } else if err.is_request() {
        Error::message("La requête vers le serveur a échoué.")
    } else {
        Error::message("Erreur réseau pendant l'échange avec le serveur.")
    }
}
