use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::debug::debug_enabled;
use crate::detect::detect_usb_extras;
use crate::model::DeviceInfo;

pub(crate) const CACHE_VERSION: u32 = 4;
const CACHE_LOCK_STALE_SECONDS: u64 = 30;
const CACHE_WAIT_ATTEMPTS: u32 = 10;
const CACHE_WAIT_MILLIS: u64 = 100;

#[derive(Serialize, Deserialize)]
pub(crate) struct Cache {
    pub(crate) version: u32,
    pub(crate) timestamp: u64,
    pub(crate) devices: Vec<DeviceInfo>,
    #[serde(default)]
    pub(crate) warnings: Vec<String>,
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

pub(crate) fn get_usb_extras_throttled(ttl_seconds: u64) -> (Vec<DeviceInfo>, Vec<String>, u64) {
    let cache_path = cache_path();
    let now = current_unix_seconds();
    if let Some(cached) = read_cache(&cache_path) {
        if cached.version == CACHE_VERSION && cache_is_fresh(now, cached.timestamp, ttl_seconds) {
            return (cached.devices, cached.warnings, now - cached.timestamp);
        }
    }

    let lock_path = cache_lock_path();
    if try_acquire_lock(&lock_path) {
        // Another process may have refreshed between our first read and lock.
        let now = current_unix_seconds();
        if let Some(cached) = read_cache(&cache_path) {
            if cached.version == CACHE_VERSION && cache_is_fresh(now, cached.timestamp, ttl_seconds)
            {
                release_lock(&lock_path);
                return (cached.devices, cached.warnings, now - cached.timestamp);
            }
        }

        let (devices, warnings) = detect_usb_extras();
        let cache = Cache {
            version: CACHE_VERSION,
            timestamp: now,
            devices: devices.clone(),
            warnings: warnings.clone(),
        };
        if let Ok(json) = serde_json::to_string(&cache) {
            if let Err(err) = write_cache_atomic(&cache_path, &json) {
                if debug_enabled() {
                    eprintln!("[debug] cache write failed: {}", err);
                }
            }
        }
        release_lock(&lock_path);
        return (devices, warnings, 0);
    }

    // Another process holds the refresh lock. Wait briefly for fresh cache.
    for _ in 0..CACHE_WAIT_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(CACHE_WAIT_MILLIS));
        let now = current_unix_seconds();
        if let Some(cached) = read_cache(&cache_path) {
            if cached.version == CACHE_VERSION && cache_is_fresh(now, cached.timestamp, ttl_seconds)
            {
                return (cached.devices, cached.warnings, now - cached.timestamp);
            }
        }
    }

    // Fall back to stale data if a refresh is still in progress.
    if let Some(cached) = read_cache(&cache_path) {
        if cached.version == CACHE_VERSION {
            let now = current_unix_seconds();
            return (
                cached.devices,
                cached.warnings,
                now.saturating_sub(cached.timestamp),
            );
        }
    }

    // No usable cache was ever written: scan directly rather than return empty.
    let (devices, warnings) = detect_usb_extras();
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
