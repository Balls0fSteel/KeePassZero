//! Bind the shared desktop watcher to the exact Windows revision.
use super::{saving::Revision, sync};
use kpz_store::FileIdentity;

pub struct Watch {
    pub revision: Revision,
    monitor: kpz_ffi::desktop::sync::Watch,
}

impl Watch {
    pub fn start(revision: Revision, expected: FileIdentity, copies: sync::Copies) -> std::io::Result<Self> {
        let monitor = kpz_ffi::desktop::sync::Watch::start(revision.path.clone(), expected, copies)?;
        Ok(Self { revision, monitor })
    }

    pub fn ready(&self) -> bool {
        self.monitor.ready()
    }
}
