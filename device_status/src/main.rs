mod cache;
mod cli;
mod config;
mod debug;
mod detect;
mod doctor;
mod format;
mod model;
mod platform;
#[cfg(test)]
mod test_support;

use cli::{
    apply_display_overrides, parse_args, print_help, resolve_runtime_overrides, CliOptions,
    CliOutcome,
};
use config::{filter_ignored, load_config};
use detect::resolve_serial_ports;
use format::{format_output, sort_devices, OutputFormat};

enum Outcome {
    Output(String),
    Exit(i32),
}

fn main() {
    let outcome = match parse_args(std::env::args().skip(1)) {
        Ok(outcome) => outcome,
        Err(err) => {
            eprintln!("device_status: {}", err);
            eprintln!("Try 'device_status --help'.");
            std::process::exit(2);
        }
    };
    let options = match outcome {
        CliOutcome::Help => {
            print_help();
            return;
        }
        CliOutcome::Version => {
            println!("device_status {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        CliOutcome::Run(options) => options,
    };
    debug::set_debug(options.debug);
    if let Some(path) = &options.cache_path {
        cache::set_cache_path_override(Some(path.clone()));
    }
    let format = options.format;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(options)));
    match result {
        Ok(Outcome::Output(text)) => println!("{}", text),
        Ok(Outcome::Exit(code)) => std::process::exit(code),
        Err(_) => {
            eprintln!("device_status: unexpected internal error; emitting fallback output");
            println!("{}", fallback_output(format));
        }
    }
}

fn run(options: CliOptions) -> Outcome {
    let mut config = load_config(options.config.as_deref());
    resolve_runtime_overrides(&mut config, &options);
    let config_path_for_refresh = config.path.clone().filter(|path| path.exists());

    if options.clear_cache {
        let removed = cache::clear_cache();
        if !options.doctor && !options.watch && !options.refresh_cache {
            let path = cache::cache_path();
            return Outcome::Output(if removed {
                format!("Cache cleared: {}", path.display())
            } else {
                format!("Cache already empty: {}", path.display())
            });
        }
    }
    if options.refresh_cache {
        let refreshed = cache::refresh_cache_now(&config.theme);
        return Outcome::Exit(if refreshed { 0 } else { 1 });
    }
    if options.watch {
        return Outcome::Exit(cache::watch_loop(config.cache_ttl_seconds, &config.theme));
    }
    if options.doctor {
        return Outcome::Exit(doctor::run_doctor(&options));
    }

    let mut display = config.display;
    apply_display_overrides(&mut display, &options);
    let (mut devices, serial_warnings) = resolve_serial_ports(&config.overrides, &config.theme);
    let mut warnings = config.warnings;
    warnings.extend(serial_warnings);

    let (mut extras, extra_warnings, cache_age_seconds) = cache::get_usb_extras_throttled(
        config.cache_ttl_seconds,
        &config.theme,
        config_path_for_refresh.as_deref(),
    );
    warnings.extend(extra_warnings);
    devices.append(&mut extras);
    let ignored = filter_ignored(&mut devices, &config.ignore);
    if ignored > 0 && debug::debug_enabled() {
        eprintln!("[debug] ignored {} device(s) by config", ignored);
    }
    sort_devices(&mut devices);

    Outcome::Output(format_output(
        &devices,
        &warnings,
        cache_age_seconds,
        options.format,
        &display,
    ))
}

fn fallback_output(format: OutputFormat) -> String {
    match format {
        OutputFormat::Yasb | OutputFormat::Json => {
            "{\"compact\":\"Scan error\",\"count\":0,\"tooltip\":\"Device status encountered an internal error\",\"warnings\":[\"Internal device scan error\"],\"cache_age_seconds\":0}".to_string()
        }
        OutputFormat::Plain => "warning: internal device scan error".to_string(),
        OutputFormat::Waybar => {
            "{\"text\":\"Scan error\",\"tooltip\":\"Internal device scan error\",\"class\":\"error\"}"
                .to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_outputs_match_golden_fixtures() {
        let yasb: serde_json::Value =
            serde_json::from_str(&fallback_output(OutputFormat::Yasb)).unwrap();
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/expected_fallback_yasb.json")).unwrap();
        assert_eq!(yasb, expected);

        let waybar: serde_json::Value =
            serde_json::from_str(&fallback_output(OutputFormat::Waybar)).unwrap();
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/expected_fallback_waybar.json"))
                .unwrap();
        assert_eq!(waybar, expected);

        assert_eq!(
            fallback_output(OutputFormat::Plain),
            "warning: internal device scan error"
        );
    }
}
