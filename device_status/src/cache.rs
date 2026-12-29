use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::debug::debug_enabled;
use crate::detect::detect_usb_extras;
use crate::model::DeviceInfo;
use crate::platform::usb_device_signature;

pub(crate) const CACHE_VERSION: u32 = 5;
const CACHE_LOCK_STALE_SECONDS: u64 = 30;
const CACHE_WAIT_ATTEMPTS: u32 = 10;
const CACHE_WAIT_MILLIS: u64 = 100;
const STALE_REFRESH_FALLBACK_SECONDS: u64 = 120;
const WATCH_INTERVAL_SECONDS: u64 = 2;

#[derive(Serialize, Deserialize)]
pub(crate) struct Cache {
    pub(crate) version: u32,
    pub(crate) timestamp: u64,
    pub(crate) devices: Vec<DeviceInfo>,
    #[serde(default)]
    pub(crate) warnings: Vec<String>,
    #[serde(default)]
    pub(crate) signature: Option<String>,
}

pub(crate) fn cache_path() -> PathBuf {
    std::env::temp_dir().join("device_status_extras_cache.json")
}

fn cache_lock_path() -> PathBuf {
    cache_path().with_extension("lock")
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

pub(crate) fn read_cache(path: &Path) -> Option<Cache> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Cache>(&raw).ok()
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
) {
    let cache = Cache {
        version: CACHE_VERSION,
        timestamp,
        devices: devices.to_vec(),
        warnings: warnings.to_vec(),
        signature,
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
pub(crate) fn refresh_cache_now() -> bool {
    let lock_path = cache_lock_path();
    if !try_acquire_lock(&lock_path) {
        if debug_enabled() {
            eprintln!("[debug] cache refresh skipped; lock already held");
        }
        return false;
    }
    let (devices, warnings) = detect_usb_extras();
    let timestamp = current_unix_seconds();
    let signature = usb_device_signature();
    store_cache(&cache_path(), &devices, &warnings, timestamp, signature);
    release_lock(&lock_path);
    true
}

fn spawn_background_refresh() -> bool {
    if cache_lock_path().exists() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::process::Command::new(exe);
    command
        .arg("--refresh-cache")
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
pub(crate) fn watch_loop(ttl_seconds: u64) -> i32 {
    if debug_enabled() {
        eprintln!("[debug] watch mode started (ttl={}s)", ttl_seconds);
    }
    let interval = Duration::from_secs(WATCH_INTERVAL_SECONDS);
    let mut tick = |_device_event: bool| {
        let signature = usb_device_signature();
        let cache_path = cache_path();
        let now = current_unix_seconds();
        let needs_refresh = match read_cache(&cache_path) {
            Some(cache) if cache.version == CACHE_VERSION => {
                !cache_is_fresh(now, cache.timestamp, ttl_seconds)
                    || !signature_matches(&cache.signature, signature.as_deref())
            }
            _ => true,
        };
        if needs_refresh {
            refresh_cache_now();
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

pub(crate) fn get_usb_extras_throttled(ttl_seconds: u64) -> (Vec<DeviceInfo>, Vec<String>, u64) {
    let cache_path = cache_path();
    let now = current_unix_seconds();
    let signature = usb_device_signature();

    if let Some(cached) = read_cache(&cache_path).filter(|cache| cache.version == CACHE_VERSION) {
        let age = now.saturating_sub(cached.timestamp);
        let fresh = cache_is_fresh(now, cached.timestamp, ttl_seconds)
            && signature_matches(&cached.signature, signature.as_deref());
        if fresh {
            return (cached.devices, cached.warnings, age);
        }

        let topology_changed = !signature_matches(&cached.signature, signature.as_deref());
        if ttl_seconds > 0
            && !topology_changed
            && age <= STALE_REFRESH_FALLBACK_SECONDS
            && spawn_background_refresh()
        {
            if debug_enabled() {
                eprintln!(
                    "[debug] returning stale cache (age {}s); background refresh started",
                    age
                );
            }
            return (cached.devices, cached.warnings, age);
        }
    }

    let lock_path = cache_lock_path();
    if try_acquire_lock(&lock_path) {
        // Another process may have refreshed between our first read and lock.
        let now = current_unix_seconds();
        let signature = usb_device_signature();
        if let Some(cached) = read_cache(&cache_path).filter(|cache| cache.version == CACHE_VERSION)
        {
            if cache_is_fresh(now, cached.timestamp, ttl_seconds)
                && signature_matches(&cached.signature, signature.as_deref())
            {
                release_lock(&lock_path);
                return (
                    cached.devices,
                    cached.warnings,
                    now.saturating_sub(cached.timestamp),
                );
            }
        }

        let (devices, warnings) = detect_usb_extras();
        let timestamp = current_unix_seconds();
        store_cache(&cache_path, &devices, &warnings, timestamp, signature);
        release_lock(&lock_path);
        return (devices, warnings, 0);
    }

    // Another process holds the refresh lock. Wait briefly for fresh cache.
    for _ in 0..CACHE_WAIT_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(CACHE_WAIT_MILLIS));
        let now = current_unix_seconds();
        let signature = usb_device_signature();
        if let Some(cached) = read_cache(&cache_path).filter(|cache| cache.version == CACHE_VERSION)
        {
            if cache_is_fresh(now, cached.timestamp, ttl_seconds)
                && signature_matches(&cached.signature, signature.as_deref())
            {
                return (
                    cached.devices,
                    cached.warnings,
                    now.saturating_sub(cached.timestamp),
                );
            }
        }
    }

    // Fall back to stale data if a refresh is still in progress.
    if let Some(cached) = read_cache(&cache_path).filter(|cache| cache.version == CACHE_VERSION) {
        let now = current_unix_seconds();
        return (
            cached.devices,
            cached.warnings,
            now.saturating_sub(cached.timestamp),
        );
    }

    // No usable cache was ever written: scan directly rather than return empty.
    let (devices, warnings) = detect_usb_extras();
    let timestamp = current_unix_seconds();
    let signature = usb_device_signature();
    store_cache(&cache_path, &devices, &warnings, timestamp, signature);
    (devices, warnings, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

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
