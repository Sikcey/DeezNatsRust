# DeezNats Rust

DeezNats is an unofficial, lightweight Windows music player for Deezer, Spotify,
and YouTube Music. Built with Rust and Win32, it’s designed to keep RAM usage low
while offering music discovery, synced lyrics, and a customizable interface with
Acrylic and album-art backgrounds.

## Getting started

- For a Windows build, check [GitHub Releases](https://github.com/Sikcey/DeezNatsRust/releases).
- If you’re building from source, follow the [build guide](docs/BUILDING.md).

## Features

- Discover music with Flow and Style Mix. Spotify and YouTube Music also offer a
  searchable genre picker.
- Follow synchronized lyrics and configure global shortcuts.
- Customize the appearance with [themes](THEMES.md), artwork backgrounds, and
  acrylic effects. The interface supports English, Turkish, and Azerbaijani.
- Listen and control playback from a browser with [Connect Audio](docs/CONNECT-AUDIO.md).
  Available controls depend on the service.

## Screenshots

| Deezer For You | Deezer Flow |
| --- | --- |
| ![Deezer For You recommendations in DeezNats](docs/screenshots/deezer-for-you.png) | ![Deezer Flow track list in DeezNats](docs/screenshots/deezer-flow.png) |

## Music services

| Service | Playback and setup |
| --- | --- |
| Deezer | Uses a modified OpenDeezer engine. Supports in-app offline downloads, equalizer, ReplayGain, gapless playback, and crossfade. |
| Spotify | Plays through a paired Soloist device. See the [Spotify setup guide](docs/SPOTIFY.md). |
| YouTube Music | Uses YouTube Music recommendations for Flow and Style Mix. See the [YouTube Music setup guide](docs/YOUTUBE-MUSIC.md). |

Playback access and audio quality depend on your account. Offline downloads are
available for Deezer only and stay inside the app.

## App data

DeezNats stores its data in `%LOCALAPPDATA%\DeezNatsRust` by default. You can move
the data folder in Settings. Uninstalling removes the active data folder,
including offline downloads.

## License

DeezNats is licensed under [AGPL-3.0](LICENSE). The Deezer playback engine is
based on [OpenDeezer](https://github.com/Cycl0o0/OpenDeezer).

[Third-party notices](NOTICE.md) · [Contributing](CONTRIBUTING.md) ·
[Security reporting](SECURITY.md)
