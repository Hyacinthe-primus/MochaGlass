use serde::Deserialize;

use crate::model::{
    clean_opt, label_template_error, CompactMode, DisplayOptions, DisplaySources, ValueSource,
};

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct DisplayConfig {
    pub(crate) compact_mode: Option<String>,
    pub(crate) max_items: Option<u64>,
    pub(crate) max_label_length: Option<u64>,
    pub(crate) separator: Option<String>,
    pub(crate) no_color: Option<bool>,
    pub(crate) empty_label: Option<String>,
    pub(crate) hide_when_empty: Option<bool>,
    pub(crate) show_cache_age: Option<bool>,
    pub(crate) label_template: Option<String>,
}

pub(super) fn parse_display_config(
    config: DisplayConfig,
    source: &str,
    warnings: &mut Vec<String>,
) -> (DisplayOptions, DisplaySources) {
    let mut display = DisplayOptions::default();
    let mut sources = DisplaySources::default();
    if let Some(mode) = config.compact_mode {
        match mode.trim().to_ascii_lowercase().as_str() {
            "full" => {
                display.compact_mode = CompactMode::Full;
                sources.compact_mode = ValueSource::Config;
            }
            "icons" => {
                display.compact_mode = CompactMode::Icons;
                sources.compact_mode = ValueSource::Config;
            }
            "count" => {
                display.compact_mode = CompactMode::Count;
                sources.compact_mode = ValueSource::Config;
            }
            _ => warnings.push(format!(
                "Config {}: display.compact_mode {:?} is invalid (expected full, icons or count); using full.",
                source, mode
            )),
        }
    }
    if let Some(max_items) = config.max_items {
        display.max_items = if max_items == 0 {
            None
        } else {
            Some(max_items as usize)
        };
        sources.max_items = ValueSource::Config;
    }
    if let Some(max_label_length) = config.max_label_length {
        display.max_label_length = if max_label_length == 0 {
            None
        } else {
            Some(max_label_length as usize)
        };
        sources.max_label_length = ValueSource::Config;
    }
    if let Some(separator) = config.separator {
        display.separator = separator;
        sources.separator = ValueSource::Config;
    }
    if let Some(no_color) = config.no_color {
        display.no_color = no_color;
        sources.no_color = ValueSource::Config;
    }
    if let Some(empty_label) = config.empty_label {
        display.empty_label = empty_label;
        sources.empty_label = ValueSource::Config;
    }
    if let Some(hide_when_empty) = config.hide_when_empty {
        display.hide_when_empty = hide_when_empty;
        sources.hide_when_empty = ValueSource::Config;
    }
    if let Some(show_cache_age) = config.show_cache_age {
        display.show_cache_age = show_cache_age;
        sources.show_cache_age = ValueSource::Config;
    }
    if let Some(template) = config.label_template {
        match clean_opt(Some(template)) {
            Some(template) => match label_template_error(&template) {
                None => {
                    display.label_template = Some(template);
                    sources.label_template = ValueSource::Config;
                }
                Some(err) => warnings.push(format!(
                    "Config {}: display.label_template is invalid ({}); using the default label.",
                    source, err
                )),
            },
            None => warnings.push(format!(
                "Config {}: display.label_template is empty; using the default label.",
                source
            )),
        }
    }
    (display, sources)
}
