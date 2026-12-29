use std::path::PathBuf;

use crate::config::{LoadedConfig, MAX_CACHE_TTL_SECONDS};
use crate::format::OutputFormat;
use crate::model::{
    label_template_error, CompactMode, DisplayOptions, DisplaySources, ValueSource,
};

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
    pub(crate) label_template: Option<String>,
    pub(crate) refresh_cache: bool,
    pub(crate) clear_cache: bool,
    pub(crate) cache_path: Option<PathBuf>,
    pub(crate) cache_ttl: Option<u64>,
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
        label_template: None,
        refresh_cache: false,
        clear_cache: false,
        cache_path: None,
        cache_ttl: None,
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
            "--refresh-cache" => options.refresh_cache = true,
            "--clear-cache" => options.clear_cache = true,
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
            "--label-template" => {
                let value = next_value(&mut iter, "--label-template")?;
                options.label_template = Some(parse_label_template(&value)?);
            }
            "--config" => {
                let value = next_value(&mut iter, "--config")?;
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            "--cache-path" => {
                let value = next_value(&mut iter, "--cache-path")?;
                if value.trim().is_empty() {
                    return Err("--cache-path requires a non-empty path".to_string());
                }
                options.cache_path = Some(PathBuf::from(value));
            }
            "--cache-ttl" => {
                let value = next_value(&mut iter, "--cache-ttl")?;
                options.cache_ttl = Some(parse_cache_ttl(&value)?);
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
            other if other.starts_with("--label-template=") => {
                let value = &other["--label-template=".len()..];
                options.label_template = Some(parse_label_template(value)?);
            }
            other if other.starts_with("--config=") => {
                let value = &other["--config=".len()..];
                if value.trim().is_empty() {
                    return Err("--config requires a non-empty path".to_string());
                }
                options.config = Some(PathBuf::from(value));
            }
            other if other.starts_with("--cache-path=") => {
                let value = &other["--cache-path=".len()..];
                if value.trim().is_empty() {
                    return Err("--cache-path requires a non-empty path".to_string());
                }
                options.cache_path = Some(PathBuf::from(value));
            }
            other if other.starts_with("--cache-ttl=") => {
                let value = &other["--cache-ttl=".len()..];
                options.cache_ttl = Some(parse_cache_ttl(value)?);
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
    }
    Ok(CliOutcome::Run(options))
}

fn parse_label_template(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("--label-template requires a non-empty template".to_string());
    }
    if let Some(err) = label_template_error(trimmed) {
        return Err(format!("invalid --label-template: {}", err));
    }
    Ok(trimmed.to_string())
}

fn parse_cache_ttl(value: &str) -> Result<u64, String> {
    let ttl = value
        .parse::<u64>()
        .map_err(|_| format!("--cache-ttl expects seconds, got {:?}", value))?;
    if ttl > MAX_CACHE_TTL_SECONDS {
        return Err(format!(
            "--cache-ttl must be between 0 and {} seconds",
            MAX_CACHE_TTL_SECONDS
        ));
    }
    Ok(ttl)
}

pub(crate) fn resolve_runtime_overrides(config: &mut LoadedConfig, options: &CliOptions) {
    if let Some(ttl) = options.cache_ttl {
        config.cache_ttl_seconds = ttl;
        config.cache_ttl_source = ValueSource::Cli;
    }
}

pub(crate) fn apply_display_overrides_tracked(
    display: &mut DisplayOptions,
    sources: &mut DisplaySources,
    options: &CliOptions,
) {
    if let Some(mode) = options.compact_mode {
        display.compact_mode = mode;
        sources.compact_mode = ValueSource::Cli;
    }
    if let Some(value) = options.max_items {
        display.max_items = if value == 0 { None } else { Some(value) };
        sources.max_items = ValueSource::Cli;
    }
    if let Some(value) = options.max_label_length {
        display.max_label_length = if value == 0 { None } else { Some(value) };
        sources.max_label_length = ValueSource::Cli;
    }
    if let Some(separator) = &options.separator {
        display.separator = separator.clone();
        sources.separator = ValueSource::Cli;
    }
    if options.no_color {
        display.no_color = true;
        sources.no_color = ValueSource::Cli;
    }
    if let Some(label) = &options.empty_label {
        display.empty_label = label.clone();
        sources.empty_label = ValueSource::Cli;
    }
    if options.hide_when_empty {
        display.hide_when_empty = true;
        sources.hide_when_empty = ValueSource::Cli;
    }
    if options.show_cache_age {
        display.show_cache_age = true;
        sources.show_cache_age = ValueSource::Cli;
    }
    if let Some(template) = &options.label_template {
        display.label_template = Some(template.clone());
        sources.label_template = ValueSource::Cli;
    }
}

pub(crate) fn apply_display_overrides(display: &mut DisplayOptions, options: &CliOptions) {
    let mut sources = DisplaySources::default();
    apply_display_overrides_tracked(display, &mut sources, options);
}

pub(crate) fn print_help() {
    println!(
        "device_status {}\n\nUSAGE:\n    device_status [OPTIONS]\n\nOPTIONS:\n    --format <yasb|json|plain|waybar>  Output format (default: yasb)\n    --compact-mode <full|icons|count>  Bar chip style (default: full)\n    --max-items <N>                    Show at most N devices, then +K (0 = unlimited)\n    --max-label-length <N>             Truncate device labels to N chars (0 = unlimited)\n    --separator <text>                 Separator between chips (default: \" \u{2022} \")\n    --no-color                         Emit bar labels without inline colors\n    --empty-label <text>               Label when no devices are connected\n    --hide-when-empty                  Emit an empty compact label when no devices\n    --show-cache-age                   Add cache age to the tooltip\n    --label-template <text>            Custom chip template using {{icon}}, {{name}}, {{port}}, {{label}}, {{kind}}\n    --clear-cache                      Remove the cached drive/phone results and exit\n    --cache-path <path>                Override the cache file path\n    --cache-ttl <seconds>              Override the cache TTL (0-3600)\n    --doctor, --diagnose               Print a fresh diagnostic report and exit\n    --watch                            Keep the cache fresh in the background\n    --debug                            Print debug diagnostics to stderr\n    --config <path>                    Use a specific config file (.json or .toml)\n    -h, --help                         Print help\n    -V, --version                      Print version\n\nENVIRONMENT:\n    DEVICE_STATUS_CONFIG     Override the config file path (.json or .toml)\n    DEVICE_STATUS_CACHE_PATH Override the cache file path\n    DEVICE_STATUS_CACHE_TTL  Override the cache TTL in seconds\n    DEVICE_STATUS_DEBUG      Enable debug output (same as --debug)\n\nDefault config: %USERPROFILE%\\.config\\device_status\\config.toml (or config.json)",
        env!("CARGO_PKG_VERSION")
    );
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
            label_template: None,
            refresh_cache: false,
            clear_cache: false,
            cache_path: None,
            cache_ttl: None,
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
            "--label-template",
            "{icon} {name} ({port})",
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
        assert_eq!(
            options.label_template.as_deref(),
            Some("{icon} {name} ({port})")
        );
    }

    #[test]
    fn parse_args_parses_cache_controls() {
        let parsed = parse_args(cli_args(&[
            "--clear-cache",
            "--cache-path=isolated.json",
            "--cache-ttl",
            "30",
        ]));
        let Ok(CliOutcome::Run(options)) = parsed else {
            panic!("expected run options, got {parsed:?}");
        };
        assert!(options.clear_cache);
        assert_eq!(options.cache_path, Some(PathBuf::from("isolated.json")));
        assert_eq!(options.cache_ttl, Some(30));
        assert_eq!(
            parse_args(cli_args(&["--refresh-cache"])),
            Ok(CliOutcome::Run({
                let mut expected = default_cli();
                expected.refresh_cache = true;
                expected
            }))
        );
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
        assert!(parse_args(cli_args(&["--cache-path"])).is_err());
        assert!(parse_args(cli_args(&["--cache-path="])).is_err());
        assert!(parse_args(cli_args(&["--cache-ttl", "abc"])).is_err());
        assert!(parse_args(cli_args(&["--cache-ttl", "3601"])).is_err());
        assert!(parse_args(cli_args(&["--label-template"])).is_err());
        assert!(parse_args(cli_args(&["--label-template="])).is_err());
        assert!(parse_args(cli_args(&["--label-template", "{bogus}"])).is_err());
        assert!(parse_args(cli_args(&["--unknown"])).is_err());
    }
}
