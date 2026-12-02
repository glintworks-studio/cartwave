//! A stand-in "app" for a one-picture capture helper that starts its app with
//! a fresh, empty data folder (`CARTWAVE_DATA_DIR`) and no way to pass
//! settings (T34; internal tool).
//!
//!   cargo build --release -p ui --example shot_launch
//!   <capture helper> target/release/examples/shot_launch <out.png>
//!
//! It reads `shot_launch.cfg` next to its own executable, one `key=value` per
//! line:
//!
//!   app=<path to the cartwave binary>
//!   size=1440x920
//!   settings={ "ui_scale": 150, "show_overview": false }
//!   env=CARTWAVE_AUDIO=0          (any number of these)
//!   delay_ms=3000                 (optional: wait before starting the app)
//!
//! writes `settings` as `settings.json` into the data folder the helper made,
//! sets the variables, and replaces itself with the app (same process, so the
//! helper finds the window by its process id and stops the app itself).

fn main() {
    let exe = std::env::current_exe().expect("own path");
    let cfg_path = exe.with_file_name("shot_launch.cfg");
    let cfg = std::fs::read_to_string(&cfg_path).unwrap_or_else(|e| panic!("{}: {e}", cfg_path.display()));
    let (mut app, mut size, mut settings, mut env, mut delay) = (None, "1440x920".to_string(), None, Vec::new(), 0u64);
    for line in cfg.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (k, v) = line.split_once('=').unwrap_or_else(|| panic!("not key=value: {line}"));
        match k {
            "app" => app = Some(v.to_string()),
            "size" => size = v.to_string(),
            "settings" => settings = Some(v.to_string()),
            "delay_ms" => delay = v.parse().expect("delay_ms=<number>"),
            "env" => {
                let (n, val) = v.split_once('=').unwrap_or_else(|| panic!("env needs NAME=VALUE: {v}"));
                env.push((n.to_string(), val.to_string()));
            }
            _ => panic!("unknown key {k}"),
        }
    }
    let app = app.expect("cfg needs app=");
    if let Some(s) = settings {
        let dir = std::env::var("CARTWAVE_DATA_DIR").expect("the helper sets CARTWAVE_DATA_DIR");
        std::fs::write(std::path::Path::new(&dir).join("settings.json"), s).expect("write settings.json");
    }
    // A helper that waits a fixed time before its picture: start the app this
    // much later, so it has run for (wait − delay) when it is captured.
    std::thread::sleep(std::time::Duration::from_millis(delay));
    let mut cmd = std::process::Command::new(&app);
    cmd.arg("--size").arg(&size).envs(env);
    eprintln!("shot_launch: {app} --size {size}");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let e = cmd.exec();
        panic!("exec {app}: {e}");
    }
    #[cfg(not(unix))]
    {
        let status = cmd.status().expect("start the app");
        std::process::exit(status.code().unwrap_or(1));
    }
}
