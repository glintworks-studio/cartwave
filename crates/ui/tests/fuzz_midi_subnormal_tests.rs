//! The fuzz inputs that hung `robustness::midi_parser_never_panics_or_hangs`
//! on the Windows gate machine (train 3, R20-D28), and their cause. These
//! MIDI files have a few notes minutes or hours apart, and the editor's
//! console compile plays the whole song. In the silences the output filter's
//! one-pole stages decayed onto subnormal floats that the step rounds back to
//! themselves (`-a1 * y1` == `y1`), so every sample after was subnormal
//! arithmetic, many times slower on that CPU. The hub counted about 515
//! million subnormal filter steps for #830's check: RT1's move made the check
//! render under the 2A03 (two filter stages) as well as the VRC6 (one), where
//! the old arranger rendered under the VRC6 twice (about 345 million).
//! The fix (`chip::filter::OnePole::process`) skips a step that can't change
//! anything, so every output stays bit for bit the same. Inputs:
//! `CARTWAVE_FUZZ_DUMP=1`, fuzz seed 0x4D49_4449 (the campaign's numbering).

use chip::filter::{FilterMode, OutputFilter};

const INPUTS: &[(&str, &str)] = &[
    ("#830", "4d546864000000060001000101e04d54726b0000003700ff03054472756d73009924643c89240081909926643c8926008134992a641e892a005a9931643c893100009951643c89510000ff2f00"),
    ("#1071", "4d546864000000060001000200604d54726b0000001b00ff510307a1208300ff51030a2c2a8300ff51030493e000ff2f004d54726b0000009400903c648170803c000090413d648170803d0000903e648170803e0000903f648170807f0000904064817080400000904164817080410000904264817080420000904364817080ffffffff446481708044000090454081708045000000008081708046ffffffff64817080470000903c648170803c0000903d648170803d0000903e648170803e0000903f648170803f0000ff2f00"),
    ("#1430", "4d546864000000060000000101e04d54726b0000012b00ff5103068a1b00903c648170803c0000903d648170803d0000903e648170803e0000903f648170803f00009040648170804000009041648170804100009042648170804200009043648170804300009044648170804400009045648170804500009046648170804600f0904764817080470000903c648170803c0000903d648170803d0000903e648170803e0000903f648170903d648170803d0000903e648170803e0000903f648170803f0000913c648170813c0000913d64810000000000913e648170813e0000913f648170813f0000914064817081400000914164817081410000914264817081420000914364817081430000914464817081440000914564817081450000914664817081460000914764817081470000913c648170813c0000913d648170813d0000913e648170813e0000913f648170813f0000ff2f00"),
    ("#1498", "4d546864000000060000000101e04d54726b0000012b00ff5103068a1b00903c648170803c0000903d648170803d0000903e648170803e0000903f648170803f0000904064817080400000904164817080410000904264817080420000904364817080430000904464010000000000904564817080450000904664817080460000904764817080470000903c648170803c0000903d648170803d0000903e648170803e0000903f648170803f000070813c0000913d648170813d0000913e648170813e0000913f81708142000091436481708143000091446481708144000091456481708145ffffff0f64817081460000914764817081470000913c648170813c0000913d648170813d0000d53e648170813e0000913f64812570813f0000ff4664817081460000914764817081470000913c648170813c0000913d648170813d0000913e648170813e00002f00"),
    ("#1822", "4d546864000000060001000200604d54726b0000001b00ff510307a1208300ff51030a2c2a8300ff51030493e000ff2f004d54726b0000009400903c648170803c0000903d648170803d0000903e648170803e007f903f648170803f000090406481708040000090416481708041000090426481708042000090436481708043000090446481708044000090456481708045000090466481708046000090476481708047b1c5ec4d648170803c0000903d648170803d0000903e648170803e000090cb648170803f0000ff2f00"),
    ("#1829", "4d546864000000060001000200604d54726b0000001b00ff510307a1208300ff51030a2c2a8300ff51030493e000ff2f004d54726b0000009400903c648170803c0000903d648170803d0000903e648170803e0000903f648170803f000000c64c19bf817080460000904764810080470000903c648170803c00aa904064818170803e0000903f648170803f00009040648170804000009041648046817080410000904276817080420000904364817080430000904464817080447080400000904164817080410000904264817080420000904364817080430000904464817080440000904564817080450000904664817080460000904764810080470000903c648170803c00aa903d648170803d0000903e648174803e0000903f648170803f0000ff2f00"),
];

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn subnormal(x: f32) -> bool {
    x != 0.0 && x.abs() < f32::MIN_POSITIVE
}

/// The cause: a note, then the input held. The decay ends in a cycle of one
/// or two values the step rounds back to (often subnormals); from there the
/// filter is at rest and repeats them without the arithmetic.
#[test]
fn the_output_filter_comes_to_rest_on_a_held_input() {
    let mut subnormal_rests = 0;
    for mode in [FilterMode::Off, FilterMode::Nes, FilterMode::NesWith440, FilterMode::Famicom] {
        for (rate, held) in [(44_100.0, 0.0f32), (48_000.0, 0.0), (48_000.0, 0.25), (96_000.0, -0.5)] {
            let mut f = OutputFilter::new(mode, rate);
            for i in 0..2_000 {
                f.process(if i % 100 < 50 { 0.8 } else { -0.8 });
            }
            assert!(!f.resting(), "{mode:?} at {rate} Hz: a note isn't rest");
            let n = 10 * rate as usize;
            let out: Vec<f32> = (0..n).map(|_| f.process(held)).collect();
            assert!(f.resting(), "{mode:?} at {rate} Hz, held {held}: not at rest after 10 s");
            // At rest the output repeats every step or every other step.
            let tail = &out[n - 1000..];
            assert!(tail.windows(3).all(|w| w[0].to_bits() == w[2].to_bits()), "{mode:?} at {rate} Hz: rest repeats");
            subnormal_rests += tail.iter().any(|x| subnormal(*x)) as usize;
            // A new input leaves rest.
            f.process(held + 0.5);
            assert!(!f.resting(), "{mode:?} at {rate} Hz: a change wakes it");
        }
    }
    assert!(subnormal_rests > 0, "the case that was slow: a rest on a subnormal");
}

/// The dumped inputs go through the fuzz check's own steps: the import under
/// both consoles, the song snapshot, a save that loads back and, for the
/// shortest (#830, a 33-minute song), the short render that compiles the
/// whole song for the console (1 to 3 s each in release: the rest are left
/// to the fuzz check itself).
#[test]
fn the_inputs_that_hung_on_windows_import_render_and_load() {
    for (name, hex) in INPUTS {
        let song = ui::midi::parse(&bytes(hex)).unwrap_or_else(|e| panic!("{name}: {e}"));
        for console in [ui::state::Target::Nes2A03, ui::state::Target::FamicomVrc6] {
            let (p, _) = ui::voices::project_from_midi(&song, console).unwrap_or_else(|| panic!("{name}: no notes"));
            let _ = p.arrangement.song_snapshot(p.target, 1);
            if *name == "#830" {
                let audio = ui::export::render_limited(&p, 0.05);
                assert!(audio.iter().all(|x| x.is_finite()), "{name} {console:?}");
            }
            ui::file::from_str(&ui::file::to_string(&p)).unwrap_or_else(|e| panic!("{name} {console:?}: {e}"));
        }
    }
}
