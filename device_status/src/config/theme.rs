use serde::Deserialize;

use super::is_hex_color;
use crate::model::{clean_opt, Style, Theme};

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThemeConfig {
    #[serde(default)]
    pub(crate) board: Option<ThemeStyle>,
    #[serde(default)]
    pub(crate) drive: Option<DriveThemeConfig>,
    #[serde(default)]
    pub(crate) phone: Option<PhoneThemeConfig>,
    #[serde(default)]
    pub(crate) text: Option<ThemeColorConfig>,
    #[serde(default)]
    pub(crate) overflow: Option<ThemeColorConfig>,
    #[serde(default)]
    pub(crate) separator: Option<ThemeColorConfig>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct DriveThemeConfig {
    #[serde(default)]
    pub(crate) removable: Option<ThemeStyle>,
    #[serde(default)]
    pub(crate) external: Option<ThemeStyle>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct PhoneThemeConfig {
    #[serde(default)]
    pub(crate) android: Option<ThemeStyle>,
    #[serde(default)]
    pub(crate) iphone: Option<ThemeStyle>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThemeStyle {
    #[serde(default)]
    pub(crate) icon: Option<String>,
    #[serde(default)]
    pub(crate) color: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThemeColorConfig {
    #[serde(default)]
    pub(crate) color: Option<String>,
}

fn parse_theme_color(
    value: Option<String>,
    label: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let value = clean_opt(value)?;
    if is_hex_color(&value) {
        Some(value)
    } else {
        warnings.push(format!(
            "{}: invalid color {:?} (expected #RGB, #RGBA, #RRGGBB or #RRGGBBAA); ignored.",
            label, value
        ));
        None
    }
}

fn parse_theme_style(style: Option<ThemeStyle>, label: &str, warnings: &mut Vec<String>) -> Style {
    let Some(ThemeStyle { icon, color }) = style else {
        return Style::default();
    };
    Style {
        icon: clean_opt(icon),
        color: parse_theme_color(color, &format!("{}.color", label), warnings),
    }
}

pub(super) fn parse_theme_config(
    config: ThemeConfig,
    source: &str,
    warnings: &mut Vec<String>,
) -> Theme {
    let mut theme = Theme::default();
    let label = format!("Config {}:", source);
    theme.board = parse_theme_style(config.board, &format!("{} theme.board", label), warnings);
    if let Some(drive) = config.drive {
        theme.drive_removable = parse_theme_style(
            drive.removable,
            &format!("{} theme.drive.removable", label),
            warnings,
        );
        theme.drive_external = parse_theme_style(
            drive.external,
            &format!("{} theme.drive.external", label),
            warnings,
        );
    }
    if let Some(phone) = config.phone {
        theme.phone_android = parse_theme_style(
            phone.android,
            &format!("{} theme.phone.android", label),
            warnings,
        );
        theme.phone_iphone = parse_theme_style(
            phone.iphone,
            &format!("{} theme.phone.iphone", label),
            warnings,
        );
    }
    if let Some(text) = config.text {
        theme.text_color =
            parse_theme_color(text.color, &format!("{} theme.text.color", label), warnings);
    }
    if let Some(overflow) = config.overflow {
        theme.overflow_color = parse_theme_color(
            overflow.color,
            &format!("{} theme.overflow.color", label),
            warnings,
        );
    }
    if let Some(separator) = config.separator {
        theme.separator_color = parse_theme_color(
            separator.color,
            &format!("{} theme.separator.color", label),
            warnings,
        );
    }
    theme
}
