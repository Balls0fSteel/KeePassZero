// The IOKit side of the hardware-key transport (macOS only). Thin on purpose: matching,
// length checks and error mapping live in `HIDFeatureReports.swift` and are tested there.
// Created only when the user chooses a hardware key. The manager is activated but never
// opened as a whole (opening is per device), so a listing alone does not ask to read input.

#if os(macOS)
import Foundation
@preconcurrency import IOKit
@preconcurrency import IOKit.hid
import Synchronization

private final class DeviceBox: @unchecked Sendable {
    let device: IOHIDDevice
    init(_ d: IOHIDDevice) { device = d }
}

public final class IOKitHIDBackend: HIDBackend, @unchecked Sendable {
    private let queue = DispatchQueue(label: "kpz.hid")
    private let manager: IOHIDManager
    private let handler = Mutex<(@Sendable () -> Void)?>(nil)
    private let live = Mutex<Bool>(true)
    /// How many sessions hold each device open. IOKit's open is not counted, so a second
    /// session (a new attempt, a new database) shares the open and the last one closes it.
    private let openCounts = Mutex<[UInt64: Int]>([:])

    public init() {
        manager = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(kIOHIDOptionsTypeNone))
        let match: [String: Any] = [kIOHIDVendorIDKey: YubiKeyMatcher.vendorID]
        IOHIDManagerSetDeviceMatching(manager, match as CFDictionary)
        // The callbacks hold a retained reference, given back by the cancel handler, which
        // IOKit runs on `queue` after every pending event: no callback can outlive `self`.
        let ctx = Unmanaged.passRetained(self).toOpaque()
        let cb: IOHIDDeviceCallback = { ctx, _, _, _ in
            guard let ctx else { return }
            Unmanaged<IOKitHIDBackend>.fromOpaque(ctx).takeUnretainedValue().changed()
        }
        IOHIDManagerRegisterDeviceMatchingCallback(manager, cb, ctx)
        IOHIDManagerRegisterDeviceRemovalCallback(manager, cb, ctx)
        IOHIDManagerSetDispatchQueue(manager, queue)
        nonisolated(unsafe) let retained = ctx
        IOHIDManagerSetCancelHandler(manager) {
            Unmanaged<IOKitHIDBackend>.fromOpaque(retained).release()
        }
        IOHIDManagerActivate(manager)
    }

    private func changed() {
        let h = handler.withLock { $0 }
        if live.withLock({ $0 }) { h?() }
    }

    private static func int(_ d: IOHIDDevice, _ key: String) -> Int {
        (IOHIDDeviceGetProperty(d, key as CFString) as? NSNumber)?.intValue ?? 0
    }

    private static func string(_ d: IOHIDDevice, _ key: String) -> String? {
        IOHIDDeviceGetProperty(d, key as CFString) as? String
    }

    private static func registryID(_ d: IOHIDDevice) -> UInt64? {
        let s = IOHIDDeviceGetService(d)
        guard s != 0 else { return nil }
        var id: UInt64 = 0
        return IORegistryEntryGetRegistryEntryID(s, &id) == KERN_SUCCESS ? id : nil
    }

    private func rawDevices() -> [(UInt64, IOHIDDevice)] {
        guard let set = IOHIDManagerCopyDevices(manager) as? Set<IOHIDDevice> else { return [] }
        return set.compactMap { d in Self.registryID(d).map { ($0, d) } }
    }

    public func attachedDevices() -> [HIDDeviceInfo] {
        rawDevices().map { id, d in
            HIDDeviceInfo(
                id: id,
                vendorID: Self.int(d, kIOHIDVendorIDKey),
                productID: Self.int(d, kIOHIDProductIDKey),
                usagePage: Self.int(d, kIOHIDPrimaryUsagePageKey),
                usage: Self.int(d, kIOHIDPrimaryUsageKey),
                product: Self.string(d, kIOHIDProductKey),
                serial: Self.string(d, kIOHIDSerialNumberKey))
        }
    }

    public func setChangeHandler(_ h: (@Sendable () -> Void)?) {
        handler.withLock { $0 = h }
    }

    public func open(deviceID: UInt64) throws -> any HIDDeviceHandle {
        guard let (_, d) = rawDevices().first(where: { $0.0 == deviceID }) else {
            throw HIDKeyError.noDevice
        }
        let alreadyOpen = openCounts.withLock { $0[deviceID, default: 0] > 0 }
        if !alreadyOpen {
            let r = IOHIDDeviceOpen(d, IOOptionBits(kIOHIDOptionsTypeNone))
            if let e = YubiKeyMatcher.mapIOReturn(r) { throw e }
        }
        openCounts.withLock { $0[deviceID, default: 0] += 1 }
        return IOKitHIDHandle(DeviceBox(d)) { [weak self] in
            let last = self?.openCounts.withLock { counts -> Bool in
                let n = (counts[deviceID] ?? 1) - 1
                counts[deviceID] = n > 0 ? n : nil
                return n <= 0
            } ?? true
            return last
        }
    }

    public func invalidate() {
        let first = live.withLock { l -> Bool in
            defer { l = false }
            return l
        }
        guard first else { return }
        handler.withLock { $0 = nil }
        IOHIDManagerCancel(manager)
    }
}

private final class IOKitHIDHandle: HIDDeviceHandle {
    private let box: DeviceBox
    /// Called at close; true when this was the last session on the device.
    private let release: @Sendable () -> Bool
    init(_ b: DeviceBox, release: @escaping @Sendable () -> Bool) {
        box = b
        self.release = release
    }

    // Feature report ID 0: the report is sent and received without an ID prefix.
    func setFeatureReport(_ report: [UInt8]) -> Int32 {
        report.withUnsafeBufferPointer {
            IOHIDDeviceSetReport(box.device, kIOHIDReportTypeFeature, 0, $0.baseAddress!, $0.count)
        }
    }

    func getFeatureReport(length: Int) -> (code: Int32, report: [UInt8]) {
        var buf = [UInt8](repeating: 0, count: length)
        var n = length
        let r = IOHIDDeviceGetReport(box.device, kIOHIDReportTypeFeature, 0, &buf, &n)
        return (r, Array(buf.prefix(n)))
    }

    func close() {
        if release() { _ = IOHIDDeviceClose(box.device, IOOptionBits(kIOHIDOptionsTypeNone)) }
    }
}
#endif
