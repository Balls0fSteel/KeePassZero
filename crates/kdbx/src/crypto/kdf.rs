//! Key derivation: AES-KDF (KDBX 3.1 and 4), Argon2d and Argon2id (KDBX 4).

use crate::error::{Error, Result, Unsupported};
use crate::limits::{MAX_ARGON2_LANES, MAX_ARGON2_MEMORY};
use crate::secret::{Key32, SecretBytes};
use crate::variant::{VariantDictionary, VariantValue};
use aes::cipher::{BlockCipherEncrypt, KeyInit};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;
use zeroize::Zeroizing;

/// AES-KDF rounds between two looks at the cancel token: well under a millisecond with AES
/// in hardware, tens of milliseconds where it runs in software (Windows on ARM).
const AES_ROUNDS_PER_POLL: u64 = 1 << 12;

/// How often a caller waiting for Argon2 looks at the cancel token.
const ARGON2_POLL: Duration = Duration::from_millis(50);

/// The one slot for a cancellable Argon2 worker: `true` while a worker thread lives. A
/// cancelled run abandons its worker, which keeps a copy of the composite key, the Argon2
/// memory and finally the transformed key until its run ends. Allowing one worker per
/// process bounds that to one run's worth of memory, however often the user cancels and
/// retries.
static ARGON2_SLOT: Mutex<bool> = Mutex::new(false);
static ARGON2_SLOT_FREED: Condvar = Condvar::new();

/// Test-only count of live workers and the highest count seen.
#[cfg(test)]
static LIVE_WORKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static MAX_LIVE_WORKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Is a cancellable Argon2 worker still running? While it is, a copy of a composite key,
/// Argon2 memory derived from it, or a transformed key may still be in this process's
/// memory, even after the caller was cancelled and the vault dropped. Once it returns
/// `false`, the worker has wiped and freed them.
pub fn argon2_worker_running() -> bool {
    *ARGON2_SLOT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Holding the Argon2 worker slot. Dropping it (also when the worker panics) frees the slot
/// and wakes waiting runs.
struct Argon2Slot;

impl Argon2Slot {
    /// Waits for the slot, looking at `cancel` every [`ARGON2_POLL`].
    fn acquire(cancel: &CancelToken) -> Result<Self> {
        let mut busy = ARGON2_SLOT.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if !*busy {
                *busy = true;
                return Ok(Argon2Slot);
            }
            cancel.check()?;
            busy = ARGON2_SLOT_FREED
                .wait_timeout(busy, ARGON2_POLL)
                .map(|(guard, _)| guard)
                .unwrap_or_else(|e| e.into_inner().0);
        }
    }
}

impl Drop for Argon2Slot {
    fn drop(&mut self) {
        *ARGON2_SLOT.lock().unwrap_or_else(PoisonError::into_inner) = false;
        ARGON2_SLOT_FREED.notify_all();
    }
}

/// A flag that asks a running key derivation to stop. Clones share the flag, so one clone
/// can be handed to the thread that opens or saves and another kept to cancel it.
///
/// A cancelled derivation returns [`Error::Cancelled`]. AES-KDF stops between chunks of
/// rounds; Argon2 cannot be stopped from inside, so the caller stops waiting for it (see
/// [`Kdf::transform_cancellable`]). Once cancelled, a token stays cancelled.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
    /// The flag of another token this one also listens to (see [`CancelToken::or`]).
    also: Option<Arc<AtomicBool>>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancel this token and its clones. A token made with [`CancelToken::or`] cancels the
    /// flag it shares with `self` of that call, never the other one.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed) || self.also.as_ref().is_some_and(|a| a.load(Ordering::Relaxed))
    }

    /// A token that counts as cancelled once `self` or `other` is cancelled. It shares
    /// `self`'s flag and listens to `other`'s own flag (not to tokens `other` listens to).
    pub fn or(&self, other: &CancelToken) -> CancelToken {
        CancelToken {
            flag: Arc::clone(&self.flag),
            also: Some(Arc::clone(&other.flag)),
        }
    }

    /// `Err(Cancelled)` once the token is cancelled.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

thread_local! {
    /// Key derivations started on this thread (see [`kdf_runs_on_this_thread`]).
    static KDF_RUNS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many key derivations ([`Kdf::transform`], [`Kdf::transform_cancellable`]) were
/// started on the calling thread. A test hook: it proves that an open with a stored
/// transformed key skipped the KDF.
#[doc(hidden)]
pub fn kdf_runs_on_this_thread() -> u64 {
    KDF_RUNS.with(std::cell::Cell::get)
}

fn count_run() {
    KDF_RUNS.with(|c| c.set(c.get().saturating_add(1)));
}

/// KDF identifiers (`$UUID` in the KDBX 4 `KdfParameters`). AES-KDF has two ids for the
/// same function. KeePass and KeePassXC write `UUID_AES` in KDBX 4 files too, and some
/// apps (KeePassium) know no other, so it is the one we write. `UUID_AES_ALT` is only read:
/// KeePassZero wrote it until December 2026, and the next save replaces it.
const UUID_AES_ALT: [u8; 16] = [
    0x7c, 0x02, 0xbb, 0x82, 0x79, 0xa7, 0x4a, 0xc0, 0x92, 0x7d, 0x11, 0x4a, 0x00, 0x64, 0x82, 0x38,
];
const UUID_AES: [u8; 16] = [
    0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea,
];
const UUID_ARGON2D: [u8; 16] = [
    0xef, 0x63, 0x6d, 0xdf, 0x8c, 0x29, 0x44, 0x4b, 0x91, 0xf7, 0xa9, 0xa4, 0x03, 0xe3, 0x0a, 0x0c,
];
const UUID_ARGON2ID: [u8; 16] = [
    0x9e, 0x29, 0x8b, 0x19, 0x56, 0xdb, 0x47, 0x73, 0xb2, 0x3d, 0xfc, 0x3e, 0xc6, 0xf0, 0xa1, 0xe6,
];

use crate::limits::{MAX_AES_KDF_ROUNDS, MAX_ARGON2_ITERATIONS, MAX_ARGON2_WORK};

/// AES-KDF rounds as both KDBX 3.1 (header) and KDBX 4 (`R`) store them.
pub(crate) fn check_aes_rounds(rounds: u64) -> Result<()> {
    if rounds == 0 {
        return Err(Error::Unsupported(Unsupported::KdfParameter("R")));
    }
    if rounds > MAX_AES_KDF_ROUNDS {
        return Err(Error::LimitExceeded("AES-KDF rounds"));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Argon2Kind {
    D,
    Id,
}

#[derive(Debug, Clone)]
pub enum Kdf {
    Aes {
        seed: [u8; 32],
        rounds: u64,
    },
    Argon2 {
        kind: Argon2Kind,
        salt: Vec<u8>,
        iterations: u64,
        /// Bytes, as stored in the file.
        memory: u64,
        parallelism: u32,
        version: u32,
        secret: Option<SecretBytes>,
        assoc: Option<Vec<u8>>,
    },
}

impl Kdf {
    /// Argon2id (version 0x13) with a fresh 32-byte salt. `memory` is in bytes. Fails with
    /// `Unsupported::KdfParameter` or `LimitExceeded` for values a read would refuse.
    pub fn new_argon2id(memory: u64, iterations: u64, parallelism: u32) -> Result<Self> {
        let kdf = Kdf::Argon2 {
            kind: Argon2Kind::Id,
            salt: crate::crypto::random::bytes::<32>()?.to_vec(),
            iterations,
            memory,
            parallelism,
            version: 0x13,
            secret: None,
            assoc: None,
        };
        kdf.check()?;
        Ok(kdf)
    }

    /// AES-KDF with a fresh seed.
    pub fn new_aes(rounds: u64) -> Result<Self> {
        check_aes_rounds(rounds)?;
        Ok(Kdf::Aes {
            seed: crate::crypto::random::bytes::<32>()?,
            rounds,
        })
    }

    /// Check the parameters against what [`Kdf::from_variant`] accepts (it round-trips
    /// through [`Kdf::to_variant`]), so a save never writes a file we would refuse to open.
    pub fn check(&self) -> Result<()> {
        Kdf::from_variant(&self.to_variant(None)).map(|_| ())
    }

    /// A fresh random seed (AES-KDF) or salt (Argon2, 32 bytes) for the next save.
    pub fn renew_seed(&mut self) -> Result<()> {
        let fresh = crate::crypto::random::bytes::<32>()?;
        match self {
            Kdf::Aes { seed, .. } => *seed = fresh,
            Kdf::Argon2 { salt, .. } => *salt = fresh.to_vec(),
        }
        Ok(())
    }

    /// Whether `other` asks for the same work and differs in the seed at most.
    pub fn same_settings(&self, other: &Kdf) -> bool {
        let mut like = other.clone();
        match (&mut like, self) {
            (Kdf::Aes { seed, .. }, Kdf::Aes { seed: own, .. }) => *seed = *own,
            (Kdf::Argon2 { salt, .. }, Kdf::Argon2 { salt: own, .. }) => salt.clone_from(own),
            _ => return false,
        }
        like.fingerprint() == self.fingerprint()
    }

    /// The `KdfParameters` dictionary for a KDBX 4 header.
    ///
    /// With `base`, the dictionary this KDF was read from (same KDF family), every item is
    /// kept in order and the known ones are updated, keeping their stored value types
    /// (D4). Otherwise a fresh dictionary in the usual order. AES-KDF is always written
    /// with the id every app reads (`UUID_AES`).
    pub fn to_variant(&self, base: Option<&VariantDictionary>) -> VariantDictionary {
        let uuid = self.uuid();
        let mut dict = match base {
            Some(b) if base_matches(b, &uuid) => b.clone(),
            _ => VariantDictionary {
                version: 0x0100,
                items: Vec::new(),
            },
        };
        set(&mut dict, "$UUID", VariantValue::Bytes(uuid.to_vec()), true);
        match self {
            Kdf::Aes { seed, rounds } => {
                set_num(&mut dict, "R", *rounds, NumKind::U64);
                set(&mut dict, "S", VariantValue::Bytes(seed.to_vec()), false);
            }
            Kdf::Argon2 {
                salt,
                iterations,
                memory,
                parallelism,
                version,
                secret,
                assoc,
                ..
            } => {
                set(&mut dict, "S", VariantValue::Bytes(salt.clone()), false);
                set_num(&mut dict, "P", u64::from(*parallelism), NumKind::U32);
                set_num(&mut dict, "M", *memory, NumKind::U64);
                set_num(&mut dict, "I", *iterations, NumKind::U64);
                set_num(&mut dict, "V", u64::from(*version), NumKind::U32);
                set_optional_bytes(&mut dict, "K", secret.as_ref().map(SecretBytes::as_bytes));
                set_optional_bytes(&mut dict, "A", assoc.as_deref());
            }
        }
        dict
    }

    fn uuid(&self) -> [u8; 16] {
        match self {
            Kdf::Aes { .. } => UUID_AES,
            Kdf::Argon2 {
                kind: Argon2Kind::D, ..
            } => UUID_ARGON2D,
            Kdf::Argon2 {
                kind: Argon2Kind::Id, ..
            } => UUID_ARGON2ID,
        }
    }

    /// Read the KDBX 4 `KdfParameters` dictionary. Unknown `$UUID` gives `Unsupported::Kdf`;
    /// parameters beyond [`crate::limits`] give `LimitExceeded` or `Unsupported::KdfParameter`.
    pub fn from_variant(dict: &VariantDictionary) -> Result<Self> {
        let uuid = match dict.get("$UUID") {
            Some(VariantValue::Bytes(b)) => <[u8; 16]>::try_from(b.as_slice())
                .map_err(|_| Error::Unsupported(Unsupported::KdfParameter("$UUID")))?,
            _ => return Err(Error::Unsupported(Unsupported::KdfParameter("$UUID"))),
        };
        match uuid {
            UUID_AES_ALT | UUID_AES => {
                let seed = match dict.get("S") {
                    Some(VariantValue::Bytes(b)) => <[u8; 32]>::try_from(b.as_slice())
                        .map_err(|_| Error::Unsupported(Unsupported::KdfParameter("S")))?,
                    _ => return Err(Error::Unsupported(Unsupported::KdfParameter("S"))),
                };
                let rounds = get_u64(dict, "R")?;
                check_aes_rounds(rounds)?;
                Ok(Kdf::Aes { seed, rounds })
            }
            UUID_ARGON2D | UUID_ARGON2ID => {
                let kind = if uuid == UUID_ARGON2D {
                    Argon2Kind::D
                } else {
                    Argon2Kind::Id
                };
                let salt = match dict.get("S") {
                    Some(VariantValue::Bytes(b)) => b.clone(),
                    _ => return Err(Error::Unsupported(Unsupported::KdfParameter("S"))),
                };
                if salt.len() < 8 {
                    return Err(Error::Unsupported(Unsupported::KdfParameter("S")));
                }
                if salt.len() > crate::limits::MAX_HEADER_FIELD {
                    return Err(Error::LimitExceeded("Argon2 salt"));
                }
                let iterations = get_u64(dict, "I")?;
                if iterations == 0 {
                    return Err(Error::Unsupported(Unsupported::KdfParameter("I")));
                }
                if iterations > MAX_ARGON2_ITERATIONS {
                    return Err(Error::LimitExceeded("Argon2 iterations"));
                }
                let memory = get_u64(dict, "M")?;
                if memory > MAX_ARGON2_MEMORY {
                    return Err(Error::LimitExceeded("Argon2 memory"));
                }
                // Argon2 counts KiB; the rest of a byte count that is not a whole number of
                // KiB has no effect, as in KeePassXC.
                if memory < 8 * 1024 {
                    return Err(Error::Unsupported(Unsupported::KdfParameter("M")));
                }
                if (memory / 1024).saturating_mul(iterations) > MAX_ARGON2_WORK {
                    return Err(Error::LimitExceeded("Argon2 work"));
                }
                let parallelism = u32::try_from(get_u64(dict, "P")?)
                    .map_err(|_| Error::LimitExceeded("Argon2 parallelism"))?;
                if parallelism == 0 {
                    return Err(Error::Unsupported(Unsupported::KdfParameter("P")));
                }
                if parallelism > MAX_ARGON2_LANES {
                    return Err(Error::LimitExceeded("Argon2 parallelism"));
                }
                // Each lane needs at least 8 blocks (KiB).
                if memory / 1024 < u64::from(parallelism) * 8 {
                    return Err(Error::Unsupported(Unsupported::KdfParameter("M")));
                }
                let version = u32::try_from(get_u64(dict, "V")?)
                    .map_err(|_| Error::Unsupported(Unsupported::KdfParameter("V")))?;
                if version != 0x10 && version != 0x13 {
                    return Err(Error::Unsupported(Unsupported::KdfParameter("V")));
                }
                let secret = match dict.get("K") {
                    None => None,
                    Some(VariantValue::Bytes(b)) if b.is_empty() => None,
                    Some(VariantValue::Bytes(b)) => Some(SecretBytes::new(b.clone())),
                    Some(_) => return Err(Error::Unsupported(Unsupported::KdfParameter("K"))),
                };
                let assoc = match dict.get("A") {
                    None => None,
                    Some(VariantValue::Bytes(b)) if b.is_empty() => None,
                    Some(VariantValue::Bytes(b)) => Some(b.clone()),
                    Some(_) => return Err(Error::Unsupported(Unsupported::KdfParameter("A"))),
                };
                Ok(Kdf::Argon2 {
                    kind,
                    salt,
                    iterations,
                    memory,
                    parallelism,
                    version,
                    secret,
                    assoc,
                })
            }
            other => Err(Error::Unsupported(Unsupported::Kdf(other))),
        }
    }

    /// Short human description for `kpz info`, e.g. "Argon2id, 64 MiB, 2 iterations, 2 lanes".
    pub fn describe(&self) -> String {
        match self {
            Kdf::Aes { rounds, .. } => format!("AES-KDF, {rounds} rounds"),
            Kdf::Argon2 {
                kind,
                iterations,
                memory,
                parallelism,
                ..
            } => {
                let name = match kind {
                    Argon2Kind::D => "Argon2d",
                    Argon2Kind::Id => "Argon2id",
                };
                let mem = if memory % (1 << 20) == 0 {
                    format!("{} MiB", memory >> 20)
                } else {
                    format!("{} KiB", memory >> 10)
                };
                let it = if *iterations == 1 {
                    "iteration"
                } else {
                    "iterations"
                };
                let lanes = if *parallelism == 1 { "lane" } else { "lanes" };
                format!("{name}, {mem}, {iterations} {it}, {parallelism} {lanes}")
            }
        }
    }

    /// SHA-256 over a fixed encoding of the KDF and every parameter that changes its
    /// output: family, seed or salt, rounds or iterations, memory, lanes, version, and the
    /// optional secret and associated data. Equal fingerprints mean the same transformed
    /// key for the same composite key; any change of seed or parameter changes it. Used to
    /// tell whether a stored transformed key still fits a file (quick unlock, D13).
    ///
    /// Encoding (version 1): the tag `KeePassZero KDF fingerprint 1`, then for AES-KDF
    /// `0x01`, the 32-byte seed and the rounds (u64 LE); for Argon2 `0x02`, the kind (`0`
    /// d, `1` id), the version (u32 LE), iterations and memory (u64 LE), lanes (u32 LE),
    /// then salt, secret and associated data, each as a presence byte, a length (u64 LE)
    /// and the bytes. The two AES-KDF ids count as one KDF.
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"KeePassZero KDF fingerprint 1");
        let bytes = |h: &mut Sha256, b: Option<&[u8]>| match b {
            Some(b) => {
                h.update([1u8]);
                h.update((b.len() as u64).to_le_bytes());
                h.update(b);
            }
            None => h.update([0u8]),
        };
        match self {
            Kdf::Aes { seed, rounds } => {
                h.update([1u8]);
                h.update(seed);
                h.update(rounds.to_le_bytes());
            }
            Kdf::Argon2 {
                kind,
                salt,
                iterations,
                memory,
                parallelism,
                version,
                secret,
                assoc,
            } => {
                h.update([2u8]);
                h.update([match kind {
                    Argon2Kind::D => 0u8,
                    Argon2Kind::Id => 1u8,
                }]);
                h.update(version.to_le_bytes());
                h.update(iterations.to_le_bytes());
                h.update(memory.to_le_bytes());
                h.update(parallelism.to_le_bytes());
                bytes(&mut h, Some(salt));
                bytes(&mut h, secret.as_ref().map(SecretBytes::as_bytes));
                bytes(&mut h, assoc.as_deref());
            }
        }
        h.finalize().into()
    }

    /// Composite key -> transformed key. CPU and memory heavy; callers run it off the UI thread.
    pub fn transform(&self, composite: &Key32) -> Result<Key32> {
        count_run();
        self.derive(composite, None)
    }

    /// [`Kdf::transform`] that stops with [`Error::Cancelled`] when `cancel` is cancelled,
    /// before or during the run.
    ///
    /// AES-KDF looks at the token every [`AES_ROUNDS_PER_POLL`] rounds. Argon2 runs on a
    /// worker thread while this thread looks at the token every 50 ms; on cancel it returns
    /// at once and abandons the worker, which keeps burning CPU (and holding its memory)
    /// until its run ends, then drops its result. Its buffers, the copy of the composite
    /// key and the result are wiped when dropped.
    ///
    /// At most one such worker lives per process: a run that finds an earlier (abandoned)
    /// worker still busy waits for it to end, still looking at its own token, and only then
    /// starts its own. [`argon2_worker_running`] tells whether a worker is alive.
    pub fn transform_cancellable(&self, composite: &Key32, cancel: &CancelToken) -> Result<Key32> {
        cancel.check()?;
        count_run();
        match self {
            Kdf::Aes { .. } => self.derive(composite, Some(cancel)),
            Kdf::Argon2 { .. } => {
                let slot = Argon2Slot::acquire(cancel)?;
                let kdf = self.clone();
                let key: Key32 = Zeroizing::new(**composite);
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                let worker = std::thread::Builder::new()
                    .name("kpz-argon2".into())
                    .spawn(move || {
                        // Locals drop in reverse order, also on a panic: the key copy, the
                        // KDF (salt, secret) and an unsent result are wiped before the slot
                        // is freed.
                        let _slot = slot;
                        #[cfg(test)]
                        let _live = LiveWorker::new();
                        let kdf = kdf;
                        let key = key;
                        // The receiver may be gone (cancelled): the result is then dropped.
                        let _ = tx.send(kdf.derive(&key, None));
                    });
                if worker.is_err() {
                    // No thread to be had (the closure and with it the slot are dropped):
                    // run here, without cancellation.
                    return self.derive(composite, None);
                }
                loop {
                    match rx.recv_timeout(ARGON2_POLL) {
                        Ok(result) => return result,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => cancel.check()?,
                        // The worker ended without a result (it panicked, a bug): report
                        // it as the argon2 crate reports a failed run.
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            return Err(Error::LimitExceeded("Argon2 memory"));
                        }
                    }
                }
            }
        }
    }

    fn derive(&self, composite: &Key32, cancel: Option<&CancelToken>) -> Result<Key32> {
        match self {
            Kdf::Aes { seed, rounds } => {
                let cipher = aes::Aes256::new(&(*seed).into());
                let mut halves = Zeroizing::new([aes::Block::default(); 2]);
                for (half, part) in halves.iter_mut().zip(composite.as_chunks::<16>().0) {
                    half.copy_from_slice(part);
                }
                let mut left = *rounds;
                while left > 0 {
                    let n = left.min(AES_ROUNDS_PER_POLL);
                    for _ in 0..n {
                        // Both halves are encrypted independently (ECB), `rounds` times;
                        // together, because AES in software does two in the time of one.
                        cipher.encrypt_blocks(halves.as_mut_slice());
                    }
                    left -= n;
                    if let Some(c) = cancel {
                        c.check()?;
                    }
                }
                let mut h = Sha256::new();
                for half in halves.iter() {
                    h.update(half);
                }
                Ok(Zeroizing::new(h.finalize().into()))
            }
            Kdf::Argon2 {
                kind,
                salt,
                iterations,
                memory,
                parallelism,
                version,
                secret,
                assoc,
            } => {
                let bad = |p| Error::Unsupported(Unsupported::KdfParameter(p));
                let m_kib = u32::try_from(memory >> 10).map_err(|_| bad("M"))?;
                let t = u32::try_from(*iterations).map_err(|_| bad("I"))?;
                let mut pb = argon2::ParamsBuilder::new();
                pb.m_cost(m_kib).t_cost(t).p_cost(*parallelism).output_len(32);
                if let Some(a) = assoc {
                    let data = argon2::AssociatedData::new(a).map_err(|_| bad("A"))?;
                    pb.data(data);
                }
                let params = pb.build().map_err(|_| bad("M"))?;
                let algorithm = match kind {
                    Argon2Kind::D => argon2::Algorithm::Argon2d,
                    Argon2Kind::Id => argon2::Algorithm::Argon2id,
                };
                let version = match version {
                    0x10 => argon2::Version::V0x10,
                    0x13 => argon2::Version::V0x13,
                    _ => return Err(bad("V")),
                };
                let ctx = match secret {
                    Some(k) => argon2::Argon2::new_with_secret(k.as_bytes(), algorithm, version, params)
                        .map_err(|_| bad("K"))?,
                    None => argon2::Argon2::new(algorithm, version, params),
                };
                let mut out = Zeroizing::new([0u8; 32]);
                ctx.hash_password_into(composite.as_slice(), salt, out.as_mut_slice())
                    .map_err(|_| Error::LimitExceeded("Argon2 memory"))?;
                Ok(out)
            }
        }
    }
}

/// Test-only marker of a live worker thread, counted in [`LIVE_WORKERS`].
#[cfg(test)]
struct LiveWorker;

#[cfg(test)]
impl LiveWorker {
    fn new() -> Self {
        let now = LIVE_WORKERS.fetch_add(1, Ordering::SeqCst) + 1;
        MAX_LIVE_WORKERS.fetch_max(now, Ordering::SeqCst);
        LiveWorker
    }
}

#[cfg(test)]
impl Drop for LiveWorker {
    fn drop(&mut self) {
        LIVE_WORKERS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Does `base` describe the same KDF family as `uuid`? (Both AES ids count as AES.)
fn base_matches(base: &VariantDictionary, uuid: &[u8; 16]) -> bool {
    let Some(VariantValue::Bytes(b)) = base.get("$UUID") else {
        return false;
    };
    let is_aes = |u: &[u8]| u == UUID_AES_ALT || u == UUID_AES;
    b.as_slice() == uuid || (is_aes(b) && is_aes(uuid))
}

#[derive(Clone, Copy)]
enum NumKind {
    U32,
    U64,
}

/// Replace the first item with this key, or append. `first` puts a new item at the front.
fn set(dict: &mut VariantDictionary, key: &str, value: VariantValue, first: bool) {
    if let Some(i) = dict.items.iter().position(|(k, _)| k == key) {
        if let Some(slot) = dict.items.get_mut(i) {
            slot.1 = value;
        }
        // Readers that keep the last of duplicated keys must see the same value.
        let mut n = 0;
        dict.items.retain(|(k, _)| {
            n += 1;
            n - 1 <= i || k != key
        });
    } else if first {
        dict.items.insert(0, (key.to_owned(), value));
    } else {
        dict.items.push((key.to_owned(), value));
    }
}

/// Set a number in the width the format gives it (`P` and `V` are UInt32, `R`, `I` and
/// `M` UInt64), whatever width the file stored: strict readers check the type.
fn set_num(dict: &mut VariantDictionary, key: &str, value: u64, width: NumKind) {
    let new = match width {
        NumKind::U32 => u32::try_from(value).map_or(VariantValue::U64(value), VariantValue::U32),
        NumKind::U64 => VariantValue::U64(value),
    };
    set(dict, key, new, false);
}

/// Set a byte-string item that is absent when empty (Argon2 `K` and `A`). A stored empty
/// item stays as it was.
fn set_optional_bytes(dict: &mut VariantDictionary, key: &str, value: Option<&[u8]>) {
    match value {
        Some(v) => set(dict, key, VariantValue::Bytes(v.to_vec()), false),
        None => {
            if matches!(dict.get(key), Some(VariantValue::Bytes(b)) if !b.is_empty())
                || matches!(dict.get(key), Some(v) if !matches!(v, VariantValue::Bytes(_)))
            {
                dict.items.retain(|(k, _)| k != key);
            }
        }
    }
}

/// A numeric parameter stored as U64, or as U32 by a lenient writer.
fn get_u64(dict: &VariantDictionary, key: &'static str) -> Result<u64> {
    match dict.get(key) {
        Some(VariantValue::U64(v)) => Ok(*v),
        Some(VariantValue::U32(v)) => Ok(u64::from(*v)),
        _ => Err(Error::Unsupported(Unsupported::KdfParameter(key))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    fn composite() -> Key32 {
        Zeroizing::new(Sha256::digest(b"composite").into())
    }

    fn dict(items: Vec<(&str, VariantValue)>) -> VariantDictionary {
        VariantDictionary {
            version: 0x100,
            items: items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        }
    }

    fn aes_dict(uuid: [u8; 16], rounds: u64) -> VariantDictionary {
        dict(vec![
            ("$UUID", VariantValue::Bytes(uuid.to_vec())),
            ("R", VariantValue::U64(rounds)),
            ("S", VariantValue::Bytes((0..32).collect())),
        ])
    }

    fn argon_dict(uuid: [u8; 16], m: u64, p: u32, v: u32) -> VariantDictionary {
        dict(vec![
            ("$UUID", VariantValue::Bytes(uuid.to_vec())),
            ("S", VariantValue::Bytes((32..64).collect())),
            ("P", VariantValue::U32(p)),
            ("I", VariantValue::U64(2)),
            ("M", VariantValue::U64(m)),
            ("V", VariantValue::U32(v)),
        ])
    }

    #[test]
    fn aes_kdf_both_uuids() {
        for uuid in [UUID_AES_ALT, UUID_AES] {
            let k = Kdf::from_variant(&aes_dict(uuid, 6000)).unwrap();
            assert_eq!(k.describe(), "AES-KDF, 6000 rounds");
            let out = k.transform(&composite()).unwrap();
            assert_eq!(
                out.to_vec(),
                unhex("6f2bf1b83a97b99d3cee1d10a25e53dc793eab85099d5c9324b1fc33f3dcee1f")
            );
        }
        let one = Kdf::from_variant(&aes_dict(UUID_AES_ALT, 1)).unwrap();
        assert_eq!(
            one.transform(&composite()).unwrap().to_vec(),
            unhex("c8a99168a053854c0c557b5eff2b4581d7898307068f5a9d880f06a837ff6407")
        );
    }

    #[test]
    fn aes_kdf_rejects_bad_parameters() {
        assert_eq!(
            Kdf::from_variant(&aes_dict(UUID_AES_ALT, 0)).unwrap_err(),
            Error::Unsupported(Unsupported::KdfParameter("R"))
        );
        assert!(matches!(
            Kdf::from_variant(&aes_dict(UUID_AES_ALT, u64::MAX)),
            Err(Error::LimitExceeded(_))
        ));
        let mut d = aes_dict(UUID_AES_ALT, 5);
        d.items.retain(|(k, _)| k != "S");
        assert_eq!(
            Kdf::from_variant(&d).unwrap_err(),
            Error::Unsupported(Unsupported::KdfParameter("S"))
        );
        let mut d = aes_dict(UUID_AES_ALT, 5);
        d.items[2].1 = VariantValue::Bytes(vec![0; 31]);
        assert!(Kdf::from_variant(&d).is_err());
    }

    #[test]
    fn unknown_kdf_uuid() {
        let id = [7u8; 16];
        assert_eq!(
            Kdf::from_variant(&aes_dict(id, 5)).unwrap_err(),
            Error::Unsupported(Unsupported::Kdf(id))
        );
        assert!(Kdf::from_variant(&dict(vec![])).is_err());
    }

    #[test]
    fn argon2_matches_independent_implementation() {
        let cases = [
            (
                UUID_ARGON2ID,
                0x13,
                "b9c195ee09dbbed45357d3141b36910da150bc50e0aa73176addca22c1ca0b20",
            ),
            (
                UUID_ARGON2D,
                0x13,
                "4f79a2e38cd13e5e6166ae2349a3ee74b1253d5922d2b33de4a17f9d02500277",
            ),
            (
                UUID_ARGON2D,
                0x10,
                "35ca1c4c0aef941be8c4e438b10a2cd8e05f7e73de19eab6914512e76f63292d",
            ),
        ];
        for (uuid, v, want) in cases {
            let k = Kdf::from_variant(&argon_dict(uuid, 8 << 20, 2, v)).unwrap();
            assert_eq!(k.transform(&composite()).unwrap().to_vec(), unhex(want));
        }
        let k = Kdf::from_variant(&argon_dict(UUID_ARGON2ID, 8 << 20, 2, 0x13)).unwrap();
        assert_eq!(k.describe(), "Argon2id, 8 MiB, 2 iterations, 2 lanes");
        let k = Kdf::from_variant(&argon_dict(UUID_ARGON2D, 8 << 20, 1, 0x13)).unwrap();
        assert_eq!(k.describe(), "Argon2d, 8 MiB, 2 iterations, 1 lane");
    }

    fn rfc9106(kind: Argon2Kind) -> Kdf {
        Kdf::Argon2 {
            kind,
            salt: vec![2; 16],
            iterations: 3,
            memory: 32 * 1024,
            parallelism: 4,
            version: 0x13,
            secret: Some(SecretBytes::new(vec![3; 8])),
            assoc: Some(vec![4; 12]),
        }
    }

    #[test]
    fn argon2_rfc9106_vectors_with_secret_and_associated_data() {
        let pwd: Key32 = Zeroizing::new([1u8; 32]);
        assert_eq!(
            rfc9106(Argon2Kind::D).transform(&pwd).unwrap().to_vec(),
            unhex("512b391b6f1162975371d30919734294f868e3be3984f3c1a13a4db9fabe4acb")
        );
        assert_eq!(
            rfc9106(Argon2Kind::Id).transform(&pwd).unwrap().to_vec(),
            unhex("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659")
        );
    }

    #[test]
    fn argon2_variant_optional_secret_and_assoc_are_read() {
        let mut d = argon_dict(UUID_ARGON2ID, 32 * 1024, 4, 0x13);
        d.items[1].1 = VariantValue::Bytes(vec![2; 16]);
        d.items[3].1 = VariantValue::U64(3);
        d.items.push(("K".into(), VariantValue::Bytes(vec![3; 8])));
        d.items.push(("A".into(), VariantValue::Bytes(vec![4; 12])));
        let k = Kdf::from_variant(&d).unwrap();
        let pwd: Key32 = Zeroizing::new([1u8; 32]);
        assert_eq!(
            k.transform(&pwd).unwrap().to_vec(),
            unhex("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659")
        );
    }

    #[test]
    fn argon2_limits_and_bad_parameters() {
        let id = UUID_ARGON2ID;
        assert!(matches!(
            Kdf::from_variant(&argon_dict(id, MAX_ARGON2_MEMORY + 1024, 2, 0x13)),
            Err(Error::LimitExceeded(_))
        ));
        assert!(Kdf::from_variant(&argon_dict(id, MAX_ARGON2_MEMORY, 2, 0x13)).is_ok());
        assert!(matches!(
            Kdf::from_variant(&argon_dict(id, 8 << 20, MAX_ARGON2_LANES + 1, 0x13)),
            Err(Error::LimitExceeded(_))
        ));
        // Not a whole number of KiB: the same key as rounded down.
        let key = |m| {
            let kdf = Kdf::from_variant(&argon_dict(id, m, 2, 0x13)).unwrap();
            *kdf.transform(&Key32::new([7; 32])).unwrap()
        };
        assert_eq!(key((1 << 20) + 7), key(1 << 20));
        for (m, p, v, name) in [
            (0, 2, 0x13, "M"),
            (8 << 20, 0, 0x13, "P"),
            (8 << 20, 2, 0x12, "V"),
            (8 << 20, 2, 0, "V"),
            (8192, 256, 0x13, "M"),
        ] {
            assert_eq!(
                Kdf::from_variant(&argon_dict(id, m, p, v)).unwrap_err(),
                Error::Unsupported(Unsupported::KdfParameter(name))
            );
        }
        let mut d = argon_dict(id, 8 << 20, 2, 0x13);
        d.items[3].1 = VariantValue::U64(0);
        assert_eq!(
            Kdf::from_variant(&d).unwrap_err(),
            Error::Unsupported(Unsupported::KdfParameter("I"))
        );
        let mut d = argon_dict(id, 8 << 20, 2, 0x13);
        d.items[1].1 = VariantValue::Bytes(vec![1; 4]);
        assert!(Kdf::from_variant(&d).is_err());
    }

    #[test]
    fn argon2_total_work_is_capped() {
        // 4 GiB is allowed, and so are many passes, but not both together.
        let mut d = argon_dict(UUID_ARGON2ID, MAX_ARGON2_MEMORY, 2, 0x13);
        d.items[3].1 = VariantValue::U64(1 << 12);
        assert_eq!(
            Kdf::from_variant(&d).unwrap_err(),
            Error::LimitExceeded("Argon2 work")
        );
        let mut d = argon_dict(UUID_ARGON2ID, 64 << 20, 2, 0x13);
        d.items[3].1 = VariantValue::U64(1 << 12);
        assert!(Kdf::from_variant(&d).is_ok());
        let mut d = argon_dict(UUID_ARGON2ID, 64 << 20, 2, 0x13);
        d.items[3].1 = VariantValue::U64(crate::limits::MAX_ARGON2_ITERATIONS + 1);
        assert!(matches!(Kdf::from_variant(&d), Err(Error::LimitExceeded(_))));
    }

    #[test]
    fn aes_rounds_checked_for_both_versions() {
        assert!(check_aes_rounds(1).is_ok());
        assert!(check_aes_rounds(crate::limits::MAX_AES_KDF_ROUNDS).is_ok());
        assert_eq!(
            check_aes_rounds(0),
            Err(Error::Unsupported(Unsupported::KdfParameter("R")))
        );
        assert_eq!(
            check_aes_rounds(u64::MAX),
            Err(Error::LimitExceeded("AES-KDF rounds"))
        );
    }

    #[test]
    fn debug_hides_secrets() {
        let k = rfc9106(Argon2Kind::Id);
        let s = format!("{k:?}");
        assert!(s.contains("redacted"));
        assert!(!s.contains("[3, 3"));
    }

    #[test]
    fn to_variant_fresh_round_trips() {
        let aes = Kdf::Aes {
            seed: [5; 32],
            rounds: 6000,
        };
        let d = aes.to_variant(None);
        let keys: Vec<&str> = d.items.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["$UUID", "R", "S"]);
        assert_eq!(d.get("$UUID"), Some(&VariantValue::Bytes(UUID_AES.to_vec())));
        assert_eq!(d.version, 0x0100);
        assert!(matches!(
            Kdf::from_variant(&d).unwrap(),
            Kdf::Aes { rounds: 6000, seed } if seed == [5; 32]
        ));

        let argon = Kdf::Argon2 {
            kind: Argon2Kind::Id,
            salt: vec![3; 32],
            iterations: 2,
            memory: 8 << 20,
            parallelism: 2,
            version: 0x13,
            secret: Some(SecretBytes::new(vec![1, 2])),
            assoc: Some(vec![4]),
        };
        let d = argon.to_variant(None);
        let keys: Vec<&str> = d.items.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["$UUID", "S", "P", "M", "I", "V", "K", "A"]);
        assert_eq!(d.get("P"), Some(&VariantValue::U32(2)));
        assert_eq!(d.get("M"), Some(&VariantValue::U64(8 << 20)));
        let back = Kdf::from_variant(&d).unwrap();
        assert_eq!(back.to_variant(None), d);
        argon.check().unwrap();
    }

    #[test]
    fn to_variant_keeps_base_items_order_and_types() {
        let mut base = argon_dict(UUID_ARGON2D, 8 << 20, 2, 0x13);
        base.items.insert(2, ("X-extra".into(), VariantValue::Bool(true)));
        base.items.push((
            "Z".into(),
            VariantValue::Unknown {
                kind: 0x77,
                data: vec![1],
            },
        ));
        // Make I a U32 as a lenient writer might.
        for (k, v) in &mut base.items {
            if k == "I" {
                *v = VariantValue::U32(3);
            }
        }
        let mut kdf = Kdf::from_variant(&base).unwrap();
        kdf.renew_seed().unwrap();
        let out = kdf.to_variant(Some(&base));
        let names = |d: &VariantDictionary| d.items.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
        assert_eq!(names(&out), names(&base));
        // Known parameters are written in the format's width whatever was stored.
        assert_eq!(out.get("I"), Some(&VariantValue::U64(3)));
        assert_eq!(out.get("X-extra"), Some(&VariantValue::Bool(true)));
        assert_ne!(out.get("S"), base.get("S"));
        // Unchanged KDF, unchanged dictionary.
        let same = Kdf::from_variant(&base).unwrap();
        let mut expected = base.clone();
        for (k, v) in &mut expected.items {
            if k == "I" {
                *v = VariantValue::U64(3);
            }
        }
        assert_eq!(same.to_variant(Some(&base)), expected);
        // A base of another KDF family is ignored.
        let other = Kdf::Aes {
            seed: [1; 32],
            rounds: 10,
        };
        assert_eq!(other.to_variant(Some(&base)), other.to_variant(None));
        // Both AES ids are read; the one every app knows is written.
        for id in [UUID_AES, UUID_AES_ALT] {
            let base = aes_dict(id, 10);
            let out = Kdf::from_variant(&base).unwrap().to_variant(Some(&base));
            assert_eq!(out.get("$UUID"), Some(&VariantValue::Bytes(UUID_AES.to_vec())));
        }
    }

    #[test]
    fn check_refuses_what_reading_refuses() {
        let bad = Kdf::Aes {
            seed: [0; 32],
            rounds: 0,
        };
        assert!(bad.check().is_err());
        let bad = Kdf::Argon2 {
            kind: Argon2Kind::D,
            salt: vec![0; 4],
            iterations: 1,
            memory: 8 << 20,
            parallelism: 1,
            version: 0x13,
            secret: None,
            assoc: None,
        };
        assert!(bad.check().is_err());
    }

    #[test]
    fn never_cancelled_token_gives_the_same_keys() {
        let token = CancelToken::new();
        for k in [
            Kdf::from_variant(&aes_dict(UUID_AES_ALT, 6000)).unwrap(),
            Kdf::from_variant(&aes_dict(UUID_AES_ALT, 1)).unwrap(),
            Kdf::from_variant(&aes_dict(UUID_AES_ALT, AES_ROUNDS_PER_POLL + 1)).unwrap(),
            Kdf::from_variant(&argon_dict(UUID_ARGON2D, 8 << 20, 2, 0x10)).unwrap(),
            rfc9106(Argon2Kind::Id),
        ] {
            let plain = k.transform(&composite()).unwrap();
            assert_eq!(k.transform_cancellable(&composite(), &token).unwrap(), plain);
        }
        let k = rfc9106(Argon2Kind::D);
        assert_eq!(
            k.transform_cancellable(&Zeroizing::new([1u8; 32]), &token)
                .unwrap()
                .to_vec(),
            unhex("512b391b6f1162975371d30919734294f868e3be3984f3c1a13a4db9fabe4acb")
        );
        assert!(!token.is_cancelled());
    }

    /// Argon2 with 256 MiB and enough passes to run for seconds.
    fn heavy_argon2() -> Kdf {
        let mut argon = argon_dict(UUID_ARGON2ID, 256 << 20, 2, 0x13);
        argon.items[3].1 = VariantValue::U64(16);
        Kdf::from_variant(&argon).unwrap()
    }

    /// AES-KDF with more rounds than any test may run, and a heavy Argon2.
    fn heavy_kdfs() -> [Kdf; 2] {
        [
            Kdf::from_variant(&aes_dict(UUID_AES_ALT, 50_000_000)).unwrap(),
            heavy_argon2(),
        ]
    }

    /// Runs `kdf` with a token cancelled from another thread after `after`; returns the
    /// result and how long the call took after the cancel.
    fn cancel_after(kdf: &Kdf, after: std::time::Duration) -> (Result<Key32>, std::time::Duration) {
        let token = CancelToken::new();
        let remote = token.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(after);
            remote.cancel();
            std::time::Instant::now()
        });
        let result = kdf.transform_cancellable(&composite(), &token);
        let returned = std::time::Instant::now();
        let cancelled_at = canceller.join().unwrap();
        (result, returned.saturating_duration_since(cancelled_at))
    }

    fn wait_for_no_worker() {
        let start = std::time::Instant::now();
        while argon2_worker_running() {
            assert!(start.elapsed() < std::time::Duration::from_secs(300));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn at_most_one_argon2_worker_and_waiting_is_cancellable() {
        let heavy = heavy_argon2();
        // First run: cancelled, its worker is abandoned and keeps running.
        let (first, lag) = cancel_after(&heavy, std::time::Duration::from_millis(100));
        assert_eq!(first, Err(Error::Cancelled));
        assert!(lag < std::time::Duration::from_secs(1));
        assert!(argon2_worker_running());
        // Second run: waits for the first worker, and that wait can itself be cancelled.
        let (second, lag) = cancel_after(&heavy, std::time::Duration::from_millis(150));
        assert_eq!(second, Err(Error::Cancelled));
        assert!(lag < std::time::Duration::from_secs(1));
        assert!(argon2_worker_running(), "the first worker should still be busy");
        // A run that is never cancelled waits its turn and gives the right key.
        let light = rfc9106(Argon2Kind::Id);
        let expected = light.transform(&composite()).unwrap();
        let token = CancelToken::new();
        assert_eq!(
            light.transform_cancellable(&composite(), &token).unwrap(),
            expected
        );
        // Two cancelled heavy runs in a row, then wait for everything to end.
        for _ in 0..2 {
            let (r, _) = cancel_after(&heavy, std::time::Duration::from_millis(100));
            assert_eq!(r, Err(Error::Cancelled));
        }
        wait_for_no_worker();
        assert_eq!(LIVE_WORKERS.load(Ordering::SeqCst), 0);
        assert_eq!(MAX_LIVE_WORKERS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn cancelled_before_start_returns_at_once() {
        let token = CancelToken::new();
        let clone = token.clone();
        clone.cancel();
        assert!(token.is_cancelled());
        for k in heavy_kdfs() {
            let start = std::time::Instant::now();
            assert_eq!(
                k.transform_cancellable(&composite(), &token),
                Err(Error::Cancelled)
            );
            assert!(start.elapsed() < std::time::Duration::from_millis(100));
        }
    }

    #[test]
    fn cancel_from_another_thread_stops_a_heavy_kdf() {
        for k in heavy_kdfs() {
            let (result, lag) = cancel_after(&k, std::time::Duration::from_millis(200));
            assert_eq!(result, Err(Error::Cancelled));
            assert!(lag < std::time::Duration::from_secs(1), "{}", k.describe());
        }
    }

    #[test]
    fn cancelled_error_is_static_text() {
        assert_eq!(Error::Cancelled.to_string(), "cancelled");
    }

    #[test]
    fn the_same_settings_are_all_but_the_seed() {
        let one = Kdf::new_aes(10).unwrap();
        let mut two = one.clone();
        two.renew_seed().unwrap();
        assert!(one.same_settings(&two) && one.fingerprint() != two.fingerprint());
        assert!(!one.same_settings(&Kdf::new_aes(11).unwrap()));
        assert!(!one.same_settings(&Kdf::new_argon2id(1 << 20, 2, 1).unwrap()));
    }

    #[test]
    fn renew_seed_changes_seed() {
        let mut k = Kdf::new_aes(10).unwrap();
        let before = k.to_variant(None);
        k.renew_seed().unwrap();
        assert_ne!(before.get("S"), k.to_variant(None).get("S"));
    }
}
