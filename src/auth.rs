use md5::{Digest, Md5};

/// Calcule le jeton Subsonic `t = md5(password + salt)` en hexadécimal minuscule.
///
/// Le sel n'est pas collé au jeton : l'API l'envoie à part dans `s`.
pub fn token(password: &str, salt: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(password.as_bytes());
    hasher.update(salt.as_bytes());
    hex_encode(&hasher.finalize())
}

/// Sel aléatoire hexadécimal (16 caractères).
pub fn random_salt() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::getrandom(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes = (nanos as u64).to_le_bytes();
    }
    hex_encode(&bytes)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Construit la chaîne de requête Subsonic. `password` n'apparaît jamais en clair.
pub fn query_string(
    user: &str,
    password: &str,
    salt: &str,
    extra: &[(&str, &str)],
    json: bool,
) -> String {
    let mut pairs: Vec<(String, String)> = vec![
        ("u".into(), user.to_string()),
        ("t".into(), token(password, salt)),
        ("s".into(), salt.to_string()),
        ("v".into(), "1.16.1".into()),
        ("c".into(), "loop".into()),
    ];
    if json {
        pairs.push(("f".into(), "json".into()));
    }
    for (key, value) in extra {
        pairs.push(((*key).to_string(), (*value).to_string()));
    }
    pairs
        .into_iter()
        .map(|(k, v)| format!("{}={}", url_encode(&k), url_encode(&v)))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn url_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = &value[index + 1..index + 3];
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(b'%');
                    index += 1;
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Ajoute `http://` si le schéma manque et retire les barres finales.
pub fn normalize_server_url(input: &str) -> Result<String, super::Error> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(super::Error::message("Indiquez l'adresse du serveur."));
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let bare = with_scheme.trim_end_matches('/');
    let Some(rest) = bare.split_once("://") else {
        return Err(super::Error::message("Adresse du serveur invalide."));
    };
    if rest.1.is_empty() || rest.1.starts_with('/') {
        return Err(super::Error::message("Adresse du serveur invalide."));
    }
    Ok(bare.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_subsonic_vector() {
        // Exemple de la spécification Subsonic : password « sesame », sel « c19b2d ».
        assert_eq!(
            token("sesame", "c19b2d"),
            "26719a1196d2a940705a59634eb18eab"
        );
    }

    #[test]
    fn query_never_contains_the_password() {
        let password = "sesame-secret";
        let query = query_string("ada", password, "c19b2d", &[("id", "1")], true);
        assert!(!query.contains(password));
        assert!(!query.contains("p="));
        assert!(query.contains(&format!("t={}", token(password, "c19b2d"))));
        assert!(query.contains("s=c19b2d"));
        assert!(query.contains("v=1.16.1"));
        assert!(query.contains("c=loop"));
        assert!(query.contains("f=json"));
        assert!(query.contains("u=ada"));
    }

    #[test]
    fn url_roundtrip_encodes_spaces_and_accents() {
        let encoded = url_encode("nuit claire/été");
        assert_eq!(url_decode(&encoded), "nuit claire/été");
        assert!(!encoded.contains(' '));
    }

    #[test]
    fn normalize_adds_http_and_strips_slash() {
        assert_eq!(
            normalize_server_url("  musique.local:4533/ ").unwrap(),
            "http://musique.local:4533"
        );
        assert_eq!(
            normalize_server_url("https://exemple.test/navidrome/").unwrap(),
            "https://exemple.test/navidrome"
        );
        assert!(normalize_server_url("   ").is_err());
        assert!(normalize_server_url("http://").is_err());
    }
}
