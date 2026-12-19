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
// - If this app's own signature cannot be read at all, every peer is refused (fail closed).
// - The name shown in prompts (`askingProcess`) is taken from the parent's verified code
//   signature, never from its path or arguments; an unverified parent shows as
//   "Unverified program".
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

        /// Who asks, as the pairing and consent prompts show it (R5). A same-user process
        /// can start the bundled proxy and choose its own path and name, so a name is shown
        /// only when the parent's code signature verifies; otherwise the label is
        /// "Unverified program" and the path's last component is a secondary line.
        public struct AskingProcess: Equatable, Sendable {
            /// The main label: the signed bundle's name, or `unverifiedName`/`unknownName`.
            public var name: String
            /// A second line: the signing team for a verified program, the file name for an
            /// unverified one. Nil when there is nothing to add.
            public var detail: String?
            /// True when the signature verified and `name` comes from the signed code.
            public var verified: Bool
        }

        /// What a signature check found out about a process: the name taken from the signed
        /// code (bundle name, else signing identifier) and the signing team, when the
        /// signature is valid, Apple-anchored (not ad-hoc, not self-signed) and unmodified.
        public struct SignedIdentity: Equatable, Sendable {
            public var name: String
            public var team: String?
            public init(name: String, team: String?) {
                self.name = name
                self.team = team
            }
        }

        /// Verifies the code signature of a process id; nil when it does not verify.
        public typealias SignatureVerifier = @Sendable (pid_t) -> SignedIdentity?

        public static let unverifiedName = "Unverified program"

        /// The program that started the proxy: verified (signed bundle name) or not.
        public static func askingProcess(
            proxyPID: pid_t, verifier: SignatureVerifier = BrowserPeer.verifiedIdentity
        ) -> AskingProcess {
            guard let ppid = parent(of: proxyPID) else {
                return AskingProcess(name: unknownName, detail: nil, verified: false)
            }
            return describe(
                path: executablePath(of: ppid), identity: verifier(ppid))
        }

        /// The pure part: `identity` is the verified one or nil; `path` is only ever a
        /// secondary line for an unverified program.
        static func describe(path: String?, identity: SignedIdentity?) -> AskingProcess {
            if let identity, let name = printable(identity.name) {
                return AskingProcess(
                    name: name, detail: identity.team.flatMap(printable).map { "Team \($0)" },
                    verified: true)
            }
            let file = path.flatMap { printable(URL(fileURLWithPath: $0).lastPathComponent) }
            return AskingProcess(name: unverifiedName, detail: file, verified: false)
        }

        /// Printable characters only, at most 60; nil when nothing is left.
        static func printable(_ text: String) -> String? {
            let clean = String(
                text.unicodeScalars.filter { $0.value >= 0x20 && $0.value != 0x7f }.prefix(60))
            return clean.isEmpty ? nil : clean
        }

        public static let unknownName = "Unknown process"

        /// The signed identity of `pid`: its code must satisfy "anchor apple generic" under
        /// strict validation (so not ad-hoc, not self-signed, not modified); the name comes
        /// from the signed code (the sealed Info.plist's display name or bundle name, else
        /// the signing identifier), never from the path or arguments.
        public static func verifiedIdentity(of pid: pid_t) -> SignedIdentity? {
            var requirement: SecRequirement?
            guard
                SecRequirementCreateWithString(
                    "anchor apple generic" as CFString, [], &requirement) == errSecSuccess,
                let requirement
            else { return nil }
            var guest: SecCode?
            let attributes = [kSecGuestAttributePid as String: pid] as CFDictionary
            guard SecCodeCopyGuestWithAttributes(nil, attributes, [], &guest) == errSecSuccess,
                let guest,
                SecCodeCheckValidity(
                    guest, SecCSFlags(rawValue: kSecCSStrictValidate), requirement) == errSecSuccess
            else { return nil }
            var staticCode: SecStaticCode?
            guard SecCodeCopyStaticCode(guest, [], &staticCode) == errSecSuccess, let staticCode
            else { return nil }
            var info: CFDictionary?
            guard
                SecCodeCopySigningInformation(
                    staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &info) == errSecSuccess,
                let dictionary = info as? [String: Any]
            else { return nil }
            let plist = dictionary[kSecCodeInfoPList as String] as? [String: Any]
            let name =
                (plist?["CFBundleDisplayName"] as? String) ?? (plist?["CFBundleName"] as? String)
                ?? (dictionary[kSecCodeInfoIdentifier as String] as? String)
            guard let name, !name.isEmpty else { return nil }
            return SignedIdentity(name: name, team: dictionary[kSecCodeInfoTeamIdentifier as String] as? String)
        }

        /// True when `path` is exactly `expected` (both already resolved).
        static func pathMatches(_ path: String?, expected: String) -> Bool {
            guard let path else { return false }
            return path == expected
        }

        /// What reading this app's own signature found.
        enum OwnSignature: Equatable {
            /// Signed with this team.
            case team(String)
            /// Read fine and carries no team: ad-hoc or unsigned (a development build).
            case noTeam
            /// Could not be read at all.
            case unreadable
        }

        /// How peers are judged.
        enum Policy: Equatable {
            /// The path check only (development builds without a team).
            case pathOnly
            /// The path check and this code requirement.
            case requirement(String)
            /// Every peer is refused: the app's own signature could not be read, so the
            /// check cannot be skipped safely (R10).
            case refuseAll
        }

        static func policy(for signature: OwnSignature) -> Policy {
            switch signature {
            case .team(let team):
                team.range(of: "^[A-Z0-9]{10}$", options: .regularExpression) != nil
                    ? .requirement(
                        "anchor apple generic and certificate leaf[subject.OU] = \"\(team)\"")
                    : .refuseAll
            case .noTeam: .pathOnly
            case .unreadable: .refuseAll
            }
        }

        /// A verifier for peers of this app: the bundled proxy, and, when this app is signed
        /// with a team, a process signed by that team. Fails closed: when this app's own
        /// signature cannot be read, no peer passes.
        public static func proxyOfThisApp(bundle: Bundle = .main) -> @Sendable (pid_t) -> Bool {
            verifier(bundle: bundle, policy: policy(for: ownSignature()))
        }

        static func verifier(bundle: Bundle, policy: Policy) -> @Sendable (pid_t) -> Bool {
            let expected = bundle.bundleURL.appending(path: "Contents/Helpers/keepasszero-proxy")
                .resolvingSymlinksInPath().path
            return { pid in
                switch policy {
                case .refuseAll:
                    return false
                case .pathOnly:
                    return pathMatches(executablePath(of: pid), expected: expected)
                case .requirement(let text):
                    guard pathMatches(executablePath(of: pid), expected: expected) else {
                        return false
                    }
                    return satisfies(pid: pid, requirementText: text)
                }
            }
        }

        /// This process's own signature: a team, none (ad-hoc, unsigned), or unreadable.
        static func ownSignature() -> OwnSignature {
            var me: SecCode?
            guard SecCodeCopySelf([], &me) == errSecSuccess, let me else { return .unreadable }
            var staticCode: SecStaticCode?
            let copied = SecCodeCopyStaticCode(me, [], &staticCode)
            // Plainly unsigned code (a development build) is a known state, not a failure.
            if copied == errSecCSUnsigned { return .noTeam }
            guard copied == errSecSuccess, let staticCode else { return .unreadable }
            var info: CFDictionary?
            let read = SecCodeCopySigningInformation(
                staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &info)
            if read == errSecCSUnsigned { return .noTeam }
            guard read == errSecSuccess, let dictionary = info as? [String: Any] else {
                return .unreadable
            }
            guard let team = dictionary[kSecCodeInfoTeamIdentifier as String] as? String else {
                return .noTeam
            }
            return .team(team)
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
