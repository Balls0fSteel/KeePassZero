//! One approval for one website request. Only the account index and verification
//! result go back to the browser host.
use super::*;
use kpz_ffi::{BrowserPasskeyChoice, BrowserPasskeyRequest, BrowserVerification};
use zeroize::Zeroizing;

pub(super) struct Fields {
    account: gtk::DropDown,
    password: Option<gtk::PasswordEntry>,
    required: bool,
    status: gtk::Label,
}

impl Fields {
    pub(super) fn new(page: &gtk::Box, request: &BrowserPasskeyRequest, asked_by: &str) -> Self {
        page.append(&wrapped(&format!("Sign in to {}?", request.origin), "heading"));
        page.append(&wrapped(&format!("Passkey for: {}", request.rp_id), "body"));
        page.append(&wrapped(&format!("Asked by: {asked_by}"), "body"));
        page.append(&wrapped(
            &format!("Connection: {}", request.association),
            "dim-label",
        ));
        page.append(&wrapped("Account", "heading"));
        let names: Vec<_> = request.accounts.iter().map(String::as_str).collect();
        let account = gtk::DropDown::from_strings(&names);
        account.update_property(&[gtk::accessible::Property::Label("Account")]);
        if names.len() != 1 {
            account.set_selected(gtk::INVALID_LIST_POSITION);
        }
        page.append(&account);
        let required = request.verification == BrowserVerification::Required;
        let password = (request.verification != BrowserVerification::Discouraged).then(|| {
            let hint = if required {
                "Enter your master password to verify it’s you."
            } else {
                "Enter your master password to verify it’s you, or leave it blank to sign in without verification."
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
        Self {
            account,
            password,
            required,
            status,
        }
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
            let index = self.account.selected();
            if index == gtk::INVALID_LIST_POSITION {
                self.status.set_text("Choose an account to sign in.");
                self.status.set_visible(true);
                self.account.grab_focus();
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
            self.account.set_sensitive(false);
            entry.set_sensitive(false);
            self.status.set_text("Verifying…");
            self.status.set_visible(true);
            // Deny, Escape, locking and the browser deadline still work during the KDF.
            let job =
                gio::spawn_blocking(move || rules::verify_passkey_user(&vault, &password, key.as_deref()));
            let respond = respond.clone();
            let (button, entry) = (button.downgrade(), entry.downgrade());
            let (account, status) = (self.account.downgrade(), self.status.downgrade());
            glib::spawn_future_local(async move {
                if job.await.unwrap_or(false) {
                    respond(choice(true));
                } else if let (Some(button), Some(entry), Some(account), Some(status)) = (
                    button.upgrade(),
                    entry.upgrade(),
                    account.upgrade(),
                    status.upgrade(),
                ) {
                    status.set_text("Could not verify your master password. Try again.");
                    button.set_sensitive(true);
                    account.set_sensitive(true);
                    entry.set_sensitive(true);
                    entry.grab_focus();
                }
            });
        });
    }
}
