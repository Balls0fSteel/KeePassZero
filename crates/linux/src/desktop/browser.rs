//! Browser integration (D16): the KeePassXC-Browser extension fills, saves and gets codes
//! through `keepasszero-proxy` and the socket in `server`. Off until the user turns it on.
//!
//! - **Who answers.** One process listens, also while all its databases are locked (D47): the
//!   browser hears "Database not opened" then, and a click on the extension brings the window
//!   forward. If another process has an unlocked database, it takes over once this one has
//!   none. Inside a process the unlocked window used last answers.
//! - **Passkey creation** saves a dedicated snapshot before confirming registration.
//!   Other edits from the browser change the open vault. The window notices the
//!   new revision, waits until the browser is silent, and saves like any other change
//!   (`Change::Browser`). Locking saves first. The gate in [`Link`] keeps requests out from
//!   the moment a save takes its snapshot until the saved vault replaces the open one.
//! - **Questions** are modal, name the site, and refuse unless explicitly approved:
//!   Escape, closing, locking, two minutes and a browser that went away all refuse.
use super::*;
use crate::saving::{Change, Failure, Write};
use kpz_ffi::desktop::{browser_gate as rules, browser_manifest as manifest};
use kpz_ffi::{BrowserConsent, BrowserConsentKind, Vault};
use manifest::Registration;
use rules::Gate;
use server::{Answer, Ask, Binding, Event, Question, Refused, Server};
use setup::Places;

mod passkey;
mod server;
mod setup;

/// How long a save or a lock waits for requests that are already inside. Open questions
/// refuse themselves sooner.
const QUIET: Duration = Duration::from_millis(1500);
/// A browser sends several requests in a row, and a save makes them wait. So save once it
/// has been silent this long, or between two requests after the longer time.
const SETTLE: Duration = Duration::from_secs(1);
const SETTLE_LIMIT: Duration = Duration::from_secs(10);

const NO_PROXY: &str =
    "Browser integration needs keepasszero-proxy in the same folder as this program, and it is not there.";
const NOT_WRITTEN: &str = "Could not write the files that browsers read. Check your home folder.";
const NOT_REMOVED: &str = "Some files could not be removed. Browsers can no longer connect.";
const REMOTE: &str = "Browsers installed as Flatpak or Snap run in a sandbox and cannot reach KeePassZero. Use a browser package of your distribution.";

/// Something a button of the window does; returns what went wrong.
type Step = Box<dyn Fn(&Rc<Desktop>) -> &'static str>;

/// The browser's side of one open vault.
pub(super) struct Link {
    gate: Arc<Gate>,
    /// The revision that is in the file.
    clean: Option<u64>,
    /// The revision a running save covers.
    covered: Cell<Option<u64>>,
    /// A save of this revision failed; the next change or the lock tries again.
    failed: Cell<Option<u64>>,
    unsaved_since: Cell<Option<Instant>>,
}

impl Link {
    pub(super) fn new(vault: &Vault) -> Self {
        Self {
            gate: Gate::new(0),
            clean: vault.revision().ok(),
            covered: Cell::default(),
            failed: Cell::default(),
            unsaved_since: Cell::default(),
        }
    }

    /// Keep requests out for a save that takes its snapshot now. `false`: one did not finish.
    pub(super) fn hold(&self, vault: &Vault) -> bool {
        self.gate.pause();
        if !self.gate.wait_quiet(QUIET) {
            self.gate.resume();
            return false;
        }
        self.covered.set(vault.revision().ok());
        true
    }

    /// The save failed and this vault stays open. `browser`: it was the save of what the
    /// browser changed, which waits for the next change then.
    pub(super) fn release(&self, browser: bool) {
        let covered = self.covered.take();
        if browser {
            self.failed.set(covered);
        }
        self.gate.resume();
    }

    /// Hold for a check of the file, if the browser is not busy and has nothing unsaved.
    pub(super) fn hold_clean(&self, vault: &Vault) -> bool {
        if self.dirty(vault) || !self.gate.pause_if_quiet() {
            return false;
        }
        // An edit can land between the two questions above, not after the second.
        let clean = !self.dirty(vault);
        if !clean {
            self.gate.resume();
        }
        clean
    }

    pub(super) fn resume(&self) {
        self.gate.resume();
    }

    pub(super) fn retire(&self) {
        self.gate.retire();
    }

    fn dirty(&self, vault: &Vault) -> bool {
        rules::dirty(vault.revision().ok(), self.covered.get().or(self.clean))
    }

    /// Whether the browser changed something that no finished save holds.
    pub(super) fn unsaved(&self, vault: &Vault) -> bool {
        rules::dirty(vault.revision().ok(), self.clean)
    }

    /// Whether to save now what the browser changed.
    fn settled(&self, vault: &Vault) -> bool {
        if !self.dirty(vault) || self.failed.get() == vault.revision().ok() {
            return false;
        }
        let since = self.unsaved_since.get().unwrap_or_else(Instant::now);
        self.unsaved_since.set(Some(since));
        (self.gate.since_last().is_none_or(|t| t >= SETTLE) || since.elapsed() >= SETTLE_LIMIT)
            && self.gate.inside() == 0
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.gate.retire();
    }
}

#[derive(Default)]
struct Hub {
    windows: Vec<std::rc::Weak<Desktop>>,
    places: Option<Places>,
    server: Option<Server>,
    refused: Option<Refused>,
    /// Held while this process has an open database and another one listens.
    turn: Option<std::fs::File>,
}

// GTK runs on one thread, and so do all windows of the process.
thread_local! {
    static HUB: RefCell<Hub> = RefCell::default();
}

fn places() -> Places {
    HUB.with_borrow_mut(|h| h.places.get_or_insert_with(Places::of_user).clone())
}

pub(super) fn windows() -> Vec<Rc<Desktop>> {
    HUB.with_borrow_mut(|h| {
        h.windows.retain(|w| w.strong_count() > 0);
        h.windows.iter().filter_map(std::rc::Weak::upgrade).collect()
    })
}

pub(super) fn register(ui: &Rc<Desktop>) {
    HUB.with_borrow_mut(|h| h.windows.push(Rc::downgrade(ui)));
}

/// The program ends: disconnect the browsers and remove the socket.
pub(super) fn stop() {
    HUB.with_borrow_mut(|h| h.server = None);
}

fn listening() -> bool {
    HUB.with_borrow(|h| h.server.is_some())
}

/// Listen while the setting is on, and say whether a database is open.
pub(super) fn update() {
    let places = places();
    let windows = windows();
    let wanted = places.proxy_ready() && windows.iter().any(|ui| ui.settings.borrow().browser);
    if !wanted {
        HUB.with_borrow_mut(|h| {
            h.server = None;
            h.refused = None;
            h.turn = None;
        });
        return;
    }
    let open = windows.iter().any(|ui| ui.answering().is_some());
    if !open {
        let waited = places.socket.as_deref().is_some_and(|path| {
            HUB.with_borrow_mut(|h| h.turn = None);
            server::waiting(path)
        });
        if waited {
            HUB.with_borrow_mut(|h| {
                h.server = None;
                h.refused = Some(Refused::InUse);
            });
            return;
        }
    }
    if listening() {
        HUB.with_borrow(|h| h.server.iter().for_each(|s| s.set_open(open)));
        return;
    }
    if HUB.with_borrow(|h| h.refused.is_none()) {
        // The app may have been updated since the copy was made.
        let _ = places.install_proxy();
    }
    let post = |event| {
        glib::idle_add_once(move || handle(event));
    };
    let started = match &places.socket {
        Some(path) => Server::start(path, places.proxy.clone(), open, Arc::new(post)),
        None => Err(Refused::Failed),
    };
    HUB.with_borrow_mut(|h| {
        h.refused = started.as_ref().err().copied();
        h.server = started.ok();
        if h.refused != Some(Refused::InUse) {
            h.turn = None;
        } else if open && h.turn.is_none() {
            h.turn = places.socket.as_deref().and_then(server::wait_for_turn);
        }
    });
}

fn handle(event: Event) {
    let owner = |gate: &Arc<Gate>| {
        windows().into_iter().find(|ui| {
            ui.library
                .borrow()
                .as_ref()
                .is_some_and(|l| Arc::ptr_eq(&l.link.gate, gate))
        })
    };
    match event {
        Event::Bind(reply) => {
            let open: Vec<_> = windows()
                .into_iter()
                .filter_map(|ui| Some((ui.last_event.get(), ui.answering()?)))
                .collect();
            if open.is_empty() {
                let _ = reply.send(None);
                return;
            }
            let last = open
                .into_iter()
                .filter(|(_, lib)| lib.link.gate.is_open())
                .max_by_key(|(used, _)| *used);
            if let Some((_, lib)) = last {
                let _ = reply.send(Some(Binding {
                    vault: lib.reader.vault.clone(),
                    gate: lib.link.gate.clone(),
                }));
            }
        }
        Event::Unlock => {
            let windows = windows();
            // One may have been opened since the click.
            if windows.iter().any(|ui| ui.answering().is_some()) {
                return;
            }
            let locked = windows.iter().filter(|ui| ui.library.borrow().is_none());
            let last = locked
                .filter_map(|ui| Some((ui.last_event.get(), ui.window.upgrade()?)))
                .max_by_key(|(used, _)| *used);
            if let Some((_, window)) = last {
                window.present();
            }
        }
        Event::Question(question) => {
            if let Some(ui) = owner(&question.gate)
                .filter(|_| question.gate.is_open() && question.waiting.strong_count() > 0)
            {
                if matches!(&question.ask, Ask::Passkey(r) if r.create_for.is_some()) {
                    ui.ask_registration(question);
                } else {
                    ui.question(question);
                }
            }
        }
        Event::Register(registration) => {
            if let Some(ui) = owner(&registration.gate) {
                ui.register_passkey(registration);
            }
        }
        Event::Lock(gate) => {
            if let Some(ui) = owner(&gate) {
                ui.lock();
            }
        }
    }
}

fn wrapped(text: &str, style: &str) -> gtk::Label {
    let l = label(text, style);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_max_width_chars(52);
    l
}

/// A default name for a new pairing. An unverified program's name is only its own claim.
fn default_name(asked_by: &str) -> &str {
    match asked_by.lines().next() {
        None | Some("" | server::UNKNOWN | server::UNVERIFIED) => "Browser",
        Some(name) => name,
    }
}

impl Desktop {
    /// The open database, if browsers can use it.
    fn answering(&self) -> Option<Rc<Library>> {
        let lib = self.library.borrow().clone()?;
        // Not `info()`, which counts the whole database, and this runs once a second.
        let ready = !lib.recovery && lib.reader.vault.needs_upgrade().is_ok_and(|old| !old);
        ready.then_some(lib)
    }

    /// Once a second. `true`: a save of what the browser changed has started.
    pub(super) fn browser_tick(self: &Rc<Self>) -> bool {
        update();
        if self.busy.get() {
            return false;
        }
        let Some(lib) = self.answering() else { return false };
        if !lib.link.settled(&lib.reader.vault) {
            return false;
        }
        self.commit(Change::Browser { revoke: None }, |ui, outcome| {
            if let Err(text) = outcome {
                ui.say(text);
            }
        })
    }

    /// Part of locking: refuse the browser and save what it changed. A save that is already
    /// running covers everything, because it keeps requests out.
    pub(super) fn close_browser(self: &Rc<Self>, lib: &Library) {
        let vault = &lib.reader.vault;
        lib.link.gate.pause();
        // A request that is still inside after this finds the vault locked.
        lib.link.gate.wait_quiet(QUIET);
        if lib.recovery || !lib.link.dirty(vault) {
            return;
        }
        let write = vault.edit_snapshot().ok().map(|snapshot| Write {
            root: self.root.clone(),
            source: lib.reader.source.clone(),
            snapshot,
            change: Change::Browser { revoke: None },
            upgrade: false,
        });
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        // Nobody can be asked for a touch any more.
        let keyed = saving::keyed(vault);
        let job = gio::spawn_blocking(move || match write {
            Some(write) if keyed => Err(write.draft().map_or(saving::LOST, |_| saving::DRAFT)),
            write => match write.map(Write::commit) {
                Some(Ok(saved)) => Ok(saved.message),
                Some(Err(Failure::Lock(text))) => Err(text),
                Some(Err(Failure::Retry(_))) | None => Err(saving::LOST),
            },
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err(saving::KEPT));
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok(text) if ui.library.borrow().is_none() => ui.notify_locked(text),
                Ok(_) => {}
                Err(text) => ui.report(text),
            }
        });
    }

    fn question(self: &Rc<Self>, question: Question) {
        let Question {
            gate,
            asked_by,
            ask,
            reply,
            waiting,
        } = question;
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        pad(&page, 20);
        let (title, button) = match &ask {
            Ask::Pairing { .. } => ("Connect a Browser", "Pair"),
            Ask::Consent { .. } => ("Browser Request", "Allow Once"),
            Ask::Passkey(r) if r.create_for.is_some() => ("Create a Passkey", "Create Passkey"),
            Ask::Passkey(_) => ("Sign In with a Passkey", "Sign In"),
        };
        // A change is confirmed every time.
        let lasting = matches!(&ask, Ask::Consent { kind, .. } if *kind != BrowserConsentKind::Save);
        let name = gtk::Entry::builder().max_length(64).build();
        name.update_property(&[gtk::accessible::Property::Label("Connection name")]);
        let fields = match &ask {
            Ask::Pairing { fingerprint } => {
                let text = "A browser extension wants to connect to this database.";
                page.append(&wrapped(text, "heading"));
                page.append(&wrapped(&format!("Asked by: {asked_by}"), "body"));
                page.append(&wrapped(&format!("Key fingerprint: {fingerprint}"), "body"));
                let text = "Only allow this if you just started it from your browser. Name this connection:";
                page.append(&wrapped(text, "dim-label"));
                name.set_text(default_name(&asked_by));
                page.append(&name);
                None
            }
            Ask::Consent {
                kind,
                site,
                association,
            } => {
                let what = match kind {
                    BrowserConsentKind::Fill => "fill saved logins for",
                    BrowserConsentKind::Save => "save a login for",
                    BrowserConsentKind::Totp => "get a one-time code for",
                };
                page.append(&wrapped(
                    &format!("Allow the browser to {what} {site}?"),
                    "heading",
                ));
                page.append(&wrapped(&format!("Asked by: {asked_by}"), "body"));
                page.append(&wrapped(&format!("Connection: {association}"), "dim-label"));
                None
            }
            Ask::Passkey(request) => {
                let Some(fields) = passkey::Fields::new(&page, request, &asked_by) else {
                    return;
                };
                Some(fields)
            }
        };
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_halign(gtk::Align::End);
        let deny = gtk::Button::with_label("Deny");
        let allow = gtk::Button::with_label(button);
        bar.append(&deny);
        bar.append(&allow);
        let until = gtk::Button::with_label("Allow Until Locked");
        if lasting {
            until.set_tooltip_text(Some(
                "Stop asking for this site and browser until the database locks",
            ));
            bar.append(&until);
        }
        let win = if fields.is_some() {
            // Even a long website-provided account name must leave Deny in reach.
            let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
            body.append(&scroll(&page));
            bar.set_margin_end(20);
            bar.set_margin_bottom(20);
            body.append(&bar);
            self.dialog(title, (480, 500), &body)
        } else {
            page.append(&bar);
            self.dialog(title, (440, 200), &page)
        };
        // Enter and Space refuse: only a deliberate choice of the other button allows.
        deny.grab_focus();
        // Whatever closes the window drops the sender, and that refuses.
        let reply = Rc::new(RefCell::new(Some(reply)));
        let held = reply.clone();
        win.connect_destroy(move |_| {
            held.take();
        });
        let close = {
            let (ui, win) = (Rc::downgrade(self), win.downgrade());
            move || {
                if let (Some(ui), Some(win)) = (ui.upgrade(), win.upgrade()) {
                    ui.close_dialog(&win);
                }
            }
        };
        let (end, cancel) = (close.clone(), reply.clone());
        deny.connect_clicked(move |_| {
            cancel.take();
            end();
        });
        let respond = {
            let (end, answer) = (close.clone(), reply.clone());
            let (gate, waiting, win) = (gate.clone(), waiting.clone(), win.downgrade());
            move |value| {
                if let Some(reply) = answer.take() {
                    if gate.is_open()
                        && waiting.strong_count() > 0
                        && win.upgrade().is_some_and(|win| win.is_visible())
                    {
                        let _ = reply.send(value);
                    }
                    end();
                }
            }
        };
        if lasting {
            let respond = respond.clone();
            until.connect_clicked(move |_| respond(Answer::Consent(BrowserConsent::UntilLocked)));
        }
        if let Some(fields) = fields {
            fields.connect(self, gate.clone(), &allow, respond);
        } else if matches!(ask, Ask::Pairing { .. }) {
            allow.connect_clicked(move |_| respond(Answer::Pair(name.text().trim().to_owned())));
        } else {
            allow.connect_clicked(move |_| respond(Answer::Consent(BrowserConsent::Once)));
        }
        glib::timeout_add_local(Duration::from_millis(200), move || {
            if reply.borrow().is_none() {
                return glib::ControlFlow::Break;
            }
            if !gate.is_open() || waiting.strong_count() == 0 {
                close();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    /// The Browser Integration window.
    pub(super) fn browser(self: &Rc<Self>) {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
        pad(&content, 20);
        page.append(&scroll(&content));
        self.dialog("Browser Integration", (540, 620), &page);
        self.browser_page(&content, "");
    }

    fn browser_page(self: &Rc<Self>, content: &gtk::Box, message: &str) {
        while let Some(child) = content.first_child() {
            content.remove(&child);
        }
        let places = places();
        let on = self.settings.borrow().browser && places.proxy_ready();
        // Runs `then` and shows its message with the new state.
        let act = |then: Step| {
            let (ui, content) = (Rc::downgrade(self), content.downgrade());
            move || {
                if let (Some(ui), Some(content)) = (ui.upgrade(), content.upgrade()) {
                    let message = then(&ui);
                    // The button that was clicked is still handling its signal.
                    glib::idle_add_local_once(move || {
                        if content.root().is_some() {
                            ui.browser_page(&content, message);
                        }
                    });
                }
            }
        };
        let switch = gtk::Switch::builder().active(on).build();
        let card = look::section(content, "");
        look::setting(
            &card,
            "Let browsers use the open database",
            self.browser_status(on),
            Some(switch.upcast_ref()),
        );
        let toggled = act(Box::new(move |ui| ui.set_browser(!on)));
        switch.connect_active_notify(move |_| toggled());
        if !message.is_empty() {
            content.append(&wrapped(message, "error"));
        }
        let row = |card: &gtk::Box, title: &str, detail: &str, button: Option<&gtk::Button>| {
            look::setting(card, title, detail, button.map(|b| b.upcast_ref()));
        };
        let card = look::section(content, "Browsers on this computer");
        let browsers = places.browsers();
        if browsers.is_empty() {
            let text = "Firefox, Chrome, Chromium, Brave, Edge and Vivaldi work.";
            row(&card, "None yet", text, None);
        }
        for browser in browsers {
            let title = browser.title();
            let (state, button) = match places.registration(browser) {
                Registration::Ours if places.needs_firefox_164(browser) => {
                    ("Set up. Needs Firefox 164 or later.", None)
                }
                Registration::Ours => ("Set up", None),
                Registration::None => ("Not set up", Some("Set Up")),
                Registration::Other(_) => (
                    "Uses another program, probably KeePassXC",
                    Some("Use KeePassZero…"),
                ),
            };
            let button = button.filter(|_| on).map(|name| {
                let ask = name.ends_with('…');
                let button = gtk::Button::with_label(name);
                let set_up = act(Box::new(move |_| {
                    self::places().register(browser).map_or(NOT_WRITTEN, |()| "")
                }));
                let ui = Rc::downgrade(self);
                let set_up = Rc::new(set_up);
                button.connect_clicked(move |_| {
                    let Some(ui) = ui.upgrade() else { return };
                    if !ask {
                        return set_up();
                    }
                    let set_up = set_up.clone();
                    ui.ask(
                        &format!("Use KeePassZero in {title}?"),
                        "Another program, most likely KeePassXC, is set up for this browser. It stops working there until you turn browser integration off here.",
                        "Use KeePassZero",
                        move |_| set_up(),
                    );
                });
                button
            });
            row(&card, title, state, button.as_ref());
        }
        let text = "Install the KeePassXC-Browser extension in your browser, restart the browser, and choose Connect in the extension.";
        content.append(&wrapped(text, "dim-label"));
        content.append(&wrapped(
            "In the extension’s General settings, select “Enable passkeys”. On the website, choose to create a passkey or sign in with one. In KeePassZero, you can save a passkey with a login for that site or in a new entry. No phone needed.",
            "dim-label",
        ));
        content.append(&wrapped(REMOTE, "dim-label"));
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let card = look::section(content, "Paired with this database");
        let paired = lib.reader.vault.browser_associations().unwrap_or_default();
        if paired.is_empty() {
            row(&card, "No browser is paired with it.", "", None);
        }
        for name in paired {
            let revoke = (!lib.recovery).then(|| gtk::Button::with_label("Revoke…"));
            row(&card, &name, "", revoke.as_ref());
            let Some(revoke) = revoke else { continue };
            let (ui, content) = (Rc::downgrade(self), content.downgrade());
            revoke.connect_clicked(move |_| {
                let Some(ui) = ui.upgrade() else { return };
                let (name, content) = (name.clone(), content.clone());
                ui.ask(
                    "Revoke this pairing?",
                    "The browser can no longer use this database until you pair it again.",
                    "Revoke",
                    move |ui| {
                        let change = Change::Browser { revoke: Some(name) };
                        ui.commit(change, move |ui, outcome| {
                            if let Some(content) = content.upgrade() {
                                ui.browser_page(&content, outcome.err().unwrap_or_default());
                            }
                        });
                    },
                );
            });
        }
    }

    fn browser_status(&self, on: bool) -> &'static str {
        if !on {
            return "Off. No browser can connect, and nothing is written to their folders.";
        }
        match HUB.with_borrow(|h| (h.server.is_some(), h.refused)) {
            (true, _) if self.library.borrow().is_none() || self.answering().is_some() => {
                "On. Browsers reach the unlocked database you used last, and you are asked before a login is handed over."
            }
            (_, Some(Refused::InUse)) => {
                "On. Another KeePassZero process answers the browsers now. This one takes over when that one locks or quits."
            }
            (_, Some(Refused::Failed)) => {
                "On, but KeePassZero cannot listen for browsers in this session's runtime folder."
            }
            _ if self.library.borrow().as_ref().is_some_and(|l| l.recovery) => {
                "On. Browsers cannot use a recovery copy."
            }
            _ if self.library.borrow().is_some() => {
                "On. Browsers cannot use the old KDBX 3.1 format. Save a change here first; that upgrades the file."
            }
            _ => "On. Browsers can connect once a database is unlocked.",
        }
    }

    /// Turn it on or off for every window. Returns what went wrong.
    fn set_browser(self: &Rc<Self>, on: bool) -> &'static str {
        let places = places();
        let mut message = "";
        if on {
            if !places.shipped.is_file() {
                return NO_PROXY;
            }
            if places.install_proxy().is_err() {
                return NOT_WRITTEN;
            }
            for browser in places.browsers() {
                if !matches!(places.registration(browser), Registration::Other(_))
                    && places.register(browser).is_err()
                {
                    message = NOT_WRITTEN;
                }
            }
        } else if !places.remove() {
            message = NOT_REMOVED;
        }
        if !self.settings.borrow_mut().change(|s| s.browser = on) {
            message = "Could not save the preferences. They count until you quit.";
        }
        for ui in windows() {
            ui.settings.borrow_mut().browser = on;
        }
        update();
        message
    }
}

#[cfg(test)]
pub(super) mod tests;
