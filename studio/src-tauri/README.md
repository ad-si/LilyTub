# LilyTub Studio

A desktop app for writing [LilyPond](https://lilypond.org) scores: it
engraves the score as you type, with
[LilyTub](https://github.com/ad-si/LilyTub), a Rust implementation of the
LilyPond music engraver, and plays it. Built with [Tauri](https://tauri.app).

- Engraves as you type and shows errors and warnings in the editor.
  Clicking a note selects its source, and selecting source highlights its
  notes.
- Plays the score, with a cursor following the music.
- Saves the score as PDF or SVG, and its MIDI output as MIDI or WAV files.
- Opens and saves `.ly` files, and lists the recent ones in File → Open
  Recent. `\include`d files are found next to the score.

## Installation

Installers for macOS, Windows and Linux are attached to the
[GitHub releases](https://github.com/ad-si/LilyTub/releases).

With a Rust toolchain:

```sh
cargo install lilytub-studio
```

This installs the `lilytub-studio` binary (run it as
`lilytub-studio [SCORE.ly]`), not an app bundle, so on macOS it has no
Dock or Finder integration. On Linux, the build needs WebKitGTK and GTK's
development files first:

```sh
# Debian, Ubuntu
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev
# Fedora
sudo dnf install webkit2gtk4.1-devel gtk3-devel librsvg2-devel
```

Windows 10 and 11 come with the WebView2 runtime the app needs.

## License

GPL-3.0-or-later. See [the repository](https://github.com/ad-si/LilyTub)
for the authors and the notices of the code LilyTub derives from.
