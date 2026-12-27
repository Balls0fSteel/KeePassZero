// The licence and the notices of the bundled dependencies, read from the two files each app
// bundle carries in its resources (copied from the repository root at build time;
// `tools/check-mac-bundle.sh` and the iPhone app's tests check they are there).

import Foundation

/// The texts of the licence window and of the iPhone's licence pages.
public enum LicenceTexts {
    /// The bundled file names, as in the repository root.
    public static let fileNames = ["LICENSE.md", "THIRD-PARTY-NOTICES.md"]

    /// One section: a heading and the file's text, or a plain note when it is missing.
    public struct Section: Equatable, Sendable {
        public var title: String
        public var text: String
    }

    /// Reads both files from `resources` (the app's resource folder).
    public static func load(resources: URL?) -> [Section] {
        fileNames.map { Section(title: $0, text: text($0, resources: resources)) }
    }

    /// One file's text. A file that is missing or unreadable gives a short note instead of an
    /// empty page.
    static func text(_ name: String, resources: URL?) -> String {
        resources.flatMap { try? String(contentsOf: $0.appending(path: name), encoding: .utf8) }
            ?? String(localized: "This file is not part of this build.", bundle: .module)
    }

    /// A piece of one of the two files, for a narrow screen.
    enum Block: Equatable, Sendable {
        case heading(String)
        /// Running text of ours, with inline Markdown.
        case text(String)
        /// A licence, word for word; only its line breaks fit the screen.
        case licence(String)
        /// A table row: the first column, then the others.
        case row(String, [String])
    }

    /// Splits a file into blocks. Reads only the Markdown these two files use: headings,
    /// tables, lists, and licences as fenced or indented code. Every word is kept, except the
    /// column titles of the tables.
    static func blocks(_ file: String) -> [Block] {
        var blocks: [Block] = []
        var lines: [String] = []
        var isLicence = false
        var isFenced = false
        func flush() {
            let text = joined(lines)
            lines = []
            if !text.isEmpty { blocks.append(isLicence ? .licence(text) : .text(text)) }
        }
        let all = file.components(separatedBy: .newlines)
        for (index, line) in all.enumerated() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") {
                flush()
                isFenced.toggle()
                continue
            }
            let code = isFenced || line.hasPrefix("    ")
            if trimmed.isEmpty {
                flush()
            } else if code {
                if !isLicence { flush() }
                isLicence = true
                lines.append(trimmed)
            } else if trimmed.hasPrefix("#") {
                flush()
                isLicence = false
                blocks.append(.heading(plain(trimmed.drop { $0 == "#" }.trimmingCharacters(in: .whitespaces))))
            } else if trimmed.hasPrefix("|") {
                flush()
                isLicence = false
                let next = index + 1 < all.count ? all[index + 1] : ""
                guard !isRule(trimmed), !isRule(next) else { continue }
                let cells = trimmed.split(separator: "|").map { plain($0.trimmingCharacters(in: .whitespaces)) }
                if let first = cells.first { blocks.append(.row(first, Array(cells.dropFirst()))) }
            } else {
                if isLicence { flush() }
                isLicence = false
                lines.append(trimmed)
            }
        }
        flush()
        return blocks
    }

    /// The line under a table's column titles.
    private static func isRule(_ line: String) -> Bool {
        line.hasPrefix("|-") && line.allSatisfy { "|-: ".contains($0) }
    }

    private static func plain(_ text: String) -> String { text.replacingOccurrences(of: "`", with: "") }

    /// Undoes the line breaks of a text wrapped for a wide screen. A short line, a list item
    /// and a copyright line keep theirs.
    private static func joined(_ lines: [String]) -> String {
        var text = ""
        var last = 0
        for line in lines {
            let startsAnew = line.hasPrefix("Copyright") || line.hasPrefix(">")
                || line.prefixMatch(of: /([-*•]|\(?[0-9a-z]{1,2}[.)])\s/) != nil
            if !text.isEmpty { text += last < 50 || startsAnew ? "\n" : " " }
            text += line
            last = line.count
        }
        return text
    }
}
