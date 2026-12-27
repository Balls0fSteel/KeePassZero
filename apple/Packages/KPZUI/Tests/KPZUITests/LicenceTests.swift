// The licence and the third-party notices as the iPhone app lays them out (`LicenceTexts`).

import Foundation
import Testing

@testable import KPZUI

private let root = URL(filePath: #filePath).deletingLastPathComponent()  // KPZUITests
    .deletingLastPathComponent().deletingLastPathComponent()  // KPZUI
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

@Test func licenceBlocksOfASmallFile() {
    let file = """
        # Notices

        First line of a text that was wrapped for a wide screen, with `code`
        and **bold**.
        - an item

        | Crate | Licence |
        |---|---|
        | `aes` | MIT |

            MIT License

            Permission is hereby granted, free of charge, to any person obtaining
            a copy.
            Copyright (c) 2020 A
            Copyright (c) 2021 B

        ```text
        # not a heading
        ```
        ## Next
        """
    #expect(
        LicenceTexts.blocks(file) == [
            .heading("Notices"),
            .text("First line of a text that was wrapped for a wide screen, with `code` and **bold**.\n- an item"),
            .row("aes", ["MIT"]),
            .licence("MIT License"),
            .licence("Permission is hereby granted, free of charge, to any person obtaining a copy.\nCopyright (c) 2020 A\nCopyright (c) 2021 B"),
            .licence("# not a heading"),
            .heading("Next"),
        ])
}

/// Nothing a licence asks to be shown may get lost on the way to the screen.
@Test(arguments: LicenceTexts.fileNames)
func licenceBlocksKeepEveryWord(name: String) throws {
    let section = try #require(LicenceTexts.load(resources: root).first { $0.title == name })
    var titles = 0
    let lines = section.text.components(separatedBy: .newlines)
    let kept = lines.enumerated().filter { index, line in
        let isTitle = index + 1 < lines.count && lines[index + 1].hasPrefix("|--")
        if isTitle { titles += 1 }
        return !isTitle && !line.hasPrefix("|--") && !line.hasPrefix("```")
    }.map(\.element)
    func words(_ text: String) -> [String.SubSequence] {
        text.replacingOccurrences(of: "`", with: "").split { $0.isWhitespace || "|#".contains($0) }
    }
    let shown = LicenceTexts.blocks(section.text).map { block in
        switch block {
        case .heading(let text), .text(let text), .licence(let text): text
        case .row(let name, let details): ([name] + details).joined(separator: " ")
        }
    }
    #expect(words(kept.joined(separator: " ")) == words(shown.joined(separator: " ")))
    #expect(words(section.text).count > 500)
    #expect(name == "LICENSE.md" || titles > 5)
}

@Test func missingLicenceFileSaysSo() {
    let sections = LicenceTexts.load(resources: nil)
    #expect(sections.map(\.title) == LicenceTexts.fileNames)
    #expect(sections.allSatisfy { !$0.text.isEmpty })
}
