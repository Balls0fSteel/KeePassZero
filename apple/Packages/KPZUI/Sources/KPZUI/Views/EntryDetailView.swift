// The selected entry's fields (UX.md, Main layout, Detail).

import KPZCore
import SwiftUI

/// The selected entry's fields: copy and reveal per field, one-time code, notes, tags.
public struct EntryDetailView: View {
    var detail: EntryDetailModel?
    /// Tags to show instead of the model's (previews); empty means the model's tags.
    var tags: [String]
    /// The attachment to save, while its question or the save panel is open.
    @State private var savingAttachment: String?

    public init(detail: EntryDetailModel?, tags: [String] = []) {
        self.init(detail: detail, tags: tags, savingAttachment: nil)
    }

    /// Opens with the question about `savingAttachment` (tests).
    init(detail: EntryDetailModel?, tags: [String] = [], savingAttachment: String?) {
        self.detail = detail
        self.tags = tags
        _savingAttachment = State(initialValue: savingAttachment)
    }

    public var body: some View {
        if let detail {
            ZStack {
                // Beside the page, not on it: the `id` closes every question and picker on the
                // page at a reload, and a reload of the same entry (a merge from another
                // device) must leave these alone. Another entry has other files.
                Color.clear
                    .savesAttachment($savingAttachment) { detail.attachmentData($0) }
                    .onChange(of: detail.entryID) { savingAttachment = nil }
                page(detail)
            }
        } else {
            ContentUnavailableView(
                L("No Entry Selected"), systemImage: "key",
                description: Text(L("Select an entry to see its details.")))
        }
    }

    private func page(_ detail: EntryDetailModel) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    EntryIcon(
                        iconID: detail.iconID, customIconID: detail.customIconID,
                        images: detail.icons, size: 24)
                        .foregroundStyle(.secondary)
                        // Centred on the first line of the title.
                        .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 3 }
                    Text(detail.title)
                        .font(.title.weight(.semibold))
                        .textSelection(.enabled)
                        .accessibilityAddTraits(.isHeader)
                }
                .padding(.bottom, 16)
                if let expires = detail.expires, detail.isExpired {
                    Label {
                        Text(L("Expired on \(Self.dateTime(expires))"))
                    } icon: {
                        Image(systemName: "calendar.badge.exclamationmark")
                            .foregroundStyle(.orange).accessibilityHidden(true)
                    }
                    .font(.body.weight(.medium))
                    .padding(.bottom, 10)
                    Divider()
                }
                ForEach(detail.fields) { field in
                    if field.id != "Title" {
                        FieldRowView(detail: detail, field: field)
                        Divider()
                    }
                }
                if let code = detail.oneTimeCode {
                    OneTimeCodeRow(
                        code: code, secondsLeft: detail.secondsLeft,
                        period: detail.oneTimeCodePeriod ?? 30,
                        copy: { detail.copyOneTimeCode() })
                    Divider()
                } else if detail.hasOneTimeCode {
                    Label(L("The one-time code cannot be read. Edit the entry to replace or remove it."),
                          systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.secondary)
                        .padding(.vertical, 10)
                    Divider()
                }
                if let passkey = detail.passkey {
                    PasskeyRow(passkey: passkey)
                    Divider()
                }
                let shownTags = tags.isEmpty ? detail.tags : tags
                if !shownTags.isEmpty {
                    TagsRow(tags: shownTags)
                    Divider()
                }
                if !detail.attachments.isEmpty {
                    AttachmentsRow(attachments: detail.attachments) { savingAttachment = $0 }
                    Divider()
                }
                if let expires = detail.expires, !detail.isExpired {
                    Label {
                        Text(L("Expires on \(Self.dateTime(expires))"))
                    } icon: {
                        Image(systemName: "calendar").foregroundStyle(.secondary)
                            .accessibilityHidden(true)
                    }
                    .padding(.vertical, 10)
                    Divider()
                }
                VStack(alignment: .leading, spacing: 2) {
                    if let modified = detail.modified {
                        Text(L("Changed on \(Self.dateTime(modified))"))
                    }
                    if let created = detail.created {
                        Text(L("Created on \(Self.dateTime(created))"))
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding(.vertical, 10)
            }
            .padding(20)
            // Keeps the copy and reveal buttons near their values on a wide pane.
            .frame(maxWidth: 640, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        #if os(macOS)
        .background(Color(nsColor: .textBackgroundColor))
        #else
        .background(Color(uiColor: .systemBackground))
        #endif
        .overlay(alignment: .bottom) {
            if let notice = detail.lastCopy {
                CopyNoticeView(notice: notice)
                    .padding(.bottom, 16)
                    .transition(.opacity)
            }
        }
        .animation(.default, value: detail.lastCopy)
        .onChange(of: detail.lastCopy) {
            // VoiceOver users do not see the notice: say it.
            guard let notice = detail.lastCopy else { return }
            AccessibilityNotification.Announcement(
                String(localized: "\(notice.label) copied.", bundle: .module)
            ).post()
        }
        // A new model per selected entry and per reload: the code timer runs only while
        // it is shown. Inside the `id`, so they run again for every model.
        .onAppear { detail.startOneTimeCodeUpdates() }
        .onDisappear { detail.stopOneTimeCodeUpdates() }
        .id(detail.viewID)
    }

    static func dateTime(_ date: Date) -> String {
        date.formatted(date: .long, time: .shortened)
    }
}

/// A password-style face: monospaced, so `0`/`O` and `1`/`l`/`I` differ (D9).
private let secretFont = Font.system(.body, design: .monospaced)

/// One field: label, value, reveal and copy buttons.
struct FieldRowView: View {
    let detail: EntryDetailModel
    let field: FieldRow

    private var isRevealed: Bool { detail.revealed.contains(field.id) }
    private var isMultiline: Bool { field.id == "Notes" }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(field.label)
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                valueView
                    .frame(maxWidth: .infinity, alignment: .leading)
                if field.isConcealed {
                    Button {
                        detail.reveal(field.id)
                    } label: {
                        Image(systemName: isRevealed ? "eye.slash" : "eye")
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(
                        Text(isRevealed ? LocalizedStringResource("Hide \(field.label)", bundle: packageBundle) : LocalizedStringResource("Show \(field.label)", bundle: packageBundle)))
                    .help(Text(isRevealed ? L("Hide") : L("Show")))
                }
                Button {
                    detail.copy(field.id)
                } label: {
                    Image(systemName: "doc.on.doc")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(LocalizedStringResource("Copy \(field.label)", bundle: packageBundle)))
                .help(Text(L("Copy")))
            }
        }
        .padding(.vertical, 10)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private var valueView: some View {
        if field.isConcealed {
            if isRevealed {
                // Not selectable (`FieldRow.isSelectable`): copied only with the clipboard
                // rules.
                Text(field.value ?? "")
                    .font(secretFont)
                    .textSelection(.disabled)
            } else {
                Text(verbatim: "••••••••••")
                    .font(secretFont)
                    .accessibilityLabel(Text(L("Hidden")))
            }
        } else if field.id == "URL", let value = field.value, let url = Self.webURL(value) {
            Link(value, destination: url)
                .textSelection(.enabled)
        } else {
            Text(field.value ?? "")
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: isMultiline)
        }
    }

    /// Only web links are made clickable.
    private static func webURL(_ text: String) -> URL? {
        guard let url = URL(string: text), let scheme = url.scheme?.lowercased(),
            scheme == "http" || scheme == "https"
        else { return nil }
        return url
    }
}

/// The current one-time code and the seconds until it changes.
struct OneTimeCodeRow: View {
    let code: String
    let secondsLeft: Int?
    /// How long a code lasts: the full length of the gauge.
    var period = 30
    let copy: () -> Void

    /// "123456" -> "123 456".
    static func grouped(_ code: String) -> String {
        guard code.count == 6 || code.count == 8 else { return code }
        return code.prefix(code.count / 2) + " " + code.suffix(code.count / 2)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(L("One-Time Code"))
                .font(.caption)
                .foregroundStyle(.secondary)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    digits
                    countdown
                    Spacer(minLength: 0)
                    copyButton
                }
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        digits
                        Spacer(minLength: 0)
                        copyButton
                    }
                    countdown
                }
            }
        }
        .padding(.vertical, 10)
        .accessibilityElement(children: .contain)
    }

    private var digits: some View {
        Text(Self.grouped(code))
            .font(.system(.title3, design: .monospaced))
            .fixedSize()
            .textSelection(.disabled)
    }

    @ViewBuilder private var countdown: some View {
        if let left = secondsLeft {
            HStack(spacing: 8) {
                Gauge(value: Double(min(max(left, 0), period)), in: 0...Double(max(period, 1))) {
                    Text(L("Seconds left"))
                }
                .gaugeStyle(.accessoryLinearCapacity)
                .frame(width: 60)
                .labelsHidden()
                Text(LocalizedStringResource("Changes in \(left) s", bundle: packageBundle))
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            .fixedSize()
        }
    }

    private var copyButton: some View {
        Button(action: copy) { Image(systemName: "doc.on.doc") }
            .buttonStyle(.borderless)
            .fixedSize()
            .accessibilityLabel(Text(L("Copy One-Time Code")))
            .help(Text(L("Copy")))
    }
}

/// The entry's tags.
struct TagsRow: View {
    let tags: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(L("Tags"))
                .font(.caption)
                .foregroundStyle(.secondary)
            Text(tags.joined(separator: ", "))
                .textSelection(.enabled)
        }
        .padding(.vertical, 10)
        .accessibilityElement(children: .combine)
    }
}

/// Where in `names` a name comes up again. The core finds an attachment by its name: only the
/// first with a name can be read.
func repeatedNames(_ names: [String]) -> Set<Int> {
    var seen: Set<String> = []
    return Set(names.indices.filter { !seen.insert(names[$0]).inserted })
}

private var repeatedNameMessage: LocalizedStringResource {
    L("Another file in this entry has the same name. Only the first one can be saved.")
}

/// Said under the row too: a phone shows no help tag.
struct RepeatedNameNote: View {
    var body: some View {
        Text(repeatedNameMessage)
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The files kept in the entry, each with its size and a button that saves a copy.
struct AttachmentsRow: View {
    let attachments: [AttachmentInfo]
    let save: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("Attachments"))
                .font(.caption)
                .foregroundStyle(.secondary)
            // Files of other apps may repeat a name.
            let repeated = repeatedNames(attachments.map(\.name))
            ForEach(Array(attachments.enumerated()), id: \.offset) { index, item in
                HStack(spacing: 8) {
                    Image(systemName: "paperclip").foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                    Text(item.name)
                        .lineLimit(2)
                        .truncationMode(.middle)
                    Group {
                        if item.damaged {
                            Text(L("Damaged"))
                        } else if let size = item.size {
                            Text(Int64(clamping: size), format: .byteCount(style: .file))
                                .monospacedDigit()
                        }
                    }
                    .foregroundStyle(.secondary)
                    .fixedSize()
                    Spacer(minLength: 0)
                    Button { save(item.name) } label: {
                        Image(systemName: "square.and.arrow.down")
                    }
                    .buttonStyle(.borderless)
                    .disabled(item.damaged || repeated.contains(index))
                    .accessibilityLabel(Text(L("Save \(item.name) As…")))
                    .help(Text(repeated.contains(index) ? repeatedNameMessage : L("Save As…")))
                }
                .accessibilityElement(children: .contain)
                if repeated.contains(index) { RepeatedNameNote() }
            }
        }
        .padding(.vertical, 10)
    }
}

/// "Password copied. Clears in 30 s." The one custom surface allowed by D9.
struct CopyNoticeView: View {
    let notice: CopyNotice

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            Label {
                if let clearsAt = notice.clearsAt {
                    let seconds = max(0, Int(clearsAt.timeIntervalSince(context.date).rounded(.up)))
                    Text(L("\(notice.label) copied. Clears in \(seconds) s."))
                } else {
                    Text(L("\(notice.label) copied."))
                }
            } icon: {
                Image(systemName: "doc.on.clipboard").accessibilityHidden(true)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .glassEffect(.regular, in: .capsule)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.updatesFrequently)
    }
}
