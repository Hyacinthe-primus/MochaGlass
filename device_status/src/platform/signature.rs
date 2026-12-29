use super::pnp::present_usb_device_ids;

pub(crate) fn usb_device_signature() -> Option<String> {
    let ids = present_usb_device_ids()?;
    // FNV-1a hash over the sorted present-USB device list.
    let mut hash: u64 = 0xcbf29ce484222325;
    for id in &ids {
        for byte in id.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Some(format!("{:016x}:{}", hash, ids.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_device_signature_is_stable_when_available() {
        let first = usb_device_signature();
        let second = usb_device_signature();
        assert_eq!(first, second);
        if let Some(signature) = first {
            assert!(signature.contains(':'));
        }
    }
}
