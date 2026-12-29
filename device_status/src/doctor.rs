use std::time::Instant;

use crate::cache::{cache_path, diagnose_cache, CACHE_VERSION};
use crate::cli::{apply_display_overrides_tracked, resolve_runtime_overrides, CliOptions};
use crate::config::{filter_ignored, load_config, ConfigFormat, LoadedConfig};
use crate::detect::{detect_usb_extras_timed, resolve_serial_ports, ScanTimings};
use crate::format::{
    device_label, kind_label, sort_devices, storage_summary, vid_pid, volume_summary,
};
use crate::model::{DeviceInfo, DisplayOptions, DisplaySources, ValueSource};
use crate::platform::usb_device_signature;

struct DoctorScan {
    devices: Vec<DeviceInfo>,
    warnings: Vec<String>,
    serial_elapsed_ms: f64,
    serial_count: usize,
    extras_elapsed_ms: f64,
    extras_count: usize,
    timings: ScanTimings,
    ignored: usize,
}

pub(crate) fn run_doctor(options: &CliOptions) -> i32 {
    println!("device_status {}", env!("CARGO_PKG_VERSION"));
    let mut config = load_config(options.config.as_deref());
    resolve_runtime_overrides(&mut config, options);
    let mut display = config.display.clone();
    let mut display_sources = config.display_sources.clone();
    apply_display_overrides_tracked(&mut display, &mut display_sources, options);

    print_config_summary(&config, &display, &display_sources);
    print_cache_section(&config);
    let scan = scan_devices(&mut config);
    print_scan_summary(&scan);
    print_devices(&scan.devices);
    print_warnings(&scan.warnings);
    0
}

fn config_status_line(config: &LoadedConfig) -> String {
    match (&config.path, config.found, config.valid) {
        (None, _, _) => "default path unavailable (using defaults)".to_string(),
        (Some(path), false, _) if config.warnings.is_empty() => {
            format!("not found (using defaults): {}", path.display())
        }
        (Some(path), false, _) => format!("not found: {}", path.display()),
        (Some(path), true, true) => format!(
            "loaded {} board override(s) from {} ({})",
            config.overrides.len(),
            path.display(),
            config.format.map(ConfigFormat::as_str).unwrap_or("JSON")
        ),
        (Some(path), true, false) => format!("invalid: {}", path.display()),
    }
}

fn print_config_summary(
    config: &LoadedConfig,
    display: &DisplayOptions,
    display_sources: &DisplaySources,
) {
    println!("Config     : {}", config_status_line(config));
    println!(
        "Cache TTL  : {}s [{}]",
        config.cache_ttl_seconds,
        config.cache_ttl_source.as_str()
    );
    println!(
        "Theme      : {}",
        if config.theme.is_default() {
            "defaults"
        } else {
            "custom theme [config]"
        }
    );
    println!("Display    :");
    print_display_section(display, display_sources);
    print_ignore_line(config);
    println!(
        "USB snapshot: {}",
        usb_device_signature().unwrap_or_else(|| "unavailable".to_string())
    );
}

fn print_display_option(label: &str, value: String, source: ValueSource) {
    println!("  {:<17}: {} [{}]", label, value, source.as_str());
}

fn print_display_section(display: &DisplayOptions, sources: &DisplaySources) {
    print_display_option(
        "compact_mode",
        display.compact_mode.as_str().to_string(),
        sources.compact_mode,
    );
    print_display_option(
        "max_items",
        display
            .max_items
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unlimited".to_string()),
        sources.max_items,
    );
    print_display_option(
        "max_label_length",
        display
            .max_label_length
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unlimited".to_string()),
        sources.max_label_length,
    );
    print_display_option(
        "separator",
        format!("{:?}", display.separator),
        sources.separator,
    );
    print_display_option("no_color", display.no_color.to_string(), sources.no_color);
    print_display_option(
        "empty_label",
        format!("{:?}", display.empty_label),
        sources.empty_label,
    );
    print_display_option(
        "hide_when_empty",
        display.hide_when_empty.to_string(),
        sources.hide_when_empty,
    );
    print_display_option(
        "show_cache_age",
        display.show_cache_age.to_string(),
        sources.show_cache_age,
    );
    print_display_option(
        "label_template",
        display
            .label_template
            .clone()
            .unwrap_or_else(|| "default".to_string()),
        sources.label_template,
    );
}

fn print_ignore_line(config: &LoadedConfig) {
    let ignore_source = if config.found && config.valid {
        "config"
    } else {
        "default"
    };
    println!(
        "Ignore     : {} rule(s) [{}] (ports={}, vids={}, pids={}, serials={}, names={}, drive_letters={}, container_ids={}, pnp_classes={}, kinds={})",
        config.ignore.len(),
        ignore_source,
        config.ignore.ports.len(),
        config.ignore.vids.len(),
        config.ignore.pids.len(),
        config.ignore.serials.len(),
        config.ignore.names.len(),
        config.ignore.drive_letters.len(),
        config.ignore.container_ids.len(),
        config.ignore.pnp_classes.len(),
        config.ignore.kinds.len()
    );
}

fn print_cache_section(config: &LoadedConfig) {
    let path = cache_path();
    let diagnosis = diagnose_cache(&path, config.cache_ttl_seconds, &config.theme);
    if diagnosis.readable {
        let schema = if diagnosis.version == Some(CACHE_VERSION) {
            "current"
        } else {
            "stale schema"
        };
        println!(
            "Cache      : {} (version {}, {}, age {}s, {} device(s), {} warning(s))",
            diagnosis.path.display(),
            diagnosis.version.unwrap_or(0),
            schema,
            diagnosis.age_seconds.unwrap_or(0),
            diagnosis.devices,
            diagnosis.warnings
        );
        println!(
            "Cache check: signature {}, theme {}",
            if diagnosis.signature_matches {
                "matches"
            } else {
                "differs"
            },
            if diagnosis.theme_matches {
                "matches"
            } else {
                "differs"
            }
        );
    } else {
        println!(
            "Cache      : {} ({})",
            diagnosis.path.display(),
            if diagnosis.present {
                "unreadable"
            } else {
                "missing"
            }
        );
    }
    println!("Cache state: {}", diagnosis.summary());
}

fn scan_devices(config: &mut LoadedConfig) -> DoctorScan {
    let serial_start = Instant::now();
    let (mut devices, serial_warnings) = resolve_serial_ports(&config.overrides, &config.theme);
    let serial_elapsed = serial_start.elapsed();
    let serial_count = devices.len();
    let mut warnings = std::mem::take(&mut config.warnings);
    warnings.extend(serial_warnings);

    let extras_start = Instant::now();
    let (extras, extra_warnings, timings) = detect_usb_extras_timed(&config.theme);
    let extras_elapsed = extras_start.elapsed();
    let extras_count = extras.len();
    warnings.extend(extra_warnings);
    devices.extend(extras);
    let ignored = filter_ignored(&mut devices, &config.ignore);
    sort_devices(&mut devices);

    DoctorScan {
        devices,
        warnings,
        serial_elapsed_ms: serial_elapsed.as_secs_f64() * 1000.0,
        serial_count,
        extras_elapsed_ms: extras_elapsed.as_secs_f64() * 1000.0,
        extras_count,
        timings,
        ignored,
    }
}

fn print_scan_summary(scan: &DoctorScan) {
    println!(
        "Serial scan: {:.1} ms, {} device(s)",
        scan.serial_elapsed_ms, scan.serial_count
    );
    println!(
        "USB scan   : {:.1} ms, {} device(s) [storage {:.1} ms, phones {:.1} ms, WPD {:.1} ms]",
        scan.extras_elapsed_ms,
        scan.extras_count,
        scan.timings.storage_ms,
        scan.timings.phones_ms,
        scan.timings.wpd_ms
    );
    println!("Ignored    : {} device(s)", scan.ignored);
}

fn print_devices(devices: &[DeviceInfo]) {
    println!("Devices ({}):", devices.len());
    for device in devices {
        println!("  [{}] {}", kind_label(device.kind), device_label(device));
        let details = device_details(device);
        if !details.is_empty() {
            println!("      {}", details.join(", "));
        }
    }
}

fn device_details(device: &DeviceInfo) -> Vec<String> {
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
    if let Some(container_id) = &device.container_id {
        details.push(format!("container={}", container_id));
    }
    if let Some(description) = &device.description {
        details.push(format!("description={}", description));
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
    details
}

fn print_warnings(warnings: &[String]) {
    if warnings.is_empty() {
        println!("Warnings   : none");
    } else {
        println!("Warnings ({}):", warnings.len());
        for warning in warnings {
            println!("  - {}", warning);
        }
    }
}
