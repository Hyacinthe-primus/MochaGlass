use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::debug::debug_enabled;
use crate::detect::{detect_usb_extras, refresh_volatile_details};
use crate::model::{DeviceInfo, Theme};
use crate::platform::usb_device_signature;

pub(crate) const CACHE_VERSION: u32 = 6;
const CACHE_LOCK_STALE_SECONDS: u64 = 30;
const CACHE_WAIT_ATTEMPTS: u32 = 10;
const CACHE_WAIT_MILLIS: u64 = 100;
const STALE_REFRESH_FALLBACK_SECONDS: u64 = 120;
const WATCH_INTERVAL_SECONDS: u64 = 2;
const WATCH_LIGHT_REFRESH_SECONDS: u64 = 10;

static CACHE_PATH_OVERRIDE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

#[derive(Serialize, Deserialize)]
pub(crate) struct Cache {
    pub(crate) version: u32,
    pub(crate) timestamp: u64,
    pub(crate) devices: Vec<DeviceInfo>,
    #[serde(default)]
    pub(crate) warnings: Vec<String>,
    #[serde(default)]
    pub(crate) signature: Option<String>,
    #[serde(default)]
    pub(crate) theme_signature: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CacheRefreshReason {
    Fresh,
    Missing,
    Unreadable,
    SchemaMismatch,
    SignatureChanged,
    ThemeChanged,
    TtlExpired,
}

#[derive(Debug)]
pub(crate) struct CacheDiagnosis {
    pub(crate) path: PathBuf,
    pub(crate) present: bool,
    pub(crate) readable: bool,
    pub(crate) version: Option<u32>,
    pub(crate) age_seconds: Option<u64>,
    pub(crate) devices: usize,
    pub(crate) warnings: usize,
    pub(crate) ttl_seconds: u64,
    pub(crate) signature_matches: bool,
    pub(crate) theme_matches: bool,
    pub(crate) lock_busy: bool,
    pub(crate) cached_signature: Option<String>,
    pub(crate) current_signature: Option<String>,
    pub(crate) reason: CacheRefreshReason,
}

impl CacheDiagnosis {
    pub(crate) fn summary(&self) -> String {
        let reason = match self.reason {
            CacheRefreshReason::Fresh => format!(
                "fresh (age {}s < TTL {}s; USB signature matches; theme matches)",
                self.age_seconds.unwrap_or(0),
                self.ttl_seconds
            ),
            CacheRefreshReason::Missing => "missing (a fresh scan will be performed)".to_string(),
            CacheRefreshReason::Unreadable => {
                "unreadable or invalid JSON (a fresh scan will be performed)".to_string()
            }
            CacheRefreshReason::SchemaMismatch => format!(
                "stale schema version {} (expected {})",
                self.version.unwrap_or(0),
                CACHE_VERSION
            ),
            CacheRefreshReason::SignatureChanged => format!(
                "stale: USB topology signature changed (cached {}, current {})",
                self.cached_signature.as_deref().unwrap_or("none"),
                self.current_signature.as_deref().unwrap_or("unavailable")
            ),
            CacheRefreshReason::ThemeChanged => "stale: theme/config signature changed".to_string(),
            CacheRefreshReason::TtlExpired => format!(
                "stale: cache age {}s >= TTL {}s",
                self.age_seconds.unwrap_or(0),
                self.ttl_seconds
            ),
        };
        if self.lock_busy {
            format!("{}; refresh lock is currently held", reason)
        } else {
            reason
        }
    }
}

fn cache_override_slot() -> &'static Mutex<Option<PathBuf>> {
    CACHE_PATH_OVERRIDE.get_or_init(|| Mutex::new(None))
}

pub(crate) fn set_cache_path_override(path: Option<PathBuf>) {
    if let Ok(mut guard) = cache_override_slot().lock() {
        *guard = path;
    }
}

fn resolve_cache_path(override_path: Option<PathBuf>, env_path: Option<&str>) -> PathBuf {
    if let Some(path) = override_path {
        return path;
    }
    if let Some(path) = env_path {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    std::env::temp_dir().join("device_status_extras_cache.json")
}

pub(crate) fn cache_path() -> PathBuf {
    let override_path = cache_override_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let env_path = std::env::var("DEVICE_STATUS_CACHE_PATH").ok();
    resolve_cache_path(override_path, env_path.as_deref())
}

fn cache_lock_path() -> PathBuf {
    cache_path().with_extension("lock")
}

pub(crate) fn clear_cache() -> bool {
    let path = cache_path();
    match fs::remove_file(&path) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            if debug_enabled() {
                eprintln!("[debug] could not remove cache {}: {}", path.display(), err);
            }
            false
        }
    }
}

pub(crate) fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn cache_is_fresh(now: u64, timestamp: u64, ttl: u64) -> bool {
    now >= timestamp && now - timestamp < ttl
}

fn signature_matches(cached: &Option<String>, current: Option<&str>) -> bool {
    match current {
        Some(current) => cached.as_deref() == Some(current),
        None => true,
    }
}

fn theme_signature(theme: &Theme) -> String {
    theme.fingerprint()
}

fn theme_matches(cached: &Cache, theme_sig: &str) -> bool {
    cached.theme_signature.as_deref() == Some(theme_sig)
}

fn classify_refresh_reason(
    schema_ok: bool,
    signature_matches: bool,
    theme_matches: bool,
    ttl_fresh: bool,
) -> CacheRefreshReason {
    if !schema_ok {
        CacheRefreshReason::SchemaMismatch
    } else if !signature_matches {
        CacheRefreshReason::SignatureChanged
    } else if !theme_matches {
        CacheRefreshReason::ThemeChanged
    } else if !ttl_fresh {
        CacheRefreshReason::TtlExpired
    } else {
        CacheRefreshReason::Fresh
    }
}

pub(crate) fn read_cache(path: &Path) -> Option<Cache> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Cache>(&raw).ok()
}

pub(crate) fn diagnose_cache(path: &Path, ttl_seconds: u64, theme: &Theme) -> CacheDiagnosis {
    let present = path.exists();
    let current_signature = usb_device_signature();
    let theme_sig = theme_signature(theme);
    let lock_busy = cache_lock_path().exists();
    if !present {
        return CacheDiagnosis {
            path: path.to_path_buf(),
            present: false,
            readable: false,
            version: None,
            age_seconds: None,
            devices: 0,
            warnings: 0,
            ttl_seconds,
            signature_matches: false,
            theme_matches: false,
            lock_busy,
            cached_signature: None,
            current_signature,
            reason: CacheRefreshReason::Missing,
        };
    }
    let Some(cache) = read_cache(path) else {
        return CacheDiagnosis {
            path: path.to_path_buf(),
            present: true,
            readable: false,
            version: None,
            age_seconds: None,
            devices: 0,
            warnings: 0,
            ttl_seconds,
            signature_matches: false,
            theme_matches: false,
            lock_busy,
            cached_signature: None,
            current_signature,
            reason: CacheRefreshReason::Unreadable,
        };
    };
    let now = current_unix_seconds();
    let age = now.saturating_sub(cache.timestamp);
    let signature_ok = signature_matches(&cache.signature, current_signature.as_deref());
    let theme_ok = theme_matches(&cache, &theme_sig);
    let ttl_fresh = cache_is_fresh(now, cache.timestamp, ttl_seconds);
    let reason = classify_refresh_reason(
        cache.version == CACHE_VERSION,
        signature_ok,
        theme_ok,
        ttl_fresh,
    );
    CacheDiagnosis {
        path: path.to_path_buf(),
        present: true,
        readable: true,
        version: Some(cache.version),
        age_seconds: Some(age),
        devices: cache.devices.len(),
        warnings: cache.warnings.len(),
        ttl_seconds,
        signature_matches: signature_ok,
        theme_matches: theme_ok,
        lock_busy,
        cached_signature: cache.signature,
        current_signature,
        reason,
    }
}

fn write_cache_atomic(path: &Path, json: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp_path = parent.join(format!(
        ".device_status_cache.{}.{}.tmp",
        std::process::id(),
        stamp
    ));
    fs::write(&temp_path, json)?;
    match fs::rename(&temp_path, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temp_path);
            Err(err)
        }
    }
}

fn try_acquire_lock(lock_path: &Path) -> bool {
    let create = || {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock_path)
    };
    if create().is_ok() {
        let _ = fs::write(lock_path, format!("{}\n", std::process::id()));
        return true;
    }
    if let Ok(metadata) = fs::metadata(lock_path) {
        if let Ok(modified) = metadata.modified() {
            if let Ok(age) = SystemTime::now().duration_since(modified) {
                if age > Duration::from_secs(CACHE_LOCK_STALE_SECONDS) {
                    let _ = fs::remove_file(lock_path);
                    if create().is_ok() {
                        let _ = fs::write(lock_path, format!("{}\n", std::process::id()));
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn release_lock(lock_path: &Path) {
    let _ = fs::remove_file(lock_path);
}

fn store_cache(
    path: &Path,
    devices: &[DeviceInfo],
    warnings: &[String],
    timestamp: u64,
    signature: Option<String>,
    theme_signature: String,
) {
    let cache = Cache {
        version: CACHE_VERSION,
        timestamp,
        devices: devices.to_vec(),
        warnings: warnings.to_vec(),
        signature,
        theme_signature: Some(theme_signature),
    };
    if let Ok(json) = serde_json::to_string(&cache) {
        if let Err(err) = write_cache_atomic(path, &json) {
            if debug_enabled() {
                eprintln!("[debug] cache write failed: {}", err);
            }
        }
    }
}

/// Force a fresh extras scan while holding the cache lock. Used by the
/// background refresh child and the optional watch loop.
pub(crate) fn refresh_cache_now(theme: &Theme) -> bool {
    let lock_path = cache_lock_path();
    if !try_acquire_lock(&lock_path) {
        if debug_enabled() {
            eprintln!("[debug] cache refresh skipped; lock already held");
        }
        return false;
    }
    let (devices, warnings) = detect_usb_extras(theme);
    let timestamp = current_unix_seconds();
    let signature = usb_device_signature();
    store_cache(
        &cache_path(),
        &devices,
        &warnings,
        timestamp,
        signature,
        theme_signature(theme),
    );
    release_lock(&lock_path);
    true
}

/// Refreshes only cheap volatile fields (drive free space, WPD storage)
/// without changing the cache timestamp or running full WMI discovery.
fn light_refresh_cache() -> bool {
    let lock_path = cache_lock_path();
    if !try_acquire_lock(&lock_path) {
        return false;
    }
    let path = cache_path();
    let Some(cache) = read_cache(&path).filter(|cache| cache.version == CACHE_VERSION) else {
        release_lock(&lock_path);
        return false;
    };
    let mut devices = cache.devices;
    let changed = refresh_volatile_details(&mut devices);
    if changed {
        let updated = Cache {
            version: CACHE_VERSION,
            timestamp: cache.timestamp,
            devices,
            warnings: cache.warnings,
            signature: cache.signature,
            theme_signature: cache.theme_signature,
        };
        if let Ok(json) = serde_json::to_string(&updated) {
            if let Err(err) = write_cache_atomic(&path, &json) {
                if debug_enabled() {
                    eprintln!("[debug] light cache refresh write failed: {}", err);
                }
            }
        }
    }
    release_lock(&lock_path);
    changed
}

fn spawn_background_refresh(config_path: Option<&Path>) -> bool {
    if cache_lock_path().exists() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::process::Command::new(exe);
    command
        .arg("--refresh-cache")
        .arg("--cache-path")
        .arg(cache_path());
    if let Some(config_path) = config_path {
        command.arg("--config").arg(config_path);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    match command.spawn() {
        Ok(_) => true,
        Err(err) => {
            if debug_enabled() {
                eprintln!("[debug] failed to spawn background cache refresh: {}", err);
            }
            false
        }
    }
}

/// Optional resident loop that keeps the extras cache fresh and reacts quickly
/// to native USB topology changes.
pub(crate) fn watch_loop(ttl_seconds: u64, theme: &Theme) -> i32 {
    if debug_enabled() {
        eprintln!("[debug] watch mode started (ttl={}s)", ttl_seconds);
    }
    let interval = Duration::from_secs(WATCH_INTERVAL_SECONDS);
    let theme_sig = theme_signature(theme);
    let mut last_light_refresh = current_unix_seconds();
    let mut tick = |_device_event: bool| {
        let signature = usb_device_signature();
        let cache_path = cache_path();
        let now = current_unix_seconds();
        let needs_refresh = match read_cache(&cache_path) {
            Some(cache) if cache.version == CACHE_VERSION => {
                !cache_is_fresh(now, cache.timestamp, ttl_seconds)
                    || !signature_matches(&cache.signature, signature.as_deref())
                    || !theme_matches(&cache, &theme_sig)
            }
            _ => true,
        };
        if needs_refresh {
            if refresh_cache_now(theme) {
                last_light_refresh = now;
            }
            return;
        }
        if now.saturating_sub(last_light_refresh) >= WATCH_LIGHT_REFRESH_SECONDS
            && light_refresh_cache()
        {
            last_light_refresh = now;
        }
    };

    #[cfg(windows)]
    match crate::platform::run_device_event_loop(interval, &mut tick) {
        Ok(()) => return 0,
        Err(err) => {
            if debug_enabled() {
                eprintln!(
                    "[debug] device event loop unavailable ({}); falling back to polling",
                    err
                );
            }
        }
    }

    loop {
        tick(false);
        std::thread::sleep(interval);
    }
}

fn try_cached_result(
    path: &Path,
    ttl_seconds: u64,
    theme_sig: &str,
) -> Option<(Vec<DeviceInfo>, Vec<String>, u64)> {
    let now = current_unix_seconds();
    let signature = usb_device_signature();
    let cached = read_cache(path).filter(|cache| cache.version == CACHE_VERSION)?;
    if !cache_is_fresh(now, cached.timestamp, ttl_seconds)
        || !signature_matches(&cached.signature, signature.as_deref())
        || !theme_matches(&cached, theme_sig)
    {
        return None;
    }
    Some((
        cached.devices,
        cached.warnings,
        now.saturating_sub(cached.timestamp),
    ))
}

fn maybe_return_stale_cache(
    path: &Path,
    ttl_seconds: u64,
    theme_sig: &str,
    config_path: Option<&Path>,
) -> Option<(Vec<DeviceInfo>, Vec<String>, u64)> {
    if ttl_seconds == 0 {
        return None;
    }
    let cached = read_cache(path).filter(|cache| cache.version == CACHE_VERSION)?;
    let now = current_unix_seconds();
    let age = now.saturating_sub(cached.timestamp);
    let signature = usb_device_signature();
    let usb_match = signature_matches(&cached.signature, signature.as_deref());
    if !usb_match
        || !theme_matches(&cached, theme_sig)
        || age > STALE_REFRESH_FALLBACK_SECONDS
        || !spawn_background_refresh(config_path)
    {
        return None;
    }
    if debug_enabled() {
        eprintln!(
            "[debug] returning stale cache (age {}s); background refresh started",
            age
        );
    }
    Some((cached.devices, cached.warnings, age))
}

fn scan_and_store(
    path: &Path,
    theme: &Theme,
    theme_sig: &str,
) -> (Vec<DeviceInfo>, Vec<String>, u64) {
    let (devices, warnings) = detect_usb_extras(theme);
    let timestamp = current_unix_seconds();
    let signature = usb_device_signature();
    store_cache(
        path,
        &devices,
        &warnings,
        timestamp,
        signature,
        theme_sig.to_string(),
    );
    (devices, warnings, 0)
}

fn wait_for_fresh_cache(
    path: &Path,
    ttl_seconds: u64,
    theme_sig: &str,
) -> Option<(Vec<DeviceInfo>, Vec<String>, u64)> {
    for _ in 0..CACHE_WAIT_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(CACHE_WAIT_MILLIS));
        if let Some(result) = try_cached_result(path, ttl_seconds, theme_sig) {
            return Some(result);
        }
    }
    None
}

fn read_any_valid_cache(path: &Path) -> Option<(Vec<DeviceInfo>, Vec<String>, u64)> {
    let cached = read_cache(path).filter(|cache| cache.version == CACHE_VERSION)?;
    let now = current_unix_seconds();
    Some((
        cached.devices,
        cached.warnings,
        now.saturating_sub(cached.timestamp),
    ))
}

pub(crate) fn get_usb_extras_throttled(
    ttl_seconds: u64,
    theme: &Theme,
    config_path: Option<&Path>,
) -> (Vec<DeviceInfo>, Vec<String>, u64) {
    let path = cache_path();
    let theme_sig = theme_signature(theme);

    if let Some(result) = try_cached_result(&path, ttl_seconds, &theme_sig) {
        return result;
    }
    if let Some(result) = maybe_return_stale_cache(&path, ttl_seconds, &theme_sig, config_path) {
        return result;
    }

    let lock_path = cache_lock_path();
    if try_acquire_lock(&lock_path) {
        let result = try_cached_result(&path, ttl_seconds, &theme_sig)
            .unwrap_or_else(|| scan_and_store(&path, theme, &theme_sig));
        release_lock(&lock_path);
        return result;
    }

    if let Some(result) = wait_for_fresh_cache(&path, ttl_seconds, &theme_sig) {
        return result;
    }
    if let Some(result) = read_any_valid_cache(&path) {
        return result;
    }
    scan_and_store(&path, theme, &theme_sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_cache_path_prefers_override_then_env_then_default() {
        let default = std::env::temp_dir().join("device_status_extras_cache.json");
        assert_eq!(
            resolve_cache_path(Some(PathBuf::from("override.json")), Some("env.json")),
            PathBuf::from("override.json")
        );
        assert_eq!(
            resolve_cache_path(None, Some("  env.json  ")),
            PathBuf::from("env.json")
        );
        assert_eq!(resolve_cache_path(None, Some("   ")), default);
        assert_eq!(resolve_cache_path(None, None), default);
    }

    #[test]
    fn cache_is_fresh_handles_expiry_and_clock_rollback() {
        assert!(cache_is_fresh(100, 100, 10));
        assert!(cache_is_fresh(109, 100, 10));
        assert!(!cache_is_fresh(110, 100, 10));
        assert!(!cache_is_fresh(50, 100, 10));
    }

    #[test]
    fn signature_matches_respects_current_signature() {
        let cached = Some("aaa:1".to_string());
        assert!(signature_matches(&cached, Some("aaa:1")));
        assert!(!signature_matches(&cached, Some("bbb:2")));
        assert!(!signature_matches(&None, Some("aaa:1")));
        assert!(signature_matches(&cached, None));
        assert!(signature_matches(&None, None));
    }

    #[test]
    fn classify_refresh_reason_orders_checks() {
        assert_eq!(
            classify_refresh_reason(true, true, true, true),
            CacheRefreshReason::Fresh
        );
        assert_eq!(
            classify_refresh_reason(false, true, true, true),
            CacheRefreshReason::SchemaMismatch
        );
        assert_eq!(
            classify_refresh_reason(true, false, true, true),
            CacheRefreshReason::SignatureChanged
        );
        assert_eq!(
            classify_refresh_reason(true, true, false, true),
            CacheRefreshReason::ThemeChanged
        );
        assert_eq!(
            classify_refresh_reason(true, true, true, false),
            CacheRefreshReason::TtlExpired
        );
    }

    #[test]
    fn theme_fingerprint_changes_with_theme() {
        let first = Theme::default();
        let mut second = Theme::default();
        second.board.color = Some("#112233".to_string());
        assert_ne!(theme_signature(&first), theme_signature(&second));
    }

    #[test]
    fn write_cache_atomic_replaces_existing_file_without_leaving_temp_files() {
        let dir =
            std::env::temp_dir().join(format!("device_status_test_atomic_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cache.json");
        write_cache_atomic(&path, "first").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "first");
        write_cache_atomic(&path, "second").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "second");
        let temp_files: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(temp_files.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_lock_is_exclusive_and_release_allows_reacquire() {
        let dir =
            std::env::temp_dir().join(format!("device_status_test_lock_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("cache.lock");
        assert!(try_acquire_lock(&lock));
        assert!(!try_acquire_lock(&lock));
        release_lock(&lock);
        assert!(try_acquire_lock(&lock));
        release_lock(&lock);
        assert!(!lock.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
