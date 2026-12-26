//! The hardware key choice of the unlock form.
use super::*;

impl Desktop {
    /// The slot of the hardware key chosen for this database.
    pub(super) fn slot(&self, path: &std::path::Path) -> Option<u8> {
        match self.slot.borrow().as_ref() {
            Some((chosen, slot)) if chosen == path => *slot,
            _ => self.settings.borrow().key_slot(path),
        }
    }

    pub(super) fn hardware_key(self: &Rc<Self>, path: &std::path::Path) -> gtk::Box {
        const SLOTS: [u8; 2] = [2, 1];
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let slot = self.slot(path);
        let on = gtk::CheckButton::with_label("Hardware key");
        on.set_active(slot.is_some());
        on.set_hexpand(true);
        on.set_tooltip_text(Some("Unlock with a YubiKey"));
        let list = gtk::DropDown::from_strings(&["Slot 2 (usual)", "Slot 1"]);
        list.set_tooltip_text(Some("The slot with the HMAC-SHA1 secret"));
        list.set_selected(u32::from(slot == Some(1)));
        list.set_visible(slot.is_some());
        let weak = Rc::downgrade(self);
        let path = path.to_owned();
        let choose = move |on: bool, index: u32| {
            if let Some(ui) = weak.upgrade() {
                let slot = SLOTS.get(index as usize).copied().filter(|_| on);
                ui.slot.replace(Some((path.clone(), slot)));
            }
        };
        let (other, then) = (list.downgrade(), choose.clone());
        on.connect_toggled(move |b| {
            if let Some(list) = other.upgrade() {
                list.set_visible(b.is_active());
                then(b.is_active(), list.selected());
            }
        });
        list.connect_selected_notify(move |l| choose(l.is_visible(), l.selected()));
        row.append(&on);
        row.append(&list);
        row
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::passgen::tests::{find, press, until};
    use super::*;
    use crate::hwkey::fake::{self, Plug};
    use crate::saving::Change;
    use crate::saving::tests::Scratch;
    use std::sync::atomic::Ordering;

    /// Remove the key, add one, and keep it with a new password, all in the form.
    fn change_master_key(
        ui: &Rc<Desktop>,
        db: &std::path::Path,
        plug: &Arc<Plug>,
        config: &std::path::Path,
    ) -> Result<(), &'static str> {
        use super::newdb::tests::{all, click, entry, front, shows};
        let opens = |password: &str, slot: Option<u8>| {
            crate::reader::Reader::open_keyed(
                db,
                None,
                SecretBytes::new(password.as_bytes().to_vec()),
                slot.and_then(|slot| YubiKeyOtp::new(plug.clone(), slot).ok()),
                Arc::new(CancelToken::new()),
            )
            .is_ok()
        };
        let change = |choice: u32, password: &str| -> Result<gtk::Window, &'static str> {
            ui.change_key();
            let win = front(ui)?;
            for name in ["New master password", "Repeat the password"] {
                entry(&win, name)?.set_text(password);
            }
            all::<gtk::DropDown>(&win)
                .pop()
                .ok_or("no hardware choice")?
                .set_selected(choice);
            click(&win, "Change")?;
            Ok(win)
        };
        let done = || until(|| ui.dialogs.borrow().is_empty() && !ui.busy.get());
        assert!(opens("demopass", Some(2)) && !opens("demopass", None));
        change(3, "no key")?;
        done();
        assert!(opens("no key", None) && !opens("no key", Some(2)));
        assert!(Settings::load(Some(config.into())).key_slot(db).is_none());

        // Without a key nothing changes and the form stays.
        plug.unplugged.store(true, Ordering::SeqCst);
        let win = change(1, "with key")?;
        until(|| shows(&win, "YubiKey, slot 2") && !ui.busy.get() && win.is_sensitive());
        assert!(shows(&win, "Plug") && opens("no key", None));
        plug.unplugged.store(false, Ordering::SeqCst);
        click(&win, "Change")?;
        done();
        assert!(opens("with key", Some(2)) && !opens("with key", None));
        assert!(Settings::load(Some(config.into())).key_slot(db) == Some(2));

        // Another key in the place of the current one is not taken for it.
        plug.swap(true);
        let win = change(0, "demopass")?;
        until(|| shows(&win, "This is not the hardware key") && !ui.busy.get());
        plug.swap(false);
        // The first report after a swap fails.
        opens("with key", Some(2));
        assert!(opens("with key", Some(2)));
        click(&win, "Change")?;
        done();
        assert!(opens("demopass", Some(2)) && !opens("with key", Some(2)));
        Ok(())
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let plug = Plug::new(false);
        fake::protect(&s.db, plug.clone())?;
        hwkey::TEST.set(Some(plug.clone()));
        let config = s.root.join("settings.json");
        let ui = Desktop::with_root(app, Some(s.db.clone()), s.root.join("r"), Some(config.clone()));
        let win = ui.window.upgrade().ok_or("no window")?;
        let shows = |text: &str| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.is_visible() && l.text().contains(text)).is_some()
        };
        let unlock = || {
            ui.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
            until(|| ui.pending.borrow().is_none());
        };
        let choice = || {
            find::<gtk::CheckButton>(win.upcast_ref(), &|b| {
                b.label().as_deref() == Some("Hardware key")
            })
            .ok_or("no choice")
        };
        let slots = || find::<gtk::DropDown>(win.upcast_ref(), &|_| true).ok_or("no slots");

        // Not chosen: the password alone does not open it.
        assert!(!choice()?.is_active() && !slots()?.is_visible());
        unlock();
        assert!(ui.library.borrow().is_none() && shows("Wrong password"));
        choice()?.set_active(true);
        assert!(slots()?.is_visible() && slots()?.selected() == 0);
        slots()?.set_selected(1);
        unlock();
        assert!(ui.library.borrow().is_none() && shows("its slot"));
        slots()?.set_selected(0);
        plug.unplugged.store(true, Ordering::SeqCst);
        unlock();
        assert!(ui.library.borrow().is_none() && shows("YubiKey"));
        plug.unplugged.store(false, Ordering::SeqCst);

        // Cancel ends the wait for a touch.
        let waiting = Plug::new(true);
        hwkey::TEST.set(Some(waiting.clone()));
        ui.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
        assert!(shows(hwkey::TOUCH));
        until(|| waiting.calls.load(Ordering::SeqCst) > 12);
        press(win.upcast_ref(), "Cancel Unlock").or_else(|_| {
            ui.lock();
            Ok::<_, &str>(())
        })?;
        assert!(ui.pending.borrow().is_none() && ui.device.borrow().is_none() && !shows(hwkey::TOUCH));
        let calls = || waiting.calls.load(Ordering::SeqCst);
        let mut last = (calls(), Instant::now());
        // The worker stops asking.
        while last.1.elapsed() < Duration::from_millis(300) {
            std::thread::sleep(Duration::from_millis(20));
            if calls() != last.0 {
                last = (calls(), Instant::now());
            }
            assert!(calls() < 200);
        }

        // The right key, and the choice is remembered.
        hwkey::TEST.set(Some(plug.clone()));
        unlock();
        let lib = ui.library.borrow().clone().ok_or("not unlocked")?;
        assert!(Settings::load(Some(config.clone())).key_slot(&s.db) == Some(2));
        let master = win.lookup_action("master-key").ok_or("no action")?;
        assert!(master.is_enabled());
        let id = lib.row().ok_or("no entry")?.id;
        drop(lib);
        change_master_key(&ui, &s.db, &plug, &config)?;

        // A save without the key leaves the change to be tried again.
        let count = || crate::saving::tests::count(&s.root.join("r"));
        let before = std::fs::read(&s.db).map_err(|_| "no file")?;
        plug.unplugged.store(true, Ordering::SeqCst);
        ui.change(Change::Duplicate(id.clone()));
        until(|| !ui.busy.get());
        assert!(ui.library.borrow().is_some() && shows("YubiKey"));
        assert!(std::fs::read(&s.db).map_err(|_| "no file")? == before);
        let copies = count();
        // The same with a lock while it runs: the change goes to Recover.
        ui.change(Change::Duplicate(id.clone()));
        ui.lock();
        until(|| !ui.busy.get());
        assert!(count() == copies + 1 && shows("Encrypted draft kept"));
        plug.unplugged.store(false, Ordering::SeqCst);

        assert!(choice()?.is_active());
        unlock();
        ui.change(Change::Duplicate(id));
        until(|| !ui.busy.get());
        assert!(shows("Saved and verified"));
        assert!(std::fs::read(&s.db).map_err(|_| "no file")? != before);
        let lib = ui.library.borrow().clone().ok_or("locked")?;
        assert!(lib.reader.entries.len() == 2);
        drop(lib);
        ui.lock();

        // Opened without the key once more: forgotten.
        choice()?.set_active(false);
        std::fs::copy(crate::reader::tests::fixture(crate::reader::tests::FAST), &s.db)
            .map_err(|_| "copy")?;
        unlock();
        assert!(ui.library.borrow().is_some());
        assert!(Settings::load(Some(config)).key_slot(&s.db).is_none());
        hwkey::TEST.set(None);
        win.close();
        Ok(())
    }
}
