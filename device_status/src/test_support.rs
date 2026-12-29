use crate::model::{DeviceInfo, DeviceKind};

pub(crate) fn board(port: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        kind: DeviceKind::Board,
        port: port.to_string(),
        name: name.to_string(),
        icon: "chip".to_string(),
        color: "#94e2d5".to_string(),
        vid: None,
        pid: None,
        manufacturer: None,
        description: None,
        serial: None,
        capacity: None,
        volumes: Vec::new(),
        storages: Vec::new(),
        container_id: None,
    }
}

pub(crate) fn drive(port: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        kind: DeviceKind::Drive,
        port: port.to_string(),
        name: name.to_string(),
        icon: "drive".to_string(),
        color: "#fab387".to_string(),
        vid: None,
        pid: None,
        manufacturer: None,
        description: None,
        serial: None,
        capacity: None,
        volumes: Vec::new(),
        storages: Vec::new(),
        container_id: None,
    }
}

pub(crate) fn phone(name: &str) -> DeviceInfo {
    DeviceInfo {
        kind: DeviceKind::Phone,
        port: String::new(),
        name: name.to_string(),
        icon: "phone".to_string(),
        color: "#a6e3a1".to_string(),
        vid: None,
        pid: None,
        manufacturer: None,
        description: None,
        serial: None,
        capacity: None,
        volumes: Vec::new(),
        storages: Vec::new(),
        container_id: None,
    }
}
