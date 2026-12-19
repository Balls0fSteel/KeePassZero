//! Hardware keys in the Windows client (M7, D15, D27). The whole challenge-response
//! protocol lives in Rust (`kpz_ffi::YubiKeyOtp`); this module only finds YubiKeys on the
//! HID bus and moves raw 8-byte feature reports for it. Nothing here touches the HID
//! system until the user turns a hardware key on (or opens a database remembered as using
//! one). The rules (which interface is a key, the report framing, error mapping, the
//! messages) have no Win32 in them and run in tests everywhere; only `win` needs Windows.
//! No report, response or challenge byte is ever put in an error, a log or a panic.
#![cfg_attr(
    test,
    allow(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]
use kpz_ffi::{HardwareKeyError, HidReports, VaultError, YubiKeyOtp};
use kpz_hwkey::{OTP_USAGE, OTP_USAGE_PAGE, REPORT_LEN, YUBICO_VENDOR_ID};
use std::sync::Arc;
use zeroize::Zeroize;

pub const NONE_FOUND: &str = "No YubiKey found. Plug it in.";
/// The slot drop-down, in list order: slot 2 is where the usual HMAC-SHA1 secret is.
pub const SLOT_NAMES: [&str; 2] = ["Slot 2 (usual)", "Slot 1"];
/// Shown where the Hello button would be, and after unlock, when a key is in use.
pub const NO_HELLO: &str = "Windows Hello is not used with a hardware key.";
pub const LOSS_WARNING: &str = "If you lose the hardware key (and have no other way in), nobody, including KeePassZero, can open this database.";

/// The slot a drop-down index stands for.
pub fn slot_of(index: usize) -> u8 {
    if index == 1 { 1 } else { 2 }
}

/// The drop-down index of a slot (1 or 2).
pub fn index_of(slot: u8) -> usize {
    usize::from(slot == 1)
}

/// What the HID layer reports about one interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attrs {
    pub vendor: u16,
    pub usage_page: u16,
    pub usage: u16,
}

/// A Yubico OTP interface: the keyboard-class interface that carries the challenge-response
/// feature reports (vendor 0x1050, usage page 1, usage 6).
pub fn is_otp_interface(a: &Attrs) -> bool {
    a.vendor == YUBICO_VENDOR_ID && a.usage_page == OTP_USAGE_PAGE && a.usage == OTP_USAGE
}

/// One HID interface the bus found.
#[derive(Clone, Debug)]
pub struct Interface {
    /// The device path, opaque, used only to open it again.
    pub id: String,
    pub attrs: Attrs,
    pub product: Option<String>,
}

/// A YubiKey the user can choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub id: String,
    /// What the list shows: the product name, numbered when several share one.
    pub name: String,
}

/// The keys among `found`: only OTP interfaces of Yubico devices, named for the list.
pub fn keys_from(found: Vec<Interface>) -> Vec<KeyInfo> {
    let mut keys: Vec<KeyInfo> = Vec::new();
    for interface in found.into_iter().filter(|i| is_otp_interface(&i.attrs)) {
        if keys.iter().any(|k| k.id == interface.id) {
            continue;
        }
        let base = interface
            .product
            .map(|p| p.trim().chars().filter(|c| !c.is_control()).collect::<String>())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "YubiKey".to_owned());
        let same = keys
            .iter()
            .filter(|k| k.name == base || k.name.starts_with(&format!("{base} (")))
            .count();
        let name = if same == 0 {
            base
        } else {
            format!("{base} ({})", same + 1)
        };
        keys.push(KeyInfo {
            id: interface.id,
            name,
        });
    }
    keys
}

/// The size of the buffer the Windows HID calls take: report ID 0, then the 8 bytes.
pub const BUFFER_LEN: usize = REPORT_LEN + 1;

/// The buffer for `HidD_SetFeature`: report ID 0 first, then the 8 report bytes. Any other
/// length is a failure of the caller. Wipe the result when done.
pub fn frame(report: &[u8]) -> Result<[u8; BUFFER_LEN], HardwareKeyError> {
    let body: &[u8; REPORT_LEN] = report.try_into().map_err(|_| HardwareKeyError::Failed)?;
    let mut buffer = [0u8; BUFFER_LEN];
    if let Some(rest) = buffer.get_mut(1..) {
        rest.copy_from_slice(body);
    }
    Ok(buffer)
}

/// The 8 report bytes of a `HidD_GetFeature` buffer (without the leading report ID).
pub fn unframe(buffer: &[u8]) -> Result<Vec<u8>, HardwareKeyError> {
    match buffer {
        [0, rest @ ..] if rest.len() == REPORT_LEN => Ok(rest.to_vec()),
        _ => Err(HardwareKeyError::Failed),
    }
}

/// A Windows error code from a HID call as the protocol wants it: a device that is gone
/// (unplugged, reset) is `NoDevice`, anything else is a failure. Never carries a byte of
/// the report.
pub fn map_error(code: u32) -> HardwareKeyError {
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_INVALID_HANDLE: u32 = 6;
    const ERROR_GEN_FAILURE: u32 = 31;
    const ERROR_DEV_NOT_EXIST: u32 = 55;
    const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
    match code {
        ERROR_FILE_NOT_FOUND
        | ERROR_INVALID_HANDLE
        | ERROR_GEN_FAILURE
        | ERROR_DEV_NOT_EXIST
        | ERROR_DEVICE_NOT_CONNECTED => HardwareKeyError::NoDevice,
        _ => HardwareKeyError::Failed,
    }
}

/// What a vault call that used the key says when it fails. `None` for errors that are not
/// about the key (the caller has its own words for those).
pub fn describe(error: &VaultError) -> Option<&'static str> {
    Some(match error {
        VaultError::HardwareKeyMissing => "No hardware key answered. Plug your YubiKey in and try again.",
        VaultError::HardwareKeyTimeout => "The hardware key did not answer in time. Try again.",
        VaultError::HardwareKeyNotTouched => {
            "The hardware key was not touched in time. Try again and touch it when it blinks."
        }
        VaultError::HardwareKeyFailed => "The hardware key failed. Unplug it, plug it in and try again.",
        VaultError::HardwareKeyMismatch => "This is not the hardware key that opened this database.",
        VaultError::Cancelled => "Cancelled.",
        _ => return None,
    })
}

/// How the bus finds and opens keys. The Windows one is `win::Hid`; tests supply a fake.
pub trait Bus {
    /// The YubiKeys attached now.
    fn list(&self) -> Vec<KeyInfo>;
    /// Raw report access to the key `id`.
    fn open(&self, id: &str) -> Result<Arc<dyn HidReports>, HardwareKeyError>;
}

/// A chosen key: the device the vault asks, and its slot (1 or 2).
#[derive(Clone)]
pub struct Key {
    pub device: Arc<YubiKeyOtp>,
    pub slot: u8,
}

impl Key {
    /// Open the key `id` and wrap it for the protocol.
    pub fn open(bus: &dyn Bus, id: &str, slot: u8) -> Result<Key, &'static str> {
        let reports = bus.open(id).map_err(|e| match e {
            HardwareKeyError::NoDevice => NONE_FOUND,
            _ => "Cannot open the hardware key. Unplug it, plug it in and try again.",
        })?;
        let device = YubiKeyOtp::new(reports, slot).map_err(|_| "Cannot use that hardware key slot.")?;
        Ok(Key { device, slot })
    }
}

/// The key of the single attached YubiKey, or the one at `chosen` when several are.
/// `NONE_FOUND` when there is none; asks nobody (the unlock screen has its own list).
pub fn pick(keys: &[KeyInfo], chosen: Option<usize>) -> Result<&KeyInfo, &'static str> {
    match (keys, chosen) {
        ([], _) => Err(NONE_FOUND),
        ([only], _) => Ok(only),
        (many, Some(i)) => many.get(i).ok_or(NONE_FOUND),
        (_, None) => Err("Choose which YubiKey to use."),
    }
}

/// The one attached key, for forms that have no list: none, or more than one, is a message.
pub fn only_key(bus: &dyn Bus) -> Result<KeyInfo, &'static str> {
    let mut keys = bus.list();
    match keys.len() {
        0 => Err(NONE_FOUND),
        1 => keys.pop().ok_or(NONE_FOUND),
        _ => Err("More than one YubiKey is attached. Unplug the others and try again."),
    }
}

#[cfg(test)]
thread_local! {
    static TEST_BUS: std::cell::RefCell<Option<Arc<dyn Bus>>> = const { std::cell::RefCell::new(None) };
}

/// Tests only: the bus this thread uses instead of the real one.
#[cfg(test)]
pub fn set_test_bus(bus: Option<Arc<dyn Bus>>) {
    TEST_BUS.with_borrow_mut(|b| *b = bus);
}

/// The bus to use now. Called from the UI thread only.
pub fn bus() -> Arc<dyn Bus> {
    #[cfg(test)]
    if let Some(bus) = TEST_BUS.with_borrow(Clone::clone) {
        return bus;
    }
    default_bus()
}

#[cfg(windows)]
fn default_bus() -> Arc<dyn Bus> {
    Arc::new(win::Hid)
}

/// Where there is no HID access (tests of the rules on another system): no keys.
#[cfg(not(windows))]
fn default_bus() -> Arc<dyn Bus> {
    struct Nothing;
    impl Bus for Nothing {
        fn list(&self) -> Vec<KeyInfo> {
            Vec::new()
        }
        fn open(&self, _: &str) -> Result<Arc<dyn HidReports>, HardwareKeyError> {
            Err(HardwareKeyError::NoDevice)
        }
    }
    Arc::new(Nothing)
}

/// Wipe a report buffer that held challenge or response bytes.
fn wipe(buffer: &mut [u8]) {
    buffer.zeroize();
}

#[cfg(windows)]
mod win {
    use super::{
        Attrs, BUFFER_LEN, Bus, HardwareKeyError, HidReports, Interface, KeyInfo, frame, map_error, unframe,
        wipe,
    };
    use std::{
        ffi::OsString, os::windows::ffi::OsStrExt, os::windows::ffi::OsStringExt, ptr::null_mut, sync::Arc,
        sync::Mutex,
    };
    use windows_sys::Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
                SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
                SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
            },
            HumanInterfaceDevice::{
                HIDD_ATTRIBUTES, HIDP_CAPS, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature,
                HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString, HidD_SetFeature, HidP_GetCaps,
            },
        },
        Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    };

    /// `HIDP_STATUS_SUCCESS`.
    const HIDP_SUCCESS: i32 = 0x0011_0000;

    /// An open device handle, closed on drop.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful CreateFileW and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Open `path` (a NUL-terminated UTF-16 device path). With `access` 0 the handle can read
    /// attributes and send feature reports but not read input, which is all we need and
    /// is allowed for keyboard-class interfaces that Windows keeps closed to read access.
    fn open_path(path: &[u16], access: u32) -> Option<Handle> {
        // SAFETY: `path` is NUL-terminated and lives through the call; the other
        // arguments are plain values or null.
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        (h != INVALID_HANDLE_VALUE && !h.is_null()).then_some(Handle(h))
    }

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text).encode_wide().chain([0]).collect()
    }

    /// Vendor, product string and top-level usage of the open interface.
    fn describe(handle: &Handle) -> Option<(Attrs, Option<String>)> {
        let mut attributes = HIDD_ATTRIBUTES {
            Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
            VendorID: 0,
            ProductID: 0,
            VersionNumber: 0,
        };
        // SAFETY: `attributes` is a writable HIDD_ATTRIBUTES with its size set.
        if !unsafe { HidD_GetAttributes(handle.0, &mut attributes) } {
            return None;
        }
        let mut preparsed = 0isize;
        // SAFETY: `preparsed` is a writable out slot; the data it returns is freed below.
        if !unsafe { HidD_GetPreparsedData(handle.0, &mut preparsed) } {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        // SAFETY: `preparsed` is the live data just obtained; `caps` is writable.
        let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
        // SAFETY: freed exactly once, after its last use.
        unsafe { HidD_FreePreparsedData(preparsed) };
        if status != HIDP_SUCCESS {
            return None;
        }
        let mut name = [0u16; 128];
        // SAFETY: the buffer is writable and its byte length is passed.
        let got = unsafe {
            HidD_GetProductString(
                handle.0,
                name.as_mut_ptr().cast(),
                std::mem::size_of_val(&name) as u32,
            )
        };
        let product = got.then(|| {
            let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            OsString::from_wide(name.get(..end).unwrap_or(&[]))
                .to_string_lossy()
                .into_owned()
        });
        Some((
            Attrs {
                vendor: attributes.VendorID,
                usage_page: caps.UsagePage,
                usage: caps.Usage,
            },
            product,
        ))
    }

    /// Every present HID interface (path, attributes, product name).
    fn enumerate() -> Vec<Interface> {
        let mut found = Vec::new();
        let mut guid = windows_sys::core::GUID::from_u128(0);
        // SAFETY: `guid` is a writable GUID.
        unsafe { HidD_GetHidGuid(&mut guid) };
        // SAFETY: the GUID is valid; a null enumerator and window are allowed.
        let set = unsafe {
            SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if set == INVALID_HANDLE_VALUE as isize || set == 0 {
            return found;
        }
        for index in 0..512u32 {
            let mut data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                InterfaceClassGuid: windows_sys::core::GUID::from_u128(0),
                Flags: 0,
                Reserved: 0,
            };
            // SAFETY: `set` is the live device set; `data` is writable with its size set.
            if unsafe { SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut data) } == 0 {
                break;
            }
            let mut needed = 0u32;
            // SAFETY: a size query: a null buffer of length 0 and a writable `needed`.
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &data,
                    std::ptr::null_mut(),
                    0,
                    &mut needed,
                    std::ptr::null_mut(),
                )
            };
            if (needed as usize) < std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() || needed > 4096 {
                continue;
            }
            // Eight-byte aligned storage for the variable-length structure.
            let mut storage = vec![0u64; (needed as usize).div_ceil(8)];
            let detail = storage.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            // SAFETY: `storage` is at least `needed` bytes and suitably aligned, so the
            // fixed part can be written; cbSize is the size of that fixed part as the API requires.
            let ok = unsafe {
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &data,
                    detail,
                    needed,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                continue;
            }
            // SAFETY: on success DevicePath holds a NUL-terminated UTF-16 string that ends
            // inside `storage` (the API wrote at most `needed` bytes).
            let path: Vec<u16> = unsafe {
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let room = (needed as usize).saturating_sub(4) / 2;
                let mut n = 0;
                while n < room && *start.add(n) != 0 {
                    n += 1;
                }
                std::slice::from_raw_parts(start, n)
                    .iter()
                    .copied()
                    .chain([0])
                    .collect()
            };
            // Zero access first: keyboard-class interfaces refuse more, and a probe must not
            // disturb a device another program is using.
            let Some(handle) = open_path(&path, 0) else {
                continue;
            };
            let Some((attrs, product)) = describe(&handle) else {
                continue;
            };
            let id = OsString::from_wide(path.get(..path.len().saturating_sub(1)).unwrap_or(&[]))
                .to_string_lossy()
                .into_owned();
            found.push(Interface { id, attrs, product });
        }
        // SAFETY: the set is destroyed once, after its last use.
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        found
    }

    /// The real bus: HID interfaces through SetupDi and `HidD_*`.
    pub struct Hid;

    impl Bus for Hid {
        fn list(&self) -> Vec<KeyInfo> {
            super::keys_from(enumerate())
        }

        fn open(&self, id: &str) -> Result<Arc<dyn HidReports>, HardwareKeyError> {
            let path = wide(id);
            // Read and write first; a keyboard-class interface refuses that, and feature
            // reports need no access of their own, so fall back to a bare handle.
            let handle = open_path(&path, GENERIC_READ | GENERIC_WRITE)
                .or_else(|| open_path(&path, 0))
                .ok_or(HardwareKeyError::NoDevice)?;
            Ok(Arc::new(Reports {
                handle,
                one_at_a_time: Mutex::new(()),
            }))
        }
    }

    /// Feature reports over one open handle.
    struct Reports {
        handle: Handle,
        one_at_a_time: Mutex<()>,
    }

    // SAFETY: a Win32 file handle may be used from any thread; each HID call below is made
    // under `one_at_a_time`, and the protocol layer already takes one exchange at a time.
    unsafe impl Send for Reports {}
    // SAFETY: as above, calls through a shared reference are serialized by the mutex.
    unsafe impl Sync for Reports {}

    impl HidReports for Reports {
        fn set_feature(&self, report: Vec<u8>) -> Result<(), HardwareKeyError> {
            let mut report = report;
            let framed = frame(&report);
            wipe(&mut report);
            let mut buffer = framed?;
            let _turn = self.one_at_a_time.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: `buffer` is BUFFER_LEN readable bytes and its length is passed.
            let ok = unsafe { HidD_SetFeature(self.handle.0, buffer.as_ptr().cast(), BUFFER_LEN as u32) };
            // SAFETY: a plain read of the thread's last error, right after the call.
            let code = if ok { 0 } else { unsafe { GetLastError() } };
            wipe(&mut buffer);
            if ok { Ok(()) } else { Err(map_error(code)) }
        }

        fn get_feature(&self) -> Result<Vec<u8>, HardwareKeyError> {
            let mut buffer = [0u8; BUFFER_LEN];
            let _turn = self.one_at_a_time.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: `buffer` is BUFFER_LEN writable bytes; byte 0 is the report ID (0).
            let ok = unsafe { HidD_GetFeature(self.handle.0, buffer.as_mut_ptr().cast(), BUFFER_LEN as u32) };
            // SAFETY: a plain read of the thread's last error, right after the call.
            let code = if ok { 0 } else { unsafe { GetLastError() } };
            let result = if ok {
                unframe(&buffer)
            } else {
                Err(map_error(code))
            };
            wipe(&mut buffer);
            result
        }
    }
}

#[cfg(test)]
pub mod fake {
    //! A fake bus for tests: attached "keys" that answer like a YubiKey (the simulator from
    //! `kpz_hwkey`), which can be unplugged, made to wait for a touch, or counted.
    use super::*;
    use kpz_hwkey::FeatureReports;
    use kpz_hwkey::simulator::{Sim, Touch};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    pub struct Plug {
        pub sim: Mutex<Arc<Sim>>,
        pub unplugged: AtomicBool,
        /// Report calls made (any), to see whether a flow touched the device at all.
        pub calls: AtomicUsize,
    }

    impl HidReports for Plug {
        fn set_feature(&self, report: Vec<u8>) -> Result<(), HardwareKeyError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.unplugged.load(Ordering::SeqCst) {
                return Err(HardwareKeyError::NoDevice);
            }
            let r: [u8; 8] = report.try_into().map_err(|_| HardwareKeyError::Failed)?;
            let sim = self.sim.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sim.set_feature(&r).map_err(|_| HardwareKeyError::Failed)
        }
        fn get_feature(&self) -> Result<Vec<u8>, HardwareKeyError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.unplugged.load(Ordering::SeqCst) {
                return Err(HardwareKeyError::NoDevice);
            }
            let sim = self.sim.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sim.get_feature()
                .map(|r| r.to_vec())
                .map_err(|_| HardwareKeyError::Failed)
        }
    }

    /// A bus with the listed plugs; `attached` false hides them all from `list`.
    pub struct Fake {
        pub plugs: Vec<(String, Arc<Plug>)>,
        pub attached: AtomicBool,
        pub listed: AtomicUsize,
        pub opened: Mutex<Vec<String>>,
    }

    impl Plug {
        /// From now on the key waits for a touch that never comes (same secrets).
        pub fn wait_for_touch(&self) {
            *self.sim.lock().unwrap_or_else(|e| e.into_inner()) = waiting_forever().arc();
        }
        pub fn plug_in(&self) {
            self.unplugged.store(false, Ordering::SeqCst);
        }
    }

    impl Fake {
        pub fn plug_in_all(&self) {
            for (_, p) in &self.plugs {
                p.plug_in();
            }
            self.attached.store(true, Ordering::SeqCst);
        }
        /// One key whose slots hold the simulator's default secrets, touch not needed.
        pub fn one() -> Arc<Fake> {
            Fake::with(vec![Sim::raw()])
        }
        pub fn with(sims: Vec<Sim>) -> Arc<Fake> {
            Arc::new(Fake {
                plugs: sims
                    .into_iter()
                    .enumerate()
                    .map(|(i, s)| {
                        (
                            format!("fake-{i}"),
                            Arc::new(Plug {
                                sim: Mutex::new(s.arc()),
                                unplugged: AtomicBool::new(false),
                                calls: AtomicUsize::new(0),
                            }),
                        )
                    })
                    .collect(),
                attached: AtomicBool::new(true),
                listed: AtomicUsize::new(0),
                opened: Mutex::new(Vec::new()),
            })
        }
        pub fn plug(&self) -> &Arc<Plug> {
            &self.plugs[0].1
        }
        pub fn unplug_all(&self) {
            for (_, p) in &self.plugs {
                p.unplugged.store(true, Ordering::SeqCst);
            }
            self.attached.store(false, Ordering::SeqCst);
        }
        pub fn calls(&self) -> usize {
            self.plugs
                .iter()
                .map(|(_, p)| p.calls.load(Ordering::SeqCst))
                .sum()
        }
    }

    impl Bus for Fake {
        fn list(&self) -> Vec<KeyInfo> {
            self.listed.fetch_add(1, Ordering::SeqCst);
            if !self.attached.load(Ordering::SeqCst) {
                return Vec::new();
            }
            self.plugs
                .iter()
                .map(|(id, _)| KeyInfo {
                    id: id.clone(),
                    name: "YubiKey (test)".into(),
                })
                .collect()
        }
        fn open(&self, id: &str) -> Result<Arc<dyn HidReports>, HardwareKeyError> {
            self.opened
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(id.to_owned());
            self.plugs
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, p)| p.clone() as Arc<dyn HidReports>)
                .ok_or(HardwareKeyError::NoDevice)
        }
    }

    /// Never answers until touched (it is never touched): for cancel tests.
    pub fn waiting_forever() -> Sim {
        let mut sim = Sim::raw();
        sim.touch = Touch::Forever;
        sim
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(id: &str, vendor: u16, page: u16, usage: u16, product: Option<&str>) -> Interface {
        Interface {
            id: id.into(),
            attrs: Attrs {
                vendor,
                usage_page: page,
                usage,
            },
            product: product.map(Into::into),
        }
    }

    #[test]
    fn only_yubico_otp_interfaces_are_keys() {
        let found = vec![
            iface("a", 0x1050, 1, 6, Some("YubiKey OTP+FIDO+CCID")),
            iface("b", 0x1050, 0xf1d0, 1, Some("YubiKey FIDO")),
            iface("c", 0x046d, 1, 6, Some("Some keyboard")),
            iface("d", 0x1050, 1, 2, Some("A mouse-like usage")),
            iface("e", 0x1050, 1, 6, None),
        ];
        let keys = keys_from(found);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].id, "a");
        assert_eq!(keys[0].name, "YubiKey OTP+FIDO+CCID");
        assert_eq!((keys[1].id.as_str(), keys[1].name.as_str()), ("e", "YubiKey"));
    }

    #[test]
    fn two_keys_with_one_name_are_numbered_and_a_repeated_path_is_listed_once() {
        let found = vec![
            iface("a", 0x1050, 1, 6, Some("YubiKey 5")),
            iface("b", 0x1050, 1, 6, Some("YubiKey 5")),
            iface("a", 0x1050, 1, 6, Some("YubiKey 5")),
            iface("c", 0x1050, 1, 6, Some("  Yubi\u{7}Key 5 ")),
        ];
        let names: Vec<String> = keys_from(found).into_iter().map(|k| k.name).collect();
        assert_eq!(names, ["YubiKey 5", "YubiKey 5 (2)", "YubiKey 5 (3)"]);
    }

    #[test]
    fn reports_are_framed_with_report_id_zero_and_unframed_again() -> Result<(), HardwareKeyError> {
        let report = [1u8, 2, 3, 4, 5, 6, 7, 0x80];
        let buffer = frame(&report)?;
        assert_eq!(buffer.len(), 9);
        assert_eq!(buffer[0], 0);
        assert_eq!(&buffer[1..], &report);
        assert_eq!(unframe(&buffer)?, report);
        // Wrong lengths are failures, in both directions, and a report ID other than 0 too.
        assert_eq!(frame(&report[..7]).err(), Some(HardwareKeyError::Failed));
        assert_eq!(frame(&[0u8; 9]).err(), Some(HardwareKeyError::Failed));
        assert_eq!(unframe(&buffer[..8]).err(), Some(HardwareKeyError::Failed));
        let mut odd = buffer;
        odd[0] = 1;
        assert_eq!(unframe(&odd).err(), Some(HardwareKeyError::Failed));
        Ok(())
    }

    #[test]
    fn a_vanished_device_is_no_device_and_the_rest_are_failures() {
        for code in [2, 6, 31, 55, 1167] {
            assert_eq!(map_error(code), HardwareKeyError::NoDevice, "{code}");
        }
        for code in [0, 5, 87, 995, 1117] {
            assert_eq!(map_error(code), HardwareKeyError::Failed, "{code}");
        }
    }

    #[test]
    fn slots_map_both_ways_and_two_is_the_default() {
        assert_eq!((slot_of(0), slot_of(1), slot_of(9)), (2, 1, 2));
        assert_eq!((index_of(2), index_of(1)), (0, 1));
    }

    #[test]
    fn choosing_among_keys() {
        let key = |id: &str| KeyInfo {
            id: id.into(),
            name: id.into(),
        };
        assert_eq!(pick(&[], None).err(), Some(NONE_FOUND));
        assert_eq!(pick(&[key("a")], None).map(|k| k.id.as_str()), Ok("a"));
        let two = [key("a"), key("b")];
        assert!(pick(&two, None).is_err());
        assert_eq!(pick(&two, Some(1)).map(|k| k.id.as_str()), Ok("b"));
        assert_eq!(pick(&two, Some(2)).err(), Some(NONE_FOUND));
    }

    #[test]
    fn a_form_without_a_list_needs_exactly_one_key() {
        let bus = fake::Fake::one();
        assert!(only_key(bus.as_ref()).is_ok());
        assert!(only_key(fake::Fake::with(vec![]).as_ref()).err() == Some(NONE_FOUND));
        let two = fake::Fake::with(vec![
            kpz_hwkey::simulator::Sim::raw(),
            kpz_hwkey::simulator::Sim::raw(),
        ]);
        assert!(only_key(two.as_ref()).is_err());
    }

    #[test]
    fn key_errors_have_words_and_other_errors_do_not() {
        for e in [
            VaultError::HardwareKeyMissing,
            VaultError::HardwareKeyTimeout,
            VaultError::HardwareKeyNotTouched,
            VaultError::HardwareKeyFailed,
            VaultError::HardwareKeyMismatch,
            VaultError::Cancelled,
        ] {
            assert!(describe(&e).is_some());
        }
        assert!(describe(&VaultError::WrongKey).is_none());
    }

    #[test]
    fn a_fake_key_answers_through_the_real_protocol() {
        let bus = fake::Fake::one();
        let key = Key::open(bus.as_ref(), "fake-0", 2);
        let key = key.map_err(|e| e.to_owned());
        assert!(key.is_ok());
        let Ok(key) = key else { return };
        let response = kpz_ffi::HardwareKey::respond(key.device.as_ref(), vec![7u8; 32]);
        assert_eq!(response.map(|r| r.len()), Ok(20));
        assert!(Key::open(bus.as_ref(), "nothing", 2).is_err());
        assert!(Key::open(bus.as_ref(), "fake-0", 3).is_err());
    }
}
