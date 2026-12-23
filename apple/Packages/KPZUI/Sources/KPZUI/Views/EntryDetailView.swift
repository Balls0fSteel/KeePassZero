// The selected entry's fields (UX.md, Main layout, Detail).

import SwiftUI

/// The selected entry's fields: copy and reveal per field, one-time code, notes, tags.
public struct EntryDetailView: View {
    var detail: EntryDetailModel?
    /// Tags to show instead of the model's (previews); empty means the model's tags.
    var tags: [String]

    public init(detail: EntryDetailModel?, tags: [String] = []) {
        self.detail = detail
        self.tags = tags
    }

    public var body: some View {
        if let detail {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(detail.title)
                        .font(.title.weight(.semibold))
                        .textSelection(.enabled)
                        .padding(.bottom, 16)
                        .accessibilityAddTraits(.isHeader)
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
                    }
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
        } else {
            ContentUnavailableView(
                L("No Entry Selected"), systemImage: "key",
                description: Text(L("Select an entry to see its details.")))
        }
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
