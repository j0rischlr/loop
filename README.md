# Loop

<img width="1429" height="948" alt="image" src="https://github.com/user-attachments/assets/4e9cccd0-37b0-4a56-826b-e066f20ba860" />
<img width="1498" height="1024" alt="image" src="https://github.com/user-attachments/assets/c50c02db-7f9d-4eb0-8c75-3c23ec83f3ef" />
<img width="1498" height="1024" alt="image" src="https://github.com/user-attachments/assets/874ed2a8-3797-4612-8fb6-989d8f17738a" />




**Loop** est un client musical natif, rapide et léger pour **Navidrome** (API Subsonic), **Jellyfin** et vos **fichiers locaux**, écrit en Rust avec une interface Slint.

## Fonctionnalités

- **Multi-sources** : connectez-vous à **Navidrome**, **Jellyfin**, un **dossier local** (MP3, FLAC, M4A, AAC, ALAC, OGG, WAV, M3U) ou combinez-les dans une bibliothèque unifiée.
- **Streaming & lecture locale** : lecture audio progressive immédiate (distante ou locale `file://`).
- **Égaliseur audio 10 bandes** : filtres biquad en temps réel, 8 presets intégrés, courbe de réponse animée et analyseur de spectre FFT.
- **Bibliothèque complète** : Accueil (ajouts récents, titres récemment joués, découvertes), Albums, Artistes, Playlists, Genres, Favoris et Recherche.
- **Interface personnalisable** : thèmes sombre/clair, palette de couleurs d'accentuation et accentuation dynamique selon la pochette en cours.
- **Intégration bureau** : contrôles multimédia MPRIS (touches clavier et barre système) et stockage sécurisé du mot de passe dans le trousseau système.

## Installation (Linux)

### Prérequis
- **Rust / Cargo** ([rustup.rs](https://rustup.rs))
- Bibliothèques système de base : `alsa-lib`, `openssl`, `dbus`

### Étapes d'installation

1. Clonez le dépôt :
   ```bash
   git clone https://github.com/j0rischlr/loop.git
   cd loop
   ```
2. Lancez le script d'installation :
   ```bash
   ./install.sh
   ```

Le script compile l'application en mode release, installe le binaire dans `~/.local/bin/loop`, ajoute l'icône système et crée le raccourci dans votre menu d'applications.

## Utilisation

Lancez **Loop** depuis votre menu d'applications ou directement dans un terminal :

```bash
loop
```

## Désinstallation

```bash
rm -f ~/.local/bin/loop \
      ~/.local/share/applications/loop.desktop \
      ~/.local/share/icons/hicolor/scalable/apps/loop.svg
```
