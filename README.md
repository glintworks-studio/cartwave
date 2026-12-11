# Cartwave

**Cartwave** is a chiptune DAW, made by **Jeffrey Scott Frederick**, free and open source
(MIT OR Apache-2.0). You write music the way you would in a modern DAW, with an arrangement, a
piano roll, a mixer and a preset browser, and one switch, **Studio | NES**, lets you hear the song
exactly as a real NES plays it. The NES music file and cartridge it exports run the same sound
engine as the editor, so what you hear on the NES side is what the console plays.

![Cartwave's arrangement playing the example song: eight parts named by role (Melody, Harmony, Bass, Drums, Samples, Lead 2, Pad, Brass), each with its own named MIDI clips over 32 bars, the playhead at bar 15, and the Studio | NES + chip switch on the NES + chip side](docs/screens/product/arrangement-example-song-playing-100.png)

Cartwave is in development. There is no release yet: build it from source (below). What it is
for and where it is going: [VISION.md](VISION.md).

## What you can do

- **Start a song** on the new-project screen: just music, NES, or NES with an extra sound chip
  (the Famicom's VRC6); from a MIDI file; or open an example song. A new project starts with
  parts named by their role (Melody, Harmony, Bass, Drums, Samples), each on one of the console's
  voices, assigned automatically and changeable in the part's header. Each part takes its role's
  color.
- **Arrange** MIDI clips on the parts: draw, move a clip by its name strip, resize, split,
  duplicate, select time and loop it. The grid can follow the zoom (Adaptive).
- **Write notes** in the piano roll: draw, move, resize, set each note's volume, quantize. Drum
  rows are named by drum (Kick, Snare, Hat, ...). In both rulers, a click or drag in the bottom
  band moves the playhead.
- **Choose sounds** in the browser: search, click to hear, drag a preset onto a part. Every part
  is an instrument: **Chip Synth** (pulse, triangle, noise, VRC6 pulse and saw) or **DPCM
  Sampler**.
- **Mix** in the mixer (`Tab`): faders, pan, mute, solo and meters; automation in the
  arrangement.
- **Hear it on the NES.** **Studio** plays every part as written, with no limits; **NES** plays
  exactly what the console plays. The **fix list** names each difference in plain words and
  offers a fix you can listen to before you apply it; your original is kept.
- **Export** (`Ctrl`+`Shift`+`R`, or the export key in the top bar): an **audio file (WAV)** of
  the whole song, with stems if you want them; an **NES music file (NSF**, or NSFe with song names
  and lengths); an **NES cartridge (ROM)** for emulators and flash cartridges; a **MIDI file** of
  the notes as you wrote them.
- Undo and redo everything; save `.cartwave` projects (`.chipdaw` files from before the rename
  still open).

**Help ▸ Keyboard Shortcuts** in the app lists every key. The common ones: `Space` play / stop,
`Tab` mixer, `Shift`+`Tab` the clip's notes or its device, `Ctrl`+`Alt`+`B` browser, `B` draw
mode, `Ctrl`+`L` loop the selection, `Ctrl`+`Z` undo. On macOS, `Cmd` stands for `Ctrl` and
`Option` for `Alt`.

## Build and run

Requires a recent stable Rust toolchain (built with rustc 1.100). On Linux you also need
`pkg-config` and the development files for ALSA, fontconfig and FreeType (on Debian and Ubuntu:
`libasound2-dev libfontconfig1-dev libfreetype-dev`).

```sh
cargo run --release -p app                      # builds and runs target/release/cartwave(.exe)
cargo run --release -p app -- --size 1200x800   # initial logical window size
cargo run --release -p app -- song.cartwave     # opens a project
```

`cartwave --help` lists the options.

Vizia, the GUI toolkit, comes from a fork, pinned by commit in `[patch.crates-io]` in
`Cargo.toml`: [jeffreyfrederick/vizia](https://github.com/jeffreyfrederick/vizia) (tag 0.4.0 plus
focused fixes: performance, frame pacing, macOS color, input timing). The first build compiles
Skia through `skia-safe`, which downloads prebuilt binaries when they are available for your
target.

Layout:

- `crates/chip`: the emulator (NES 2A03 + VRC6) and sound driver (`no_std`, no dependencies).
- `crates/engine`: the real-time host (cpal output, lock-free queues, song snapshots).
- `crates/ui`: the library (views, theme, state, the checker and the exports).
- `crates/app`: the standalone window (the `cartwave` executable). `--render-demo DIR` renders the
  demo offline to WAV.

## Platforms

Cartwave runs on Windows and macOS, and builds and runs on Linux. Full Linux support (the last
platform details) is planned for 1.0, which ships on all three.

**Linux (x86_64):** `packaging/linux/build-appimage.sh` builds an AppImage,
`target/appimage/Cartwave-<version>-x86_64.AppImage` (it needs `rsvg-convert` for the icon sizes).
The AppImage runs on a desktop Linux with:

- glibc as new as the build machine's, or newer (the script prints the version);
- ALSA for sound, which PipeWire and PulseAudio serve through their ALSA plugins
  (`pipewire-alsa` or `alsa-plugins`);
- X11 or Wayland, OpenGL, fontconfig and FreeType.

Where FUSE isn't available (some containers), run it with `--appimage-extract-and-run`.

## macOS: why Cartwave isn't notarised by Apple (yet)

Cartwave is free and open source. On a Mac, an app only opens without warnings if its developer
pays Apple $99 every year for a developer membership and sends each release to Apple for
notarisation. There is no free route for an open-source project like ours: Apple's fee waiver
covers only nonprofits, schools and government bodies.

We don't think a yearly fee should stand between free software and the people who use it. So until
donations or sponsorship cover it, Cartwave's macOS builds are not notarised. Every build is made
in public, from this repository, by our automated builds, and you can build it yourself from
source.

**Opening it the first time (macOS 15 and later):**

1. Open Cartwave. macOS says it can't verify the developer; click **Done**.
2. Open **System Settings → Privacy & Security**, scroll to **Security**, and click **Open Anyway**
   next to Cartwave.
3. Confirm with your password. From then on it opens normally.

## Documents

- [VISION.md](VISION.md): what Cartwave is for, its model and its roadmap. It wins over every
  other document.
- [UX.md](UX.md): the build spec (menus, settings, behavior tables).
- [`docs/specs/studio-nes.md`](docs/specs/studio-nes.md): Studio | NES, parts by role and the fix
  list.
- [`docs/specs/phase-a-checker-export.md`](docs/specs/phase-a-checker-export.md): the hardware
  rules, the NSF and ROM export.
- [ENGINE.md](ENGINE.md): the chip engine (emulation, band-limiting, the real-time
  architecture). The listening pack is in [`docs/audio/`](docs/audio/), and the tuning table is in
  [`docs/tuning.md`](docs/tuning.md).
- [PRESETS.md](PRESETS.md): Chip Synth, the browser and the preset bank.
- [`docs/ASSETS.md`](docs/ASSETS.md): where every non-code file came from.

History: [FINDINGS.md](FINDINGS.md) (the GUI bake-off this repository started as),
[DESIGN.md](DESIGN.md) (the visual design, after the designer's prototype
[`docs/design/reference.png`](docs/design/reference.png)), [PERF.md](PERF.md) and
[PERF-macos.md](PERF-macos.md) (playback CPU and frame pacing), [PRODUCT.md](PRODUCT.md) (the
rundown of November 2026). Screenshots are in [`docs/screens/`](docs/screens/).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.

Third-party components keep their own licenses. The bundled fonts (Inter and JetBrains Mono)
are under the SIL Open Font License 1.1; see `assets/fonts/*-OFL.txt`. Some dependencies
(including Vizia's CSS stack) are MPL-2.0, which is file-level copyleft and compatible with
this license choice.
