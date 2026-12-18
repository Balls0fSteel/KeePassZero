// This process's memory, for the AutoFill extension's unlock budget (M6) and its
// measurement: the footprint the system's memory limit counts, and what is left before it.

import Darwin
import Foundation

/// The memory figures the kernel keeps for this process.
public enum ProcessMemory {
    /// Physical footprint in bytes (what Activity Monitor calls Memory, and what a memory
    /// limit counts); nil when the kernel does not answer.
    public static func footprint() -> UInt64? {
        vmInfo().map { $0.phys_footprint }
    }

    /// Bytes left before this process hits its memory limit; nil when it has none (an
    /// ordinary Mac app) or the kernel does not answer.
    public static func limitRemaining() -> UInt64? {
        guard let info = vmInfo(), info.limit_bytes_remaining > 0 else { return nil }
        return info.limit_bytes_remaining
    }

    private static func vmInfo() -> task_vm_info_data_t? {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(
            MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let status = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return status == KERN_SUCCESS ? info : nil
    }
}
