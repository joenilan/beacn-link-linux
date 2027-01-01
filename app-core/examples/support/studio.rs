//! A pretend Studio in a pretend /sys, for sandboxes where /sys is empty.
use std::{fs, os::unix::fs::symlink, path::Path};

pub const ROOT: &str = "/sys/devices/pretend/usb1/1-4";
/// The same Studio plugged in again, for engine/fake_usb.c to swap in.
pub const SPARE: &str = "/sys/devices/spare";

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
}
pub fn descriptors() -> Vec<u8> {
    unhex(&include_str!("../../../fixtures/usb-handshake.synthetic.hex").split_whitespace().collect::<String>())
}
pub fn device(at: &str, address: u8) {
    let put = |name: &str, text: &str| fs::write(format!("{at}/{name}"), text).unwrap();
    for n in 0..4 {
        fs::create_dir_all(format!("{at}/1-4:1.{n}")).unwrap();
        put(&format!("1-4:1.{n}/bInterfaceNumber"), &format!("{n:02x}\n"));
        put(&format!("1-4:1.{n}/bAlternateSetting"), " 0\n");
    }
    put("idVendor", "33ae\n");
    put("idProduct", "4003\n");
    put("busnum", "1\n");
    put("devnum", &format!("{address}\n"));
    fs::write(format!("{at}/descriptors"), descriptors()).unwrap();
    symlink("/sys/bus/usb", format!("{at}/subsystem")).unwrap();
}
pub fn plug_in(address: u8) {
    for dir in ["/sys/bus/usb/devices", "/sys/class/sound", "/sys/devices/pretend/sound/card2"] { fs::create_dir_all(dir).unwrap() }
    device(ROOT, address);
    device(SPARE, address);
    symlink(format!("{ROOT}/1-4:1.0"), "/sys/devices/pretend/sound/card2/device").unwrap();
    symlink("/sys/devices/pretend/sound/card2", "/sys/class/sound/card2").unwrap();
    symlink(ROOT, "/sys/bus/usb/devices/1-4").unwrap();
}
pub fn unplug() {
    for dir in ["/sys/bus", "/sys/class", "/sys/devices"] {
        if Path::new(dir).exists() { fs::remove_dir_all(dir).unwrap() }
    }
}
