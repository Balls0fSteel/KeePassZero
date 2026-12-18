// Notices when another process or app changes, moves or deletes an open database (M5,
// "External change"): an NSFilePresenter per open file, reporting on an AsyncStream.

import Foundation

/// What happened to a watched file.
public enum FileChangeEvent: Sendable, Equatable {
    /// Someone else wrote the file (a burst of writes is reported once).
    case changed
    /// The file was moved or renamed; the watcher now follows the new URL.
    case moved(URL)
    /// The file is gone: someone else deleted it and nothing took its place.
    case deleted
}

/// A file presenter for one open file. Call `start()` to register and `stop()` when the
/// file closes (the system keeps registered presenters alive). Pass the watcher to
/// `DatabaseFileWriter` so the app's own saves are not reported.
public final class FileChangeWatcher: NSObject, NSFilePresenter, @unchecked Sendable {
    /// The events, in order. Ends after `stop()`.
    public let events: AsyncStream<FileChangeEvent>

    public let presentedItemOperationQueue: OperationQueue

    private let continuation: AsyncStream<FileChangeEvent>.Continuation
    /// Serial queue behind `presentedItemOperationQueue`; guards `generation`.
    private let queue: DispatchQueue
    private let coalescing: TimeInterval
    private let lock = NSLock()
    private var url: URL
    private var registered = false
    private var generation = 0

    /// Watches the file at `url`. Change notices within `coalescing` seconds of each other
    /// are reported once, after the last. (The system delivers a change notice about half a
    /// second after a coordinated write, and holds the next writer until then, so a burst
    /// of writes arrives about that far apart.)
    public init(url: URL, coalescing: TimeInterval = 1.0) {
        self.url = url
        self.coalescing = coalescing
        queue = DispatchQueue(label: "KPZPlatform.FileChangeWatcher")
        let operations = OperationQueue()
        operations.maxConcurrentOperationCount = 1
        operations.underlyingQueue = queue
        presentedItemOperationQueue = operations
        (events, continuation) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(32))
        super.init()
    }

    public var presentedItemURL: URL? {
        lock.withLock { url }
    }

    /// Registers with the file coordination system; events start arriving.
    public func start() {
        let first = lock.withLock {
            defer { registered = true }
            return !registered
        }
        if first { NSFileCoordinator.addFilePresenter(self) }
    }

    /// Unregisters and ends `events`.
    public func stop() {
        let was = lock.withLock {
            defer { registered = false }
            return registered
        }
        if was { NSFileCoordinator.removeFilePresenter(self) }
        continuation.finish()
    }

    // MARK: - NSFilePresenter

    public func presentedItemDidChange() {
        scheduleCheck()
    }

    public func presentedItemDidMove(to newURL: URL) {
        lock.withLock { url = newURL }
        continuation.yield(.moved(newURL))
    }

    /// Also sent before every coordinated `.forReplacing` write by someone else (a safe
    /// save replaces the file), so the coalesced check decides between `.changed` and
    /// `.deleted` by whether a file is there afterwards.
    public func accommodatePresentedItemDeletion(
        completionHandler: @escaping @Sendable ((any Error)?) -> Void
    ) {
        scheduleCheck()
        completionHandler(nil)
    }

    // MARK: - Private

    /// Runs on `queue` (the operation queue's underlying queue): reports once, `coalescing`
    /// seconds after the last notice of a burst.
    private func scheduleCheck() {
        generation += 1
        let mine = generation
        queue.asyncAfter(deadline: .now() + coalescing) { [weak self] in
            guard let self, self.generation == mine, let url = self.presentedItemURL else {
                return
            }
            let exists = FileManager.default.fileExists(atPath: url.path)
            self.continuation.yield(exists ? .changed : .deleted)
        }
    }
}
