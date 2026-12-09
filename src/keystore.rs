use crate::error::Error;

const SERVICE: &str = "loop";

/// Enregistre le mot de passe dans le trousseau du système (service « loop »).
pub fn store_password(account: &str, password: &str) -> Result<(), Error> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|_| Error::message("Le trousseau système est indisponible."))?;
    entry
        .set_password(password)
        .map_err(|_| Error::message("Impossible d'enregistrer le mot de passe dans le trousseau."))
}

pub fn load_password(account: &str) -> Result<String, Error> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|_| Error::message("Le trousseau système est indisponible."))?;
    entry
        .get_password()
        .map_err(|_| Error::message("Aucun mot de passe enregistré dans le trousseau."))
}

pub fn delete_password(account: &str) -> Result<(), Error> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|_| Error::message("Le trousseau système est indisponible."))?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(Error::message(
            "Impossible d'effacer le mot de passe du trousseau.",
        )),
    }
}
