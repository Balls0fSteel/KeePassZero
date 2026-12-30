//! Undo and redo for one vault: bounded stacks of whole-model snapshots.
//!
//! A snapshot is a clone of the `kpz_core::Vault` taken before an undoable command ran. It
//! shares the vault's session key, so every value in it stays sealed as it was; nothing
//! is opened to take or restore one. Undo and redo exchange content only
//! (`kpz_core::Vault::restore_content`, which gives what differs new times, so that a merge
//! with another device keeps the undo): the outer header (KDF, cipher, compression) and the
//! key bookkeeping of the FFI vault are never rolled back. That is why commands that
//! change them are not undoable and clear both stacks.
//!
//! A merge that changed anything clears both stacks too: undoing across it could drop
//! the other copy's changes, which a later save would then erase from the file. Lock
//! drops the stacks with the rest of the state.
//!
//! Bounds: at most [`MAX_STEPS`] undo steps, and the attachment bytes held by all
//! snapshots together stay under [`BYTE_BUDGET`] (oldest dropped first; the newest step is
//! always kept).

use std::collections::VecDeque;
use std::sync::Arc;

use crate::command::CommandKind;
use crate::records::UndoState;

pub(crate) const MAX_STEPS: usize = 50;
pub(crate) const BYTE_BUDGET: usize = 256 << 20;

#[derive(Clone)]
pub(crate) struct Step {
    /// Shared with the private snapshots of desktop saves (`Vault::edit_snapshot`).
    vault: Arc<kpz_core::Vault>,
    pub(crate) kind: CommandKind,
    /// Attachment bytes this snapshot holds.
    bytes: usize,
}

impl Step {
    pub(crate) fn new(vault: kpz_core::Vault, kind: CommandKind) -> Self {
        let bytes = vault.pool_bytes();
        Step {
            vault: Arc::new(vault),
            kind,
            bytes,
        }
    }

    /// The model to exchange with the current one. Copies it when a snapshot shares it.
    pub(crate) fn vault_mut(&mut self) -> &mut kpz_core::Vault {
        Arc::make_mut(&mut self.vault)
    }
}

#[derive(Clone, Default)]
pub(crate) struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
}

impl History {
    /// A new edit: `before` becomes the newest undo step; redo is cleared.
    pub(crate) fn record(&mut self, before: kpz_core::Vault, kind: CommandKind) {
        self.redo.clear();
        self.push_undo(Step::new(before, kind));
    }

    pub(crate) fn push_undo(&mut self, step: Step) {
        self.undo.push_back(step);
        self.trim();
    }

    pub(crate) fn push_redo(&mut self, step: Step) {
        self.redo.push(step);
        self.trim();
    }

    /// Make the newest `count` undo steps one: the oldest of them, which goes back furthest.
    pub(crate) fn join(&mut self, count: usize) {
        for _ in 1..count.min(self.undo.len()) {
            self.undo.pop_back();
        }
    }

    pub(crate) fn pop_undo(&mut self) -> Option<Step> {
        self.undo.pop_back()
    }

    /// Used only while writing an approved registration. The destination
    /// that was shown must still be the same entry in the incoming file.
    pub(crate) fn before_registration(&self) -> Option<&kpz_core::Vault> {
        self.undo
            .back()
            .filter(|s| s.kind == CommandKind::CreatePasskey)
            .map(|s| s.vault.as_ref())
    }

    pub(crate) fn pop_redo(&mut self) -> Option<Step> {
        self.redo.pop()
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub(crate) fn state(&self) -> UndoState {
        UndoState {
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            undo_kind: self.undo.back().map(|s| s.kind),
            redo_kind: self.redo.last().map(|s| s.kind),
        }
    }

    fn bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(&self.redo)
            .fold(0, |n, s| n.saturating_add(s.bytes))
    }

    /// Drop the oldest undo steps beyond the bounds, then the oldest redo steps (the
    /// bottom of the redo stack) if the budget still does not hold; one step always stays.
    fn trim(&mut self) {
        while self.undo.len() > MAX_STEPS {
            self.undo.pop_front();
        }
        while self.bytes() > BYTE_BUDGET && self.undo.len() + self.redo.len() > 1 {
            if self.undo.len() > 1 {
                self.undo.pop_front();
            } else {
                // At most one undo step, so at least one redo step.
                self.redo.remove(0);
            }
        }
    }
}
