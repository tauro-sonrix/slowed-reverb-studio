# Slowed Reverb Studio

Turn songs into slowed and reverb versions on Windows. Written in Rust, with its own installer.

**[Download for Windows](https://github.com/tauro-sonrix/slowed-reverb-studio/releases/latest/download/SlowedReverbStudio-Setup.exe)**

![Slowed Reverb Studio](docs/screenshot.png)

The installer isn't signed, so Windows SmartScreen may show a warning. Choose "More info", then "Run anyway".

## Features

- Opens MP3, WAV, FLAC, M4A, OGG, Opus and the audio of MP4 or WebM, by drag and drop
- Changes speed (0.5× to 1.5×) and reverb while the song plays
- Room size, reverb delay, bass, highs, pitch, stereo width and 8D movement
- Presets: Slowed + Reverb, Ultra Slowed, Daycore, Lo-Fi, Nightcore, 8D, plus your own
- Exports MP3 (up to 320 kbit/s) and WAV (16 or 24 bit), one song or the whole list
- 12 languages: German, English, Russian, Ukrainian, Polish, Spanish, Portuguese, French, Italian, Turkish, Japanese, Chinese

## Screenshots

| Nightcore, faster than the original | Several songs, exported in one go |
| --- | --- |
| ![Nightcore preset](docs/nightcore.png) | ![Song list](docs/song-list.png) |

The dashed line marks the original length. The echoes behind the waveform show the reverb.

![Installer](docs/installer.png)

## Build on Windows

Install Rust, the Visual Studio C++ build tools, CMake and Python, then run:

```
cargo build --release
python pack.py target\release\setup.exe target\release\SlowedReverbStudio.exe SlowedReverbStudio-Setup.exe
```

Python only packs the installer. The program doesn't need it.

GitHub Actions builds the installer on every push. Pushing a tag such as `v1.0.1` creates a release with the installer attached.

## Install without a window

```
SlowedReverbStudio-Setup.exe /S /D "D:\Programs\Slowed Reverb Studio"
```

## Code

| Path | Contents |
| --- | --- |
| `app/src/dsp.rs` | Speed, pitch, reverb and the other effects |
| `app/src/export.rs` | MP3 and WAV export |
| `app/src/main.rs` | Interface |
| `app/assets/texts.txt` | Translations, one line per text |
| `setup/` | Installer and uninstaller |

## Copyright

© 2026 [tauro_sonrix](https://t.me/tauro_sonrix) and [sorito_kun on YouTube](https://www.youtube.com/@sorito_kun). See [COPYRIGHT.md](COPYRIGHT.md).
