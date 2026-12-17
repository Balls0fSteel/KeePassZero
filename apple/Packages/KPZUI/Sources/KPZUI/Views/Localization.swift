// Strings live in Resources/Localizable.xcstrings (UX.md, Accessibility and language).
// A package's strings sit in its own bundle, so views look keys up through `L`.

import Foundation
import SwiftUI

/// The bundle description for interpolated keys: `LocalizedStringResource("... \(n)", bundle: packageBundle)`.
let packageBundle: LocalizedStringResource.BundleDescription = .atURL(Bundle.module.bundleURL)

/// A localized string from this package's string catalog. The English text is the key.
func L(_ key: String.LocalizationValue) -> LocalizedStringResource {
    LocalizedStringResource(key, bundle: packageBundle)
}
