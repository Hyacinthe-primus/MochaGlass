use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::cache::{cache_path, current_unix_seconds, read_cache, CACHE_VERSION};
use crate::config::load_config;
use crate::detect::{detect_usb_extras, resolve_serial_ports};
use crate::format::{
    device_label, kind_label, sort_devices, storage_summary, vid_pid, volume_summary, OutputFormat,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CliOptions {
    pub(crate) format: OutputFormat,
    pub(crate) doctor: bool,
    pub(crate) debug: bool,
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CliOutcome {
    Run(CliOptions),
    Help,
    Version,
}

fn parse_format(value: &str) -> Result<OutputFormat, String> {
    match value.to_ascii_lowercase().as_str() {
        "yasb" => Ok(OutputFormat::Yasb),
        "json" => Ok(OutputFormat::Json),
        "plain" => Ok(OutputFormat::Plain),
        _ => Err(format!(
            "unknown format {:?} (expected yasb, json or plain)",
            value
        )),
    }
}

pub(crate) fn parse_args<I>(args: I) -> Result<CliOutcome, String>
where
    I: IntoIterator<Item = String>,
{
    let mut options = CliOptions {
        format: OutputFormat::Yasb,
        doctor: false,
        debug: false,
        config: None,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliOutcome::Help),
            "-V" | "--version" => return Ok(CliOutcome::Version),
            "--doctor" => options.doctor = true,
            "--debug" => options.debug = true,
            "--format" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--format requires a value".to_string())?;
                options.format = parse_format(&value)?;
            }
            "--config" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--config requires a path".to_string())?;
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            other if other.starts_with("--format=") => {
                let value = &other["--format=".len()..];
                options.format = parse_format(value)?;
            }
            other if other.starts_with("--config=") => {
                let value = &other["--config=".len()..];
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
    }
    Ok(CliOutcome::Run(options))
}

pub(crate) fn print_help() {
    println!(
        "device_status {}\n\nUSAGE:\n    device_status [OPTIONS]\n\nOPTIONS:\n    --format <yasb|json|plain>  Output format (default: yasb)\n    --doctor                    Print a fresh diagnostic report and exit\n    --debug                     Print debug diagnostics to stderr\n    --config <path>             Use a specific config file\n    -h, --help                  Print help\n    -V, --version               Print version\n\nENVIRONMENT:\n    DEVICE_STATUS_CONFIG   Override the config file path\n    DEVICE_STATUS_DEBUG    Enable debug output (same as --debug)\n\nDefault config: %USERPROFILE%\\.config\\device_status\\config.json",
        env!("CARGO_PKG_VERSION")
    );
}

pub(crate) fn run_doctor(config_override: Option<&Path>) -> i32 {
    println!("device_status {}", env!("CARGO_PKG_VERSION"));
    let config = load_config(config_override);
    let config_status = match (&config.path, config.found, config.valid) {
        (None, _, _) => "default path unavailable (using defaults)".to_string(),
        (Some(path), false, _) => {
            if config.warnings.is_empty() {
                format!("not found (using defaults): {}", path.display())
            } else {
                format!("not found: {}", path.display())
            }
        }
        (Some(path), true, true) => format!(
            "loaded {} board override(s) from {}",
            config.overrides.len(),
            path.display()
        ),
        (Some(path), true, false) => format!("invalid: {}", path.display()),
    };
    println!("Config     : {}", config_status);
    println!("Cache TTL  : {}s", config.cache_ttl_seconds);

    let cache_path = cache_path();
    match read_cache(&cache_path) {
        Some(cache) => {
            let now = current_unix_seconds();
            let age = now.saturating_sub(cache.timestamp);
            let schema = if cache.version == CACHE_VERSION {
                "current"
            } else {
                "stale schema"
            };
            println!(
                "Cache      : {} (version {}, {}, age {}s, {} device(s), {} warning(s))",
                cache_path.display(),
                cache.version,
                schema,
                age,
                cache.devices.len(),
                cache.warnings.len()
            );
        }
        None => println!(
            "Cache      : {} (missing or unreadable)",
            cache_path.display()
        ),
    }

    let serial_start = Instant::now();
    let (mut devices, serial_warnings) = resolve_serial_ports(&config.overrides);
    let serial_elapsed = serial_start.elapsed();
    let serial_count = devices.len();
    let mut warnings = config.warnings;
    warnings.extend(serial_warnings);

    let extras_start = Instant::now();
    let (extras, extra_warnings) = detect_usb_extras();
    let extras_elapsed = extras_start.elapsed();
    let extras_count = extras.len();
    warnings.extend(extra_warnings);
    devices.extend(extras);
    sort_devices(&mut devices);

    println!(
        "Serial scan: {:.1} ms, {} device(s)",
        serial_elapsed.as_secs_f64() * 1000.0,
        serial_count
    );
    println!(
        "USB scan   : {:.1} ms, {} device(s)",
        extras_elapsed.as_secs_f64() * 1000.0,
        extras_count
    );
    println!("Devices ({}):", devices.len());
    for device in &devices {
        println!("  [{}] {}", kind_label(device.kind), device_label(device));
        let mut details = Vec::new();
        if let Some(manufacturer) = &device.manufacturer {
            details.push(format!("manufacturer={}", manufacturer));
        }
        if let Some(vid_pid) = vid_pid(device) {
            details.push(format!("vid:pid={}", vid_pid));
        }
        if let Some(capacity) = &device.capacity {
            details.push(format!("capacity={}", capacity));
        }
        if let Some(serial) = &device.serial {
            details.push(format!("serial={}", serial));
        }
        if !device.volumes.is_empty() {
            let volumes = device
                .volumes
                .iter()
                .map(volume_summary)
                .collect::<Vec<_>>()
                .join("; ");
            details.push(format!("volumes=[{}]", volumes));
        }
        if !device.storages.is_empty() {
            let storages = device
                .storages
                .iter()
                .map(storage_summary)
                .collect::<Vec<_>>()
                .join("; ");
            details.push(format!("storages=[{}]", storages));
        }
        if !details.is_empty() {
            println!("      {}", details.join(", "));
        }
    }
    if warnings.is_empty() {
        println!("Warnings   : none");
    } else {
        println!("Warnings ({}):", warnings.len());
        for warning in &warnings {
            println!("  - {}", warning);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) fn cli_args(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn parse_args_handles_help_version_and_defaults() {
        assert_eq!(parse_args(cli_args(&["--help"])), Ok(CliOutcome::Help));
        assert_eq!(parse_args(cli_args(&["-h"])), Ok(CliOutcome::Help));
        assert_eq!(
            parse_args(cli_args(&["--version"])),
            Ok(CliOutcome::Version)
        );
        assert_eq!(parse_args(cli_args(&["-V"])), Ok(CliOutcome::Version));
        assert_eq!(
            parse_args(cli_args(&[])),
            Ok(CliOutcome::Run(CliOptions {
                format: OutputFormat::Yasb,
                doctor: false,
                debug: false,
                config: None,
            }))
        );
    }

    #[test]
    fn parse_args_parses_format_config_and_flags() {
        assert_eq!(
            parse_args(cli_args(&[
                "--format",
                "json",
                "--doctor",
                "--debug",
                "--config",
                "custom.json"
            ])),
            Ok(CliOutcome::Run(CliOptions {
                format: OutputFormat::Json,
                doctor: true,
                debug: true,
                config: Some(PathBuf::from("custom.json")),
            }))
        );
        assert_eq!(
            parse_args(cli_args(&["--format=PLAIN", "--config=other.json"])),
            Ok(CliOutcome::Run(CliOptions {
                format: OutputFormat::Plain,
                doctor: false,
                debug: false,
                config: Some(PathBuf::from("other.json")),
            }))
        );
    }

    #[test]
    fn parse_args_reports_invalid_arguments() {
        assert!(parse_args(cli_args(&["--format", "xml"])).is_err());
        assert!(parse_args(cli_args(&["--format"])).is_err());
        assert!(parse_args(cli_args(&["--format="])).is_err());
        assert!(parse_args(cli_args(&["--config"])).is_err());
        assert!(parse_args(cli_args(&["--config="])).is_err());
        assert!(parse_args(cli_args(&["--unknown"])).is_err());
    }
}
