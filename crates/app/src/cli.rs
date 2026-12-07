//! The command line: what `cartwave` does before (or instead of) opening a
//! window. `--help`, `--version` and any flag it doesn't know print text and
//! end the process: no window, no audio device, no data folder touched.

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Cli {
    /// Open the window. `size`: `--size WxH` (logical px). Files named on
    /// the command line are opened by the app itself (`ui`), so they are
    /// only checked here for being plain arguments.
    Run { size: Option<(u32, u32)> },
    /// `--render-demo [DIR [SECONDS]]`: render the demo offline (no window).
    RenderDemo { dir: String, secs: f64 },
    /// `--help` / `-h`: print [`usage`], exit 0.
    Help,
    /// `--version` / `-V`: print [`version`], exit 0.
    Version,
    /// Anything else that looks like a flag, or a flag missing its value:
    /// print the message and [`usage`] to stderr, exit 2.
    Error(String),
}

/// The process's exit code for a command-line error (the usual one).
pub const USAGE_ERROR: i32 = 2;

pub fn usage() -> String {
    format!(
        "Usage: cartwave [OPTIONS] [FILE ...]\n\
         \n\
         Opens the {name} window. FILEs (projects, MIDI files, WAV files) open in order.\n\
         \n\
         Options:\n\
         \x20 --size WxH                  the window's starting size in logical pixels (for example 1440x920)\n\
         \x20 --render-demo [DIR [SECS]]  render the demo song to DIR as WAV files, with no window or audio device\n\
         \x20 -h, --help                  print this help and exit\n\
         \x20 -V, --version               print the version and exit\n",
        name = ui::identity::APP_NAME
    )
}

pub fn version() -> String {
    format!("{} {}\n", ui::identity::APP_NAME, env!("CARGO_PKG_VERSION"))
}

/// Reads the arguments after the program name.
pub fn parse(args: &[String]) -> Cli {
    let mut size = None;
    let mut i = 0;
    let mut files_only = false;
    while i < args.len() {
        let a = args[i].as_str();
        if files_only || !a.starts_with('-') || a == "-" {
            i += 1;
            continue;
        }
        match a {
            "--" => files_only = true,
            "-h" | "--help" | "-?" => return Cli::Help,
            "-V" | "--version" => return Cli::Version,
            "--size" => {
                let Some(v) = args.get(i + 1) else {
                    return Cli::Error("--size needs a value, for example --size 1440x920".into());
                };
                match parse_size(v) {
                    Some(s) => size = Some(s),
                    None => return Cli::Error(format!("--size takes WIDTHxHEIGHT in pixels, for example 1440x920 (not '{v}')")),
                }
                i += 1;
            }
            "--render-demo" => {
                let rest = &args[i + 1..];
                let dir = rest.first().cloned().unwrap_or_else(|| "docs/audio".into());
                let secs = match rest.get(1) {
                    None => 25.6,
                    Some(s) => match s.parse::<f64>() {
                        Ok(v) if v > 0.0 && v.is_finite() => v,
                        _ => return Cli::Error(format!("--render-demo takes a length in seconds after the folder (not '{s}')")),
                    },
                };
                return Cli::RenderDemo { dir, secs };
            }
            // macOS (before 10.9) adds a process serial number when Finder starts an app.
            _ if a.starts_with("-psn_") => {}
            _ => return Cli::Error(format!("unknown option '{a}'")),
        }
        i += 1;
    }
    Cli::Run { size }
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Cli {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn help_and_version_end_before_anything_starts() {
        for a in ["--help", "-h", "-?"] {
            assert_eq!(p(&[a]), Cli::Help, "{a}");
            assert_eq!(p(&["song.cartwave", a]), Cli::Help, "{a} after a file");
        }
        for a in ["--version", "-V"] {
            assert_eq!(p(&[a]), Cli::Version, "{a}");
        }
        // The first of them wins.
        assert_eq!(p(&["--version", "--help"]), Cli::Version);
    }

    #[test]
    fn the_texts_say_what_they_are() {
        let u = usage();
        assert!(u.starts_with("Usage: cartwave"));
        for flag in ["--size", "--render-demo", "--help", "--version"] {
            assert!(u.contains(flag), "usage lists {flag}");
        }
        assert_eq!(version(), format!("Cartwave {}\n", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn an_unknown_flag_is_an_error_that_names_it() {
        for a in ["--hlep", "-x", "--size=1440x920", "--render", "-help"] {
            match p(&[a]) {
                Cli::Error(m) => assert!(m.contains(a), "{a}: {m}"),
                other => panic!("{a}: {other:?}"),
            }
        }
        // Even after a file or a good flag.
        assert!(matches!(p(&["song.cartwave", "--nope"]), Cli::Error(_)));
        assert!(matches!(p(&["--size", "800x600", "--nope"]), Cli::Error(_)));
    }

    #[test]
    fn a_flag_missing_its_value_is_an_error() {
        assert!(matches!(p(&["--size"]), Cli::Error(_)));
        assert!(matches!(p(&["--size", "big"]), Cli::Error(_)));
        assert!(matches!(p(&["--size", "0x600"]), Cli::Error(_)));
        assert!(matches!(p(&["--render-demo", "out", "soon"]), Cli::Error(_)));
    }

    #[test]
    fn files_and_known_flags_open_the_window() {
        assert_eq!(p(&[]), Cli::Run { size: None });
        assert_eq!(p(&["a.cartwave", "b.mid"]), Cli::Run { size: None });
        assert_eq!(p(&["--size", "1280x800", "a.cartwave"]), Cli::Run { size: Some((1280, 800)) });
        assert_eq!(p(&["-psn_0_12345"]), Cli::Run { size: None });
        // After "--" everything is a file, even a name that starts with "-".
        assert_eq!(p(&["--", "-odd name.cartwave", "--help"]), Cli::Run { size: None });
    }

    #[test]
    fn render_demo_takes_a_folder_and_seconds() {
        assert_eq!(p(&["--render-demo"]), Cli::RenderDemo { dir: "docs/audio".into(), secs: 25.6 });
        assert_eq!(p(&["--render-demo", "out", "4"]), Cli::RenderDemo { dir: "out".into(), secs: 4.0 });
    }
}
