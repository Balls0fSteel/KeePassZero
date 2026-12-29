//! The password generator, by itself and for the password field of an editor.
use super::*;
use kpz_ffi::desktop::passgen::{MAX_LENGTH, MAX_WORDS, Settings as Choices};
use kpz_ffi::{estimate_strength, generate_password, profile_entropy};
use zeroize::Zeroizing;

thread_local! {
    /// The last choices, for this session only.
    static CHOICES: RefCell<Choices> = RefCell::new(Choices::default());
}

/// Keep what a dialog's controls share until the window is destroyed. Closures of the controls
/// hold it weakly, so nothing outlives the window.
pub(super) fn keep<T: 'static>(win: &gtk::Window, state: &Rc<T>) {
    let state = Cell::new(Some(state.clone()));
    win.connect_destroy(move |_| drop(state.take()));
}

/// The buttons at the bottom of a dialog: `left` and then, at the right end, `right`.
pub(super) fn footer(left: &gtk::Button, right: Option<&gtk::Button>) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.add_css_class("foot");
    bar.append(left);
    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_hexpand(true);
    bar.append(&space);
    if let Some(right) = right {
        bar.append(right);
    }
    bar
}

/// A line for messages that takes no more width than the window has.
pub(super) fn message(style: &str) -> gtk::Label {
    let text = label("", style);
    text.set_wrap(true);
    text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    text.set_max_width_chars(40);
    text
}

/// The text inside a password box. It never keeps an undo history.
pub(super) fn inner(entry: &gtk::PasswordEntry) -> Option<gtk::Text> {
    let text = entry.delegate().and_downcast::<gtk::Text>()?;
    text.set_enable_undo(false);
    Some(text)
}

/// A button that shows and hides what is in a password box.
pub(super) fn show_button(entry: &gtk::PasswordEntry, what: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .icon_name("view-reveal-symbolic")
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.set_tooltip_text(Some(&format!("Show or hide {what}")));
    if let Some(text) = inner(entry) {
        text.bind_property("visibility", &button, "active")
            .bidirectional()
            .sync_create()
            .build();
    }
    button
}

/// What an editor does with the password the user takes.
type Take = Box<dyn Fn(&str)>;

struct Generator {
    ui: std::rc::Weak<Desktop>,
    win: gtk::Window,
    pages: gtk::Stack,
    phrase: gtk::CheckButton,
    length: gtk::SpinButton,
    /// Lowercase, uppercase, digits, symbols, no look-alikes.
    kinds: [gtk::Switch; 5],
    words: gtk::SpinButton,
    separator: gtk::Entry,
    capitalize: gtk::Switch,
    add_digit: gtk::Switch,
    value: gtk::Label,
    info: look::Strength,
    note: gtk::Label,
    take: gtk::Button,
    current: RefCell<Zeroizing<String>>,
}

impl Generator {
    fn choices(&self) -> Choices {
        let [lower, upper, digits, symbols, lookalikes] = &self.kinds;
        Choices {
            passphrase: self.phrase.is_active(),
            length: self.length.value_as_int().unsigned_abs(),
            lower: lower.is_active(),
            upper: upper.is_active(),
            digits: digits.is_active(),
            symbols: symbols.is_active(),
            lookalikes: lookalikes.is_active(),
            words: self.words.value_as_int().unsigned_abs(),
            separator: self.separator.text().to_string(),
            capitalize: self.capitalize.is_active(),
            add_digit: self.add_digit.is_active(),
        }
    }

    /// A new password for the choices as they are now.
    fn refresh(&self) {
        // Closing empties the controls, which must not make another password.
        if !self
            .ui
            .upgrade()
            .is_some_and(|ui| ui.dialogs.borrow().contains(&self.win))
        {
            return;
        }
        let choices = self.choices();
        self.pages
            .set_visible_child_name(if choices.passphrase { "words" } else { "characters" });
        self.note.set_text("");
        let made = choices.profile().and_then(|profile| {
            let bits = profile_entropy(profile.clone());
            let secret =
                generate_password(profile).map_err(|_| "Cannot generate a password with these choices.")?;
            let text = std::str::from_utf8(secret.as_bytes())
                .map(|s| Zeroizing::new(s.to_owned()))
                .map_err(|_| "Cannot generate a password.")?;
            Ok((text, bits, estimate_strength(secret)))
        });
        self.take.set_sensitive(made.is_ok());
        match made {
            Ok((text, bits, mut rating)) => {
                self.value.set_text(&text);
                self.value.set_attributes(Some(&look::password_attributes(&text)));
                self.current.replace(text);
                // Chance made it, so its size counts and not what a word list says.
                rating.bits = bits;
                rating.weaknesses.clear();
                self.info.rate(&rating);
                CHOICES.set(choices);
            }
            Err(reason) => {
                self.value.set_text("");
                self.current.take();
                self.info.say(reason);
            }
        }
    }

    fn copy(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let text = self.current.borrow().clone();
        let lib = ui.library.borrow().clone();
        let done = lib.map_or_else(
            || ui.copy_without_database(&text),
            |lib| lib.copy("Password", &text),
        );
        self.note.set_text(&if done {
            let seconds = ui.settings.borrow().clipboard;
            look::copied("Password", seconds)
        } else {
            "Could not copy".to_owned()
        });
    }
}

/// A choice as a row of a card.
fn switch(card: &gtk::Box, title: &str, on: bool) -> gtk::Switch {
    let switch = gtk::Switch::builder().active(on).build();
    look::setting(card, title, "", Some(switch.upcast_ref()));
    switch
}

/// One half of a choice of two, drawn as joined buttons. A check button in a group, so that
/// a screen reader still hears a radio button.
fn half(joined: &gtk::Box, title: &str, on: bool) -> gtk::CheckButton {
    let button = gtk::CheckButton::with_label(title);
    button.set_active(on);
    // The words in the middle of their half.
    if let Some(words) = button.last_child() {
        words.set_hexpand(true);
        words.set_halign(gtk::Align::Center);
    }
    joined.append(&button);
    button
}

/// A number with a slider below it for the usual range. The spin button takes any number; the
/// slider stops at its ends.
fn counted(card: &gtk::Box, title: &str, spin: &gtk::SpinButton, (low, high): (u32, u32)) {
    let part = gtk::Box::new(gtk::Orientation::Vertical, 0);
    look::setting(&part, title, "", Some(spin.upcast_ref()));
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, low.into(), high.into(), 1.);
    slider.set_draw_value(false);
    slider.set_round_digits(0);
    slider.set_value(spin.value());
    slider.update_property(&[gtk::accessible::Property::Label(title)]);
    slider.add_css_class("count");
    part.append(&slider);
    card.append(&part);
    let weak = spin.downgrade();
    // Only what the user does with the slider: following the number must not cut it short.
    slider.connect_change_value(move |_, _, value| {
        if let Some(spin) = weak.upgrade() {
            spin.set_value(value.round().clamp(low.into(), high.into()));
        }
        glib::Propagation::Proceed
    });
    let weak = slider.downgrade();
    spin.connect_value_changed(move |spin| {
        if let Some(slider) = weak.upgrade() {
            slider.set_value(spin.value());
        }
    });
}

fn number(max: u32, value: u32) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(1., max.into(), 1.);
    spin.set_numeric(true);
    spin.set_value(value.into());
    spin
}

impl Desktop {
    pub(super) fn generator(self: &Rc<Self>) {
        self.generate(None);
    }

    /// Open the generator over an editor; `then` gets the password the user takes.
    pub(super) fn generate_for(self: &Rc<Self>, parent: &gtk::Window, then: impl Fn(&str) + 'static) {
        self.generate(Some((parent, Box::new(then))));
    }

    fn generate(self: &Rc<Self>, user: Option<(&gtk::Window, Take)>) {
        let old = CHOICES.with_borrow(Clone::clone);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 14);
        pad(&page, 20);
        let shown = look::card();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.add_css_class("row");
        let value = label("", "monospace");
        value.add_css_class("password");
        look::ltr(&value);
        value.set_wrap(true);
        value.set_wrap_mode(gtk::pango::WrapMode::Char);
        look::no_hyphens(&value);
        value.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
        value.set_max_width_chars(30);
        value.set_hexpand(true);
        let pane = scroll(&value);
        pane.set_min_content_height(76);
        line.append(&pane);
        let again = look::icon_button("view-refresh-symbolic", "Generate Again");
        line.append(&again);
        shown.append(&line);
        page.append(&shown);
        let info = look::Strength::new();
        page.append(&info.root);

        let modes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        modes.add_css_class("joined");
        modes.set_halign(gtk::Align::Center);
        let characters = half(&modes, "Characters", !old.passphrase);
        let phrase = half(&modes, "Words", old.passphrase);
        phrase.set_group(Some(&characters));
        page.append(&modes);
        let pages = gtk::Stack::new();
        pages.set_vhomogeneous(true);
        let form = look::card();
        form.set_valign(gtk::Align::Start);
        let length = number(MAX_LENGTH, old.length);
        counted(&form, "Length", &length, (4, 64));
        let kinds = [
            ("Lowercase a-z", old.lower),
            ("Uppercase A-Z", old.upper),
            ("Digits 0-9", old.digits),
            ("Symbols", old.symbols),
            ("Leave out look-alike characters", old.lookalikes),
        ]
        .map(|(title, on)| switch(&form, title, on));
        pages.add_named(&form, Some("characters"));
        let form = look::card();
        form.set_valign(gtk::Align::Start);
        let words = number(MAX_WORDS, old.words);
        counted(&form, "Words", &words, (3, 12));
        let separator = gtk::Entry::builder().text(&old.separator).max_length(8).build();
        separator.set_width_chars(8);
        look::setting(&form, "Separator", "", Some(separator.upcast_ref()));
        let capitalize = switch(&form, "Capitalize words", old.capitalize);
        let add_digit = switch(&form, "Add a digit", old.add_digit);
        pages.add_named(&form, Some("words"));
        page.append(&pages);
        let note = message("dim-label");
        page.append(&note);
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        outer.append(&scroll(&page));

        let win = self.dialog("Password Generator", (440, 650), &outer);
        let take = if user.is_some() {
            self.decide(&win, "Use Password")
        } else {
            let take = gtk::Button::with_label("Copy");
            take.add_css_class("suggested-action");
            take.add_css_class("big");
            take.set_hexpand(true);
            let foot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            foot.add_css_class("foot");
            foot.append(&take);
            outer.append(&foot);
            take
        };
        let state = Rc::new(Generator {
            ui: Rc::downgrade(self),
            win: win.clone(),
            pages,
            phrase,
            length,
            kinds,
            words,
            separator,
            capitalize,
            add_digit,
            value,
            info,
            note,
            take,
            current: RefCell::default(),
        });
        keep(&win, &state);
        let refresh = {
            let state = Rc::downgrade(&state);
            move || {
                if let Some(state) = state.upgrade() {
                    state.refresh();
                }
            }
        };
        // Of the two modes one changes with the other.
        let changed = refresh.clone();
        state.phrase.connect_toggled(move |_| changed());
        for switch in state.kinds.iter().chain([&state.capitalize, &state.add_digit]) {
            let refresh = refresh.clone();
            switch.connect_active_notify(move |_| refresh());
        }
        for spin in [&state.length, &state.words] {
            let refresh = refresh.clone();
            spin.connect_value_changed(move |_| refresh());
        }
        let changed = refresh.clone();
        state.separator.connect_changed(move |_| changed());
        again.connect_clicked(move |_| refresh());
        let (parent, then) = user.unzip();
        if let Some(parent) = parent {
            win.set_transient_for(Some(parent));
        }
        let weak = Rc::downgrade(&state);
        state.take.connect_clicked(move |_| {
            let Some(state) = weak.upgrade() else { return };
            match (&then, state.ui.upgrade()) {
                (Some(then), Some(ui)) => {
                    let text = state.current.take();
                    ui.close_dialog(&state.win);
                    then(&text);
                }
                _ => state.copy(),
            }
        });
        state.refresh();
        state.take.grab_focus();
    }

    /// Copy a new password while no database is open. As with a database it leaves the
    /// clipboard after the chosen time, and with the window.
    fn copy_without_database(&self, text: &str) -> bool {
        let Some(main) = self.window.upgrade() else {
            return false;
        };
        let provider = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_value(&text.to_value()),
            gdk::ContentProvider::for_bytes(
                "application/x-kde-passwordManagerHint",
                &glib::Bytes::from_static(b"secret"),
            ),
        ]);
        let clipboard = main.clipboard();
        if clipboard.set_content(Some(&provider)).is_err() {
            return false;
        }
        let ours = provider.downgrade();
        let clear = move || {
            if clipboard.is_local() && ours.upgrade().is_some_and(|p| clipboard.content() == Some(p)) {
                let _ = clipboard.set_content(None::<&gdk::ContentProvider>);
            }
        };
        let after = Duration::from_secs(self.settings.borrow().clipboard.into());
        let closing = clear.clone();
        let handler = main.connect_close_request(move |_| {
            closing();
            glib::Propagation::Proceed
        });
        let main = main.downgrade();
        glib::timeout_add_local_once(after, move || {
            clear();
            if let Some(main) = main.upgrade() {
                main.disconnect(handler);
            }
        });
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::desktop) fn until(condition: impl Fn() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "GTK operation timed out"
            );
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(in crate::desktop) fn find<T: IsA<gtk::Widget>>(
        widget: &gtk::Widget,
        predicate: &impl Fn(&T) -> bool,
    ) -> Option<T> {
        if let Some(value) = widget.downcast_ref::<T>()
            && predicate(value)
        {
            return Some(value.clone());
        }
        let mut next = widget.first_child();
        while let Some(w) = next {
            if let Some(result) = find(&w, predicate) {
                return Some(result);
            }
            next = w.next_sibling();
        }
        None
    }

    /// Press a button by its label or its tooltip.
    pub(in crate::desktop) fn press(win: &gtk::Window, name: &str) -> Result<(), &'static str> {
        let button = find::<gtk::Button>(win.upcast_ref(), &|b| {
            b.label().as_deref() == Some(name) || b.tooltip_text().as_deref() == Some(name)
        });
        button.ok_or("missing button")?.emit_clicked();
        Ok(())
    }

    /// Answer the question that a dialog of ours put over `win`.
    pub(in crate::desktop) fn answer(win: &gtk::Window, name: &str) -> Result<(), &'static str> {
        let question = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| w.is_visible() && w != win && w.transient_for().as_ref() == Some(win))
        };
        until(|| question().is_some());
        press(&question().ok_or("no question")?, name)
    }

    /// A window on a scratch copy of the test database, unlocked.
    pub(in crate::desktop) fn session(
        app: &gtk::Application,
    ) -> Result<(crate::saving::tests::Scratch, Rc<Desktop>), &'static str> {
        let s = crate::saving::tests::Scratch::new()?;
        let ui = Desktop::with_root(app, Some(s.db.clone()), s.root.clone(), None);
        unlock(&ui)?;
        Ok((s, ui))
    }

    pub(in crate::desktop) fn unlock(ui: &Rc<Desktop>) -> Result<(), &'static str> {
        let path = ui.path.borrow().clone().ok_or("no path")?;
        ui.unlock(path, SecretBytes::new(b"demopass".to_vec()));
        until(|| ui.pending.borrow().is_none());
        ui.library.borrow().as_ref().map(|_| ()).ok_or("unlock failed")
    }

    pub(in crate::desktop) fn top(ui: &Desktop) -> Result<gtk::Window, &'static str> {
        ui.dialogs.borrow().last().cloned().ok_or("no dialog")
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (_s, ui) = session(app)?;
        let main = ui.window.upgrade().ok_or("no window")?;
        let shown = |win: &gtk::Window| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.has_css_class("monospace"))
                .map(|l| l.text().to_string())
                .ok_or("no password")
        };
        let toggle = |win: &gtk::Window, title: &str| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text() == title)
                .and_then(|l| l.mnemonic_widget())
                .and_downcast::<gtk::Switch>()
                .ok_or("no switch")
        };
        let lookup = |win: &gtk::Window, title: &str| {
            find::<gtk::CheckButton>(win.upcast_ref(), &|b| b.label().as_deref() == Some(title))
                .ok_or("no choice")
        };
        ui.act("generator");
        let win = top(&ui)?;
        let first = shown(&win)?;
        assert!(first.chars().count() == 20);
        press(&win, "Generate Again")?;
        assert!(shown(&win)? != first);
        find::<gtk::SpinButton>(win.upcast_ref(), &|s| s.is_mapped())
            .ok_or("no length")?
            .set_value(33.);
        assert!(shown(&win)?.chars().count() == 33);
        // The slider sets the number, and keeps out of the way of one beyond its end.
        let slider = find::<gtk::Scale>(win.upcast_ref(), &|s| s.is_mapped()).ok_or("no slider")?;
        let slide = |to: f64| slider.emit_by_name::<bool>("change-value", &[&gtk::ScrollType::Jump, &to]);
        slide(12.);
        assert!(shown(&win)?.chars().count() == 12);
        let spin = find::<gtk::SpinButton>(win.upcast_ref(), &|s| s.is_mapped()).ok_or("no length")?;
        spin.set_value(100.);
        assert!(slider.value() == 64. && shown(&win)?.chars().count() == 100);
        spin.set_value(33.);
        press(&win, "Copy")?;
        let clipboard = main.clipboard();
        assert!(clipboard.is_local() && clipboard.content().is_some());
        for kind in ["Lowercase a-z", "Uppercase A-Z", "Digits 0-9", "Symbols"] {
            toggle(&win, kind)?.set_active(false);
        }
        assert!(shown(&win)?.is_empty());
        let copy = find::<gtk::Button>(win.upcast_ref(), &|b| b.label().as_deref() == Some("Copy"));
        assert!(!copy.ok_or("no Copy")?.is_sensitive());
        toggle(&win, "Digits 0-9")?.set_active(true);
        assert!(shown(&win)?.bytes().all(|b| b.is_ascii_digit()));
        lookup(&win, "Words")?.set_active(true);
        assert!(shown(&win)?.split('-').count() >= 6);
        let value = find::<gtk::Label>(win.upcast_ref(), &|l| l.has_css_class("monospace"));
        ui.lock();
        assert!(value.is_some_and(|v| v.text().is_empty()) && !win.is_visible());
        assert!(clipboard.content().is_none());
        // Also without a database, with the choices of before, and out of the clipboard again.
        ui.act("generator");
        let win = top(&ui)?;
        assert!(shown(&win)?.split('-').count() >= 6);
        ui.settings.borrow_mut().clipboard = 1;
        press(&win, "Copy")?;
        assert!(clipboard.content().is_some());
        until(|| clipboard.content().is_none());
        press(&win, "Copy")?;
        main.close();
        assert!(clipboard.content().is_none());
        CHOICES.take();
        Ok(())
    }
}
