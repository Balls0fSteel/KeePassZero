//! Set up, change or remove the one-time code of an entry.
use super::*;
use crate::saving::Change;
use kpz_ffi::desktop::{otpsetup, qr};
use kpz_ffi::{
    EntryEdit, OneTimeCodeSettings, OtpCode, SecretString, one_time_code_preview, read_one_time_code,
};
use passgen::{footer, keep, message, show_button};
use zeroize::Zeroizing;

const NAMELESS: &str = "This names no service, so it cannot name a new entry. Use One-Time Code… in the menu of the entry it belongs to.";

/// Why a change of a dialog did not start.
pub(super) const WAIT: &str = "Wait for the other save to finish, then try again.";

/// What the code is for.
enum For {
    Entry(String),
    /// A new entry in this group, named by the link.
    New(String),
}

struct Setup {
    ui: std::rc::Weak<Desktop>,
    win: gtk::Window,
    of: For,
    /// The code the entry has now.
    current: Option<gtk::Label>,
    paste: gtk::PasswordEntry,
    preview: gtk::Label,
    note: gtk::Label,
    save: gtk::Button,
    checked: RefCell<Option<(SecretString, OneTimeCodeSettings)>>,
}

/// The digits and the time they have left, without the words before them.
fn digits(code: Option<OtpCode>) -> Zeroizing<String> {
    let line = otpsetup::line(code.as_ref());
    if let Some(code) = code {
        drop(Zeroizing::new(code.code));
    }
    match line.split_once(": ") {
        Some((_, rest)) => Zeroizing::new(rest.to_owned()),
        None => line,
    }
}

/// Ask for image bytes only, on a button press. Do not follow a copied
/// file name or fetch a URL. Drop a partial read if the dialog goes away.
async fn screenshot(
    clipboard: gdk::Clipboard,
    win: glib::WeakRef<gtk::Window>,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let (stream, _) = clipboard
        .read_future(&["image/png", "image/jpeg", "image/bmp"], glib::Priority::DEFAULT)
        .await
        .map_err(|_| qr::CLIPBOARD)?;
    let mut buffer = Zeroizing::new(Vec::new());
    while win.upgrade().is_some_and(|w| w.is_visible()) {
        let bytes = stream
            .read_bytes_future(65536, glib::Priority::DEFAULT)
            .await
            .map_err(|_| qr::CLIPBOARD)?;
        if bytes.is_empty() {
            return Ok(buffer);
        }
        if buffer.len() + bytes.len() > qr::MAX_BYTES {
            return Err(qr::LARGE);
        }
        buffer.extend_from_slice(&bytes);
    }
    Err(qr::CLIPBOARD)
}

fn phone(ui: &Rc<Desktop>, code: qr::PhoneCode) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 16);
    pad(&page, 20);
    let local = message("body");
    local.set_text(qr::DIRECT);
    page.append(&local);
    let setup = gtk::Button::with_label("Open Browser Integration");
    setup.add_css_class("suggested-action");
    page.append(&setup);
    let note = message("dim-label");
    note.set_text(qr::PHONE);
    page.append(&note);
    let show = gtk::Button::with_label("Show QR Code for Phone");
    page.append(&show);
    let picture = gtk::DrawingArea::new();
    picture.set_content_height(300);
    picture.set_visible(false);
    picture.set_draw_func(move |_, context, width, height| {
        let side = code.side() as i32;
        let size = width.min(height) / (side + 8);
        let x = (width - size * side) / 2;
        let y = (height - size * side) / 2;
        context.set_source_rgb(1., 1., 1.);
        let _ = context.paint();
        context.set_source_rgb(0., 0., 0.);
        for (row, cells) in code.rows().enumerate() {
            for (col, &dark) in cells.iter().enumerate() {
                if dark != 0 {
                    context.rectangle(
                        (x + col as i32 * size) as f64,
                        (y + row as i32 * size) as f64,
                        size as f64,
                        size as f64,
                    );
                }
            }
        }
        let _ = context.fill();
    });
    page.append(&picture);
    let win = ui.dialog("Sign In with a Passkey", (440, 180), &page);
    let (owner, question) = (Rc::downgrade(ui), win.downgrade());
    setup.connect_clicked(move |_| {
        if let (Some(ui), Some(win)) = (owner.upgrade(), question.upgrade()) {
            win.close();
            ui.browser();
        }
    });
    show.connect_clicked(move |button| {
        button.set_visible(false);
        setup.set_visible(false);
        local.set_visible(false);
        note.set_text(qr::SCAN);
        picture.set_visible(true);
    });
    let weak = win.downgrade();
    glib::timeout_add_local_once(Duration::from_secs(90), move || {
        if let Some(win) = weak.upgrade() {
            win.close();
        }
    });
}

enum Source {
    File(PathBuf),
    Clipboard,
}

impl Setup {
    fn scan(self: &Rc<Self>, source: Source) {
        let Some(page) = self.win.child() else { return };
        page.set_sensitive(false);
        self.save.set_sensitive(false);
        self.note.set_text("Reading QR code…");
        let weak = Rc::downgrade(self);
        let win = self.win.downgrade();
        let clipboard = self.win.clipboard();
        glib::spawn_future_local(async move {
            let job = match source {
                Source::File(path) => gio::spawn_blocking(move || qr::file(&path)),
                Source::Clipboard => {
                    let bytes = screenshot(clipboard, win).await;
                    gio::spawn_blocking(move || bytes.and_then(|b| qr::image(&b, false)))
                }
            };
            let result = job.await.unwrap_or(Err("Could not read the image."));
            let Some(state) = weak.upgrade().filter(|s| s.win.is_visible()) else {
                return;
            };
            let Some(ui) = state.ui.upgrade() else { return };
            if let Some(page) = state.win.child() {
                page.set_sensitive(true);
            }
            state.read();
            match result {
                Ok(qr::Code::Setup(setup)) => {
                    if let Some(text) = passgen::inner(&state.paste) {
                        text.set_visibility(false);
                    }
                    state.paste.set_text(setup.uri.as_str());
                }
                Ok(qr::Code::Phone(code)) => phone(&ui, code),
                Err(message) => state.note.set_text(message),
            }
        });
    }

    fn choose(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let weak = Rc::downgrade(self);
        ui.pick(
            "Choose a QR image (PNG, JPEG or BMP)",
            None,
            None,
            move |_, path| {
                if let Some(state) = weak.upgrade() {
                    state.scan(Source::File(path));
                }
            },
        );
    }

    fn tick(&self) {
        let now = glib::real_time() / 1_000_000;
        if let Some(text) = &self.current
            && let For::Entry(id) = &self.of
            && let Some(lib) = self.ui.upgrade().and_then(|ui| ui.library.borrow().clone())
        {
            let code = lib.reader.vault.totp(id.clone(), now).ok().flatten();
            text.set_text(&digits(code));
        }
        if let Some((_, settings)) = self.checked.borrow().as_ref() {
            let code = one_time_code_preview(settings.clone(), now).ok();
            self.preview.set_text(&digits(code));
        }
    }

    /// Check what is in the box and show the code it gives.
    fn read(&self) {
        let typed = Zeroizing::new(self.paste.text().to_string());
        self.preview.set_text("No code yet");
        self.note.set_text("");
        self.checked.take();
        if !typed.trim().is_empty() {
            let found = otpsetup::read(&typed).and_then(|setup| {
                let settings = read_one_time_code(setup.uri.clone()).map_err(|_| otpsetup::UNREADABLE)?;
                if let Some(name) = &setup.name {
                    self.note.set_text(&format!("For {name}"));
                } else if matches!(self.of, For::New(_)) {
                    return Err(NAMELESS);
                }
                Ok((setup.uri, settings))
            });
            match found {
                Ok(found) => drop(self.checked.replace(Some(found))),
                Err(text) => self.note.set_text(text),
            }
        }
        self.save.set_sensitive(self.checked.borrow().is_some());
        self.tick();
    }

    fn edit(self: &Rc<Self>, edit: EntryEdit) {
        if let For::Entry(id) = &self.of {
            self.commit(Change::Edit(id.clone(), vec![edit]));
        }
    }

    fn commit(self: &Rc<Self>, change: Change) {
        let Some(ui) = self.ui.upgrade() else { return };
        let weak = Rc::downgrade(self);
        let begun = ui.commit(change, move |ui, outcome| {
            let Some(state) = weak.upgrade() else { return };
            match outcome {
                Ok(()) => ui.close_dialog(&state.win),
                Err(text) => state.note.set_text(text),
            }
        });
        if !begun {
            self.note.set_text(WAIT);
        }
    }

    fn store(self: &Rc<Self>) {
        let uri = self.checked.borrow().as_ref().map(|c| c.0.clone());
        let (Some(uri), Some(ui)) = (uri, self.ui.upgrade()) else {
            return;
        };
        if let For::New(group) = &self.of {
            let group = group.clone();
            return self.commit(Change::NewCode { group, uri });
        }
        let edit = EntryEdit::SetOneTimeCode { uri };
        if self.current.is_none() {
            return self.edit(edit);
        }
        let weak = Rc::downgrade(self);
        ui.ask(
            "Replace the one-time code?",
            "The old one stays in the entry's history.",
            "Replace",
            move |_| {
                if let Some(state) = weak.upgrade() {
                    state.edit(edit);
                }
            },
        );
    }

    fn remove(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let weak = Rc::downgrade(self);
        ui.ask(
            "Remove the one-time code from this entry?",
            "If the website still asks for codes, turn them off there first. The code stays in the entry's history.",
            "Remove",
            move |_| {
                if let Some(state) = weak.upgrade() {
                    state.edit(EntryEdit::RemoveOneTimeCode);
                }
            },
        );
    }
}

impl Desktop {
    pub(super) fn one_time_code(self: &Rc<Self>, id: &str) {
        let entry = self
            .library
            .borrow()
            .as_ref()
            .map(|l| l.reader.vault.entry(id.into()));
        let Some(Ok(entry)) = entry else { return };
        self.code_dialog(For::Entry(id.to_owned()), entry.has_otp);
    }

    /// A new entry for the code of a setup link, in the group that is shown.
    pub(super) fn new_from_code(self: &Rc<Self>) {
        let target = self.library.borrow().as_ref().and_then(|l| l.target("new"));
        if let Some(Target::New(group)) = target {
            self.code_dialog(For::New(group), false);
        }
    }

    fn code_dialog(self: &Rc<Self>, of: For, has_otp: bool) {
        let new = matches!(of, For::New(_));
        let mut remover = None;
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 18);
        form.set_vexpand(true);
        pad(&form, 20);
        page.append(&form);
        let code = |title: &str| {
            let text = message("body");
            text.add_css_class("row");
            text.add_css_class("numeric");
            look::section(&form, title).append(&text);
            text
        };
        let current = has_otp.then(|| code("Code now"));
        let part = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let paste = gtk::PasswordEntry::new();
        paste.set_hexpand(true);
        line.append(&paste);
        line.append(&show_button(&paste, "the setup key"));
        let name = if has_otp {
            "Replace it with"
        } else {
            "Setup link or key"
        };
        super::newdb::named(&look::section(&part, ""), name, &line);
        paste.update_property(&[gtk::accessible::Property::Label(name)]);
        let hint = message("caption");
        hint.set_max_width_chars(52);
        hint.set_text(
            "Enter a setup link or key, or use a screenshot of a passkey request or authenticator QR code.",
        );
        part.append(&hint);
        let images = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let choose = gtk::Button::with_label("Choose QR Image…");
        let clipboard = gtk::Button::with_label("Paste Screenshot");
        images.append(&choose);
        images.append(&clipboard);
        part.append(&images);
        form.append(&part);
        let preview = code("New code, to compare before you save");
        let note = message("dim-label");
        form.append(&note);
        if has_otp {
            let remove = gtk::Button::with_label("Remove…");
            remove.add_css_class("destructive-action");
            page.append(&footer(&remove, None));
            remover = Some(remove);
        }
        let title = if new {
            "QR Code or Setup Link"
        } else {
            "One-Time Code"
        };
        let win = self.dialog(title, (480, 490), &page);
        let save = self.decide(
            &win,
            match (new, has_otp) {
                (true, _) => "Add Entry",
                (_, true) => "Replace…",
                _ => "Save",
            },
        );
        let state = Rc::new(Setup {
            ui: Rc::downgrade(self),
            win: win.clone(),
            of,
            current,
            paste,
            preview,
            note,
            save,
            checked: RefCell::default(),
        });
        keep(&win, &state);
        let weak = Rc::downgrade(&state);
        let on = move |act: fn(&Rc<Setup>)| {
            let weak = weak.clone();
            move || {
                if let Some(state) = weak.upgrade() {
                    act(&state);
                }
            }
        };
        let act = on(Setup::choose);
        choose.connect_clicked(move |_| act());
        let act = on(|s| s.scan(Source::Clipboard));
        clipboard.connect_clicked(move |_| act());
        let act = on(|s| s.read());
        state.paste.connect_changed(move |_| act());
        let act = on(|s| s.store());
        state.paste.connect_activate(move |_| act());
        let act = on(|s| s.store());
        state.save.connect_clicked(move |_| act());
        let act = on(|s| s.remove());
        if let Some(remove) = remover {
            remove.connect_clicked(move |_| act());
        }
        let weak = Rc::downgrade(&state);
        glib::timeout_add_local(Duration::from_secs(1), move || match weak.upgrade() {
            Some(state) => {
                state.tick();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        state.read();
        state.paste.grab_focus();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use passgen::tests::{answer, find, press, session, top, until};

    const KEY: &str = "JBSW Y3DP EHPK 3PXP";
    const LINK: &str = "otpauth://totp/Example:demo?secret=GEZDGNBVGY3TQOJQ&issuer=Example&digits=8";

    fn copy_qr(win: &gtk::Window, text: &str) -> Result<(), &'static str> {
        let code = qrcode::QrCode::new(text).map_err(|_| "test QR")?;
        let size = (code.width() + 8) * 6;
        let mut pixels = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let dark = (24..size - 24).contains(&x)
                    && (24..size - 24).contains(&y)
                    && code[(x / 6 - 4, y / 6 - 4)] == qrcode::Color::Dark;
                pixels.extend_from_slice(&[if dark { 0u8 } else { 255 }; 3]);
            }
        }
        let texture = gdk::MemoryTexture::new(
            size as i32,
            size as i32,
            gdk::MemoryFormat::R8g8b8,
            &glib::Bytes::from_owned(pixels),
            size * 3,
        );
        win.clipboard().set_texture(&texture);
        press(win, "Paste Screenshot")
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (_s, ui) = session(app)?;
        let row = || {
            ui.library
                .borrow()
                .as_ref()
                .and_then(|l| l.row())
                .ok_or("no entry")
        };
        let link = |ui: &Desktop, id: &str| {
            let lib = ui.library.borrow().clone()?;
            let settings = lib.reader.vault.one_time_code_settings(id.into()).ok()??;
            Some((settings.key.as_str().to_owned(), settings.digits))
        };
        let paste = |win: &gtk::Window, text: &str| -> Result<gtk::PasswordEntry, &'static str> {
            let entry = find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).ok_or("no box")?;
            entry.set_text(text);
            Ok(entry)
        };
        let has = |win: &gtk::Window, text: &str| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains(text)).is_some()
        };
        let id = row()?.id;
        assert!(!row()?.has_otp);
        ui.act("otp");
        let win = top(&ui)?;
        let save = |win: &gtk::Window, name: &str| {
            find::<gtk::Button>(win.upcast_ref(), &|b| b.label().as_deref() == Some(name)).ok_or("no Save")
        };
        assert!(!save(&win, "Save")?.is_sensitive());
        paste(&win, "123456")?;
        assert!(has(&win, otpsetup::UNREADABLE) && !save(&win, "Save")?.is_sensitive());
        paste(&win, KEY)?;
        assert!(has(&win, "s left)") && !has(&win, otpsetup::UNREADABLE));
        press(&win, "Save")?;
        assert!(ui.busy.get());
        until(|| !ui.busy.get());
        assert!(ui.dialogs.borrow().is_empty() && row()?.has_otp);
        assert!(link(&ui, &id).is_some_and(|(key, digits)| key == KEY.replace(' ', "") && digits == 6));

        ui.act("otp");
        let win = top(&ui)?;
        copy_qr(&win, LINK)?;
        until(|| has(&win, "For Example"));
        assert!(has(&win, "For Example"));
        press(&win, "Replace…")?;
        answer(&win, "Replace")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(link(&ui, &id).is_some_and(|(_, digits)| digits == 8));

        ui.act("otp");
        let win = top(&ui)?;
        press(&win, "Remove…")?;
        answer(&win, "Remove")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(!row()?.has_otp);

        ui.act("otp");
        let win = top(&ui)?;
        let entry = paste(&win, KEY)?;
        let state =
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains("s left)")).ok_or("no code")?;
        copy_qr(&win, &format!("FIDO:/{}", "0123456789".repeat(16)))?;
        until(|| ui.dialogs.borrow().len() == 2);
        let phone = top(&ui)?;
        assert!(has(&phone, qr::DIRECT) && has(&phone, qr::PHONE));
        assert!(save(&phone, "Open Browser Integration")?.is_visible());
        press(&phone, "Show QR Code for Phone")?;
        assert!(!save(&phone, "Open Browser Integration")?.is_visible());
        assert!(has(&phone, qr::SCAN) && entry.text() == KEY);
        ui.lock();
        assert!(!phone.is_visible());
        assert!(entry.text().is_empty() && state.text().is_empty() && !win.is_visible());
        passgen::tests::unlock(&ui)?;
        // A new entry from a link: the link has to name it.
        let count = |ui: &Desktop| ui.library.borrow().as_ref().map_or(0, |l| l.reader.entries.len());
        let before = count(&ui);
        ui.act("new-code");
        let win = top(&ui)?;
        paste(&win, KEY)?;
        assert!(has(&win, NAMELESS) && !save(&win, "Add Entry")?.is_sensitive());
        paste(&win, LINK)?;
        press(&win, "Add Entry")?;
        until(|| !ui.busy.get() && ui.dialogs.borrow().is_empty());
        assert!(count(&ui) == before + 1);
        assert!(row()?.has_otp && row()?.title.as_deref() == Some("Example"));
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
