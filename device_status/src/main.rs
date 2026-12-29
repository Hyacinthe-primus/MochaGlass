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

use cli::{apply_display_overrides, parse_args, print_help, run_doctor, CliOutcome};
use config::load_config;
use detect::resolve_serial_ports;
use format::{format_output, sort_devices};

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

    if options.doctor {
        std::process::exit(run_doctor(options.config.as_deref()));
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
    sort_devices(&mut devices);

    println!(
        "{}",
        format_output(
            &devices,
            &warnings,
            cache_age_seconds,
            options.format,
            &display
        )
    );
}
