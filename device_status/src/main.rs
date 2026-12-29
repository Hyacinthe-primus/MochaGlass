mod cache;
mod cli;
mod config;
mod debug;
mod detect;
mod format;
mod model;
mod platform;
#[cfg(test)]
mod test_support;

use cli::{apply_display_overrides, parse_args, print_help, run_doctor, CliOptions, CliOutcome};
use config::{filter_ignored, load_config};
use detect::resolve_serial_ports;
use format::{format_output, sort_devices, OutputFormat};

enum Outcome {
    Output(String),
    Exit(i32),
}

fn main() {
    if std::env::args().skip(1).any(|arg| arg == "--refresh-cache") {
        cache::refresh_cache_now();
        return;
    }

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
    if options.watch {
        let config = load_config(options.config.as_deref());
        return Outcome::Exit(cache::watch_loop(config.cache_ttl_seconds));
    }
    if options.doctor {
        return Outcome::Exit(run_doctor(options.config.as_deref()));
    }

    let config = load_config(options.config.as_deref());
    let mut display = config.display;
    apply_display_overrides(&mut display, &options);
    let (mut devices, serial_warnings) = resolve_serial_ports(&config.overrides);
    let mut warnings = config.warnings;
    warnings.extend(serial_warnings);

    let (mut extras, extra_warnings, cache_age_seconds) =
        cache::get_usb_extras_throttled(config.cache_ttl_seconds);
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
