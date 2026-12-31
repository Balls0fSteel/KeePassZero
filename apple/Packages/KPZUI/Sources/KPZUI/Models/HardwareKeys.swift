// Hardware keys in the app (M7, D15, D27): the bridge from the Mac's HID transport
// (`YubiKeyHID` in KPZPlatform) to the core's `HidReports`, the shared service that lists
// attached keys, and the per-form choice ("use a hardware key", which key, which slot).
//
// Touch it only when asked: nothing here creates the HID backend until a form's control is
// turned on (or a database remembered as using a key is opened). No response, challenge or
// report is stored or logged anywhere in this file.

import Foundation
import KPZCore
import KPZPlatform
import Observation
import Synchronization

// MARK: - Problems in words

/// Why a hardware key did not work. No case carries data. `accessDenied` is kept apart from
/// "failed" so the message can point at System Settings; it comes from a side channel
/// (`HardwareKeyDevice.accessDenied`), never from parsing a string.
public enum HardwareKeyProblem: Sendable, Hashable {
    /// No key attached (or it was unplugged).
    case missing
    /// The key waited for a touch and none came.
    case notTouched
    /// The key did not answer in time.
    case timedOut
    /// macOS did not let the app use the key (sandbox, Input Monitoring).
    case accessDenied
    /// The user cancelled the wait.
    case cancelled
    /// The key is not the one that was used before (another key, or one that answers
    /// differently).
    case mismatch
    /// Any other failure of the transport.
    case failed

    /// The words shown next to the form or banner.
    public var message: String {
        switch self {
        case .missing:
            String(localized: "No hardware key was found. Plug it in and try again.", bundle: .module)
        case .notTouched:
            String(localized: "The hardware key was not touched in time. Touch it when it blinks and try again.", bundle: .module)
        case .timedOut:
            String(localized: "The hardware key did not answer in time. Unplug it, plug it in again and try again.", bundle: .module)
        case .accessDenied:
            String(localized: "macOS did not allow VaultBadger to use the hardware key. Open System Settings > Privacy & Security > Input Monitoring, turn on VaultBadger, then try again.", bundle: .module)
        case .cancelled:
            String(localized: "Waiting for the hardware key was cancelled.", bundle: .module)
        case .mismatch:
            String(localized: "This is not the hardware key the database was opened with. Plug in the right key and try again.", bundle: .module)
        case .failed:
            String(localized: "The hardware key did not work. Check that its slot holds a challenge-response (HMAC-SHA1) secret, or unplug it and try again.", bundle: .module)
        }
    }

    /// The problem behind `error`, or nil when it is not about the hardware key.
    /// `accessDenied` is the side channel: the transport was refused by the system.
    static func from(_ error: any Error, accessDenied: Bool) -> HardwareKeyProblem? {
        if let error = error as? VaultError {
            switch error {
            case .HardwareKeyMissing: return accessDenied ? .accessDenied : .missing
            case .HardwareKeyFailed: return accessDenied ? .accessDenied : .failed
            case .HardwareKeyTimeout: return .timedOut
            case .HardwareKeyNotTouched: return .notTouched
            case .HardwareKeyMismatch: return .mismatch
            default: return nil
            }
        }
        return nil
    }
}

// MARK: - The device a vault asks

/// One hardware key as the core sees it (`HardwareKey`), with what the app needs around it:
/// a way to cancel a wait for the touch, a side channel for "access denied", a hook that
/// tells the screen while the key is being asked, and `close()` for the HID session.
///
/// One per unlock attempt (a cancelled one is never reused) and then kept by the open
/// vault, because every save asks the key again.
public final class HardwareKeyDevice: HardwareKey, Sendable {
    private let inner: any HardwareKey
    private let cancelAction: @Sendable () -> Void
    private let closeAction: @Sendable () -> Void
    private let denied: DeniedFlag
    private let hook = Mutex<(@MainActor @Sendable (Bool) -> Void)?>(nil)
    private let gate: ExchangeGate
    /// Whether `respond` is waiting for the gate, and whether a cancel came meanwhile.
    private let queue = Mutex((queued: false, running: false, cancelled: false))
    /// The slot this device was made for (1 or 2).
    public let slot: Int

    init(
        key: any HardwareKey, slot: Int, denied: DeniedFlag = DeniedFlag(),
        gate: ExchangeGate = ExchangeGate(),
        cancel: @escaping @Sendable () -> Void = {}, close: @escaping @Sendable () -> Void = {}
    ) {
        inner = key
        self.slot = slot
        self.denied = denied
        self.gate = gate
        cancelAction = cancel
        closeAction = close
    }

    /// The system refused the transport at some point (Input Monitoring, sandbox).
    public var accessDenied: Bool { denied.value }

    /// Ends a wait for the key with `Cancelled` (any thread), also a wait for an earlier
    /// exchange on the same key to end. Does nothing when no exchange is pending.
    public func cancel() {
        let pending = queue.withLock { s -> Bool in
            if s.queued { s.cancelled = true }
            return s.queued || s.running
        }
        // Nothing to cancel between exchanges: the transport would keep the request and
        // cancel the next one.
        if pending { cancelAction() }
    }

    /// Releases the HID session. The device is not used after this.
    public func close() { closeAction() }

    /// Called on the main actor with true when the key is asked and false when it answered
    /// (or failed). In order.
    func onAsking(_ handler: (@MainActor @Sendable (Bool) -> Void)?) {
        hook.withLock { $0 = handler }
    }

    public func respond(challenge: Data) throws -> Data {
        // One exchange at a time on the physical key (R9): a new one starts only after the
        // one before it, cancelled or not, has ended.
        queue.withLock { $0 = (queued: true, running: false, cancelled: false) }
        let entered: Bool
        do {
            entered = try gate.enter(cancelled: { self.queue.withLock { $0.cancelled } })
        } catch {
            queue.withLock { $0.queued = false }
            throw error
        }
        queue.withLock { $0.queued = false; $0.running = true }
        defer {
            queue.withLock { $0.running = false }
            if entered { gate.leave() }
        }
        notify(true)
        defer { notify(false) }
        return try inner.respond(challenge: challenge)
    }

    /// Main-queue order is first in, first out, so a late "false" never overtakes "true".
    private func notify(_ asking: Bool) {
        guard let handler = hook.withLock({ $0 }) else { return }
        DispatchQueue.main.async { MainActor.assumeIsolated { handler(asking) } }
    }
}

/// Lets one exchange with the hardware key run at a time. A device that asks while another
/// exchange is running waits (polling every 10 ms, at most `timeout`) and can be cancelled
/// while it waits.
final class ExchangeGate: Sendable {
    private let busy = Mutex(false)
    let timeout: TimeInterval

    init(timeout: TimeInterval = 30) { self.timeout = timeout }

    /// True while an exchange holds the gate.
    var isBusy: Bool { busy.withLock { $0 } }

    private let waiting = Mutex(0)
    /// True while another exchange waits for the gate.
    var isAwaited: Bool { waiting.withLock { $0 > 0 } }

    /// Takes the gate; throws `Cancelled` when `cancelled` turns true first and `Failed`
    /// at the timeout.
    func enter(cancelled: () -> Bool) throws -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        waiting.withLock { $0 += 1 }
        defer { waiting.withLock { $0 -= 1 } }
        while true {
            if cancelled() { throw HardwareKeyError.Cancelled }
            if busy.withLock({ b in if b { return false } else { b = true; return true } }) {
                return true
            }
            if Date() > deadline { throw HardwareKeyError.Failed }
            Thread.sleep(forTimeInterval: 0.01)
        }
    }

    func leave() { busy.withLock { $0 = false } }
}

/// Set once when the system refuses the transport.
final class DeniedFlag: Sendable {
    private let state = Mutex(false)
    var value: Bool { state.withLock { $0 } }
    func set() { state.withLock { $0 = true } }
}

/// `HidReports` over a `HIDFeatureReports` session, opened at the first report (so a
/// device is touched only when the protocol starts), mapping `HIDKeyError` to the core's
/// `HardwareKeyError`. `accessDenied` becomes `.Failed` with the flag set.
final class HIDReportsAdapter: HidReports {
    private let opener: @Sendable () throws -> any HIDFeatureReports
    private let denied: DeniedFlag
    private let session = Mutex<(any HIDFeatureReports)?>(nil)

    init(denied: DeniedFlag, open: @escaping @Sendable () throws -> any HIDFeatureReports) {
        self.denied = denied
        opener = open
    }

    func setFeature(report: Data) throws {
        let reports = try current()
        do { try reports.setFeature([UInt8](report)) } catch { throw failed(error) }
    }

    func getFeature() throws -> Data {
        let reports = try current()
        do { return Data(try reports.getFeature()) } catch { throw failed(error) }
    }

    /// A session is of no use after an error: the key may have been taken out. The next
    /// report opens a new one, and the vault then checks that it is the same key.
    private func failed(_ error: any Error) -> HardwareKeyError {
        close()
        return map(error)
    }

    /// Closes the underlying HID session; a later report opens a new one.
    func close() {
        let old = session.withLock { s -> (any HIDFeatureReports)? in
            defer { s = nil }
            return s
        }
        (old as? HIDKeySession)?.close()
    }

    private func current() throws -> any HIDFeatureReports {
        try session.withLock { s in
            if let s { return s }
            do {
                let opened = try opener()
                s = opened
                return opened
            } catch { throw map(error) }
        }
    }

    func map(_ error: any Error) -> HardwareKeyError {
        guard let error = error as? HIDKeyError else { return .Failed }
        switch error {
        case .noDevice: return .NoDevice
        case .accessDenied:
            denied.set()
            return .Failed
        case .ioFailure, .badReportLength: return .Failed
        }
    }
}

// MARK: - Attached keys

/// A key the user can pick (no secret; the serial is shown when the OTP interface has one).
public struct HardwareKeyInfo: Sendable, Equatable, Identifiable {
    public let id: UInt64
    public let name: String
    public let serial: String?

    public init(id: UInt64, name: String, serial: String? = nil) {
        self.id = id
        self.name = name
        self.serial = serial
    }

    init(_ info: HIDDeviceInfo) {
        self.init(
            id: info.id, name: info.product ?? String(localized: "YubiKey", bundle: .module),
            serial: info.serial)
    }
}

/// One reason to keep the HID backend alive. Release it when done; releasing twice does
/// nothing.
@MainActor
public final class HardwareKeyHold {
    private weak var service: HardwareKeyService?
    init(_ service: HardwareKeyService) { self.service = service }
    public func release() {
        guard let service else { return }
        self.service = nil
        service.released()
    }
}

/// The app's one view of attached hardware keys: shared by every window and form, started
/// by the first `hold()` and shut down with the last `release()`. Until then no IOKit object
/// exists (`hasBackend` is false).
@MainActor
@Observable
public final class HardwareKeyService {
    /// The keys attached now; empty while nobody holds the service.
    public private(set) var keys: [HardwareKeyInfo] = []

    @ObservationIgnored let hid: YubiKeyHID
    /// Serializes exchanges for every device this service makes.
    @ObservationIgnored let gate = ExchangeGate()
    @ObservationIgnored private var holders = 0
    /// Tests replace the device (a fake `HardwareKey`) instead of the HID transport.
    @ObservationIgnored var deviceFactory: (@MainActor (UInt64?, Int) -> HardwareKeyDevice)?

    public init(hid: YubiKeyHID = YubiKeyHID()) {
        self.hid = hid
    }

    /// True once the HID backend exists (nothing creates it before a key is asked for).
    public var hasBackend: Bool { hid.hasBackend }

    /// Starts listing keys (first holder) and returns the hold to release.
    func hold() -> HardwareKeyHold {
        holders += 1
        if holders == 1 {
            hid.watch { [weak self] list in
                let infos = list.map(HardwareKeyInfo.init)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { self?.updated(infos) }
                }
            }
            keys = hid.attachedKeys().map(HardwareKeyInfo.init)
        }
        return HardwareKeyHold(self)
    }

    private func updated(_ infos: [HardwareKeyInfo]) {
        if holders > 0, infos != keys { keys = infos }
    }

    fileprivate func released() {
        holders = max(0, holders - 1)
        if holders == 0 {
            hid.watch(nil)
            hid.shutdown()
            keys = []
        }
    }

    /// A device for the chosen key (`keyID` nil: the first one attached when the key is
    /// asked) and slot. Nothing is opened yet: the HID session opens at the first report.
    func makeDevice(keyID: UInt64?, slot: Int) -> HardwareKeyDevice {
        if let deviceFactory { return deviceFactory(keyID, slot) }
        let denied = DeniedFlag()
        let hid = hid
        let adapter = HIDReportsAdapter(denied: denied) {
            let attached = hid.attachedKeys()
            // A key that was taken out and put back has another ID.
            let same = attached.first { $0.id == keyID }
            let chosen = same ?? (keyID == nil || attached.count == 1 ? attached.first : nil)
            guard let chosen else { throw HIDKeyError.noDevice }
            return try hid.open(chosen)
        }
        let otp: YubiKeyOtp
        do { otp = try YubiKeyOtp(reports: adapter, slot: UInt8(clamping: slot)) } catch {
            // Only a slot other than 1 or 2 fails; the choice never offers one.
            return HardwareKeyDevice(key: FailingKey(), slot: slot, denied: denied, gate: gate)
        }
        return HardwareKeyDevice(
            key: otp, slot: slot, denied: denied, gate: gate, cancel: { otp.cancel() },
            close: { adapter.close() })
    }
}

/// Answers every challenge with a failure (an impossible slot).
private final class FailingKey: HardwareKey {
    func respond(challenge: Data) throws -> Data { throw HardwareKeyError.Failed }
}

// MARK: - The choice in a form

/// "Use a hardware key" in the unlock, new-database and change-key forms: off by default;
/// turning it on starts the key list, turning it off (or leaving the form) stops it.
@MainActor
@Observable
public final class HardwareKeyChoice {
    /// The control. Off by default.
    public var isOn = false {
        didSet {
            guard isOn != oldValue else { return }
            if isOn {
                if hold == nil { hold = service?.hold() }
            } else {
                releaseHold()
            }
        }
    }
    /// 1 or 2; slot 2 is what KeePassXC-style setups use.
    public var slot = 2
    /// The key picked when several are attached; nil takes the first one.
    public var selectedKeyID: UInt64?

    @ObservationIgnored private var service: HardwareKeyService?
    @ObservationIgnored private var hold: HardwareKeyHold?

    public init(service: HardwareKeyService? = nil) {
        self.service = service
    }

    /// Connects the choice to the app's service (sheets get it when they appear).
    public func bind(_ service: HardwareKeyService) {
        guard self.service !== service else { return }
        releaseHold()
        self.service = service
        if isOn { hold = service.hold() }
    }

    /// The attached keys (empty while the control is off).
    public var keys: [HardwareKeyInfo] { isOn ? service?.keys ?? [] : [] }

    /// The control is on and no key is plugged in.
    public var noKeyFound: Bool { isOn && keys.isEmpty }

    /// The key a device would use: the picked one while attached, else the first.
    public var effectiveKeyID: UInt64? {
        if let selectedKeyID, keys.contains(where: { $0.id == selectedKeyID }) { return selectedKeyID }
        return keys.first?.id
    }

    /// A device for the current choice; nil while the control is off.
    func makeDevice() -> HardwareKeyDevice? {
        guard isOn, let service else { return nil }
        return service.makeDevice(keyID: selectedKeyID, slot: slot == 1 ? 1 : 2)
    }

    /// Back to the default (off) and stops listing.
    public func reset() {
        isOn = false
        slot = 2
        selectedKeyID = nil
    }

    /// Stops listing without changing the choice (a sheet closes).
    public func release() { releaseHold() }

    /// Starts listing again after `release()` when the control is on.
    public func resume() {
        if isOn, hold == nil { hold = service?.hold() }
    }

    private func releaseHold() {
        hold?.release()
        hold = nil
    }
}
