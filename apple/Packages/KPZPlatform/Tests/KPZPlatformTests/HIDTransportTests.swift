import Foundation
import Synchronization
import Testing

@testable import KPZPlatform

private let otp = HIDDeviceInfo(id: 1, vendorID: 0x1050, productID: 0x0407, usagePage: 1, usage: 6, product: "Key")
private let fido = HIDDeviceInfo(id: 2, vendorID: 0x1050, productID: 0x0407, usagePage: 0xF1D0, usage: 1)
private let other = HIDDeviceInfo(id: 3, vendorID: 0x046D, productID: 1, usagePage: 1, usage: 6)

private final class FakeHandle: HIDDeviceHandle {
    let setCode = Mutex<Int32>(0)
    let getCode = Mutex<Int32>(0)
    let reply = Mutex<[UInt8]>([UInt8](repeating: 7, count: 8))
    let sent = Mutex<[[UInt8]]>([])
    let closes = Mutex(0)
    func setFeatureReport(_ r: [UInt8]) -> Int32 { sent.withLock { $0.append(r) }; return setCode.withLock { $0 } }
    func getFeatureReport(length: Int) -> (code: Int32, report: [UInt8]) {
        (getCode.withLock { $0 }, reply.withLock { $0 })
    }
    func close() { closes.withLock { $0 += 1 } }
}

private final class FakeBackend: HIDBackend {
    let devices = Mutex<[HIDDeviceInfo]>([otp, fido, other])
    let handle = FakeHandle()
    let handler = Mutex<(@Sendable () -> Void)?>(nil)
    func attachedDevices() -> [HIDDeviceInfo] { devices.withLock { $0 } }
    func setChangeHandler(_ h: (@Sendable () -> Void)?) { handler.withLock { $0 = h } }
    func open(deviceID: UInt64) throws -> any HIDDeviceHandle { handle }
    func invalidate() {}
}

@Test func matcherAcceptsOnlyYubicoKeyboardInterface() {
    #expect(YubiKeyMatcher.matches(otp))
    #expect(!YubiKeyMatcher.matches(fido))
    #expect(!YubiKeyMatcher.matches(other))
}

@Test func ioReturnMapping() {
    #expect(YubiKeyMatcher.mapIOReturn(0) == nil)
    #expect(YubiKeyMatcher.mapIOReturn(Int32(bitPattern: 0xe000_02c0)) == .noDevice)
    #expect(YubiKeyMatcher.mapIOReturn(Int32(bitPattern: 0xe000_02d9)) == .noDevice)
    let denied = Int32(bitPattern: 0xe000_02e2)
    #expect(YubiKeyMatcher.mapIOReturn(denied) == .accessDenied(denied))
    let other = Int32(bitPattern: 0xe000_02bc)
    #expect(YubiKeyMatcher.mapIOReturn(other) == .ioFailure(other))
}

@Test func nothingCreatedUntilAsked() {
    let made = Mutex(0)
    let hid = YubiKeyHID(backendFactory: { made.withLock { $0 += 1 }; return FakeBackend() })
    #expect(!hid.hasBackend)
    #expect(made.withLock { $0 } == 0)
    #expect(hid.attachedKeys() == [otp])
    #expect(hid.hasBackend)
    _ = hid.attachedKeys()
    #expect(made.withLock { $0 } == 1)
    hid.shutdown()
    #expect(!hid.hasBackend)
}

@Test func reportLengthsAreChecked() throws {
    let b = FakeBackend()
    let hid = YubiKeyHID(backendFactory: { b })
    let s = try hid.open(otp)
    #expect(throws: HIDKeyError.badReportLength) { try s.setFeature([1, 2, 3]) }
    try s.setFeature([UInt8](repeating: 1, count: 8))
    #expect(b.handle.sent.withLock { $0.count } == 1)
    #expect(try s.getFeature().count == 8)
    b.handle.reply.withLock { $0 = [1, 2] }
    #expect(throws: HIDKeyError.badReportLength) { try s.getFeature() }
}

@Test func errorsFromDeviceAreMappedAndNonKeysRefused() throws {
    let b = FakeBackend()
    let hid = YubiKeyHID(backendFactory: { b })
    #expect(throws: HIDKeyError.noDevice) { try hid.open(fido) }
    let s = try hid.open(otp)
    b.handle.setCode.withLock { $0 = Int32(bitPattern: 0xe000_02c0) }
    #expect(throws: HIDKeyError.noDevice) { try s.setFeature([UInt8](repeating: 0, count: 8)) }
    b.handle.getCode.withLock { $0 = Int32(bitPattern: 0xe000_02e2) }
    #expect(throws: HIDKeyError.accessDenied(Int32(bitPattern: 0xe000_02e2))) { try s.getFeature() }
}

@Test func sessionClosesOnceAndWatchReportsList() throws {
    let b = FakeBackend()
    let hid = YubiKeyHID(backendFactory: { b })
    var s: HIDKeySession? = try hid.open(otp)
    s?.close()
    s = nil
    #expect(b.handle.closes.withLock { $0 } == 1)

    let seen = Mutex<[[HIDDeviceInfo]]>([])
    hid.watch { l in seen.withLock { $0.append(l) } }
    b.devices.withLock { $0 = [other] }
    b.handler.withLock { $0 }?()
    #expect(seen.withLock { $0 } == [[]])
    hid.watch(nil)
    #expect(b.handler.withLock { $0 } == nil)
}
