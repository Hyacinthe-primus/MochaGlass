use serde::Deserialize;

use super::normalize_hex4;
use crate::model::{DeviceInfo, DeviceKind};

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct IgnoreConfig {
    #[serde(default)]
    pub(crate) ports: Vec<String>,
    #[serde(default)]
    pub(crate) vids: Vec<String>,
    #[serde(default)]
    pub(crate) pids: Vec<String>,
    #[serde(default)]
    pub(crate) serials: Vec<String>,
    #[serde(default)]
    pub(crate) names: Vec<String>,
    #[serde(default)]
    pub(crate) drive_letters: Vec<String>,
    #[serde(default)]
    pub(crate) container_ids: Vec<String>,
    #[serde(default)]
    pub(crate) pnp_classes: Vec<String>,
    #[serde(default)]
    pub(crate) kinds: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct IgnoreRules {
    pub(crate) ports: Vec<String>,
    pub(crate) vids: Vec<String>,
    pub(crate) pids: Vec<String>,
    pub(crate) serials: Vec<String>,
    pub(crate) names: Vec<String>,
    pub(crate) drive_letters: Vec<String>,
    pub(crate) container_ids: Vec<String>,
    pub(crate) pnp_classes: Vec<String>,
    pub(crate) kinds: Vec<DeviceKind>,
}

fn wildcard_match(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut p, mut v) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_v = 0usize;
    while v < value.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == value[v]) {
            p += 1;
            v += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            star_v = v;
            p += 1;
        } else if let Some(star_pos) = star {
            p = star_pos + 1;
            star_v += 1;
            v = star_v;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn ignore_value_matches(patterns: &[String], value: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| wildcard_match(pattern, value))
}

impl IgnoreRules {
    pub(crate) fn len(&self) -> usize {
        self.ports.len()
            + self.vids.len()
            + self.pids.len()
            + self.serials.len()
            + self.names.len()
            + self.drive_letters.len()
            + self.container_ids.len()
            + self.pnp_classes.len()
            + self.kinds.len()
    }

    pub(crate) fn matches(&self, device: &DeviceInfo) -> bool {
        let port = device.port.trim().to_uppercase();
        let vid = device
            .vid
            .as_deref()
            .map(|value| value.trim().to_uppercase());
        let pid = device
            .pid
            .as_deref()
            .map(|value| value.trim().to_uppercase());
        let serial = device
            .serial
            .as_deref()
            .map(|value| value.trim().to_uppercase());
        let name = device.name.trim().to_lowercase();
        let container_id = device
            .container_id
            .as_deref()
            .map(|value| value.trim().to_lowercase())
            .unwrap_or_default();
        let pnp_class = device
            .description
            .as_deref()
            .map(|value| value.trim().to_uppercase())
            .unwrap_or_default();

        if self.kinds.contains(&device.kind) {
            return true;
        }
        if !port.is_empty() {
            let port_parts: Vec<String> = port
                .split(',')
                .map(|part| part.trim().to_string())
                .filter(|part| !part.is_empty())
                .collect();
            if port_parts
                .iter()
                .any(|part| ignore_value_matches(&self.ports, part))
            {
                return true;
            }
        }
        if self
            .vids
            .iter()
            .any(|ignored| vid.as_deref() == Some(ignored.as_str()))
        {
            return true;
        }
        if self
            .pids
            .iter()
            .any(|ignored| pid.as_deref() == Some(ignored.as_str()))
        {
            return true;
        }
        if let Some(serial) = serial.as_deref() {
            if ignore_value_matches(&self.serials, serial) {
                return true;
            }
        }
        if ignore_value_matches(&self.names, &name) {
            return true;
        }
        if !container_id.is_empty() && ignore_value_matches(&self.container_ids, &container_id) {
            return true;
        }
        if device.kind == DeviceKind::Phone
            && !pnp_class.is_empty()
            && ignore_value_matches(&self.pnp_classes, &pnp_class)
        {
            return true;
        }
        if device.kind == DeviceKind::Drive {
            let letters: Vec<String> = if device.volumes.is_empty() {
                device
                    .port
                    .split(',')
                    .map(|letter| letter.trim().to_uppercase())
                    .filter(|letter| !letter.is_empty())
                    .collect()
            } else {
                device
                    .volumes
                    .iter()
                    .map(|volume| volume.letter.trim().to_uppercase())
                    .collect()
            };
            if letters
                .iter()
                .any(|letter| self.drive_letters.iter().any(|ignored| ignored == letter))
            {
                return true;
            }
        }
        false
    }
}

pub(crate) fn filter_ignored(devices: &mut Vec<DeviceInfo>, rules: &IgnoreRules) -> usize {
    if rules.len() == 0 {
        return 0;
    }
    let before = devices.len();
    devices.retain(|device| !rules.matches(device));
    before - devices.len()
}

fn parse_pattern_list(
    values: Vec<String>,
    target: &mut Vec<String>,
    field: &str,
    source: &str,
    uppercase: bool,
    warnings: &mut Vec<String>,
) {
    for value in values {
        let value = value.trim();
        let value = if uppercase {
            value.to_uppercase()
        } else {
            value.to_lowercase()
        };
        if value.is_empty() {
            warnings.push(format!(
                "Config {}: ignore.{} contains an empty entry; ignored.",
                source, field
            ));
        } else {
            target.push(value);
        }
    }
}

fn parse_kind_list(
    values: Vec<String>,
    target: &mut Vec<DeviceKind>,
    source: &str,
    warnings: &mut Vec<String>,
) {
    for value in values {
        match value.trim().to_ascii_lowercase().as_str() {
            "board" => target.push(DeviceKind::Board),
            "drive" => target.push(DeviceKind::Drive),
            "phone" => target.push(DeviceKind::Phone),
            _ => warnings.push(format!(
                "Config {}: ignore.kinds has invalid kind {:?} (expected board, drive or phone); entry ignored.",
                source, value
            )),
        }
    }
}

fn parse_hex_list(
    values: Vec<String>,
    target: &mut Vec<String>,
    field: &str,
    source: &str,
    warnings: &mut Vec<String>,
) {
    for value in values {
        match normalize_hex4(&value) {
            Some(value) => target.push(value),
            None => warnings.push(format!(
                "Config {}: ignore.{} has invalid hex value {:?}; entry ignored.",
                source, field, value
            )),
        }
    }
}

fn parse_drive_letter_list(
    values: Vec<String>,
    target: &mut Vec<String>,
    source: &str,
    warnings: &mut Vec<String>,
) {
    for value in values {
        let mut value = value.trim().trim_end_matches('\\').to_uppercase();
        if value.len() == 1
            && value
                .chars()
                .next()
                .map(|ch| ch.is_ascii_alphabetic())
                .unwrap_or(false)
        {
            value.push(':');
        }
        let valid = value.len() == 2
            && value.ends_with(':')
            && value
                .chars()
                .next()
                .map(|ch| ch.is_ascii_alphabetic())
                .unwrap_or(false);
        if valid {
            target.push(value);
        } else {
            warnings.push(format!(
                "Config {}: ignore.drive_letters has invalid drive letter {:?}; entry ignored.",
                source, value
            ));
        }
    }
}

pub(super) fn parse_ignore_config(
    config: IgnoreConfig,
    source: &str,
    warnings: &mut Vec<String>,
) -> IgnoreRules {
    let mut rules = IgnoreRules::default();
    parse_pattern_list(
        config.ports,
        &mut rules.ports,
        "ports",
        source,
        true,
        warnings,
    );
    parse_pattern_list(
        config.serials,
        &mut rules.serials,
        "serials",
        source,
        true,
        warnings,
    );
    parse_pattern_list(
        config.names,
        &mut rules.names,
        "names",
        source,
        false,
        warnings,
    );
    parse_pattern_list(
        config.container_ids,
        &mut rules.container_ids,
        "container_ids",
        source,
        false,
        warnings,
    );
    parse_pattern_list(
        config.pnp_classes,
        &mut rules.pnp_classes,
        "pnp_classes",
        source,
        true,
        warnings,
    );
    parse_kind_list(config.kinds, &mut rules.kinds, source, warnings);
    parse_hex_list(config.vids, &mut rules.vids, "vids", source, warnings);
    parse_hex_list(config.pids, &mut rules.pids, "pids", source, warnings);
    parse_drive_letter_list(
        config.drive_letters,
        &mut rules.drive_letters,
        source,
        warnings,
    );
    rules
}
