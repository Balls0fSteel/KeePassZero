// Which addresses of an entry open in the browser.

import Foundation

/// The web page an entry's address stands for, or nil when it only is text. http and https open
/// as they are, a bare host (`example.com/login`) with https; no other scheme is opened.
func webAddress(_ address: String) -> URL? {
    let text = address.trimmingCharacters(in: .whitespacesAndNewlines)
    if let url = URL(string: text), let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" {
        return url
    }
    // `example.com:8443` reads as a scheme too, so the parts are looked at with https in front.
    guard !text.contains("://"), !text.contains(where: \.isWhitespace),
        let url = URL(string: "https://" + text), url.user() == nil, url.password() == nil,
        let host = url.host()?.lowercased()
    else { return nil }
    let labels = host.split(separator: ".", omittingEmptySubsequences: false)
    guard host == "localhost" || (labels.count > 1 && !labels.contains("")) else { return nil }
    return url
}
