//! URL matching (M3) for AutoFill and browsers (SECURITY_DESIGN.md "AutoFill extension").
//!
//! Hosts are extracted leniently from stored URLs (missing scheme, ports, user info,
//! trailing dots, upper case, IDN). Registrable domains come from the embedded public-
//! suffix list (D19). An entry matches by its `URL` field and its extra URLs (`KP2A_URL`, `KP2A_URL_1`, ...). A credential is never offered to a
//! different registrable domain.
//!
//! Skeleton from the M3 push; the URL worker fills it in.

use crate::uuid::Uuid;
use crate::vault::Vault;

/// How closely an entry matched, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchLevel {
    /// Scheme, host, port and path prefix agree.
    Exact,
    /// Same host (and port, when both name one).
    Host,
    /// Same registrable domain (`login.example.co.uk` and `example.co.uk`).
    Domain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlMatch {
    pub entry: Uuid,
    pub level: MatchLevel,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatchOptions {
    /// Also return entries inside the recycle bin.
    pub include_recycle_bin: bool,
    /// Require at least this level (default: [`MatchLevel::Domain`], any match).
    pub min_level: Option<MatchLevel>,
}

/// The lower-case host of a stored or requested URL, if one can be found.
pub fn host_of(url: &str) -> Option<String> {
    let _ = url;
    None
}

/// The registrable domain (public suffix plus one label) of `host`; `None` for an IP
/// address, a bare public suffix or an unknown top-level domain with a single label.
pub fn registrable_domain(host: &str) -> Option<String> {
    let _ = host;
    None
}

impl Vault {
    /// Entries whose URLs match `url`, best match first, then in document order.
    pub fn match_url(&self, url: &str, options: &MatchOptions) -> Vec<UrlMatch> {
        let _ = (url, options);
        Vec::new()
    }
}
