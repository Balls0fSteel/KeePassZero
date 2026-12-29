//! URL matching (M3) for AutoFill and browsers (SECURITY_DESIGN.md "AutoFill extension").
//!
//! Hosts are extracted leniently from stored URLs (missing scheme, ports, user info,
//! trailing dots, upper case, IDN). Registrable domains come from the embedded public-
//! suffix list (D19), private section included, so `a.github.io` and `b.github.io` are
//! different sites. An entry matches by its `URL` field and its extra URLs (`KP2A_URL`,
//! `KP2A_URL_1`, ...). A credential is never offered to a different registrable domain.
//!
//! # Rules
//!
//! - **Levels.** [`MatchLevel::Exact`]: scheme, host and port agree and the stored path is a
//!   prefix of the requested path (on a `/` boundary: `/log` does not cover `/login`).
//!   [`MatchLevel::Host`]: same host and, when both name a port, the same port.
//!   [`MatchLevel::Domain`]: same registrable domain (ports are ignored here). An entry
//!   gets the best level over all its URLs.
//! - **IP addresses, `localhost`, single-label hosts, bare public suffixes** have no
//!   registrable domain: they match by exact host only, and an IP never matches a name.
//!   A host whose last label is a number (all digits, or `0x` and hex digits) is an IPv4
//!   address as the WHATWG URL Standard reads it (`192.0.0x2.1`, `3221225985`,
//!   `0300.0.2.1` are all `192.0.2.1`); it is turned into dotted form, or refused when it
//!   is not a valid address (`example.0x1`).
//! - **Ports.** A missing port means the default of the scheme (80 for `http`, 443 for
//!   `https`). A stored address without scheme and port (`192.0.2.1`, `localhost`)
//!   matches any port, at `Host` level.
//! - **Paths** lose their dot segments (`.`, `..`, also as `%2e`) before the prefix test,
//!   so `/app1/../app2` is `/app2`. A `\` counts as a `/`.
//! - **Schemes.** A stored URL without scheme matches `http` and `https` requests (and a
//!   request without scheme, which is what AutoFill passes: a bare domain). A stored
//!   `https` URL is **never** offered to an `http` request, at any level: a page that was
//!   downgraded (or an attacker's plain-HTTP copy of the site) must not receive a
//!   credential that was saved for the encrypted site. A stored `http` URL is offered to an
//!   `https` request at `Host` and `Domain` level (a site that moved to HTTPS keeps its old
//!   entry; the transport only got safer) but not at `Exact`. For a request without
//!   scheme, a stored `https` URL can reach `Exact`, a stored `http` URL at most `Host`
//!   (so it never ranks with or above `https`). Other schemes (`ftp`, `ws`, `ssh`, ...)
//!   match only themselves, never a request without scheme. The user can still pick an
//!   entry by hand in the UI.
//! - **Scheme forms.** A known scheme followed by `:` is never read as `user:pw@host`:
//!   `http:user@example.com` and `mailto:...` have no host. A network scheme must be
//!   followed by `//`. A stored URL may be written `user@host` without scheme; a request
//!   without scheme that carries user info (`sip:alice@example.com`) is refused, so an
//!   unknown `scheme:user@host` cannot pose as a bare domain.
//!
//! # Limits
//!
//! Internationalised names are lower-cased with `str::to_lowercase`, the ideographic full
//! stops are read as dots, and each label with non-ASCII characters is encoded with
//! punycode (RFC 3492). There is no full UTS #46 mapping (no NFC/NFKC normalisation, no
//! deviation characters): two spellings a browser would unify can stay different here.
//! That can only cause a missed match, never a wrong one. Percent-encoded hosts are
//! refused. Nothing here touches the network or the clock.

use std::net::{Ipv4Addr, Ipv6Addr};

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

// ------------------------------------------------------------------ parsing

/// Schemes that name a network host. Anything else (`androidapp://`, `file://`, ...) has
/// no host to match.
const NETWORK_SCHEMES: &[&str] = &["http", "https", "ws", "wss", "ftp", "ftps", "sftp", "ssh"];

/// Schemes whose `scheme:rest` form must not be read as `user:password@host`.
const OPAQUE_SCHEMES: &[&str] = &[
    "mailto",
    "javascript",
    "data",
    "file",
    "tel",
    "sms",
    "about",
    "blob",
    "androidapp",
    "iosapp",
    "view-source",
    "chrome",
    "chrome-extension",
    "moz-extension",
    "market",
    "intent",
];

struct Parsed {
    scheme: Option<String>,
    /// Lower-case ASCII host; an IPv6 address in brackets.
    host: String,
    port: Option<u16>,
    /// Always starts with `/`.
    path: String,
}

fn is_scheme(s: &str) -> bool {
    let mut it = s.chars();
    it.next().is_some_and(|c| c.is_ascii_alphabetic())
        && it.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `host:port` without scheme: the part after the colon is digits up to the end or a
/// path, query or fragment.
fn looks_like_port(post: &str) -> bool {
    let digits = post.chars().take_while(char::is_ascii_digit).count();
    let rest = post.get(digits..).unwrap_or("");
    digits > 0 && (rest.is_empty() || rest.starts_with(['/', '?', '#', '\\']))
}

/// Characters that end the authority (WHATWG treats `\` as `/` for web schemes).
const AUTHORITY_END: [char; 4] = ['/', '?', '#', '\\'];

/// Split off a scheme. `None`: not a network URL. `Some((scheme, authority_and_rest))`.
fn split_scheme(s: &str) -> Option<(Option<String>, &str)> {
    if let Some(rest) = s.strip_prefix("//") {
        return Some((None, rest));
    }
    if let Some((pre, post)) = s.split_once(':')
        && is_scheme(pre)
    {
        let lower = pre.to_ascii_lowercase();
        let network = NETWORK_SCHEMES.contains(&lower.as_str());
        if let Some(auth) = post.strip_prefix("//") {
            return network.then_some((Some(lower), auth));
        }
        // A known scheme is never re-read as `user:pw@host`: `http:user@example.com`,
        // `mailto:`, `javascript:`, `data:`, ...
        if network || OPAQUE_SCHEMES.contains(&lower.as_str()) {
            return None;
        }
        if looks_like_port(post) {
            return Some((None, s)); // `example.com:8443/x`
        }
        let authority = post.split(AUTHORITY_END).next().unwrap_or("");
        if authority.contains('@') {
            return Some((None, s)); // `user:pw@host`
        }
        return None;
    }
    Some((None, s))
}

/// `Some(None)`: empty port. `None`: not a port.
fn parse_port(p: &str) -> Option<Option<u16>> {
    if p.is_empty() {
        return Some(None);
    }
    if p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match p.parse::<u16>() {
        Ok(0) | Err(_) => None,
        Ok(n) => Some(Some(n)),
    }
}

/// Which side a URL comes from. Stored URLs are read leniently (`user@host` without
/// scheme); a request without scheme must not carry user info.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Stored,
    Request,
}

fn parse(url: &str, side: Side) -> Option<Parsed> {
    let s = url.trim();
    if s.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (scheme, rest) = split_scheme(s)?;
    let end = rest.find(AUTHORITY_END).unwrap_or(rest.len());
    let auth = rest.get(..end)?;
    let tail = rest.get(end..)?;
    if side == Side::Request && scheme.is_none() && auth.contains('@') {
        return None; // `sip:alice@example.com` must not pose as `example.com`
    }
    // The last `@` ends the user info (`good.com@evil.com` is the host `evil.com`). // privacy-check: allow
    let hostport = auth.rsplit_once('@').map_or(auth, |(_, h)| h);

    let (host, port) = if let Some(r) = hostport.strip_prefix('[') {
        let (ip, after) = r.split_once(']')?;
        let ip6: Ipv6Addr = ip.parse().ok()?;
        let port = match after.strip_prefix(':') {
            Some(p) => parse_port(p)?,
            None if after.is_empty() => None,
            None => return None,
        };
        (format!("[{ip6}]"), port)
    } else {
        let (h, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h, parse_port(p)?),
            None => (hostport, None),
        };
        (normalize_host(h)?, port)
    };

    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let mut path = tail.get(..path_end)?.replace('\\', "/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    Some(Parsed {
        scheme,
        host,
        port,
        path: remove_dot_segments(&path),
    })
}

/// 1 for a `.` segment, 2 for `..` (also written with `%2e`), else 0.
fn dot_segment(seg: &str) -> u8 {
    match seg.to_ascii_lowercase().as_str() {
        "." | "%2e" => 1,
        ".." | ".%2e" | "%2e." | "%2e%2e" => 2,
        _ => 0,
    }
}

/// Remove `.` and `..` segments (RFC 3986 section 5.2.4, as the WHATWG path parser does
/// it). `path` starts with `/`; so does the result. `..` never climbs above the root.
fn remove_dot_segments(path: &str) -> String {
    let segs: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let n = segs.len();
    let mut out: Vec<&str> = Vec::with_capacity(n);
    for (i, seg) in segs.into_iter().enumerate() {
        let last = i + 1 == n;
        match dot_segment(seg) {
            0 => out.push(seg),
            kind => {
                if kind == 2 {
                    out.pop();
                }
                if last {
                    out.push(""); // `/a/..` is `/`, `/a/.` is `/a/`
                }
            }
        }
    }
    let mut s = String::with_capacity(path.len());
    s.push('/');
    s.push_str(&out.join("/"));
    s
}

/// Lower-case, strip one trailing dot, convert to ASCII (punycode), validate. IPv4
/// addresses come back in dotted form; anything whose last label is numeric but is not a
/// dotted quad is refused.
fn normalize_host(raw: &str) -> Option<String> {
    let lowered: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '\u{3002}' | '\u{FF0E}' | '\u{FF61}') {
                '.'
            } else {
                c
            }
        })
        .collect::<String>()
        .to_lowercase();
    let h = lowered.strip_suffix('.').unwrap_or(&lowered);
    if h.is_empty() || h.len() > 253 * 4 {
        return None;
    }
    let mut out = String::with_capacity(h.len());
    for (i, label) in h.split('.').enumerate() {
        if label.is_empty() {
            return None;
        }
        if i > 0 {
            out.push('.');
        }
        if label.is_ascii() {
            if !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return None; // also catches `%`, `:`, `[`, `@`, ...
            }
            if label.len() > 63 {
                return None;
            }
            out.push_str(label);
        } else {
            if label
                .chars()
                .any(|c| c.is_ascii() && !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                || label.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return None;
            }
            let enc = punycode_encode(label)?;
            if enc.len() + 4 > 63 {
                return None;
            }
            out.push_str("xn--");
            out.push_str(&enc);
        }
    }
    if out.len() > 253 {
        return None;
    }
    if ends_in_number(&out) {
        return parse_ipv4(&out).map(|ip| ip.to_string());
    }
    Some(out)
}

/// WHATWG URL Standard, "ends in a number": the last label is all ASCII digits or an
/// IPv4 number (`0x` plus hex digits, ...). Such a host is an IPv4 address or invalid.
fn ends_in_number(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or("");
    (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())) || ipv4_number(last).is_some()
}

/// WHATWG "IPv4 number parser": decimal, octal after a leading `0`, hex after `0x`.
/// `0x` alone is 0. `None` on failure or on a value too large for any IPv4 part.
fn ipv4_number(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let (digits, radix) = if let Some(r) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (r, 16)
    } else if s.len() >= 2
        && let Some(r) = s.strip_prefix('0')
    {
        (r, 8)
    } else {
        (s, 10)
    };
    if digits.is_empty() {
        return Some(0);
    }
    if !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    // Too large for u64 is too large for any part: failure either way.
    u64::from_str_radix(digits, radix).ok()
}

/// WHATWG "IPv4 parser": one to four parts; all but the last at most 255, the last
/// filling the remaining bytes (`192.0.513` is `192.0.2.1`). The trailing empty label is
/// already gone (`normalize_host` strips one trailing dot and refuses empty labels).
fn parse_ipv4(host: &str) -> Option<Ipv4Addr> {
    let nums = host.split('.').map(ipv4_number).collect::<Option<Vec<u64>>>()?;
    if nums.len() > 4 {
        return None;
    }
    let (last, init) = nums.split_last()?;
    if init.iter().any(|&n| n > 255) {
        return None;
    }
    let spare_bytes = 4 - u32::try_from(init.len()).ok()?;
    if *last >= 256u64.checked_pow(spare_bytes)? {
        return None;
    }
    let mut value = *last;
    for (i, &n) in (0u32..).zip(init) {
        value |= n << (8 * (3 - i));
    }
    u32::try_from(value).ok().map(Ipv4Addr::from)
}

// ---------------------------------------------------------------- punycode

const PC_BASE: u32 = 36;
const PC_TMIN: u32 = 1;
const PC_TMAX: u32 = 26;
const PC_SKEW: u32 = 38;
const PC_DAMP: u32 = 700;
const PC_INITIAL_BIAS: u32 = 72;
const PC_INITIAL_N: u32 = 128;

fn pc_digit(d: u32) -> char {
    // 0..=25 -> a..z, 26..=35 -> 0..9
    match u8::try_from(d) {
        Ok(d) if d < 26 => char::from(b'a' + d),
        Ok(d) => char::from(b'0' + (d - 26) % 10),
        Err(_) => '-',
    }
}

fn pc_adapt(mut delta: u32, num_points: u32, first: bool) -> u32 {
    delta = if first { delta / PC_DAMP } else { delta / 2 };
    delta += delta / num_points.max(1);
    let mut k = 0;
    while delta > ((PC_BASE - PC_TMIN) * PC_TMAX) / 2 {
        delta /= PC_BASE - PC_TMIN;
        k += PC_BASE;
    }
    k + (PC_BASE * delta) / (delta + PC_SKEW)
}

/// RFC 3492 encoding of one label (without the `xn--` prefix). `None` on overflow.
fn punycode_encode(input: &str) -> Option<String> {
    let chars: Vec<u32> = input.chars().map(u32::from).collect();
    let mut out: String = input.chars().filter(char::is_ascii).collect();
    let b = u32::try_from(out.len()).ok()?;
    let total = u32::try_from(chars.len()).ok()?;
    let mut h = b;
    if b > 0 {
        out.push('-');
    }
    let mut n = PC_INITIAL_N;
    let mut delta: u32 = 0;
    let mut bias = PC_INITIAL_BIAS;
    while h < total {
        let m = chars.iter().copied().filter(|&c| c >= n).min()?;
        delta = delta.checked_add((m - n).checked_mul(h + 1)?)?;
        n = m;
        for &c in &chars {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let mut q = delta;
                let mut k = PC_BASE;
                loop {
                    let t = if k <= bias {
                        PC_TMIN
                    } else if k >= bias + PC_TMAX {
                        PC_TMAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    out.push(pc_digit(t + (q - t) % (PC_BASE - t)));
                    q = (q - t) / (PC_BASE - t);
                    k += PC_BASE;
                }
                out.push(pc_digit(q));
                bias = pc_adapt(delta, h + 1, h == b);
                delta = 0;
                h += 1;
            }
        }
        delta = delta.checked_add(1)?;
        n += 1;
    }
    Some(out)
}

// -------------------------------------------------------------- public API

/// The lower-case ASCII host of a stored or requested URL, if one can be found.
///
/// Accepts URLs with or without scheme, user info, port, path, query and fragment; strips
/// one trailing dot; converts Unicode names to punycode. IPv4 addresses come back in
/// dotted form, IPv6 addresses in brackets, compressed (`[::1]`). `None` for
/// non-network schemes, empty or malformed hosts and percent-encoded hosts.
pub fn host_of(url: &str) -> Option<String> {
    parse(url, Side::Stored).map(|p| p.host)
}

/// `scheme://host[:port]` of an `http` or `https` page URL, parsed with exactly the rules
/// [`Vault::match_url`] uses for a request (so `https://good.com\@evil.com/` names the
/// same host here and there). The scheme must be present; the port appears only when the
/// URL gives one. `None` for other schemes and for URLs the matcher refuses. Browser
/// consent prompts name this site.
pub fn site_of(url: &str) -> Option<String> {
    let p = parse(url, Side::Request)?;
    let scheme = p.scheme?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    Some(match p.port {
        Some(port) => format!("{scheme}://{}:{port}", p.host),
        None => format!("{scheme}://{}", p.host),
    })
}

/// The registrable domain (public suffix plus one label) of `host`, in ASCII form;
/// `None` for an IP address, a bare public suffix or a single-label host. Private-section
/// suffixes (`github.io`, `blogspot.com`) count as public suffixes. `host` is a bare host
/// name (no port); Unicode names are converted as in [`host_of`].
pub fn registrable_domain(host: &str) -> Option<String> {
    let h = normalize_host(host)?;
    if h.parse::<Ipv4Addr>().is_ok() {
        return None;
    }
    psl::domain_str(&h).map(str::to_owned)
}

fn is_ip(host: &str) -> bool {
    host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok()
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        "ssh" | "sftp" => Some(22),
        _ => None,
    }
}

/// The level at which `stored` matches `req`, if at all.
fn level_of(stored: &Parsed, req: &Parsed) -> Option<MatchLevel> {
    // Scheme policy (module docs).
    let s = stored.scheme.as_deref();
    let r = req.scheme.as_deref();
    let web = |x: &str| x == "http" || x == "https";
    let (compatible, same_scheme) = match (s, r) {
        (Some(a), Some(b)) if a == b => (true, true),
        (Some("http"), Some("https")) => (true, false),
        (Some(_), Some(_)) => (false, false),
        (None, Some(b)) => (web(b), web(b)),
        // A bare-domain request (AutoFill): web schemes only; `http` at most `Host`.
        (Some(a), None) => (web(a), a == "https"),
        (None, None) => (true, true),
    };
    if !compatible {
        return None;
    }
    // Host level: a side without port takes its own scheme's default, if it has a scheme
    // (a stored `http` URL read for an `https` request takes 443); no scheme and no port
    // agrees with any port.
    let own = |p: Option<u16>, scheme: Option<&str>| p.or_else(|| scheme.and_then(default_port));
    let stored_scheme = if s == Some("http") && r == Some("https") {
        r
    } else {
        s
    };
    let ports_agree = match (own(stored.port, stored_scheme), own(req.port, r)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    // Exact level: the ports must be equal after both take the default of the scheme
    // they are read with.
    let defaults = r.or(s);
    let eff = |p: Option<u16>| p.or_else(|| defaults.and_then(default_port));
    let ports_equal = eff(stored.port) == eff(req.port);

    if stored.host == req.host {
        if !ports_agree {
            return if is_ip(&req.host) {
                None
            } else {
                domain_level(stored, req)
            };
        }
        if same_scheme && ports_equal && path_covers(&stored.path, &req.path) {
            return Some(MatchLevel::Exact);
        }
        return Some(MatchLevel::Host);
    }
    if is_ip(&stored.host) || is_ip(&req.host) {
        return None;
    }
    domain_level(stored, req)
}

fn domain_level(stored: &Parsed, req: &Parsed) -> Option<MatchLevel> {
    let a = registrable_domain(&stored.host)?;
    let b = registrable_domain(&req.host)?;
    (a == b).then_some(MatchLevel::Domain)
}

/// `stored` is a prefix of `req` on a `/` boundary.
fn path_covers(stored: &str, req: &str) -> bool {
    let Some(rest) = req.strip_prefix(stored) else {
        return false;
    };
    rest.is_empty() || stored.ends_with('/') || rest.starts_with('/')
}

/// `KP2A_URL` or `KP2A_URL_<digits>`.
fn is_extra_url_field(name: &str) -> bool {
    name == "KP2A_URL"
        || name
            .strip_prefix("KP2A_URL_")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Vault {
    /// Entries whose URLs match `url` (a full URL or a bare domain), best match first,
    /// then in document order. Considers the `URL` field and the extra URL fields
    /// (`KP2A_URL`, `KP2A_URL_1`, ...); ignores history, and the recycle bin unless
    /// `options.include_recycle_bin`. A URL without a usable host gives no matches.
    pub fn match_url(&self, url: &str, options: &MatchOptions) -> Vec<UrlMatch> {
        let Some(req) = parse(url, Side::Request) else {
            return Vec::new();
        };
        let floor = options.min_level.unwrap_or(MatchLevel::Domain);
        let mut out = Vec::new();
        for item in self.entries(options.include_recycle_bin) {
            let mut best: Option<MatchLevel> = None;
            for f in &item.entry.fields {
                let name = f.name();
                if name != "URL" && !is_extra_url_field(name) {
                    continue;
                }
                let secret;
                let value: &str = match f.plain() {
                    Some(v) => v,
                    None => {
                        secret = f.reveal();
                        secret.as_str()
                    }
                };
                if let Some(stored) = parse(value, Side::Stored)
                    && let Some(l) = level_of(&stored, &req)
                {
                    best = Some(best.map_or(l, |b| b.min(l)));
                }
            }
            if let Some(level) = best
                && level <= floor
            {
                out.push(UrlMatch {
                    entry: item.entry.id(),
                    level,
                });
            }
        }
        out.sort_by_key(|m| m.level); // stable: document order within a level
        out
    }
}
