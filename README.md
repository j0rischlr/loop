# Loop

<img width="1384" height="983" alt="image" src="https://github.com/user-attachments/assets/cfba19e9-78b6-47aa-9deb-410e24295217" />
<img width="1384" height="983" alt="image" src="https://github.com/user-attachments/assets/7c13bee5-1fa8-490c-adc2-e248bd7ba8eb" />
<img width="1384" height="983" alt="image" src="https://github.com/user-attachments/assets/d5f165d0-5c9a-4836-b191-9cf164e9ee9f" />
<img width="1384" height="983" alt="image" src="https://github.com/user-attachments/assets/9e0343e0-76e4-41c8-b2f9-cbc40cd904de" />





**Loop** est un client musical natif, rapide et léger pour **Navidrome** (API Subsonic), écrit en Rust avec une interface Slint.

## Fonctionnalités

- **Streaming progressif** : lecture audio immédiate dès les premiers octets reçus (MP3, AAC, ALAC, FLAC, etc.).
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
