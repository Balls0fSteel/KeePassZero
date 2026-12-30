//! A single approved registration. The host can run the edit on its live
//! editor (Mac) or on a private snapshot (Windows and GTK). Only the public
//! parts of the new key cross back to the browser after the write.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use kpz_browser::passkey::{Created, Creation};
use kpz_core::Uuid;
use kpz_core::passkey::{PasskeyInfo, PasskeyTarget};

use super::{DEFAULT_GROUP, current, named_group, now, picker_label, site_entries};
use crate::{CommandKind, Vault, VaultError};

/// Held only during an approved write. Sharing the parsed request also
/// identifies this exact approval when the live editor rolls back a failure.
pub(crate) struct PendingRegistration {
    pub entry: Uuid,
    pairing: String,
    request: Arc<Creation>,
}

impl PendingRegistration {
    /// Check the incoming file before a union of custom data could restore
    /// a revoked pairing. A second writer may also have registered a key.
    pub(crate) fn check_merge(
        &self,
        before: &kpz_core::Vault,
        disk: &kpz_core::Vault,
    ) -> Result<(), VaultError> {
        let id = &self.entry;
        let key = before.database_custom_data(&self.pairing);
        if key.is_none()
            || disk.database_custom_data(&self.pairing) != key
            || excluded(disk, &self.request)
            || ((before.entry(id).is_some() || disk.entry(id).is_some())
                && !before.same_active_entry(disk, id))
        {
            return Err(VaultError::MergeConflict);
        }
        Ok(())
    }
}

fn excluded(vault: &kpz_core::Vault, request: &Creation) -> bool {
    request.has_exclusions()
        && vault
            .passkeys(&request.ceremony.rp_id)
            .iter()
            .any(|info| request.excludes(info))
}

pub(super) struct Destinations {
    pub revision: (u64, u64),
    pub ids: Vec<Option<Uuid>>,
    pub labels: Vec<String>,
    pub suggested: u32,
}

/// D45. The connection learns none of these logins. Use only the origin and
/// the validated RP host, including their usual www aliases, never siblings
/// merely sharing a registrable domain. Do not overwrite partial key records.
pub(super) fn destinations(vault: &Vault, request: &Creation) -> Result<Destinations, VaultError> {
    vault.with(|s| {
        let v = &s.vault;
        v.check_savable(false)?;
        if s.browser_registration.is_some() {
            return Err(VaultError::Cancelled);
        }
        let rp = &request.ceremony.rp_id;
        if excluded(v, request) {
            return Err(VaultError::InvalidArgument);
        }
        let mut choices = Destinations {
            revision: s.passkey_revision(),
            ids: vec![None],
            labels: vec![format!("New entry in “{DEFAULT_GROUP}”")],
            suggested: 0,
        };
        let mut candidates = site_entries(v, &request.ceremony.origin);
        for id in site_entries(v, &format!("https://{rp}")) {
            if !candidates.contains(&id) {
                candidates.push(id);
            }
        }
        let ambiguous = v.duplicate_uuids();
        let at = now();
        let user = request.user_name.to_lowercase();
        let mut matches = 0;
        for id in candidates {
            if id.is_nil() || ambiguous.contains(&id) || !current(v, &id, at) {
                continue;
            }
            let Some(entry) = v.entry_snapshot(&id) else {
                continue;
            };
            if entry.in_recycle_bin
                || !entry
                    .field(kpz_core::snapshot::PASSWORD)
                    .is_some_and(|p| p.has_value)
                || entry
                    .fields
                    .iter()
                    .any(|f| f.has_value && f.name.starts_with("KPEX_PASSKEY_"))
            {
                continue;
            }
            let index = choices.ids.len();
            let name = entry.user_name.as_deref().unwrap_or_default();
            if !user.is_empty() && user == name.to_lowercase() {
                choices.suggested = u32::try_from(index).map_err(|_| VaultError::TooLarge)?;
                matches += 1;
            }
            let name = picker_label(name);
            let title = picker_label(entry.title.as_deref().unwrap_or_default());
            let label = match (title.is_empty(), name.is_empty()) {
                (true, true) => format!("Login {index}"),
                (true, false) => name,
                (false, _) if name.is_empty() || title == name => title,
                _ => format!("{title} · {name}"),
            };
            choices.ids.push(Some(id));
            choices.labels.push(label);
        }
        let mut seen = std::collections::HashSet::new();
        if choices.labels.iter().any(|label| !seen.insert(label)) {
            for (i, label) in choices.labels.iter_mut().enumerate().skip(1) {
                *label = format!("{i}. {label}");
            }
        }
        if matches > 1 {
            choices.suggested = 0;
        }
        Ok(choices)
    })
}

enum Step {
    Approved,
    Applied(PasskeyInfo, Vec<u8>),
    Closed,
}

/// A one-use edit, bound to the unlocked database that showed the question.
#[derive(uniffi::Object)]
pub struct BrowserPasskeySave {
    source: Weak<Vault>,
    revision: (u64, u64),
    pairing: String,
    request: Arc<Creation>,
    target: Option<Uuid>,
    verified: bool,
    step: Mutex<Step>,
}

impl BrowserPasskeySave {
    pub(super) fn new(
        source: &Arc<Vault>,
        revision: (u64, u64),
        association: &str,
        request: &Creation,
        verified: bool,
        target: Option<Uuid>,
    ) -> Arc<Self> {
        Arc::new(Self {
            source: Arc::downgrade(source),
            revision,
            pairing: kpz_browser::association_custom_data_key(association),
            request: Arc::new(request.clone()),
            target,
            verified,
            step: Mutex::new(Step::Approved),
        })
    }

    fn validate(&self, source: &Arc<Vault>) -> Result<(), VaultError> {
        if !self.source.ptr_eq(&Arc::downgrade(source))
            || self.request.ceremony.expired()
            || source.with(|s| Ok(s.passkey_revision()))? != self.revision
        {
            return Err(VaultError::Cancelled);
        }
        Ok(())
    }

    /// The window holds its quiet browser gate throughout the snapshot.
    #[cfg(feature = "desktop-edit")]
    pub fn snapshot(&self, source: &Arc<Vault>) -> Result<Arc<Vault>, VaultError> {
        self.validate(source)?;
        let snapshot = source.edit_snapshot()?;
        self.validate(source)?;
        self.create(&snapshot, false)?;
        Ok(snapshot)
    }

    fn create(&self, vault: &Vault, live: bool) -> Result<(), VaultError> {
        let mut step = self.step.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*step, Step::Approved) {
            return Err(VaultError::Cancelled);
        }
        *step = Step::Closed;
        let request = &self.request;
        vault.change(CommandKind::CreatePasskey, |s| {
            if (live && s.passkey_revision() != self.revision) || request.ceremony.expired() {
                return Err(VaultError::Cancelled);
            }
            // No change can have intervened since the exclusion check. Group
            // and credential are one undo step, rolled back together on error.
            let at = now();
            let target = match self.target {
                Some(id) if current(&s.vault, &id, at) => PasskeyTarget::Entry(id),
                Some(_) => return Err(VaultError::Cancelled),
                None => PasskeyTarget::NewEntryIn(named_group(&mut s.vault, DEFAULT_GROUP, at)?),
            };
            let (id, key) = s.vault.create_passkey(
                target,
                &request.ceremony.rp_id,
                &request.user_name,
                &request.user_handle,
                at,
            )?;
            let public = key.public_key_der()?;
            s.browser_registration = Some(PendingRegistration {
                entry: id,
                pairing: self.pairing.clone(),
                request: self.request.clone(),
            });
            *step = Step::Applied(key.info, public);
            Ok((Some(id), None))
        })?;
        Ok(())
    }

    /// Close even a never-applied ticket when its host gives up. A merge can
    /// replace a vault, revoke a pairing or remove a credential. Re-read the
    /// key and check the exclusion list again in the vault the window kept.
    pub(super) fn finish(&self, saved: Option<&Vault>) -> Result<Created, VaultError> {
        let step = {
            let mut step = self.step.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *step, Step::Closed)
        };
        let (Step::Applied(expected, public), Some(saved)) = (step, saved) else {
            return Err(VaultError::SaveFailed);
        };
        saved.with(|s| {
            if !s.passkey_written()
                || self.request.ceremony.expired()
                || !current(&s.vault, &expected.entry, now())
            {
                return Err(VaultError::SaveFailed);
            }
            let keys = s.vault.passkeys(&expected.rp_id);
            if !keys.contains(&expected) || keys.iter().any(|info| self.request.excludes(info)) {
                return Err(VaultError::SaveFailed);
            }
            let key = s.vault.passkey(&expected.entry)?;
            if key.public_key_der()? != public {
                return Err(VaultError::SaveFailed);
            }
            Ok(Created {
                registration: key.registration_with_verification(self.verified),
                public_key_der: public,
            })
        })
    }
}

#[uniffi::export]
impl BrowserPasskeySave {
    /// Time left for this registration, including the save.
    pub fn remaining_ms(&self) -> u32 {
        self.request.ceremony.remaining_ms()
    }

    /// For the live editor only. Remove an unwritten registration if it
    /// is still the last edit. A completed write already cleared the marker.
    pub fn discard_unwritten(&self, vault: Arc<Vault>) -> Option<u64> {
        if !self.source.ptr_eq(&Arc::downgrade(&vault)) {
            return None;
        }
        vault
            .with_mut(|s| {
                if !s
                    .browser_registration
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(&p.request, &self.request))
                {
                    return Ok(None);
                }
                Ok(s.discard_registration(self.revision))
            })
            .ok()
            .flatten()
    }

    /// Apply to the live Mac editor. The caller must still save and verify.
    pub fn apply_to(&self, vault: Arc<Vault>) -> Result<(), VaultError> {
        self.validate(&vault)?;
        self.create(&vault, true)
    }
}
