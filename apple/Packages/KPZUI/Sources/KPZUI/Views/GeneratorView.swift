// The password generator (UX.md, Generator): a popover in the entry editor and a window
// of its own (Window > Password Generator).

import KPZCore
import KPZPlatform
import SwiftUI

/// The generator's controls, candidate and strength. `use` adds a "Use Password" button
/// (entry editor); without it the view offers Copy only.
public struct GeneratorView: View {
    @Bindable var model: GeneratorModel
    var use: ((Data) -> Void)?
    /// Said below the phone's form.
    var note: Text?

    public init(model: GeneratorModel, note: Text? = nil, use: ((Data) -> Void)? = nil) {
        self.model = model
        self.note = note
        self.use = use
    }

    #if os(macOS)
        public var body: some View {
            VStack(alignment: .leading, spacing: 12) {
                kind
                candidate
                    .padding(10)
                    .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 8))
                StrengthMeter(estimate: model.strength)
                Form { controls }
                    .formStyle(.grouped)
                    .scrollDisabled(true)
                HStack {
                    againButton
                    Spacer()
                    copyButton
                    if use != nil { useButton.keyboardShortcut(.defaultAction) }
                }
            }
            .padding()
            .frame(minWidth: 380)
        }
    #else
        public var body: some View {
            Form {
                Section {
                    candidate
                    StrengthMeter(estimate: model.strength)
                    againButton
                    copyButton
                    if use != nil { useButton.fontWeight(.semibold) }
                } header: {
                    kind.textCase(nil).padding(.bottom, 10)
                }
                Section { controls } footer: { note }
            }
        }
    #endif

    private var kind: some View {
        Picker(selection: $model.mode) {
            Text(L("Characters")).tag(GeneratorModel.Mode.characters)
            Text(L("Passphrase")).tag(GeneratorModel.Mode.passphrase)
        } label: {
            Text(L("Kind"))
        }
        .pickerStyle(.segmented)
        .labelsHidden()
    }

    @ViewBuilder private var controls: some View {
        switch model.mode {
        case .characters: characterControls
        case .passphrase: passphraseControls
        }
    }

    private var againButton: some View {
        Button(action: model.regenerate) {
            Label(L("Generate Again"), systemImage: "arrow.clockwise")
        }
        .keyboardShortcut("r", modifiers: .command)
    }

    private var copyButton: some View {
        Button(action: model.copy) {
            #if os(macOS)
                Text(L("Copy"))
            #else
                Label(L("Copy"), systemImage: "doc.on.doc")
            #endif
        }
        .disabled(model.password.isEmpty)
    }

    private var useButton: some View {
        Button {
            model.rememberProfile()
            use?(model.password)
        } label: {
            #if os(macOS)
                Text(L("Use Password"))
            #else
                Label(L("Use Password"), systemImage: "checkmark")
            #endif
        }
        .disabled(model.password.isEmpty)
    }

    private var candidate: some View {
        Group {
            if model.settingsInvalid {
                Text(L("Choose at least one kind of character."))
                    .foregroundStyle(.secondary)
            } else {
                // Not selectable: copying goes through the clipboard rules (SECURITY_DESIGN.md).
                Text(model.passwordText)
                    .font(.system(.title3, design: .monospaced))
                    .lineLimit(3)
                    .minimumScaleFactor(0.6)
                    .accessibilityLabel(Text(L("Generated password")))
            }
        }
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
    }

    @ViewBuilder private var characterControls: some View {
        LabeledContent {
            HStack {
                Slider(
                    value: Binding(
                        get: { Double(model.length) },
                        set: { model.length = Int($0.rounded()) }),
                    in: Double(GeneratorModel.lengthRange.lowerBound)...Double(GeneratorModel.lengthRange.upperBound))
                .accessibilityLabel(Text(L("Length")))
                Stepper(value: $model.length, in: GeneratorModel.lengthRange) {
                    Text(verbatim: "\(model.length)").monospacedDigit().frame(minWidth: 28, alignment: .trailing)
                }
                .accessibilityLabel(Text(L("Length")))
            }
        } label: {
            Text(L("Length"))
        }
        Toggle(isOn: $model.upper) { Text(L("Capital letters (A–Z)")) }
        Toggle(isOn: $model.lower) { Text(L("Small letters (a–z)")) }
        Toggle(isOn: $model.digits) { Text(L("Digits (0–9)")) }
        Toggle(isOn: $model.symbols) { Text(L("Symbols (!@#…)")) }
        Toggle(isOn: $model.excludeLookalikes) { Text(L("Avoid look-alikes (l, 1, O, 0…)")) }
        CaptionedField(L("Never use")) {
            TextField(text: $model.exclude) { Text(L("Never use")) }
        }
    }

    @ViewBuilder private var passphraseControls: some View {
        Stepper(value: $model.words, in: GeneratorModel.wordRange) {
            Text(L("Words: \(model.words)"))
        }
        CaptionedField(L("Separator")) {
            TextField(text: $model.separator) { Text(L("Separator")) }
        }
        Toggle(isOn: $model.capitalize) { Text(L("Capitalize words")) }
        Toggle(isOn: $model.addDigit) { Text(L("Add a digit")) }
    }
}

/// A bar and a word for a strength estimate.
public struct StrengthMeter: View {
    var estimate: StrengthEstimate?

    public init(estimate: StrengthEstimate?) { self.estimate = estimate }

    public var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                gauge
                words.fixedSize()
            }
            VStack(alignment: .leading, spacing: 4) {
                gauge
                words
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(L("Strength")))
        .accessibilityValue(estimate.map { Text(Self.name($0.rating)) } ?? Text(verbatim: ""))
    }

    private var gauge: some View {
        let level = estimate.map { Self.level($0.rating) } ?? 0
        return Gauge(value: Double(level), in: 0...5) { EmptyView() }
            .gaugeStyle(.accessoryLinearCapacity)
            .tint(Self.color(level))
            .frame(minWidth: 40, maxWidth: 160)
            .accessibilityHidden(true)
    }

    @ViewBuilder private var words: some View {
        if let estimate {
            Text(Self.name(estimate.rating))
                .font(.callout)
            Text(L("\(Int(estimate.bits.rounded())) bits"))
                .font(.callout).foregroundStyle(.secondary).monospacedDigit()
        }
    }

    static func level(_ rating: StrengthRating) -> Int {
        switch rating {
        case .veryWeak: 1
        case .weak: 2
        case .fair: 3
        case .strong: 4
        case .veryStrong: 5
        }
    }

    static func color(_ level: Int) -> Color {
        switch level {
        case ...2: .red
        case 3: .orange
        default: .green
        }
    }

    static func name(_ rating: StrengthRating) -> LocalizedStringResource {
        switch rating {
        case .veryWeak: L("Very weak")
        case .weak: L("Weak")
        case .fair: L("Fair")
        case .strong: L("Strong")
        case .veryStrong: L("Very strong")
        }
    }
}

/// Window > Password Generator (Option-Command-G): the generator on its own, copying with
/// the app's clipboard rules.
public struct PasswordGeneratorWindow: View {
    @State private var model: GeneratorModel
    let settings: AppSettings

    public init(app: AppModel) {
        _model = State(initialValue: GeneratorModel(app: app))
        settings = app.settings
    }

    public var body: some View {
        GeneratorView(model: model)
        #if os(macOS)
            // Every control in sight: the form does not scroll.
            .frame(width: 440, height: 500)
            // The candidate is a secret: the screen-capture block applies here too (D12).
            .background(
                WindowAccessor { [blocked = settings.blockScreenCapture] window in
                    ScreenCapture.setBlocked(blocked, for: window)
                }
                .frame(width: 0, height: 0)
                .accessibilityHidden(true)
            )
        #endif
    }

    /// The window's id and title, for the app's `Window` scene.
    public static let windowID = "password-generator"
    public static var title: Text { Text(L("Password Generator")) }
}
