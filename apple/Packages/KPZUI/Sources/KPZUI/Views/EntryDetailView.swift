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

    /// Opens the earlier versions; nil without a way to them.
    var showVersions: (() -> Void)?

    public init(detail: EntryDetailModel?, showVersions: (() -> Void)?) {
        self.init(detail: detail, tags: [], savingAttachment: nil)
        self.showVersions = showVersions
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

    /// The page behind the cards.
    static var pageColor: Color {
        #if os(macOS)
            Color(nsColor: .windowBackgroundColor)
        #else
            Color(uiColor: .systemGroupedBackground)
        #endif
    }

    private func page(_ detail: EntryDetailModel) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                header(detail)
                if let expires = detail.expires, detail.isExpired {
                    Label {
                        Text(L("Expired on \(Self.dateTime(expires))"))
                    } icon: {
                        Image(systemName: "calendar.badge.exclamationmark")
                            .foregroundStyle(.orange).accessibilityHidden(true)
                    }
                    .font(.body.weight(.medium))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .background(.orange.opacity(0.12), in: .rect(cornerRadius: 12))
                }
                DetailCard(rows: login(detail))
                DetailCard(rows: detail.fields
                    .filter { !Self.loginFields.contains($0.id) && $0.id != "Title" && $0.id != "Notes" }
                    .map { AnyView(FieldRowView(detail: detail, field: $0)) })
                DetailCard(rows: more(detail))
                VStack(alignment: .leading, spacing: 2) {
                    if let modified = detail.modified {
                        Text(L("Changed on \(Self.dateTime(modified))"))
                    }
                    if let created = detail.created {
                        Text(L("Created on \(Self.dateTime(created))"))
                    }
                    if let showVersions {
                        Button(L("Earlier Versions…"), action: showVersions)
                            .buttonStyle(.borderless)
                            .foregroundStyle(.tint)
                            .padding(.top, 6)
                    }
                }
                .font(.footnote)
                .foregroundStyle(.secondary)
                .padding(.horizontal, 12)
            }
            .padding(.horizontal, 16)
            .padding(.top, 6)
            .padding(.bottom, 24)
            // Keeps the copy and reveal buttons near their values on a wide pane.
            .frame(maxWidth: 640, alignment: .leading)
            #if os(macOS)
                .frame(maxWidth: .infinity, alignment: .leading)
            #else
                .frame(maxWidth: .infinity)
            #endif
        }
        .background(Self.pageColor)
        .showsCopies(of: detail)
        // A new model per selected entry and per reload: the code timer runs only while
        // it is shown. Inside the `id`, so they run again for every model.
        .onAppear { detail.startOneTimeCodeUpdates() }
        .onDisappear { detail.stopOneTimeCodeUpdates() }
        .id(detail.viewID)
    }

    private func header(_ detail: EntryDetailModel) -> some View {
        HStack(spacing: 14) {
            EntryIcon(
                iconID: detail.iconID, customIconID: detail.customIconID, title: detail.title,
                images: detail.icons, size: 48)
            Group {
                if detail.title.isEmpty { Text(L("Untitled")) } else { Text(verbatim: detail.title) }
            }
            .font(.title2.weight(.semibold))
            .textSelection(.enabled)
            .accessibilityAddTraits(.isHeader)
            #if os(iOS)
                // The Mac has the star button above.
                if detail.isFavorite {
                    Image(systemName: "star.fill")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .accessibilityLabel(Text(L("Favorite")))
                }
            #endif
        }
        .padding(.horizontal, 2)
        .padding(.vertical, 4)
    }

    private static let loginFields = ["UserName", "Password", "URL"]

    /// What signs in: user name, password, one-time code, passkey, website.
    private func login(_ detail: EntryDetailModel) -> [AnyView] {
        func field(_ id: String) -> [AnyView] {
            detail.fields.filter { $0.id == id }.map { AnyView(FieldRowView(detail: detail, field: $0)) }
        }
        var rows = field("UserName") + field("Password")
        if let code = detail.oneTimeCode {
            rows.append(AnyView(OneTimeCodeRow(
                code: code, secondsLeft: detail.secondsLeft, period: detail.oneTimeCodePeriod ?? 30,
                copy: { detail.copyOneTimeCode() })))
        } else if detail.hasOneTimeCode {
            rows.append(AnyView(
                Label(L("The one-time code cannot be read. Edit the entry to replace or remove it."),
                      systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 10)))
        }
        if let passkey = detail.passkey { rows.append(AnyView(PasskeyRow(passkey: passkey))) }
        return rows + field("URL")
    }

    /// Notes, files, tags, expiry.
    private func more(_ detail: EntryDetailModel) -> [AnyView] {
        var rows = detail.fields.filter { $0.id == "Notes" }
            .map { AnyView(FieldRowView(detail: detail, field: $0)) }
        if !detail.attachments.isEmpty {
            rows.append(AnyView(AttachmentsRow(attachments: detail.attachments) { savingAttachment = $0 }))
        }
        let shownTags = tags.isEmpty ? detail.shownTags : tags
        if !shownTags.isEmpty { rows.append(AnyView(TagsRow(tags: shownTags))) }
        if let expires = detail.expires, !detail.isExpired {
            rows.append(AnyView(
                VStack(alignment: .leading, spacing: 4) {
                    RowCaption(L("Expires"))
                    Text(Self.dateTime(expires))
                }
                .padding(.vertical, 10)
                .accessibilityElement(children: .combine)))
        }
        return rows
    }

    static func dateTime(_ date: Date) -> String {
        date.formatted(date: .long, time: .shortened)
    }
}

/// Rows on one surface with lines between them; nothing without rows.
struct DetailCard: View {
    let rows: [AnyView]

    var body: some View {
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    if index > 0 { Divider() }
                    row.frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(.horizontal, 12)
            #if os(macOS)
                .background(.quaternary.opacity(0.4), in: .rect(cornerRadius: 10))
            #else
                .background(Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 20))
            #endif
        }
    }
}

/// The label over a value.
struct RowCaption: View {
    let text: LocalizedStringResource

    init(_ text: LocalizedStringResource) { self.text = text }

    var body: some View {
        Text(text).font(rowCaptionFont).foregroundStyle(.secondary)
    }
}

#if os(macOS)
    private let rowCaptionFont = Font.subheadline
#else
    private let rowCaptionFont = Font.footnote
#endif

extension View {
    /// A small action beside a value: one width, so that the actions of all rows line up, and
    /// large enough for a finger.
    func rowAction() -> some View {
        buttonStyle(.borderless)
        #if os(macOS)
            .frame(width: 22, height: 20)
        #else
            .frame(width: 40, height: 40)
        #endif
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
                .font(rowCaptionFont)
                .foregroundStyle(.secondary)
            valueView
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.trailing, actionsWidth)
        .overlay(alignment: isMultiline ? .topTrailing : .trailing) { actions }
        .padding(.vertical, 10)
        .accessibilityElement(children: .contain)
    }

    private var address: URL? {
        field.id == "URL" ? field.value.flatMap(webAddress) : nil
    }

    private var actionsWidth: CGFloat {
        #if os(macOS)
            let one: CGFloat = 26
        #else
            let one: CGFloat = 40
        #endif
        return field.isConcealed || address != nil ? 2 * one : one
    }

    private var actions: some View {
        HStack(spacing: 6) {
            if field.isConcealed {
                Button {
                    detail.reveal(field.id)
                } label: {
                    Image(systemName: isRevealed ? "eye.slash" : "eye")
                }
                .rowAction()
                .accessibilityLabel(
                    Text(isRevealed ? LocalizedStringResource("Hide \(field.label)", bundle: packageBundle) : LocalizedStringResource("Show \(field.label)", bundle: packageBundle)))
                .help(Text(isRevealed ? L("Hide") : L("Show")))
            }
            if let address {
                Link(destination: address) { Image(systemName: "arrow.up.forward.square") }
                    .rowAction()
                    .accessibilityLabel(Text(L("Open Website")))
                    .help(Text(L("Open Website")))
            }
            Button {
                detail.copy(field.id)
            } label: {
                Image(systemName: "doc.on.doc")
            }
            .rowAction()
            .accessibilityLabel(Text(LocalizedStringResource("Copy \(field.label)", bundle: packageBundle)))
            .help(Text(L("Copy")))
        }
        #if os(iOS)
            .offset(x: 8)
        #endif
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
        } else if address != nil, let value = field.value {
            Text(verbatim: value)
                .lineLimit(4)
                .truncationMode(.middle)
                .textSelection(.enabled)
        } else {
            Text(field.value ?? "")
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: isMultiline)
        }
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
            RowCaption(L("One-Time Code"))
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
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
        // Kept left to right: a right-to-left layout would swap the two groups.
        Text(verbatim: "\u{2066}" + Self.grouped(code) + "\u{2069}")
            .font(.system(.title2, design: .rounded).weight(.medium).monospacedDigit())
            .fixedSize()
            .textSelection(.disabled)
    }

    @ViewBuilder private var countdown: some View {
        if let left = secondsLeft {
            let part = Double(min(max(left, 0), period)) / Double(max(period, 1))
            // Orange when a code typed now may come too late.
            let color: Color = left <= 5 ? .orange : .accentColor
            HStack(spacing: 6) {
                ZStack {
                    Circle().stroke(.quaternary, lineWidth: 2.5)
                    Circle().trim(from: 0, to: part)
                        .stroke(color, style: StrokeStyle(lineWidth: 2.5, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                }
                .frame(width: 15, height: 15)
                Text(verbatim: "\(left) s")
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            .fixedSize()
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(LocalizedStringResource("Changes in \(left) s", bundle: packageBundle)))
            .accessibilityAddTraits(.updatesFrequently)
        }
    }

    private var copyButton: some View {
        Button(action: copy) { Image(systemName: "doc.on.doc") }
            .rowAction()
            .accessibilityLabel(Text(L("Copy One-Time Code")))
            .help(Text(L("Copy")))
            #if os(iOS)
                .offset(x: 8)
            #endif
    }
}

/// The entry's tags.
struct TagsRow: View {
    let tags: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            RowCaption(L("Tags"))
            FlowRow {
                ForEach(tags, id: \.self) { tag in
                    Text(verbatim: tag)
                        .font(.callout)
                        .lineLimit(1)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(.quaternary.opacity(0.6), in: .capsule)
                }
            }
        }
        .padding(.vertical, 10)
        .accessibilityElement(children: .combine)
    }
}

/// Left to right, on as many lines as it takes.
struct FlowRow: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let places = arrange(subviews, width: proposal.width ?? .infinity)
        return CGSize(
            width: places.map(\.maxX).max() ?? 0, height: places.map(\.maxY).max() ?? 0)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (view, place) in zip(subviews, arrange(subviews, width: bounds.width)) {
            view.place(
                at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.minY),
                proposal: ProposedViewSize(place.size))
        }
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> [CGRect] {
        var places: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0
        for view in subviews {
            var size = view.sizeThatFits(.unspecified)
            size.width = min(size.width, width)
            if x > 0, x + size.width > width {
                x = 0
                y += line + spacing
                line = 0
            }
            places.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            line = max(line, size.height)
        }
        return places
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
            RowCaption(L("Attachments"))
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
                    .rowAction()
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
                    Text(L("\(notice.label) copied. Clears in ^[\(seconds) second](inflect: true)."))
                        .monospacedDigit()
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
