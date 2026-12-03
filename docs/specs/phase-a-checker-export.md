# Phase A: the checker, hardware export and "editor = export"

*Spec draft for the CEO's sign-off · 2026-12-03 · Product (Marcus), with Research (Hannah) ·
branch `factory/vision-checker` · Nothing here is built yet, and nothing merges before sign-off.*

VISION.md ("The hardware target and the checker", "Editor = export", "Build roadmap") says
*what* and *why*. This page says exactly *how*, so each ticket can be built and checked on its
own. Where this page and VISION.md disagree, VISION.md wins and this page is wrong.

Sources: the NESdev wiki (linked per rule, read 2026-12-03), the creators research of
December 2026 (its links are given where used), and Cartwave's own code as it stands on `main`.

---

## 1. What phase A delivers

1. **The hardware target** (none · NES (2A03) · Famicom + VRC6) replaces the hardware profile,
   and **channels** replace locks.
2. **The checker:** the exact rules below, marks where the problem is, one report; **warn by
   default**, **strict export refuses**.
3. **Migration:** every old project opens with its locks turned into channels, and **renders
   to the same hashes** as before.
4. **Our own 6502 sound engine**, running in **our own 6502 core** inside the emulator, plays
   every track that is on a hardware channel ("editor = export").
5. **Hardware export:** NSF, NSFe and an NES ROM, for the 2A03 and the VRC6.
6. **The proof** that the editor's hardware render is the export: bit for bit in our
   emulator, within a stated tolerance in NSFPlay.

Not in phase A: PAL and Dendy (§3.7), the other Famicom expansions (phase C), engine data for
homebrew games as a separate export (see open question 5), FamiStudio / FamiTracker export
(phase C), bankswitched NSFs (§5.1).

---

## 2. The model: target, channels, studio tracks

| Today (`main`) | Phase A |
|---|---|
| `Profile` / `SoundChip` (`StudioOnly`, `Base2A03`, `WithVrc6`) | `Target` (`None`, `Nes2A03`, `FamicomVrc6`); same three values |
| `Lane.lock: Option<usize>` (the console channel, 0..8) | `Lane.channel: Option<usize>`: the channel the track plays on; `None` = a studio track |
| `Lane.before_lock` (fader and pan saved at lock time) | removed (never heard; see §4) |
| 🔒 on the track header, the dimmed device, "Reset and lock", Unlock, the ask-first dialogs (UX.md M4, M7, P3) | gone; the checker's marks and its report |
| Fader and pan pinned on locked tracks | fader and pan work on every track (rule K-08) |
| Channel budget, Fit to hardware, the Main track | kept |

**Lock Envelopes** (the Ableton-style option that stops time commands moving automation,
`lock_envelopes`) is not a hardware lock and stays.

**Where a track plays.** Under a target, a track **plays on the console** (our 6502 engine in
the emulator, through the console's shared non-linear mixer) when it has a channel and no
*studio feature* (rules marked **S** below). Otherwise it **plays as a studio track** (its own
chip instance, normal mixer and effects), and the checker says why. This is what an unlock did
before ("sounds the same, with polyphony and effects"), without the lock.

**Channel assignment.** A new track under a target takes the first free channel of its voice
type; the track header's channel menu changes it (P1, P2, … or *Studio*). Two tracks never share
a channel: the second gets none, and the checker marks it (C-02).

**The checker is the list of differences.** Every mark is something the editor plays that the
hardware export won't play the same way. When the report is empty, what you hear is the export,
and §7 proves it.

---

## 3. The checker's rules

**Severity.** **Mark**: the export differs from what you hear (warned; a strict export refuses).
**Info**: the hardware really does this, maybe oddly; shown once in the report for knowledge,
never a warning and never a refusal. *A rule the hardware doesn't have is a bug*: creators
object to wrong limits most (Dn-FamiTracker
[#300](https://github.com/Dn-Programming-Core-Management/Dn-FamiTracker/issues/300) asks to remove
a VRC6 restriction new cartridges make wrong). **S** marks a *studio feature*: the track plays as a
studio track in the editor while it has one (§2).

Every rule has a test that builds the smallest project breaking it and checks the mark, and a
test of the nearest legal case that checks there is none.

### 3.1 Channels and the target

| ID | Rule | Sev. | Source |
|---|---|---|---|
| C-01 | **NES (2A03):** Pulse 1, Pulse 2, Triangle, Noise, DMC (one each). **Famicom + VRC6:** the 2A03's five plus VRC6 Pulse 1, VRC6 Pulse 2, Saw. A track whose voice type the target lacks (a Saw under NES) has no channel. | Mark | [APU](https://www.nesdev.org/wiki/APU), [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) |
| C-02 | More tracks of a voice type than the target has channels: the extra tracks have no channel (the budget turns red). | Mark | as C-01 |
| C-03 | A studio track (channel *Studio*) under a target: heard in the editor, not in the hardware export. | Mark | — |
| C-04 | One expansion per project (VISION.md): a real cartridge carries one mapper. Phase A has one expansion, so this can only fire on an old file over budget. | Mark | [VRC6](https://www.nesdev.org/wiki/VRC6) |

### 3.2 Notes and pitch

| ID | Rule | Sev. | Source |
|---|---|---|---|
| N-01 | **One note at a time per channel.** Overlapping notes or a chord on a channel (also a MIDI effect's chord). Fit: the last note wins. | Mark (S) | [APU](https://www.nesdev.org/wiki/APU) |
| N-02 | **2A03 pulse range:** period t = 8..$7FF, f = CPU / (16 (t + 1)). Below 8 the channel is silenced. MIDI A1 (33) to G9 (127) at A4 = 440 Hz. A note outside has no period. Fit: by octaves. | Mark | [APU Pulse](https://www.nesdev.org/wiki/APU_Pulse), [APU Sweep](https://www.nesdev.org/wiki/APU_Sweep) ("t < 8 … silences") |
| N-03 | **Triangle range:** t = 0..$7FF, f = CPU / (32 (t + 1)): MIDI A0 (21) to G9. | Mark outside | [APU Triangle](https://www.nesdev.org/wiki/APU_Triangle) |
| N-04 | Triangle periods 0 and 1 are ultrasonic (55.9 and 28 kHz) and come out as a constant level near half, with a pop at the change. The hardware does this; some games used it to silence the channel. | Info | [APU Triangle](https://www.nesdev.org/wiki/APU_Triangle) |
| N-05 | **VRC6 pulse:** 12-bit t = 0..$FFF, f = CPU / (16 (t + 1)): MIDI A0 (21) up. **Saw:** f = CPU / (14 (t + 1)): MIDI C1 (24) up. | Mark outside | [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) |
| N-06 | **Pitch is the period table's:** equal temperament is rounded to the nearest period (`chip::pitch`); the tuning error is shown, never marked. Detune and fine pitch beyond the period are studio features. | Info / Mark (S) for Detune | `crates/chip/src/pitch.rs` |
| N-07 | **Noise** has 16 periods and two modes (32,767 steps; or 93 or 31 steps, depending on the shift register when the mode is set). Notes map to the 16 indices (`noise_index_for`). Nothing to mark. | Info | [APU Noise](https://www.nesdev.org/wiki/APU_Noise) |
| N-08 | A DPCM note with no sample assigned. Fit: removed. | Mark | UX.md M7 |

### 3.3 Controls

| ID | Rule | Sev. | Source |
|---|---|---|---|
| K-01 | **2A03 pulse duty:** 4 values (12.5, 25, 50, 75 %). **VRC6 pulse duty:** 8 values (1/16 to 8/16) plus the mode bit (constant output at volume V). The editor's dials have exactly these. Pulse-width drift is a studio feature. | Info / Mark (S) for drift | [APU Pulse](https://www.nesdev.org/wiki/APU_Pulse), [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) |
| K-02 | **Volume** is 4-bit (0–15) on the pulses, noise and VRC6 pulses. **The triangle has no volume** ("only either cycling or suspended"); DMC has the 7-bit output level only. A per-note volume on the triangle is not heard in the editor either, so it is info, not a mark. | Info | [APU Triangle](https://www.nesdev.org/wiki/APU_Triangle), [APU DMC](https://www.nesdev.org/wiki/APU_DMC) |
| K-03 | **The hardware envelope and length counter** ($4000/$400C bits 4–5) are the editor's Envelope control: hardware. | Info | [APU Envelope](https://www.nesdev.org/wiki/APU_Envelope) |
| K-04 | **Sweep:** a target period above $7FF silences the pulse **even with the sweep disabled**, so the engine keeps the negate flag set ($08) when the sweep is off; Pulse 1 negates by ones' complement, Pulse 2 by two's complement. The emulator models both; nothing to mark. | Info | [APU Sweep](https://www.nesdev.org/wiki/APU_Sweep) |
| K-05 | **Saw accumulator rate** is 6-bit (0–63); above 42 the accumulator wraps and the saw distorts. That is the hardware's sound, so it is never an error. | Info | [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) |
| K-06 | **Studio-only controls:** Unison, Detune, pulse-width drift, Voices above 1. | Mark (S) | VISION.md "Instruments" |
| K-07 | **Audio effects** on a track (Compressor, Limiter, Delay, Reverb; the real chip has none). | Mark (S) | VISION.md "The device chain" |
| K-08 | **Fader not at 0 dB** on a console track: the editor applies it as that channel's gain before the console's mixer (as `tracks.rs` does now for locked tracks, pinned at 0 dB); the export plays the channel at full level. **Pan not centred:** the console is mono. | Fader: Mark. Pan: Mark (S) | [APU Mixer](https://www.nesdev.org/wiki/APU_Mixer) |
| K-09 | **Automation** on a console track is quantised to the register's steps and applied on the frame tick (VISION.md "Automation"): hardware. Smooth fader automation falls under K-08. | Info | — |
| K-10 | **The Main track** (gain, devices) and **the output filter** come after the chip mix; the hardware export bypasses both by design. Listed in the report; never makes a strict export refuse. | Info | VISION.md "Export" |

### 3.4 DPCM

| ID | Rule | Sev. | Source |
|---|---|---|---|
| D-01 | **Rates:** 16, the NTSC table (CPU cycles per bit): 428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54. The editor offers exactly these. | Info | [APU DMC](https://www.nesdev.org/wiki/APU_DMC) |
| D-02 | **Address:** $C000 + A × 64 (A = 0..255): every sample starts on a 64-byte boundary from $C000 to $FFC0. **Length:** L × 16 + 1 bytes, at most **4,081**. The editor's sample ROM is this window today (`dmc.rs`: `ROM_BASE` $C000, 16 KB; `samples.rs`: `MAX_SAMPLE_BYTES` 4,081). | Mark if a sample breaks it | [APU DMC](https://www.nesdev.org/wiki/APU_DMC) |
| D-03 | **The export's layout:** the samples share $C000–$FFFF with whatever of the engine and song doesn't fit below $C000, and a ROM's vectors take $FFFA–$FFFF. If samples + engine + song don't fit the export (§5), mark with the bytes over. | Mark | [APU DMC](https://www.nesdev.org/wiki/APU_DMC), [CPU memory map](https://www.nesdev.org/wiki/CPU_memory_map) |
| D-04 | **A sample's address wraps past $FFFF to $8000**, not $C000: the exporter never places a sample across $FFFF. | Info (exporter rule) | [APU DMC](https://www.nesdev.org/wiki/APU_DMC) |
| D-05 | **DMC DMA halts the CPU 1–4 cycles per sample byte:** counted in the engine's CPU time (S-03). | Info | [APU DMC](https://www.nesdev.org/wiki/APU_DMC), [DMA](https://www.nesdev.org/wiki/DMA) |
| D-06 | **Output level** ($4011) is 7-bit (0–127); playback moves it in steps of 2. The start level (64) is the editor's. | Info | [APU DMC](https://www.nesdev.org/wiki/APU_DMC) |

### 3.5 Size and CPU (per export)

| ID | Rule | Sev. | Source |
|---|---|---|---|
| S-01 | **NSF (phase A: not bankswitched):** engine + song data + samples in $8000–$FFFF (32 KB), samples at $C000 or above (D-02). Over: mark with the bytes over. | Mark | [NSF](https://www.nesdev.org/wiki/NSF) |
| S-02 | **ROM:** the layout of §5.3 (NROM-256: 32 KB less the player shell and vectors; VRC6: §5.3). Over: mark. | Mark | [NROM](https://www.nesdev.org/wiki/NROM), [VRC6](https://www.nesdev.org/wiki/VRC6) |
| S-03 | **CPU per frame:** the engine's measured cost on every frame of the song (in our 6502 core, with DMC stalls) must end before the next frame: **29,780 cycles** (NTSC). The report shows the average and the peak against the engine budget (§6.3); only the hard limit is a mark. | Mark over the limit; budget: Info | [Cycle reference chart](https://www.nesdev.org/wiki/Cycle_reference_chart) |

### 3.6 Timing

| ID | Rule | Sev. | Source |
|---|---|---|---|
| T-01 | **NTSC:** CPU 1.789773 MHz (21.477272 MHz ÷ 12), a frame every 29,780.5 cycles = **60.0988 Hz**, which is the editor's frame tick today (`chip::tables`). The NSF's play speed is $40FF (16,639 µs ≈ 60.099 Hz). | Info | [Cycle reference chart](https://www.nesdev.org/wiki/Cycle_reference_chart), [NSF](https://www.nesdev.org/wiki/NSF) |
| T-02 | Notes and parameter changes on console tracks land on frame ticks: the hardware's own resolution (VISION.md "Time signatures"). | Info | — |
| T-03 | Tempo, tempo automation and time signatures are never marked: drivers change tempo freely and hardware has no meter. | — | VISION.md |

### 3.7 Region (PAL)

Phase A is **NTSC only**: the emulator runs the NTSC clock and tables. A PAL target later
needs the PAL CPU clock (1.662607 MHz), the PAL noise and DMC tables
([APU Noise](https://www.nesdev.org/wiki/APU_Noise), [APU DMC](https://www.nesdev.org/wiki/APU_DMC)),
its own period tables and 50 Hz frames. **No rule will tie the VRC6 to NTSC**: the original
cartridges were Famicom-only, but new cartridges run it on PAL consoles (Dn-FT #300 above). See
open question 3.

### 3.8 Hardware facts the report states once

- **VRC6 audio is heard on a Famicom.** The NES has no expansion-audio path without a
  modification: the cartridge audio pins exist only on the Famicom's 60-pin connector; the
  ROM export says so ([Cartridge connector](https://www.nesdev.org/wiki/Cartridge_connector)).
- **The VRC6's level against the 2A03** varies by cartridge and console; the emulator uses one
  mix (IDEAS.md: calibrate from a real recording). It is not a checker rule.

---

## 4. Migration: locks to target and channels, bit-identical audio

**What changes in the file.** Format **v12** (from v10/v11): `profile` becomes `target` (same
values), each lane's `lock` becomes `channel` (same channel index), `before_lock` is dropped.
Every older version (v1–v11, `.chipdaw` and `.cartwave`) still opens; saving writes v12. Older
builds can't open v12: a one-way door.

| Old | New | Heard the same because |
|---|---|---|
| Profile NES / Famicom + VRC6 | Target NES / Famicom + VRC6 | same chip set |
| Profile None | Target None | no console |
| Locked track on channel c | Track with `channel = c` | it has no studio feature (locks forbade them), so it still plays on the console, on channel c |
| Its pinned fader (0 dB) and pan (centre) | the same values, now movable | unchanged values |
| `before_lock` (fader and pan before locking) | dropped, listed in the open report | it was never heard while locked; restoring it would change the sound |
| A studio track in a profile project | Channel *Studio* (C-03 marks it) | still a studio track |

**How it is proven (the hashes).** The corpus tool (`crates/ui/examples/corpus_hashes.rs`)
prints, per project, the render hash, the export hash and the **console hash** (the export
with every studio track muted). The gate:

1. On `main`, hash the whole corpus (every project in `docs/songs`, the examples' projects and
   the corpus list the factory already uses for "corpus unchanged").
2. On the migration branch, open each old file, render, hash: **all three hashes equal**,
   project by project.
3. Save each as v12, reopen, hash again: equal.
4. A test per old version (v1…v11 fixtures) does the same in `cargo test`.

**One honest limit (open question 1).** Steps 1–4 prove the *model* change is bit-identical,
with today's Rust driver still writing the registers. When console playback moves to the 6502
engine (§6), the engine writes the **same register values on the same frames** (proven per
frame, below), but each write lands at the CPU cycle the 6502 makes it, a few hundred cycles
into the frame, as on hardware, where the Rust driver applies all of a frame's writes at the
frame tick. Samples near a write move by up to that much (≈ 0.1–0.5 ms). So:

- **Proven bit for bit:** the migration (hashes) and the engine's per-frame register writes
  against the Rust driver's (a write log per frame: register, value, order), for every corpus
  project.
- **Measured, not bit-identical:** the audio after the switch: the write-time offsets per frame
  and the per-frame level difference, reported, with Mika listening to the corpus A/B.
- The CEO decides whether that counts as "sounds exactly the same", then the corpus hashes are
  re-based once, on the switch commit.

---

## 5. Hardware export: NSF, NSFe and the NES ROM

All three contain **the engine (§6) and the song data compiled from the project**; nothing else
of anyone's. *Warn* exports what the hardware plays and lists every mark; *Strict* refuses while
any mark remains (K-10 and info rules never count).

### 5.1 NSF

Per [NSF](https://www.nesdev.org/wiki/NSF):
- Header `NESM` $1A, **version 1**; total songs (1 per project in phase A; more with open
  question 4's song list), starting song 1; load, init and play addresses in $8000–$FFFF; name,
  artist, copyright (32 bytes each, truncated, ASCII; the project's name and author); NTSC
  speed **$40FF**; PAL/NTSC flags **0** (NTSC); expansion flags **bit 0** for VRC6, else 0;
  bankswitch bytes all zero (not bankswitched: S-01).
- INIT takes the song in A and the region in X and ends with RTS; PLAY runs once per frame and
  returns. The engine respects the NSF rules: it never sets the stack pointer, never writes
  $8000–$FFFF, avoids CLI/SEI/BRK, keeps $4017 bit 6 and $4010 bit 7 as the page says, and
  doesn't fill the vectors.
- Bankswitched NSFs (4 KB banks via $5FF8–$5FFF) are left for later: phase A's limit is S-01.
  FamiStudio documents its own limit as "approximately 28KB minus the size of the DPCM
  samples" ([export docs](https://famistudio.org/doc/export/)); ours is computed exactly and
  shown before export.

### 5.2 NSFe

Per [NSFe](https://www.nesdev.org/wiki/NSFe): `NSFE`, then chunks **INFO** (addresses, region,
expansion, song count, start), **DATA**, **NEND**, plus **tlbl** (track names), **time** (the
loop's length in ms) and **fade**, **auth** (title, artist, copyright, and an empty "ripper": nothing was ripped). Players listed there: NSFPlay, Game Emu Player, Mesen,
VLC and others. FamiStudio offers the same pair for the same reason (NSFe "adds support for
per-track names and durations", [export docs](https://famistudio.org/doc/export/)).

### 5.3 The NES ROM

- **Header:** NES 2.0 (backward compatible with iNES) ([NES 2.0](https://www.nesdev.org/wiki/NES_2.0)).
- **2A03: mapper 0, NROM-256** ([NROM](https://www.nesdev.org/wiki/NROM)): 32 KB PRG, 8 KB CHR.
  No bankswitching, so the layout is the NSF's plus a small **player shell** (reset, NMI that
  calls PLAY, a title screen with the song and artist, a play/stop button), and the vectors.
  The simplest board every flash cartridge and emulator supports. (FamiStudio uses MMC3,
  mapper 4, for no-expansion ROMs, [export docs](https://famistudio.org/doc/export/), which
  allows larger songs: open question 4.)
- **VRC6: mapper 24 (VRC6a)** ([VRC6](https://www.nesdev.org/wiki/VRC6)), the variant whose
  audio registers are $9000–$9002, $A000–$A002, $B000–$B002 as the
  [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) page lists them (mapper 26 swaps A0 and
  A1). Layout: 16 KB switchable at $8000, 8 KB switchable at $C000, 8 KB fixed at $E000; phase A
  maps one fixed set of banks (32 KB, like NROM) so the song layout is the NSF's. The shell
  writes $9003 = $00 at start, as the original games do. FamiStudio also uses mapper 24 for
  VRC6 ROMs.
- **The shell's graphics** (a font, a frame) are our own, drawn for Cartwave, with an ASSETS.md
  entry. The ROM is checked in an emulator and on a flash cartridge (needs:eyes, needs:ear).
- One song per ROM in phase A. Multi-song ROMs come with open question 4.

---

## 6. The 6502 sound engine

### 6.1 Scope

**Everything the editor's console path does today**, so a migrated project plays identically
(per frame, §4): per channel, notes on frame ticks with note-off and release; per-note volume;
instrument macros (volume, arpeggio, pitch, duty: up to 64 steps with loop and release,
`chip::instrument`); vibrato; arpeggio speed; the hardware envelope and sweep; noise mode and
period; DPCM sample, rate, loop and start level; VRC6 duty (8 + mode), volume, saw rate;
frame-tick automation (quantised values); the song's loop.

**Not in the 6502:** tempo math and song position. The compiler (Rust, on the UI thread) turns
the arrangement into **events per frame**, using exactly the driver's own tick arithmetic
(`chip::player`, `chip::tempo`), so tempo and tempo automation cost nothing on the console and
can't drift from the editor.

**Song data:** per channel, a stream of frame-delta events (note with instrument, release,
volume, parameter change, automation value, wait, loop), with repeated clips stored once and
called. Period tables: 2A03 pulse/triangle and VRC6 pulse/saw, NTSC.

**Seeking in the editor:** the compiler also emits a state snapshot (engine RAM and APU
registers) every 4 bars, so playback can start anywhere by loading the nearest snapshot and
running the engine forward silently.

**Considered and rejected:** compiling the song to a raw register-write stream (VGM-like) for
a trivial player. It would match trivially, but costs far more ROM per minute of music, gives
homebrew developers nothing they can reuse, and isn't what NESdev compares engines on.

**How it is written:** 6502 assembly in the repository (`crates/chip/engine6502/`), assembled
with **ca65** (cc65, zlib licence) as a developer tool; the assembled binary and its listing are
committed, so a normal build needs no assembler, and a check reassembles it and compares
bytes where ca65 is installed. Written from the NESdev APU documentation and Cartwave's own
driver, never from another engine's source (VISION.md: "Editor = export").

### 6.2 Our 6502 core

The emulator has the APU and VRC6 today but no CPU. Phase A adds a **clean-room 6502 core**
(official opcodes only; an unofficial opcode stops with an error, since we only run our own
code): cycle-exact, including page-crossing and branch penalties and DMC DMA stalls (D-05),
from the NESdev [CPU](https://www.nesdev.org/wiki/CPU) pages. It is tested per instruction
against a public single-step test set kept outside the repository as an oracle (licence checked
before use), as the authenticity method does for audio cores. Cost on the audio thread: about
1.8 million emulated cycles per second at most; budgeted in PERF.md before it ships.

### 6.3 Size and CPU budget, against NESdev's engines

What NESdev publishes (ROM bytes; RAM as zero page / other; CPU cycles per frame):

| Engine | ROM | RAM | CPU per frame | Source |
|---|---|---|---|---|
| FamiTone2 | 1,636 | 3 / 186 | — | [Audio drivers](https://www.nesdev.org/wiki/Audio_drivers) |
| Pently | 1,918 (1,283 for FamiTone2's features) | 32 / 112 | avg 825, peak 2,649 | [Audio drivers](https://www.nesdev.org/wiki/Audio_drivers), [benchmark](https://archive.nes.science/nesdev-forums/f6/t13580.xhtml) |
| GGSound | 3,048 (marked out of date) | 66 / 168 | avg 1,577, peak 5,361 | same |
| Sabre | 1,749 | 42 / 121 | — | [Audio drivers](https://www.nesdev.org/wiki/Audio_drivers) |
| Lizard | 2,152 | 22 / 105 | ~1,800 | same |
| Penguin | — | 12 / 86 | constant 790 | same |
| FamiTracker NSF driver | — | — | avg 1,464, peak 5,561 | [benchmark](https://archive.nes.science/nesdev-forums/f6/t13580.xhtml) |
| FamiStudio engine | grows with features (tables not in text) | 7 bytes ZP temporaries | — | [sound engine docs](https://famistudio.org/doc/soundengine/) |

The benchmark is from 2015 (one test song per engine); a NESdev regular puts most games'
drivers at "the 1000-2000 cycle range" (same thread). FamiStudio makes every costly feature
switchable ([README](https://raw.githubusercontent.com/BleuBleu/FamiStudio/master/README.md));
so do we: the compiler leaves out any engine feature the song doesn't use.

**Our budget (to sign off; measured per song and shown in the report):**

| | 2A03 song | + VRC6 |
|---|---|---|
| Engine code with every feature | ≤ 2,500 bytes | ≤ 3,200 bytes |
| RAM | ≤ 16 zero page, ≤ 160 other | ≤ 16, ≤ 200 |
| CPU per frame, average | ≤ 1,500 cycles | ≤ 2,000 |
| CPU per frame, peak | ≤ 3,000 cycles | ≤ 4,000 |

That is in the range of the engines above with every feature on, and inside "the 1000-2000
cycle range" on average. The hard limit (S-03) is the frame; the budget is a target the engine
ticket must meet on the corpus, or report why.

---

## 7. How "editor = export" is tested

Two comparisons, because they can promise different things:

**1. Bit for bit, in our emulator (a gate on every build).** For every corpus project and a set
of rule-by-rule fixtures:
- render the project through the editor's hardware path (offline, the golden-render loop);
- export the NSF, then **load the NSF file's bytes** into a minimal NSF player in our emulator
  (load, INIT, PLAY at the header's speed) and render it;
- the two sample buffers must have **the same hash**. Same for the ROM: run it with an NMI at
  the frame rate and compare the APU write log (register, value, cycle) with the editor's.

This proves the file is what the editor plays: same code, same data, same console.

**2. Against NSFPlay, to a tolerance (a release check, on one machine).** NSFPlay is the
reference player creators use; it is an *external oracle*, never part of the build. Its
command-line tools can render to WAV ([repo](https://github.com/bbbradsmith/nsfplay)); the
exact usage is the ticket's first step.

**Bit for bit against NSFPlay is impossible in principle, so we don't claim it:** NSFPlay has
its own APU model, mixer, filters and resampling; ours is band-limited synthesis with our own
output filter. Two correct emulators of the same register writes never agree to the sample. What
*can* differ in a way a creator would hear is a wrong note, a wrong time, a wrong volume step or
duty, a missing sample: each shows up at the frame level. So the tolerance is stated per frame
(16.6 ms), after aligning the two renders by cross-correlation, at 48 kHz, with NSFPlay's
filters set as near ours as it allows:

- **every note starts on the same frame** (onset detection on each channel's solo render);
- **pitch per note within ±1 cent** (both run the same period values; anything more is a bug);
- **level per frame within ±1.0 dB** on frames above −40 dBFS, per channel solo, and **±1.5 dB**
  on the full mix (the non-linear mixer and the VRC6 level, §3.8, are where emulators differ);
- the null residual is reported, not gated.

A miss on any of these is a bug in our engine, our exporter or our emulator until shown
otherwise. These numbers are a proposal (open question 1 covers the CEO's view of "exactly").

---

## 8. Tickets (phase A, in the factory's Inbox)

Filed in the internal tracker (the internal factory process), **Inbox, not Ready**: they wait
for the CEO's sign-off of VISION.md and this spec on this branch. The order is the build order;
T44, T46 and T52 can run alongside the others.

| Ticket | What | Door | Spec |
|---|---|---|---|
| T43 | The hardware target and channels replace profiles and locks (format v12, bit-identical migration) | one-way | §2, §4 |
| T44 | The checker: exact 2A03 and VRC6 rules, one report | two-way | §3 |
| T45 | Checker marks and report in the app; locks, "Reset and lock" and pinned faders removed | one-way | §2, §3 |
| T46 | A clean-room 6502 core in the emulator | two-way | §6.2 |
| T47 | Our 6502 sound engine for the 2A03, and the song compiler | two-way | §6.1, §6.3 |
| T48 | VRC6 in the 6502 sound engine | two-way | §6 |
| T49 | Editor = export: console tracks play through our 6502 engine | one-way | §4, §6, §7 |
| T50 | NSF and NSFe export (Warn and Strict) | two-way | §5.1, §5.2 |
| T51 | NES ROM export: NROM for the 2A03, mapper 24 for the VRC6 | two-way | §5.3 |
| T52 | The editor = export gate: the exported NSF renders bit for bit like the editor | two-way | §7 part 1 |
| T53 | NSFPlay comparison to a stated tolerance (release check) | two-way | §7 part 2 |

---

## 9. Open questions for the CEO

1. **"Sounds exactly the same" after the engine switch.** The migration is bit-identical
   (§4). When console playback moves to the 6502 engine, the register writes are identical per
   frame but land at the cycle the 6502 makes them, as on hardware: samples move by up to
   ≈ 0.5 ms. Accept that (with Mika's A/B listening and the measured report), and re-base the
   corpus hashes once? *Recommendation: yes; the alternative is giving up "editor = export".*
2. **Fader on a console track.** Proposed: the fader works and is heard in the editor; the
   checker marks it (K-08) because the console has no fader; the export plays at 0 dB. Pan
   makes the track a studio track (mono console). *Recommendation: yes.*
3. **PAL.** Phase A is NTSC only (the emulator is NTSC). PAL (and Dendy) as a target option
   in a later phase, with no rule tying the VRC6 to NTSC? *Recommendation: yes, phase C.*
4. **Size and songs.** Phase A: one song per file, not bankswitched (32 KB with samples),
   NROM for 2A03 ROMs. Bankswitched NSFs, multi-song NSFs/ROMs and a larger ROM mapper
   (MMC3, as FamiStudio) later? *Recommendation: yes, after phase A, if songs hit the limit.*
5. **Engine data for homebrew games** (the research's proposal 2: the engine and the song as
   ca65/NESASM/ASM6 source for a game). The engine will be open source and documented, so it is
   cheap to add after phase A; it is not in the CEO's phase list. Add it to phase B?
