# Loop

<img width="1180" height="914" alt="image" src="https://github.com/user-attachments/assets/8ace220a-e665-4ee4-9a3b-a82592677f34" />

<img width="1180" height="914" alt="image" src="https://github.com/user-attachments/assets/1532e247-b39a-4869-b683-bb6d82cbdaaf" />

<img width="1209" height="914" alt="image" src="https://github.com/user-attachments/assets/1a73a1ad-998e-41bc-bccc-b8f1133b73f4" />




Client musical natif pour un serveur [Navidrome](https://www.navidrome.org/) (API Subsonic 1.16.1). L'interface est en français, le thème est sombre, et la lecture ne bloque pas l'affichage.

Loop parle au serveur avec un jeton : `t = md5(mot de passe + sel)` en hexadécimal, le sel part dans le paramètre `s`. Le mot de passe en clair n'est jamais envoyé.

## Fonctions

- Connexion : adresse du serveur, nom d'utilisateur, mot de passe. Le mot de passe est enregistré dans le trousseau du système (service `loop`), pas dans le fichier de configuration.
- Bibliothèque : grille d'albums (`getAlbumList2`), artistes (`getArtists`), fiche d'album, recherche (`search3`, touche Entrée), playlists (`getPlaylists` / `getPlaylist`).
- Lecteur : lecture, pause, piste précédente et suivante, barre de progression, volume, file d'attente, lecture aléatoire et répétition.
- Flux audio via `stream`, démarré dès les premiers échantillons décodés.
- Scrobble (`scrobble`) : « en cours » puis validation, selon la règle Subsonic (pas en dessous de 30 s, sinon à la moitié de la durée ou à 4 minutes).
- MPRIS sous le nom `org.mpris.MediaPlayer2.loop` (touches multimédia, Waybar, `playerctl -p loop`).

Raccourcis clavier, hors d'un champ de texte :

| Touche | Action |
| --- | --- |
| Espace | Lecture / pause |
| Flèche gauche / droite | Reculer / avancer de 5 s |
| Maj + flèche gauche / droite | Piste précédente / suivante |
| Flèche haut / bas | Volume |
| Ctrl + F | Recherche |

## Dépendances (Arch Linux)

```sh
sudo pacman -S --needed base-devel pkgconf cmake fontconfig freetype2 libxkbcommon wayland libx11 libxcb mesa alsa-lib dbus ttf-dejavu
```

Il faut aussi :

- [rustup](https://rustup.rs/) avec la toolchain stable (Rust 1.95 au minimum, exigé par Slint 1.19) ;
- un service Secret Service pour le trousseau : `gnome-keyring` ou `kwallet` ;
- `pipewire-alsa` (ou `pipewire` avec la couche ALSA) pour que la sortie son fonctionne sous Hyprland ;
- `libxkbcommon-x11` seulement si la session est X11. Sous Wayland, `libxkbcommon` suffit.

Si le rendu OpenGL échoue, le moteur logiciel reste disponible :

```sh
SLINT_BACKEND=winit-software loop
```

## Compilation et lancement

```sh
cargo build --release
cargo test
./target/release/loop
```

La configuration est écrite dans `~/.config/loop/config.toml` (ou `$XDG_CONFIG_HOME/loop/config.toml`), en mode `0600`. Elle contient l'adresse, le nom d'utilisateur, le volume et l'option de certificat. Jamais le mot de passe.

Les pochettes sont mises en cache dans `~/.cache/loop/covers`.

Pour un certificat auto-signé, cochez « Accepter un certificat non vérifié » sur l'écran de connexion. Le réglage est conservé.

## Serveur de démonstration

Sans Navidrome, un petit serveur Subsonic local suffit. Il n'écoute que sur `127.0.0.1`.

```sh
cargo run --release --bin loop-mock
# dans un autre terminal
cargo run --release --bin loop
```

Adresse `http://127.0.0.1:4533`, compte `demo` / `demo`. Le catalogue est une bibliothèque fictive (Clara Lune, Les Rives, Atlas Nord, Mina Sol, Orée) et les morceaux sont des fichiers WAV générés à la volée.

## Limites connues

- La lecture progressive démarre dès que les premiers échantillons sont décodés. Un saut au-delà de la zone déjà décodée attend la suite du fichier. Le flux n'est pas annoncé comme adressable, pour éviter qu'un démultiplexeur MP3 ne lise la fin avant le premier son. Certains fichiers dont l'en-tête est à la fin peuvent tout de même retarder le départ.
- La grille d'albums n'est pas virtualisée. Elle charge des pages de 60 albums.
- Pas de création ni d'édition de playlist, pas de téléchargement hors ligne, pas de radio ni de podcasts, pas de choix de transcodage : Loop demande le fichier d'origine.
- Le décodeur est Symphonia 0.5 (MP3, AAC, ALAC, FLAC, Ogg Vorbis, WAV). Opus n'est pas pris en charge par cette version.
- MPRIS a besoin d'un bus de session D-Bus. Sans bus, Loop affiche un avertissement et continue.
- Le trousseau a besoin d'un Secret Service. S'il est absent, la session reste ouverte mais le mot de passe n'est pas mémorisé.
- La recherche se lance avec Entrée.
- L'annulation d'un téléchargement attend le prochain bloc si le socket est bloqué en lecture.

## Tests

```sh
cargo test
cargo clippy --all-targets
```

Les tests couvrent le jeton d'authentification, l'analyse des réponses JSON (y compris le cas « un seul objet au lieu d'un tableau »), les droits du fichier de configuration, la lecture progressive d'un WAV partiel, et le serveur de démonstration.

Les captures d'écran de `docs/screenshots/` sont produites sans réseau ni carte son :

```sh
SLINT_BACKEND=winit-software xvfb-run -a cargo run -- --screenshots docs/screenshots
```
