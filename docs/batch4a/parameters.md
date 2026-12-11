# Automatable parameters (Batch 4a §6)

The registry automation is built on (`crates/ui/src/params.rs`, unit-tested): Batch 5's lanes, chooser and engine targets all read it (Batch 5 added `track.active`).

**Rate classes.** *frame-tick*: stepped at the driver's frame tick (60.0988 Hz), as game sound drivers did: on tracks on a console channel the chip registers and the instrument macros (values quantised to the register's real steps, VISION.md "Automation"). A studio track's channel controls and macros are frame-tick too (RUNLOG B4A-D11): a studio voice runs the same driver code, which reads them once per frame tick, so automation there sounds like the chip's own macros. *smooth*: per audio block with de-zippering (a ramp over the block, as the engine does for track gains and the Main gain today): a studio track's volume and pan, and the Main gain; an audio effect's parameters (its switches and choices step at the block boundary). *note*: a MIDI effect's parameters, read at each note's start (each arp step's) and held (device-chain spec §3, §6).

A track on a channel has no Volume or Track On parameters (the console channel has no gain or switch to automate: phase A spec K-08; its level comes from the chip's Volume register, `chip.volume`, and the volume macro). Its pan, Unison, Detune and Drift come last: an envelope that takes the pan off centre, Unison above 1 or Drift above 0 plays the track as a studio track (K-08, K-06), and the checker marks it.

### Main track

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `main.gain` | Main gain | dB | −inf … 6 | 0 | smooth |
| `song.tempo` | Song Tempo | BPM | 40 … 300 | 150 | smooth |

### Pulse track, studio

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `track.gain` | Volume | dB | −inf … 6 | 0 | smooth |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `track.active` | Track On | on/off | 0 … 1 | 1 | frame-tick |
| `chip.duty` | Duty | step | 0 … 3 | 2 | frame-tick |
| `chip.volume` | Volume | register (0–15) | 0 … 15 | 12 | frame-tick |
| `chip.envelope` | Envelope | mode | 0 … 2 | 0 | frame-tick |
| `chip.sweep` | Sweep | shift | -7 … 7 | 0 | frame-tick |
| `chip.sweep_rate` | Sweep rate | period | 0 … 7 | 3 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.duty` | Duty macro | step | 0 … 15 | 0 | frame-tick |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Pulse track, on a channel

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `chip.duty` | Duty | step | 0 … 3 | 2 | frame-tick |
| `chip.volume` | Volume | register (0–15) | 0 … 15 | 12 | frame-tick |
| `chip.envelope` | Envelope | mode | 0 … 2 | 0 | frame-tick |
| `chip.sweep` | Sweep | shift | -7 … 7 | 0 | frame-tick |
| `chip.sweep_rate` | Sweep rate | period | 0 … 7 | 3 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.duty` | Duty macro | step | 0 … 15 | 0 | frame-tick |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Triangle track, studio

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `track.gain` | Volume | dB | −inf … 6 | 0 | smooth |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `track.active` | Track On | on/off | 0 … 1 | 1 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.gate` | Gate | on/off | 0 … 1 | 1 | frame-tick |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Triangle track, on a channel

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.gate` | Gate | on/off | 0 … 1 | 1 | frame-tick |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Noise track, studio

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `track.gain` | Volume | dB | −inf … 6 | 0 | smooth |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `track.active` | Track On | on/off | 0 … 1 | 1 | frame-tick |
| `chip.noise_mode` | Noise mode | mode | 0 … 1 | 0 | frame-tick |
| `chip.noise_period` | Noise period | index | -1 … 15 | -1 | frame-tick |
| `chip.volume` | Volume | register (0–15) | 0 … 15 | 12 | frame-tick |
| `chip.envelope` | Envelope | mode | 0 … 2 | 1 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.duty` | Duty macro | step | 0 … 15 | 0 | frame-tick |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |

### Noise track, on a channel

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `chip.noise_mode` | Noise mode | mode | 0 … 1 | 0 | frame-tick |
| `chip.noise_period` | Noise period | index | -1 … 15 | -1 | frame-tick |
| `chip.volume` | Volume | register (0–15) | 0 … 15 | 12 | frame-tick |
| `chip.envelope` | Envelope | mode | 0 … 2 | 1 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.duty` | Duty macro | step | 0 … 15 | 0 | frame-tick |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |

### Samples track, studio

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `track.gain` | Volume | dB | −inf … 6 | 0 | smooth |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `track.active` | Track On | on/off | 0 … 1 | 1 | frame-tick |
| `chip.sample` | Sample | slot | -1 … 7 | -1 | frame-tick |
| `chip.rate` | Rate | index | 0 … 15 | 15 | frame-tick |
| `chip.loop` | Loop | on/off | 0 … 1 | 0 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |

### Samples track, on a channel

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `chip.sample` | Sample | slot | -1 … 7 | -1 | frame-tick |
| `chip.rate` | Rate | index | 0 … 15 | 15 | frame-tick |
| `chip.loop` | Loop | on/off | 0 … 1 | 0 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |

### Extra pulse track, studio

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `track.gain` | Volume | dB | −inf … 6 | 0 | smooth |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `track.active` | Track On | on/off | 0 … 1 | 1 | frame-tick |
| `chip.duty` | Duty | step | 0 … 8 | 7 | frame-tick |
| `chip.volume` | Volume | register (0–15) | 0 … 15 | 12 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.duty` | Duty macro | step | 0 … 15 | 0 | frame-tick |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Extra pulse track, on a channel

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `chip.duty` | Duty | step | 0 … 8 | 7 | frame-tick |
| `chip.volume` | Volume | register (0–15) | 0 … 15 | 12 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `macro.duty` | Duty macro | step | 0 … 15 | 0 | frame-tick |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Saw track, studio

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `track.gain` | Volume | dB | −inf … 6 | 0 | smooth |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `track.active` | Track On | on/off | 0 … 1 | 1 | frame-tick |
| `chip.rate` | Rate | index | 0 … 63 | 42 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

### Saw track, on a channel

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `chip.rate` | Rate | index | 0 … 63 | 42 | frame-tick |
| `macro.volume` | Volume macro | step (0–15) | 0 … 15 | 15 | frame-tick |
| `macro.arpeggio` | Arpeggio | semitones | -12 … 12 | 0 | frame-tick |
| `macro.pitch` | Pitch | cents | -100 … 100 | 0 | frame-tick |
| `macro.vibrato` | Vibrato depth | cents | 0 … 100 | 0 | frame-tick |
| `track.pan` | Pan | L/R | -50 … 50 | 0 | smooth |
| `voice.unison` | Unison | voices | 1 … 4 | 1 | frame-tick |
| `voice.detune` | Detune | cents (spread) | 0 … 50 | 0 | frame-tick |
| `voice.drift` | Drift | cents | 0 … 10 | 0 | frame-tick |

## Devices

A device's parameters follow its track's (or Main's) in the lane chooser, one group per device in signal order. The ids carry the device's id in its chain: `<id>` below.

### Chip Arp (`midi.chip_arp.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `midi.chip_arp.<id>.on` | Device On | on/off | 0 … 1 | 1 | note |
| `midi.chip_arp.<id>.style` | Style | choice | 0 … 4 | 0 | note |
| `midi.chip_arp.<id>.rate` | Rate | frames | 1 … 16 | 1 | note |
| `midi.chip_arp.<id>.gate` | Gate | frames | 1 … 16 | 16 | note |
| `midi.chip_arp.<id>.octaves` | Octaves | count | 0 … 3 | 0 | note |
| `midi.chip_arp.<id>.hold` | Hold | on/off | 0 … 1 | 0 | note |

### Chord (`midi.chord.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `midi.chord.<id>.on` | Device On | on/off | 0 … 1 | 1 | note |
| `midi.chord.<id>.shift_1_on` | Shift 1 On | on/off | 0 … 1 | 0 | note |
| `midi.chord.<id>.shift_1` | Shift 1 | semitones | -36 … 36 | 0 | note |
| `midi.chord.<id>.shift_2_on` | Shift 2 On | on/off | 0 … 1 | 0 | note |
| `midi.chord.<id>.shift_2` | Shift 2 | semitones | -36 … 36 | 0 | note |
| `midi.chord.<id>.shift_3_on` | Shift 3 On | on/off | 0 … 1 | 0 | note |
| `midi.chord.<id>.shift_3` | Shift 3 | semitones | -36 … 36 | 0 | note |
| `midi.chord.<id>.shift_4_on` | Shift 4 On | on/off | 0 … 1 | 0 | note |
| `midi.chord.<id>.shift_4` | Shift 4 | semitones | -36 … 36 | 0 | note |
| `midi.chord.<id>.shift_5_on` | Shift 5 On | on/off | 0 … 1 | 0 | note |
| `midi.chord.<id>.shift_5` | Shift 5 | semitones | -36 … 36 | 0 | note |
| `midi.chord.<id>.shift_6_on` | Shift 6 On | on/off | 0 … 1 | 0 | note |
| `midi.chord.<id>.shift_6` | Shift 6 | semitones | -36 … 36 | 0 | note |
| `midi.chord.<id>.level` | Level | % | 0 … 100 | 100 | note |

### Scale (`midi.scale.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `midi.scale.<id>.on` | Device On | on/off | 0 … 1 | 1 | note |
| `midi.scale.<id>.root` | Root | choice | 0 … 11 | 0 | note |
| `midi.scale.<id>.scale` | Scale | choice | 0 … 11 | 0 | note |
| `midi.scale.<id>.mode` | Mode | choice | 0 … 1 | 0 | note |

### Compressor (`fx.compressor.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `fx.compressor.<id>.on` | Device On | on/off | 0 … 1 | 1 | smooth |
| `fx.compressor.<id>.threshold` | Threshold | dB | -60 … 0 | -20 | smooth |
| `fx.compressor.<id>.ratio` | Ratio | ratio (n : 1) | 1 … 20 | 4 | smooth |
| `fx.compressor.<id>.ratio_infinite` | Infinite | on/off | 0 … 1 | 0 | smooth |
| `fx.compressor.<id>.attack` | Attack | ms | 0.1 … 100 | 10 | smooth |
| `fx.compressor.<id>.release` | Release | ms | 10 … 2000 | 100 | smooth |
| `fx.compressor.<id>.knee` | Knee | dB | 0 … 12 | 6 | smooth |
| `fx.compressor.<id>.makeup` | Makeup | dB | 0 … 24 | 0 | smooth |
| `fx.compressor.<id>.makeup_auto` | Auto | on/off | 0 … 1 | 0 | smooth |
| `fx.compressor.<id>.mix` | Mix | % | 0 … 100 | 100 | smooth |
| `fx.compressor.<id>.detection` | Detection | choice | 0 … 1 | 0 | smooth |

### Limiter (`fx.limiter.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `fx.limiter.<id>.on` | Device On | on/off | 0 … 1 | 1 | smooth |
| `fx.limiter.<id>.ceiling` | Ceiling | dB | -12 … 0 | -1 | smooth |
| `fx.limiter.<id>.gain` | Gain | dB | 0 … 24 | 0 | smooth |
| `fx.limiter.<id>.release` | Release | ms | 10 … 1000 | 100 | smooth |

### Delay (`fx.delay.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `fx.delay.<id>.on` | Device On | on/off | 0 … 1 | 1 | smooth |
| `fx.delay.<id>.sync` | Sync | on/off | 0 … 1 | 1 | smooth |
| `fx.delay.<id>.beats` | Beats | beats | 0.25 … 4 | 1 | smooth |
| `fx.delay.<id>.feel` | Feel | choice | 0 … 2 | 0 | smooth |
| `fx.delay.<id>.time` | Time | ms | 1 … 2000 | 250 | smooth |
| `fx.delay.<id>.feedback` | Feedback | % | 0 … 100 | 50 | smooth |
| `fx.delay.<id>.ping_pong` | Ping-pong | on/off | 0 … 1 | 0 | smooth |
| `fx.delay.<id>.low_cut` | Low Cut | Hz | 20 … 20000 | 20 | smooth |
| `fx.delay.<id>.high_cut` | High Cut | Hz | 20 … 20000 | 20000 | smooth |
| `fx.delay.<id>.mix` | Mix | % | 0 … 100 | 50 | smooth |

### Reverb (`fx.reverb.<id>.*`)

| Id | Name | Unit | Range | Default | Rate |
|---|---|---|---|---|---|
| `fx.reverb.<id>.on` | Device On | on/off | 0 … 1 | 1 | smooth |
| `fx.reverb.<id>.size` | Size | % | 0 … 100 | 50 | smooth |
| `fx.reverb.<id>.decay` | Decay | s | 0.1 … 20 | 2 | smooth |
| `fx.reverb.<id>.predelay` | Pre-delay | ms | 0 … 250 | 20 | smooth |
| `fx.reverb.<id>.damping` | Damping | % | 0 … 100 | 50 | smooth |
| `fx.reverb.<id>.width` | Width | % | 0 … 100 | 100 | smooth |
| `fx.reverb.<id>.mix` | Mix | % | 0 … 100 | 30 | smooth |
