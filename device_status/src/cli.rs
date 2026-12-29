use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::cache::{cache_path, current_unix_seconds, read_cache, CACHE_VERSION};
use crate::config::{filter_ignored, load_config};
use crate::detect::{detect_usb_extras_timed, resolve_serial_ports};
use crate::format::{
    device_label, kind_label, sort_devices, storage_summary, vid_pid, volume_summary, OutputFormat,
};
use crate::model::{CompactMode, DisplayOptions};
use crate::platform::usb_device_signature;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CliOptions {
    pub(crate) format: OutputFormat,
    pub(crate) doctor: bool,
    pub(crate) debug: bool,
    pub(crate) config: Option<PathBuf>,
    pub(crate) watch: bool,
    pub(crate) compact_mode: Option<CompactMode>,
    pub(crate) max_items: Option<usize>,
    pub(crate) max_label_length: Option<usize>,
    pub(crate) separator: Option<String>,
    pub(crate) no_color: bool,
    pub(crate) empty_label: Option<String>,
    pub(crate) hide_when_empty: bool,
    pub(crate) show_cache_age: bool,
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
        "waybar" => Ok(OutputFormat::Waybar),
        _ => Err(format!(
            "unknown format {:?} (expected yasb, json, plain or waybar)",
            value
        )),
    }
}

fn parse_compact_mode(value: &str) -> Result<CompactMode, String> {
    match value.to_ascii_lowercase().as_str() {
        "full" => Ok(CompactMode::Full),
        "icons" => Ok(CompactMode::Icons),
        "count" => Ok(CompactMode::Count),
        _ => Err(format!(
            "unknown compact mode {:?} (expected full, icons or count)",
            value
        )),
    }
}

fn parse_count(value: &str, flag: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .map_err(|_| format!("{} expects a non-negative integer, got {:?}", flag, value))
}

fn next_value<I: Iterator<Item = String>>(iter: &mut I, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("{} requires a value", flag))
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
        watch: false,
        compact_mode: None,
        max_items: None,
        max_label_length: None,
        separator: None,
        no_color: false,
        empty_label: None,
        hide_when_empty: false,
        show_cache_age: false,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliOutcome::Help),
            "-V" | "--version" => return Ok(CliOutcome::Version),
            "--doctor" | "--diagnose" => options.doctor = true,
            "--watch" => options.watch = true,
            "--debug" => options.debug = true,
            "--no-color" => options.no_color = true,
            "--hide-when-empty" => options.hide_when_empty = true,
            "--show-cache-age" => options.show_cache_age = true,
            "--format" => {
                let value = next_value(&mut iter, "--format")?;
                options.format = parse_format(&value)?;
            }
            "--compact-mode" => {
                let value = next_value(&mut iter, "--compact-mode")?;
                options.compact_mode = Some(parse_compact_mode(&value)?);
            }
            "--max-items" => {
                let value = next_value(&mut iter, "--max-items")?;
                options.max_items = Some(parse_count(&value, "--max-items")?);
            }
            "--max-label-length" => {
                let value = next_value(&mut iter, "--max-label-length")?;
                options.max_label_length = Some(parse_count(&value, "--max-label-length")?);
            }
            "--separator" => {
                options.separator = Some(next_value(&mut iter, "--separator")?);
            }
            "--empty-label" => {
                options.empty_label = Some(next_value(&mut iter, "--empty-label")?);
            }
            "--config" => {
                let value = next_value(&mut iter, "--config")?;
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            other if other.starts_with("--format=") => {
                let value = &other["--format=".len()..];
                options.format = parse_format(value)?;
            }
            other if other.starts_with("--compact-mode=") => {
                let value = &other["--compact-mode=".len()..];
                options.compact_mode = Some(parse_compact_mode(value)?);
            }
            other if other.starts_with("--max-items=") => {
                let value = &other["--max-items=".len()..];
                options.max_items = Some(parse_count(value, "--max-items")?);
            }
            other if other.starts_with("--max-label-length=") => {
                let value = &other["--max-label-length=".len()..];
                options.max_label_length = Some(parse_count(value, "--max-label-length")?);
            }
            other if other.starts_with("--separator=") => {
                options.separator = Some(other["--separator=".len()..].to_string());
            }
            other if other.starts_with("--empty-label=") => {
                options.empty_label = Some(other["--empty-label=".len()..].to_string());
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

pub(crate) fn apply_display_overrides(display: &mut DisplayOptions, options: &CliOptions) {
    if let Some(mode) = options.compact_mode {
        display.compact_mode = mode;
    }
    if let Some(value) = options.max_items {
        display.max_items = if value == 0 { None } else { Some(value) };
    }
    if let Some(value) = options.max_label_length {
        display.max_label_length = if value == 0 { None } else { Some(value) };
    }
    if let Some(separator) = &options.separator {
        display.separator = separator.clone();
    }
    if options.no_color {
        display.no_color = true;
    }
    if let Some(label) = &options.empty_label {
        display.empty_label = label.clone();
    }
    if options.hide_when_empty {
        display.hide_when_empty = true;
    }
    if options.show_cache_age {
        display.show_cache_age = true;
    }
}

pub(crate) fn print_help() {
    println!(
        "device_status {}\n\nUSAGE:\n    device_status [OPTIONS]\n\nOPTIONS:\n    --format <yasb|json|plain|waybar>  Output format (default: yasb)\n    --compact-mode <full|icons|count>  Bar chip style (default: full)\n    --max-items <N>                    Show at most N devices, then +K (0 = unlimited)\n    --max-label-length <N>             Truncate device labels to N chars (0 = unlimited)\n    --separator <text>                 Separator between chips (default: \" \u{2022} \")\n    --no-color                         Emit bar labels without inline colors\n    --empty-label <text>               Label when no devices are connected\n    --hide-when-empty                  Emit an empty compact label when no devices\n    --show-cache-age                   Add cache age to the tooltip\n    --doctor, --diagnose               Print a fresh diagnostic report and exit\n    --watch                            Keep the cache fresh in the background\n    --debug                            Print debug diagnostics to stderr\n    --config <path>                    Use a specific config file\n    -h, --help                         Print help\n    -V, --version                      Print version\n\nENVIRONMENT:\n    DEVICE_STATUS_CONFIG   Override the config file path\n    DEVICE_STATUS_DEBUG    Enable debug output (same as --debug)\n\nDefault config: %USERPROFILE%\\.config\\device_status\\config.json",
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
    println!(
        "USB snapshot: {}",
        usb_device_signature().unwrap_or_else(|| "unavailable".to_string())
    );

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
    let (extras, extra_warnings, timings) = detect_usb_extras_timed();
    let extras_elapsed = extras_start.elapsed();
    let extras_count = extras.len();
    warnings.extend(extra_warnings);
    devices.extend(extras);
    let ignored = filter_ignored(&mut devices, &config.ignore);
    sort_devices(&mut devices);

    println!(
        "Serial scan: {:.1} ms, {} device(s)",
        serial_elapsed.as_secs_f64() * 1000.0,
        serial_count
    );
    println!(
        "USB scan   : {:.1} ms, {} device(s) [storage {:.1} ms, phones {:.1} ms, WPD {:.1} ms]",
        extras_elapsed.as_secs_f64() * 1000.0,
        extras_count,
        timings.storage_ms,
        timings.phones_ms,
        timings.wpd_ms
    );
    println!("Ignored    : {} device(s)", ignored);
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

    fn cli_args(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    fn default_cli() -> CliOptions {
        CliOptions {
            format: OutputFormat::Yasb,
            doctor: false,
            debug: false,
            config: None,
            watch: false,
            compact_mode: None,
            max_items: None,
            max_label_length: None,
            separator: None,
            no_color: false,
            empty_label: None,
            hide_when_empty: false,
            show_cache_age: false,
        }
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
            Ok(CliOutcome::Run(default_cli()))
        );
        let mut diagnose = default_cli();
        diagnose.doctor = true;
        assert_eq!(
            parse_args(cli_args(&["--diagnose"])),
            Ok(CliOutcome::Run(diagnose))
        );
    }

    #[test]
    fn parse_args_parses_format_config_and_flags() {
        let mut expected = default_cli();
        expected.format = OutputFormat::Json;
        expected.doctor = true;
        expected.debug = true;
        expected.config = Some(PathBuf::from("custom.json"));
        assert_eq!(
            parse_args(cli_args(&[
                "--format",
                "json",
                "--doctor",
                "--debug",
                "--config",
                "custom.json"
            ])),
            Ok(CliOutcome::Run(expected))
        );

        let mut expected = default_cli();
        expected.format = OutputFormat::Plain;
        expected.config = Some(PathBuf::from("other.json"));
        assert_eq!(
            parse_args(cli_args(&["--format=PLAIN", "--config=other.json"])),
            Ok(CliOutcome::Run(expected))
        );
    }

    #[test]
    fn parse_args_parses_display_options() {
        let parsed = parse_args(cli_args(&[
            "--format=waybar",
            "--compact-mode",
            "icons",
            "--max-items=3",
            "--max-label-length",
            "12",
            "--separator",
            " | ",
            "--no-color",
            "--empty-label",
            "None",
            "--hide-when-empty",
            "--show-cache-age",
        ]));
        let Ok(CliOutcome::Run(options)) = parsed else {
            panic!("expected run options, got {parsed:?}");
        };
        assert_eq!(options.format, OutputFormat::Waybar);
        assert_eq!(options.compact_mode, Some(CompactMode::Icons));
        assert_eq!(options.max_items, Some(3));
        assert_eq!(options.max_label_length, Some(12));
        assert_eq!(options.separator.as_deref(), Some(" | "));
        assert!(options.no_color);
        assert_eq!(options.empty_label.as_deref(), Some("None"));
        assert!(options.hide_when_empty);
        assert!(options.show_cache_age);
    }

    #[test]
    fn apply_display_overrides_merges_cli_into_config_display() {
        let mut display = DisplayOptions {
            max_items: Some(7),
            ..Default::default()
        };
        let parsed = parse_args(cli_args(&[
            "--compact-mode=count",
            "--max-items=0",
            "--max-label-length=4",
            "--separator=::",
            "--no-color",
            "--empty-label=X",
            "--hide-when-empty",
            "--show-cache-age",
        ]));
        let Ok(CliOutcome::Run(options)) = parsed else {
            panic!("expected run options, got {parsed:?}");
        };
        apply_display_overrides(&mut display, &options);
        assert_eq!(display.compact_mode, CompactMode::Count);
        assert_eq!(display.max_items, None);
        assert_eq!(display.max_label_length, Some(4));
        assert_eq!(display.separator, "::");
        assert!(display.no_color);
        assert_eq!(display.empty_label, "X");
        assert!(display.hide_when_empty);
        assert!(display.show_cache_age);
    }

    #[test]
    fn parse_args_reports_invalid_arguments() {
        assert!(parse_args(cli_args(&["--format", "xml"])).is_err());
        assert!(parse_args(cli_args(&["--format"])).is_err());
        assert!(parse_args(cli_args(&["--format="])).is_err());
        assert!(parse_args(cli_args(&["--compact-mode", "weird"])).is_err());
        assert!(parse_args(cli_args(&["--compact-mode"])).is_err());
        assert!(parse_args(cli_args(&["--compact-mode="])).is_err());
        assert!(parse_args(cli_args(&["--max-items", "nope"])).is_err());
        assert!(parse_args(cli_args(&["--max-items"])).is_err());
        assert!(parse_args(cli_args(&["--max-label-length", "-1"])).is_err());
        assert!(parse_args(cli_args(&["--separator"])).is_err());
        assert!(parse_args(cli_args(&["--empty-label"])).is_err());
        assert!(parse_args(cli_args(&["--config"])).is_err());
        assert!(parse_args(cli_args(&["--config="])).is_err());
        assert!(parse_args(cli_args(&["--unknown"])).is_err());
    }
}
