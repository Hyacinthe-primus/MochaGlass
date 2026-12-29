use std::sync::atomic::{AtomicBool, Ordering};

static DEBUG_FLAG: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_debug(enabled: bool) {
    DEBUG_FLAG.store(enabled, Ordering::Relaxed);
}

pub(crate) fn debug_enabled() -> bool {
    DEBUG_FLAG.load(Ordering::Relaxed) || std::env::var_os("DEVICE_STATUS_DEBUG").is_some()
}
