# The output path on Windows, measured through the M2's loopback (T11)

2026-12-02. A Windows 11 machine, the MOTU M2 (the reference output device) on its own
WASAPI driver; Cartwave's engine through cpal 0.18.2 (shared mode). Instrument:
`crates/engine/examples/loopback_check.rs`. The WAVs stay out of git; the numbers below are
the tool's output, copied.

## How the M2 shows on Windows

Four endpoints: `Out 1-2` (output), `In 1-2`, `Loopback` and `Loopback Mix` (captures). Its
outputs and inputs share one clock.

- **`Loopback`** carries exactly what the computer plays to Out 1-2: the left tone was only on
  input 1 and the right only on input 2 (the other tone at -351 dBFS). **This is the endpoint used.**
- `Loopback Mix` is the monitor mix: the playback 9 dB down, with a trace of the inputs
  (-153 dBFS). Not used.
- No cable: the loopback is digital, inside the interface.

## The device's rate

- The M2 normally runs at **48 kHz** (every endpoint's default format: 24-bit PCM, 48 kHz).
- Opening a stream at 44.1 kHz doesn't move the clock in shared mode, unlike CoreAudio
  (`set-rate`: "48000 Hz -> 48000 Hz (asked 44100)"). On Windows the rate is the endpoint's
  default format. **`at-rate` sets it** (2026-12-03), the way the Sound control panel's
  Advanced tab does, then sets it back and checks it from two sources (the stored format and
  the rate cpal is offered).
- **The M2's four endpoints share a clock.** Setting `Out 1-2` to 44.1 kHz moved `In 1-2`,
  `Loopback` and `Loopback Mix` with it within a second. Setting it back alone did *not* move
  them back: they stayed at 44.1 kHz until each was set to 48 kHz. List every endpoint.
- **On Windows the fallback in `rate.rs` never comes into play, now measured.** With the M2 at
  44.1 kHz the engine asked for 48 kHz got a 48 kHz stream (`ask`: "stream 48000 Hz, measured
  47923 frames/s ... device now 44100 Hz"), and Windows converts 48 → 44.1. cpal opens WASAPI
  outputs with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`, so the first attempt at the wanted rate
  succeeds. The status bar reports the stream's rate (48 kHz), not the device's.

## At 48 kHz (the M2 at 48 kHz, the engine asked for 48 kHz)

**The stream opens at the device's rate:** `stream: 48000 Hz, "Out 1-2 (MOTU M Series) ·
48000 Hz · 2 ch · requested default"`. The device was at 48000 before and after. Callbacks
were 512..1126 frames, with 0 underruns and 0 overloads.

### The onset song (`song`, through `Engine`)

A held A3, then 8 short notes at uneven times up to 19 s (the tests' `STARTS`), 20 s.

| | studio track | console pulse |
|---|---|---|
| engine's copy = offline render (1126-frame buffers), bit for bit, 20 s | true | true |
| recording vs engine's copy: gain | -3.010485 dB | -3.010485 dB |
| residual with that gain taken off: rms / peak | -154.5 / -144.0 dBFS | -154.5 / -144.0 dBFS |
| drift (best lag, first vs last 8192 frames) | 0 frames over 19.1 s | 0 frames over 19.1 s |
| clipped samples | 0 | 0 |
| held A3, recording | 220.198 Hz | 220.198 Hz |
| vs the 48 kHz render / the chip's pitch | +0.000 / -0.003 cents | +0.000 / -0.003 cents |
| onsets found | 9 of 9 | 9 of 9 |
| onset error vs the render, worst | 0.000 samples | 0.000 samples |
| callback of frame 0 → its capture at the loopback | 32.54 ms | 33.53 ms |

- **Expected times:** at 48 kHz the scale factor is 1, so the expected onsets are the 48 kHz
  offline render's. Measured onsets (s, kernel delay off): 0, 4.25980, 5.10847, 6.25636,
  9.01858, 12.01360, 15.10854, 17.37139, 19.00219. These are the nominal note times moved
  onto the 60 Hz frame tick.
- **The tolerance I can measure:** the interpolated half-height crossing, printed to 0.001
  sample (21 ns). The recording is the engine's copy × 0.7071 with 24-bit rounding, and the
  level of that rounding (-154 dBFS) moves a crossing of a -19 dBFS edge by far less than
  0.001 sample. So the bound is the printing, ±0.0005 sample. This compares onsets with the
  engine's own render; the time from callback to sound (32.5 to 33.5 ms) is less certain.
  That figure is an upper bound on output latency: it includes the capture endpoint's
  buffering, since cpal reports 0 ms input latency on WASAPI. It varies by about 1 ms between
  runs.
- **Gain:** -3.0105 dB is 1/√2 to 0.0002 dB, on both channels, steady across runs. **Its
  cause is the Windows volume of `Out 1-2`** (read 2026-12-03 with `formats`): master
  -3.0105 dB (slider 0.82), both channels -3.0105 dB, not muted. The endpoint reports no
  hardware volume (support mask 0), so the audio engine scales the samples. The capture
  endpoints read 0 dB. It is not a pan law: `file` and `tones` write to the device without the
  engine and show the same -3.010485 dB, with each channel's tone only on its own input.
  The volume was not set to 0 dB to confirm (only the rate was cleared to change).
- **Stream clock against the host clock:** 48019 frames/s. The frames counter is read
  between callbacks of up to 1126 frames, so over 19 s it resolves ±59 frames/s. This is not
  a clock error. The real check is the drift column (0 frames, one shared clock).

### The test file (`file`: clicks, log sweep 20 Hz to 20 kHz, a 4 s song excerpt; 10.25 s)

The file is the same on every machine at a given rate: `testfile-48000.wav`, made by the
tool. It is played the way the engine's stream is opened (the device's channels, f32, its
rate).

| | as recorded | gain off |
|---|---|---|
| whole file: residual rms / peak | -23.7 / -16.7 dBFS | -150.2 / -142.6 dBFS |
| clicks | -57.5 / -16.7 | -191.3 / -150.5 |
| sweep | -20.0 / -16.7 | -149.1 / -142.6 |
| song | -36.2 / -29.8 | -150.0 / -144.0 |

- The gain was -3.010485 dB, the lag 25,536 frames from the capture's start, the same at the
  end (no drift over 8.8 s). No clipped samples (none in the source either). Both channels
  were identical. A repeat run gave the same numbers.
- **No resampling artefacts at 48 kHz:** the null reaches 24-bit rounding (-150 dBFS) over the
  whole sweep.

### Steady tones (`tones`, -6 dBFS: 997 Hz left, 17,997 Hz right)

At 48 kHz, the control: both tones measured -12.04 dBFS rms (−9.03 sent, −3.01 path).
Everything else was -148.8 dBFS: **SINAD 136.7 dB** at both frequencies.

## The mirror case: the engine at 44.1 kHz into the M2 at 48 kHz

Measured 2026-12-02, before the device's rate could be set: the engine was asked for
44.1 kHz, which puts Windows' converter in the path, converting 44.1 → 48 kHz. The real case
(the device at 44.1 kHz, Cartwave at 48 kHz) converts the other way: see "The M2 at 44.1 kHz"
below.

- **The rate Cartwave reports:** `stream 44100 Hz, measured 44213 frames/s, "Out 1-2 (MOTU M
  Series) · 44100 Hz · 2 ch · requested default"; device now 48000 Hz`. The stream reports the
  rate it was opened at, not the device's.
- **Onset song (studio track):** the engine's copy is the 44.1 kHz offline render bit for bit.
  On the recording (48 kHz, aligned on the first onset), the held A3 is 220.198 Hz
  (−0.003 cents from the chip's pitch). All 9 onsets were found. Their errors against the
  rate-scaled render were +0.814..+0.873 samples (48 kHz): a constant offset of about 0.85
  samples, which comes from the alignment and the converter's delay. The spread was
  0.06 samples, and the drift +0.052 samples over 19 s. Peak -21.83 dBFS, 0 clipped samples.
- **Steady tones through the converter:**

| | at 48 kHz (no conversion) | 44.1 → 48 kHz (Windows) |
|---|---|---|
| 997 Hz: level / SINAD | -12.04 dBFS / 136.7 dB | -12.04 dBFS / 119.2 dB |
| 997 Hz: first image (4,897 Hz) | (none) | -152.4 dBFS |
| 17,997 Hz: level / SINAD | -12.04 dBFS / 136.7 dB | -12.04 dBFS / 105.1 dB |
| 17,997 Hz: first image (21,897 Hz) | (none) | -117.2 dBFS |

The converter keeps level, pitch and timing. It raises the floor by 17 to 32 dB, still
more than 100 dB below the tone.

## The M2 at 44.1 kHz (2026-12-03)

All four endpoints at 44.1 kHz (24-bit PCM), set by `at-rate` and put back to 48 kHz after;
the changes and the final check are logged with their times. The loopback carries the
playback at 44.1 kHz: `probe` found the 1 kHz tone only on input 1 and the 1.5 kHz tone only
on input 2 (-26.0 dBFS each; the other tone at -171 and -206 dBFS).

### The real case: the engine asked for 48 kHz, Windows converts 48 → 44.1

`song` (studio track): stream 48000 Hz, callbacks 557..1294 frames, 0 underruns, 0 overloads.
The engine's copy is the 48 kHz offline render bit for bit (20 s). The recording (44.1 kHz,
aligned on its first onset):

| | recording at 44.1 kHz |
|---|---|
| held A3 | 220.198 Hz: +0.000 cents from the 48 kHz render, -0.003 from the chip's pitch |
| onsets found | 9 of 9 |
| onset error vs the rate-scaled render (44.1 kHz samples) | -0.307 .. -0.495; spread 0.19, drift first→last +0.007 |
| peak / clipped | -21.94 dBFS / 0 |

The constant part (about -0.42 sample) is the alignment on the first onset and the
converter's delay; the spread is what the conversion adds to note timing, 0.19 sample
(4.3 µs). The pitch is kept exactly.

`tones` through the converter (played at 48 kHz, recorded at 44.1 kHz):

| | 44.1 kHz into 44.1 kHz (control) | 48 → 44.1 kHz (Windows) |
|---|---|---|
| 997 Hz: level / SINAD | -12.04 dBFS / 136.7 dB | -12.04 dBFS / 116.2 dB |
| 997 Hz: first image (47,003 Hz, folded to 2,903 Hz) | (none) | -135.9 dBFS |
| 17,997 Hz: level / SINAD | -12.04 dBFS / 136.9 dB | -12.04 dBFS / 113.5 dB |
| 17,997 Hz: first image (30,003 Hz, folded to 14,097 Hz) | (none) | -126.0 dBFS |

Downconversion keeps level and pitch; the floor rises by 20 to 23 dB, still more than 110 dB
below the tone. (The run printed the 997 Hz image's place as "-2903 Hz": the fold didn't
handle an image above the capture's rate. The level was measured at ±2903 Hz, which is the
same bin; the label is fixed in the tool.)

### The fallback's rate: the engine asked for 44.1 kHz, no conversion

What the Mac's fallback does, measured on this device. Both songs: stream 44100 Hz, callbacks
512..1126 frames, 0 underruns, 0 overloads; the engine's copy is the 44.1 kHz offline render
bit for bit (20 s).

| | studio track | console pulse |
|---|---|---|
| recording vs engine's copy: gain | -3.010485 dB | -3.010485 dB |
| residual with the gain off: rms / peak | -154.5 / -143.9 dBFS | -154.5 / -144.0 dBFS |
| drift | 0 frames over 19.1 s | 0 frames over 19.1 s |
| held A3 | 220.198 Hz (+0.000 cents) | 220.198 Hz (+0.000 cents) |
| onsets / worst error vs the rate-scaled render | 9 of 9 / 0.094 sample | 9 of 9 / 0.148 sample |
| callback of frame 0 → its capture | 33.06 ms | 34.73 ms |

The onset errors are the same on the recording and on the engine's copy, so the path adds
nothing; they are the 44.1 kHz render's own difference from the scaled 48 kHz one, within
the tests' 1-sample bound.

### The test file at 44.1 kHz (`file`, twice)

Gain -3.010485 dB; residual with the gain off rms -150.2 / peak -142.5 dBFS (clicks -191.0 /
-150.6, sweep -149.1 / -142.5, song -150.0 / -144.0); drift 0; no clipping; both channels the
same. Two runs gave the same numbers. The path is transparent to 24 bits at 44.1 kHz.

## The tool's own proof

`selftest` runs the analysis on made-up recordings: a clean A/A (exact, and through
1/√2 with 24-bit rounding) and six planted faults (a -60 dBFS click, a dropped sample, a
0.1 dB gain, a 0.2 dB level step, an inserted sample before four notes, a 5-cent pitch shift).
Each must be caught; all are. Its first run found that the "largest difference" pointed at the
gain rather than at a click; the tool now also reports the largest difference with the gain
off.

## Not measured

- The output latency that later callbacks report. The tool reads the engine's first published
  position, and at that point cpal's WASAPI timestamp has nothing buffered (it reported
  0.33 ms, the step kernel's delay alone).
- Unplugging and device changes on real hardware (the logic is covered by `rate::tests`).
- A screenshot of the app on the M2: the screenshot helper captured the console host's window
  both times, not Cartwave's.
