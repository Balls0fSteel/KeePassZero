// Hardware-key transport, platform-neutral half (M7). The Rust core speaks the YubiKey
// OTP-interface challenge-response protocol; the platforms only move raw 8-byte HID feature
// reports. This file holds the protocol, the error type, device matching, report length
// checks and IOReturn mapping, behind a small backend seam so tests use a fake device.
// The IOKit backend is in `IOKitHIDBackend.swift`.

import Foundation
import Synchronization

/// Exactly 8 bytes out and 8 bytes in, as the YubiKey OTP interface uses. The report ID, if
/// the operating system needs one, is handled inside. Calls BLOCK (the key may wait for a
/// touch): never call them on the main thread.
public protocol HIDFeatureReports: Sendable {
    func setFeature(_ report: [UInt8]) throws
    func getFeature() throws -> [UInt8]
}

/// Why a hardware-key transport call failed. Numbers only, no paths or values.
public enum HIDKeyError: Error, Sendable, Equatable {
    /// No such device (never attached, or unplugged).
    case noDevice
    /// The system refused access (sandbox or the Input Monitoring privacy setting). Carries
    /// the IOReturn code.
    case accessDenied(Int32)
    /// The device or the system failed the transfer. Carries the IOReturn code.
    case ioFailure(Int32)
    /// A report was not exactly 8 bytes.
    case badReportLength
}

/// What the matcher needs to know about a HID interface. No secrets.
public struct HIDDeviceInfo: Sendable, Equatable, Hashable, Identifiable {
    /// A stable id for this attachment (the registry entry ID on the Mac).
    public let id: UInt64
    public let vendorID: Int
    public let productID: Int
    public let usagePage: Int
    public let usage: Int
    public let product: String?
    /// Often absent on the OTP interface.
    public let serial: String?

    public init(
        id: UInt64, vendorID: Int, productID: Int, usagePage: Int, usage: Int,
        product: String? = nil, serial: String? = nil
    ) {
        self.id = id
        self.vendorID = vendorID
        self.productID = productID
        self.usagePage = usagePage
        self.usage = usage
        self.product = product
        self.serial = serial
    }
}

/// Which HID interfaces count as a YubiKey OTP interface: Yubico's vendor ID and the
/// keyboard usage (generic desktop page, keyboard usage), which is how the OTP interface
/// presents itself. The FIDO and CCID interfaces are not matched.
public enum YubiKeyMatcher {
    public static let vendorID = 0x1050
    public static let usagePageGenericDesktop = 0x01
    public static let usageKeyboard = 0x06
    public static let reportLength = 8

    public static func matches(_ info: HIDDeviceInfo) -> Bool {
        info.vendorID == vendorID && info.usagePage == usagePageGenericDesktop
            && info.usage == usageKeyboard
    }

    /// Maps an IOReturn code (as `Int32`) to the error that goes up; `nil` for success.
    public static func mapIOReturn(_ code: Int32) -> HIDKeyError? {
        // IOReturn values are `0xe00002xx` (sys_iokit | sub_iokit_common | code).
        let u = UInt32(bitPattern: code)
        switch u {
        case 0: return nil
        case 0xe000_02c0, 0xe000_02d9: return .noDevice  // kIOReturnNoDevice, kIOReturnNotAttached
        case 0xe000_02e2, 0xe000_02c1: return .accessDenied(code)  // kIOReturnNotPermitted, kIOReturnNotPrivileged
        default: return .ioFailure(code)
        }
    }

    public static func checkLength(_ report: [UInt8]) throws {
        guard report.count == reportLength else { throw HIDKeyError.badReportLength }
    }
}

/// An open device. Return codes are raw IOReturn values; `YubiKeyHID` maps them.
public protocol HIDDeviceHandle: Sendable {
    func setFeatureReport(_ report: [UInt8]) -> Int32
    func getFeatureReport(length: Int) -> (code: Int32, report: [UInt8])
    func close()
}

/// The seam over the operating system's HID service.
public protocol HIDBackend: Sendable {
    /// Every HID interface currently attached that the backend was told to look at.
    func attachedDevices() -> [HIDDeviceInfo]
    /// Called after attach or detach (on an arbitrary queue). Replaces any earlier handler.
    func setChangeHandler(_ handler: (@Sendable () -> Void)?)
    /// Opens one device; throws `HIDKeyError`.
    func open(deviceID: UInt64) throws -> any HIDDeviceHandle
    /// Releases the manager.
    func invalidate()
}

/// An open key as `HIDFeatureReports`. Closes on `close()` or deinit.
public final class HIDKeySession: HIDFeatureReports {
    private let handle: any HIDDeviceHandle
    private let closed = Mutex(false)

    init(handle: any HIDDeviceHandle) { self.handle = handle }
    deinit { close() }

    public func close() {
        let first = closed.withLock { c -> Bool in
            defer { c = true }
            return !c
        }
        if first { handle.close() }
    }

    public func setFeature(_ report: [UInt8]) throws {
        try YubiKeyMatcher.checkLength(report)
        if let e = YubiKeyMatcher.mapIOReturn(handle.setFeatureReport(report)) { throw e }
    }

    public func getFeature() throws -> [UInt8] {
        let r = handle.getFeatureReport(length: YubiKeyMatcher.reportLength)
        if let e = YubiKeyMatcher.mapIOReturn(r.code) { throw e }
        guard r.report.count == YubiKeyMatcher.reportLength else { throw HIDKeyError.badReportLength }
        return r.report
    }
}

/// Finds YubiKeys and opens their OTP interface.
///
/// Touch it only when asked: constructing this does nothing, and the backend (on the Mac,
/// an `IOHIDManager`) is created by the first call that needs it, which the app makes only
/// after the user chose a hardware key. Nothing talks to IOKit at launch.
public final class YubiKeyHID: Sendable {
    private let factory: @Sendable () -> any HIDBackend
    private let backend = Mutex<(any HIDBackend)?>(nil)

    /// `backendFactory` is not called until a method needs it.
    public init(backendFactory: @escaping @Sendable () -> any HIDBackend = YubiKeyHID.systemBackend) {
        self.factory = backendFactory
    }

    /// An activated IOKit manager must be cancelled before it goes away.
    deinit { shutdown() }

    /// The system backend: IOKit on the Mac. Elsewhere a backend with no devices.
    public static let systemBackend: @Sendable () -> any HIDBackend = {
        #if os(macOS)
        IOKitHIDBackend()
        #else
        EmptyHIDBackend()
        #endif
    }

    /// True once a backend exists (for tests of the "only when asked" rule).
    public var hasBackend: Bool { backend.withLock { $0 != nil } }

    private func current() -> any HIDBackend {
        backend.withLock { b in
            if let b { return b }
            let n = factory()
            b = n
            return n
        }
    }

    /// The attached keys' OTP interfaces.
    public func attachedKeys() -> [HIDDeviceInfo] {
        current().attachedDevices().filter(YubiKeyMatcher.matches)
    }

    /// Calls `handler` with the new list after each plug or unplug. Pass `nil` to stop.
    public func watch(_ handler: (@Sendable ([HIDDeviceInfo]) -> Void)?) {
        guard let handler else {
            backend.withLock { $0?.setChangeHandler(nil) }
            return
        }
        let b = current()
        b.setChangeHandler { [weak self] in
            guard let self else { return }
            handler(self.attachedKeys())
        }
    }

    /// Opens a key. Blocking; throws `HIDKeyError`.
    public func open(_ key: HIDDeviceInfo) throws -> HIDKeySession {
        let b = current()
        guard b.attachedDevices().contains(where: { $0.id == key.id && YubiKeyMatcher.matches($0) })
        else { throw HIDKeyError.noDevice }
        return HIDKeySession(handle: try b.open(deviceID: key.id))
    }

    /// Releases the backend; a later call makes a new one.
    public func shutdown() {
        let b = backend.withLock { b -> (any HIDBackend)? in
            defer { b = nil }
            return b
        }
        b?.setChangeHandler(nil)
        b?.invalidate()
    }
}

struct EmptyHIDBackend: HIDBackend {
    func attachedDevices() -> [HIDDeviceInfo] { [] }
    func setChangeHandler(_ handler: (@Sendable () -> Void)?) {}
    func open(deviceID: UInt64) throws -> any HIDDeviceHandle { throw HIDKeyError.noDevice }
    func invalidate() {}
}
