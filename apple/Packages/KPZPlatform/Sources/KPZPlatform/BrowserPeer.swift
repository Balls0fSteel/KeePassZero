// Who is on the other end of the browser socket (M8, D16). The socket is 0600 in a private
// folder and the peer's uid is checked, but any process of the same user could still connect
// and ask. So the accepting side also looks at the peer's process: it must be the proxy that
// is bundled inside this app (`Contents/Helpers/keepasszero-proxy`).
//
// - Always: the peer's executable path (proc_pidpath, symlinks resolved) equals the bundled
//   proxy's path.
// - When this app is code-signed with a team: the peer's code signature must also satisfy
//   "signed by Apple-anchored certificate of the same team". Ad-hoc and unsigned builds
//   (development) have no team, so there only the path check applies; that is a speed bump,
//   not a boundary, and is documented as such in docs/SECURITY_DESIGN.md.
// Nothing here logs paths or names.

#if os(macOS)
    import Darwin
    import Foundation
    import Security

    public enum BrowserPeer {
        /// The process id on the other end of the connected Unix socket `fd`.
        public static func pid(of fd: Int32) -> pid_t? {
            var pid: pid_t = 0
            var length = socklen_t(MemoryLayout<pid_t>.size)
            guard getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, &pid, &length) == 0, pid > 0 else { return nil }
            return pid
        }

        /// The executable path of `pid`, symlinks resolved.
        public static func executablePath(of pid: pid_t) -> String? {
            var buffer = [CChar](repeating: 0, count: 4 * Int(MAXPATHLEN))
            let n = proc_pidpath(pid, &buffer, UInt32(buffer.count))
            guard n > 0 else { return nil }
            let raw = String(cString: buffer)
            return URL(fileURLWithPath: raw).resolvingSymlinksInPath().path
        }

        /// The parent process id of `pid`.
        public static func parent(of pid: pid_t) -> pid_t? {
            var info = proc_bsdinfo()
            let size = Int32(MemoryLayout<proc_bsdinfo>.size)
            guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else { return nil }
            let ppid = pid_t(info.pbi_ppid)
            return ppid > 1 ? ppid : nil
        }

        /// A name for the process that started the proxy (the browser): the name of the
        /// enclosing application bundle, else the executable's file name; "Unknown process"
        /// when it cannot be found. Printable characters only, at most 60.
        public static func askingProcessName(proxyPID: pid_t) -> String {
            guard let ppid = parent(of: proxyPID), let path = executablePath(of: ppid),
                let name = displayName(forExecutable: path)
            else { return unknownName }
            return name
        }

        public static let unknownName = "Unknown process"

        static func displayName(forExecutable path: String) -> String? {
            let components = URL(fileURLWithPath: path).pathComponents
            var name: String?
            if let app = components.first(where: { $0.hasSuffix(".app") }) {
                name = String(app.dropLast(4))
            } else {
                name = components.last
            }
            guard let name else { return nil }
            let clean = String(
                name.unicodeScalars.filter { $0.value >= 0x20 && $0.value != 0x7f }.prefix(60))
            return clean.isEmpty ? nil : clean
        }

        /// True when `path` is exactly `expected` (both already resolved).
        static func pathMatches(_ path: String?, expected: String) -> Bool {
            guard let path else { return false }
            return path == expected
        }

        /// A verifier for peers of this app: the bundled proxy, and, when this app is signed
        /// with a team, a process signed by that team.
        public static func proxyOfThisApp(bundle: Bundle = .main) -> @Sendable (pid_t) -> Bool {
            let expected = bundle.bundleURL.appending(path: "Contents/Helpers/keepasszero-proxy")
                .resolvingSymlinksInPath().path
            let requirement = teamRequirementText()
            return { pid in
                guard pathMatches(executablePath(of: pid), expected: expected) else { return false }
                guard let requirement else { return true }
                return satisfies(pid: pid, requirementText: requirement)
            }
        }

        /// The requirement text "an Apple-anchored certificate of our team", or nil when this
        /// process has no team (ad-hoc or unsigned).
        static func teamRequirementText() -> String? {
            var me: SecCode?
            guard SecCodeCopySelf([], &me) == errSecSuccess, let me else { return nil }
            var staticCode: SecStaticCode?
            guard SecCodeCopyStaticCode(me, [], &staticCode) == errSecSuccess, let staticCode else {
                return nil
            }
            var info: CFDictionary?
            guard
                SecCodeCopySigningInformation(
                    staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &info) == errSecSuccess,
                let dictionary = info as? [String: Any],
                let team = dictionary[kSecCodeInfoTeamIdentifier as String] as? String,
                team.range(of: "^[A-Z0-9]{10}$", options: .regularExpression) != nil
            else { return nil }
            return "anchor apple generic and certificate leaf[subject.OU] = \"\(team)\""
        }

        static func satisfies(pid: pid_t, requirementText: String) -> Bool {
            var requirement: SecRequirement?
            guard SecRequirementCreateWithString(requirementText as CFString, [], &requirement) == errSecSuccess,
                let requirement
            else { return false }
            var guest: SecCode?
            let attributes = [kSecGuestAttributePid as String: pid] as CFDictionary
            guard SecCodeCopyGuestWithAttributes(nil, attributes, [], &guest) == errSecSuccess,
                let guest
            else { return false }
            return SecCodeCheckValidity(guest, [], requirement) == errSecSuccess
        }
    }
#endif
