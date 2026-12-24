//! YubiKeys on Linux (D15): finds the key's OTP interface among the kernel's hidraw devices
//! and moves raw 8-byte feature reports for [`crate::YubiKeyOtp`], which holds the whole
//! protocol. No report byte is put in an error, a log or a panic.

use std::fs::{File, OpenOptions, read, read_dir, read_to_string};
use std::io::{Error, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kpz_hwkey::{OTP_USAGE, OTP_USAGE_PAGE, REPORT_LEN, YUBICO_VENDOR_ID};
use kpz_kdbx::secret::wipe;

use crate::{HardwareKeyError, HidReports};

const CLASS: &str = "/sys/class/hidraw";
/// Report ID 0, then the report.
const BUFFER: usize = REPORT_LEN + 1;

/// Why no key can be asked now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    None,
    Several,
    /// The system does not let this user open the key.
    Denied,
    Failed,
}

/// The usage page and usage a report descriptor starts with. An OTP interface is a keyboard,
/// and its descriptor begins with those two items.
fn usage(descriptor: &[u8]) -> Option<(u16, u16)> {
    match descriptor {
        [0x05, page, 0x09, usage, ..] => Some((u16::from(*page), u16::from(*usage))),
        _ => None,
    }
}

/// The vendor in the `HID_ID=bus:vendor:product` line of a device.
fn vendor(uevent: &str) -> Option<u16> {
    let id = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let vendor = u32::from_str_radix(id.split(':').nth(1)?, 16).ok()?;
    u16::try_from(vendor).ok()
}

/// The names (`hidraw3`) of the YubiKey OTP interfaces under `class`.
fn names(class: &Path) -> Vec<String> {
    let mut found: Vec<String> = read_dir(class)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let device = entry.path().join("device");
            read_to_string(device.join("uevent")).is_ok_and(|t| vendor(&t) == Some(YUBICO_VENDOR_ID))
                && read(device.join("report_descriptor"))
                    .is_ok_and(|d| usage(&d) == Some((OTP_USAGE_PAGE, OTP_USAGE)))
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    found.sort();
    found
}

/// The request number of a hidraw feature call for a buffer of `BUFFER` bytes:
/// `_IOC(_IOC_READ | _IOC_WRITE, 'H', number, BUFFER)`.
const fn request(number: u32) -> u32 {
    (3 << 30) | ((BUFFER as u32) << 16) | ((b'H' as u32) << 8) | number
}
const SET_FEATURE: u32 = request(6);
const GET_FEATURE: u32 = request(7);

/// One feature call. Returns the byte count of the kernel.
fn feature(file: &File, request: u32, buffer: &mut [u8; BUFFER]) -> Result<usize, HardwareKeyError> {
    // SAFETY: both requests carry `BUFFER` as their size, so the kernel reads or writes at
    // most that many bytes of `buffer`, which is live and exclusively borrowed for the
    // synchronous call. The descriptor stays open because `file` is borrowed.
    #[allow(unsafe_code)]
    let count = unsafe { libc::ioctl(file.as_raw_fd(), request as _, buffer.as_mut_ptr()) };
    usize::try_from(count).map_err(|_| gone(&Error::last_os_error()))
}

fn gone(error: &Error) -> HardwareKeyError {
    match error.raw_os_error() {
        Some(libc::ENODEV | libc::ENXIO | libc::ENOENT) => HardwareKeyError::NoDevice,
        _ => HardwareKeyError::Failed,
    }
}

/// Open the only key there is.
fn open(class: &Path, dev: &Path) -> Result<File, Problem> {
    let found = names(class);
    let name = match found.as_slice() {
        [] => return Err(Problem::None),
        [name] => name,
        _ => return Err(Problem::Several),
    };
    let path: PathBuf = dev.join(name);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| match e.kind() {
            ErrorKind::PermissionDenied => Problem::Denied,
            ErrorKind::NotFound => Problem::None,
            _ => Problem::Failed,
        })?;
    // The name may have gone to another device meanwhile.
    let device = file.metadata().is_ok_and(|m| m.file_type().is_char_device());
    if !device || names(class) != found {
        return Err(Problem::Failed);
    }
    Ok(file)
}

/// Why the key cannot be used now; `None` when it can be opened.
pub fn problem() -> Option<Problem> {
    open(Path::new(CLASS), Path::new("/dev")).err()
}

/// The attached YubiKey. It is looked for at the first report, and again after it was
/// unplugged, when it can have another number. The call that finds it unplugged fails, even
/// when a key is attached again: that error makes the vault check that it is the same key.
#[derive(Default)]
pub struct Attached {
    file: Mutex<Option<File>>,
}

impl Attached {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn call(&self, request: u32, buffer: &mut [u8; BUFFER]) -> Result<usize, HardwareKeyError> {
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(open) = file.as_ref() {
            let result = feature(open, request, buffer);
            if matches!(result, Err(HardwareKeyError::NoDevice)) {
                *file = None;
            }
            return result;
        }
        let new = open(Path::new(CLASS), Path::new("/dev")).map_err(|p| match p {
            Problem::Failed => HardwareKeyError::Failed,
            _ => HardwareKeyError::NoDevice,
        })?;
        let result = feature(&new, request, buffer);
        *file = Some(new);
        result
    }
}

impl HidReports for Attached {
    fn set_feature(&self, mut report: Vec<u8>) -> Result<(), HardwareKeyError> {
        let mut buffer = [0; BUFFER];
        let whole = report.len() == REPORT_LEN;
        for (to, from) in buffer.iter_mut().skip(1).zip(&report) {
            *to = *from;
        }
        wipe(&mut report);
        let result = if whole {
            self.call(SET_FEATURE, &mut buffer)
        } else {
            Err(HardwareKeyError::Failed)
        };
        wipe(&mut buffer);
        result.map(|_| ())
    }

    fn get_feature(&self) -> Result<Vec<u8>, HardwareKeyError> {
        let mut buffer = [0; BUFFER];
        // The kernel counts the report ID. Fewer bytes are a short read, never data.
        let result = match self.call(GET_FEATURE, &mut buffer) {
            Ok(BUFFER) => Ok(buffer.iter().skip(1).copied().collect()),
            Ok(_) => Err(HardwareKeyError::Failed),
            Err(e) => Err(e),
        };
        wipe(&mut buffer);
        result
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn request_numbers_are_those_of_the_kernel_header() {
        assert_eq!(SET_FEATURE, 0xC009_4806);
        assert_eq!(GET_FEATURE, 0xC009_4807);
    }

    #[test]
    fn only_yubico_keyboards_are_keys() {
        let root = std::env::temp_dir().join(format!("kpz-hidraw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let add = |name: &str, id: &str, descriptor: &[u8]| {
            let device = root.join("class").join(name).join("device");
            fs::create_dir_all(&device).unwrap();
            fs::write(
                device.join("uevent"),
                format!("DRIVER=hid-generic\nHID_ID={id}\n"),
            )
            .unwrap();
            fs::write(device.join("report_descriptor"), descriptor).unwrap();
        };
        let (class, dev) = (root.join("class"), root.join("dev"));
        fs::create_dir_all(&dev).unwrap();
        let keyboard = [0x05, 0x01, 0x09, 0x06, 0xA1, 0x01];
        assert_eq!(open(&class, &dev).err(), Some(Problem::None));
        add("hidraw0", "0003:0000046D:0000C31C", &keyboard);
        add(
            "hidraw1",
            "0003:00001050:00000407",
            &[0x06, 0xD0, 0xF1, 0x09, 0x01],
        );
        add("hidraw2", "0003:00001050:00000407", &[]);
        add("hidraw3", "nonsense", &keyboard);
        assert!(names(&class).is_empty());
        add("hidraw4", "0003:00001050:00000407", &keyboard);
        assert_eq!(names(&class), ["hidraw4"]);
        // No node, then something that is not a device.
        assert_eq!(open(&class, &dev).err(), Some(Problem::None));
        fs::write(dev.join("hidraw4"), b"").unwrap();
        assert_eq!(open(&class, &dev).err(), Some(Problem::Failed));
        add("hidraw5", "0003:00001050:00000010", &keyboard);
        assert_eq!(open(&class, &dev).err(), Some(Problem::Several));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_report_of_another_length_is_refused() {
        assert_eq!(
            Attached::new().set_feature(vec![0; 7]),
            Err(HardwareKeyError::Failed)
        );
    }
}
