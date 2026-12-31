//! One approval for one website request. New passkeys are saved before the
//! browser gets the registration result.
use super::*;
use kpz_ffi::{BrowserPasskeyChoice, BrowserPasskeyRequest, BrowserVerification};
use zeroize::Zeroizing;

pub(super) struct Fields {
    account: Option<gtk::DropDown>,
    password: Option<gtk::PasswordEntry>,
    required: bool,
    status: gtk::Label,
}

impl Fields {
    pub(super) fn new(page: &gtk::Box, request: &BrowserPasskeyRequest, asked_by: &str) -> Option<Self> {
        let creating = request.create_for.is_some();
        let action = if creating {
            "Create a passkey for"
        } else {
            "Sign in to"
        };
        page.append(&wrapped(&format!("{action} {}?", request.origin), "heading"));
        page.append(&wrapped(&format!("Passkey for: {}", request.rp_id), "body"));
        page.append(&wrapped(&format!("Asked by: {asked_by}"), "body"));
        page.append(&wrapped(
            &format!("Connection: {}", request.association),
            "dim-label",
        ));
        if request.accounts.is_empty() {
            return None;
        }
        if let Some(name) = &request.create_for {
            page.append(&wrapped("Account provided by the website", "heading"));
            page.append(&wrapped(name, "body"));
        }
        let account = if creating && request.accounts.len() == 1 {
            page.append(&wrapped(
                "VaultBadger will save a new entry in “Browser Passwords”.",
                "body",
            ));
            None
        } else {
            let label = if creating { "Save to" } else { "Account" };
            page.append(&wrapped(label, "heading"));
            let names: Vec<_> = request.accounts.iter().map(String::as_str).collect();
            let account = gtk::DropDown::from_strings(&names);
            account.update_property(&[gtk::accessible::Property::Label(label)]);
            if creating {
                let selected = request.suggested_index.filter(|i| (*i as usize) < names.len());
                account.set_selected(selected.unwrap_or(0));
            } else if names.len() != 1 {
                account.set_selected(gtk::INVALID_LIST_POSITION);
            }
            page.append(&account);
            Some(account)
        };
        let required = request.verification == BrowserVerification::Required;
        let password = (request.verification != BrowserVerification::Discouraged).then(|| {
            let hint = if required {
                "Enter your master password to verify it’s you."
            } else {
                "Enter your master password to verify it’s you, or leave it blank to continue without verification."
            };
            page.append(&wrapped(hint, "body"));
            let entry = gtk::PasswordEntry::builder().placeholder_text("Master password").build();
            entry.update_property(&[gtk::accessible::Property::Label("Master password")]);
            page.append(&entry);
            entry
        });
        let status = wrapped("", "dim-label");
        status.set_visible(false);
        page.append(&status);
        Some(Self {
            account,
            password,
            required,
            status,
        })
    }

    pub(super) fn connect(
        self,
        ui: &Rc<Desktop>,
        gate: Arc<Gate>,
        allow: &gtk::Button,
        respond: impl Fn(Answer) + Clone + 'static,
    ) {
        let ui = Rc::downgrade(ui);
        allow.connect_clicked(move |button| {
            if !button.is_sensitive() || !gate.is_open() {
                return;
            }
            let index = self.account.as_ref().map_or(0, gtk::DropDown::selected);
            if let Some(account) = &self.account
                && index == gtk::INVALID_LIST_POSITION
            {
                self.status.set_text("Choose an account to continue.");
                self.status.set_visible(true);
                account.grab_focus();
                return;
            }
            let choice = move |verified| Answer::Passkey(BrowserPasskeyChoice { index, verified });
            let Some(entry) = &self.password else {
                return respond(choice(false));
            };
            let password = Zeroizing::new(entry.text().to_string());
            entry.set_text("");
            if password.is_empty() {
                if self.required {
                    self.status
                        .set_text("A master password is required for this website.");
                    self.status.set_visible(true);
                    entry.grab_focus();
                    return;
                }
                return respond(choice(false));
            }
            let Some(ui) = ui.upgrade() else { return };
            let Some(lib) = ui.answering().filter(|lib| Arc::ptr_eq(&gate, &lib.link.gate)) else {
                return;
            };
            let vault = lib.reader.vault.clone();
            let key = ui.key.borrow().clone();
            button.set_sensitive(false);
            if let Some(account) = &self.account {
                account.set_sensitive(false);
            }
            entry.set_sensitive(false);
            self.status.set_text("Verifying…");
            self.status.set_visible(true);
            // Deny, Escape, locking and the browser deadline still work during the KDF.
            let job =
                gio::spawn_blocking(move || rules::verify_passkey_user(&vault, &password, key.as_deref()));
            let respond = respond.clone();
            let (button, entry) = (button.downgrade(), entry.downgrade());
            let account = self.account.as_ref().map(|a| a.downgrade());
            let status = self.status.downgrade();
            glib::spawn_future_local(async move {
                if job.await.unwrap_or(false) {
                    respond(choice(true));
                } else if let (Some(button), Some(entry), Some(status)) =
                    (button.upgrade(), entry.upgrade(), status.upgrade())
                {
                    status.set_text("Could not verify your master password. Try again.");
                    button.set_sensitive(true);
                    if let Some(account) = account.and_then(|a| a.upgrade()) {
                        account.set_sensitive(true);
                    }
                    entry.set_sensitive(true);
                    entry.grab_focus();
                }
            });
        });
    }
}

impl Desktop {
    /// Avoid prompting for a master password for a known read-only file.
    /// The writer still checks access, identity and backups before replacement.
    pub(super) fn ask_registration(self: &Rc<Self>, question: Question) {
        use std::os::unix::fs::MetadataExt;
        let Some(lib) = self.answering() else { return };
        let path = lib.reader.source.path.clone();
        let weak = Rc::downgrade(self);
        let job = gio::spawn_blocking(move || {
            std::fs::symlink_metadata(path)
                .is_ok_and(|meta| meta.is_file() && !meta.permissions().readonly() && meta.nlink() == 1)
        });
        glib::spawn_future_local(async move {
            let ready = job.await.unwrap_or(false);
            let Some(ui) = weak.upgrade() else { return };
            if question.waiting.strong_count() == 0
                || !question.gate.is_open()
                || !ui
                    .answering()
                    .is_some_and(|lib| Arc::ptr_eq(&lib.link.gate, &question.gate))
            {
                return;
            }
            if ready {
                ui.question(question);
            } else {
                ui.say("Open a writable database to create a passkey.");
            }
        });
    }

    pub(super) fn register_passkey(self: &Rc<Self>, registration: server::Registration) {
        let Some(lib) = self.answering() else { return };
        let vault = &lib.reader.vault;
        if self.busy.get()
            || !listening()
            || !registration.pending()
            || !Arc::ptr_eq(&lib.link.gate, &registration.gate)
            || !registration.source.ptr_eq(&Arc::downgrade(vault))
            || !registration.gate.is_open()
            || !lib.link.hold(vault)
        {
            return;
        }
        // The shared connection has left the gate. Save only a snapshot, keeping
        // the original live vault (and any pending browser edits) on a retry.
        let Ok(snapshot) = registration.save.snapshot(vault) else {
            lib.link.release(false);
            return;
        };
        if !registration.pending() {
            lib.link.release(false);
            return;
        }
        let write = Write {
            root: self.root.clone(),
            source: lib.reader.source.clone(),
            snapshot,
            change: Change::Browser { revoke: None },
            upgrade: false,
        };
        lib.status
            .set_text(shell::saving_text(vault, Some(&write.change)));
        let path = write.source.path.clone();
        // run_write drops this callback on lock, window close or database switch.
        self.run_write(&lib, write, move |ui, outcome| {
            if let Err(message) = outcome {
                ui.say(message);
                return;
            }
            if registration.pending()
                && listening()
                && let Some(saved) = ui.answering()
                && saved.reader.source.path == path
                && saved.link.gate.is_open()
            {
                let _ = registration.reply.send(saved.reader.vault.clone());
            }
        });
    }
}
