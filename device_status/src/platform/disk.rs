/// Queries total and free bytes for a mounted drive letter without WMI.
#[cfg(windows)]
pub(crate) fn volume_usage_for_letter(letter: &str) -> Option<(u64, u64)> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let trimmed = letter.trim().trim_end_matches('\\');
    if trimmed.len() != 2
        || !trimmed.ends_with(':')
        || !trimmed
            .chars()
            .next()
            .map(|ch| ch.is_ascii_alphabetic())
            .unwrap_or(false)
    {
        return None;
    }
    let root = format!("{}\\", trimmed);
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut free_available = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let result = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_available),
            Some(&mut total),
            Some(&mut total_free),
        )
    };
    if result.is_err() {
        return None;
    }
    let free = free_available.max(total_free);
    Some((total, free))
}

#[cfg(not(windows))]
pub(crate) fn volume_usage_for_letter(_letter: &str) -> Option<(u64, u64)> {
    None
}
