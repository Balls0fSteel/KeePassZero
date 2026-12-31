//! The real proxy binary over the real socket, driven by a protocol client that shares no code
//! with `kpz-browser` but the framing.
use super::server::Post;
use super::*;
use crate::desktop::passgen::tests::{find, until};
use crate::saving::tests::{Scratch, read};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey, aead::Aead};
use kpz_browser::framing;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, mpsc};

type Outcome<T> = std::result::Result<T, &'static str>;

/// The proxy, built where this test was built.
fn proxy() -> Outcome<PathBuf> {
    let exe = std::env::current_exe().map_err(|_| "no test path")?;
    let target = exe.ancestors().nth(3).ok_or("no target folder")?;
    let done = Command::new(env!("CARGO"))
        .args(["build", "--locked", "--offline", "-q", "-p", "kpz-browser"])
        .args(["--bin", "vaultbadger-proxy", "--target-dir"])
        .arg(target)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status();
    assert!(done.is_ok_and(|s| s.success()), "cannot build the proxy");
    Ok(target.join("debug/vaultbadger-proxy"))
}

fn mode(path: &Path) -> Outcome<u32> {
    let meta = fs::symlink_metadata(path).map_err(|_| "no such file")?;
    Ok(meta.permissions().mode() & 0o777)
}

/// The extension: its own keys, and a proxy it started.
struct Client {
    child: Arc<Mutex<Child>>,
    input: ChildStdin,
    output: ChildStdout,
    secret: SecretKey,
    identity: SecretKey,
    host: Option<PublicKey>,
    count: u8,
    /// The user clicked the extension.
    click: bool,
    /// What the app said without being asked.
    told: Vec<String>,
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Client {
    fn start(proxy: &Path, runtime: &Path) -> Option<Self> {
        let mut child = Command::new(proxy)
            .arg("chrome-extension://origin-ignored/")
            .env_remove("VAULTBADGER_BROWSER_SOCKET")
            .env("XDG_RUNTIME_DIR", runtime)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut client = Self {
            input: child.stdin.take()?,
            output: child.stdout.take()?,
            child: Arc::new(Mutex::new(child)),
            secret: SecretKey::from([7; 32]),
            identity: SecretKey::from([9; 32]),
            host: None,
            count: 0,
            click: false,
            told: Vec::new(),
        };
        let request = json!({
            "action": "change-public-keys",
            "publicKey": B64.encode(client.secret.public_key().as_bytes()),
            "nonce": B64.encode([1u8; 24]),
            "clientID": "test-client",
        });
        let reply = client.exchange(&request)?;
        let key: [u8; 32] = B64
            .decode(reply.get("publicKey")?.as_str()?)
            .ok()?
            .try_into()
            .ok()?;
        client.host = Some(PublicKey::from(key));
        Some(client)
    }

    fn exchange(&mut self, request: &Value) -> Option<Value> {
        framing::write_message(&mut self.input, &serde_json::to_vec(request).ok()?).ok()?;
        loop {
            let reply = self.hear()?;
            match reply.get("action").and_then(Value::as_str) {
                Some(state) if state.starts_with("database-") => self.told.push(state.to_owned()),
                _ => return Some(reply),
            }
        }
    }

    fn hear(&mut self) -> Option<Value> {
        serde_json::from_slice(&framing::read_message(&mut self.output).ok()??).ok()
    }

    /// The decrypted reply, or the plain error reply. `None`: the connection has ended.
    fn call(&mut self, action: &str, mut inner: Value) -> Option<Value> {
        let secrets = SalsaBox::new(self.host.as_ref()?, &self.secret);
        self.count += 1;
        let nonce = [self.count + 1; 24];
        inner.as_object_mut()?.insert("action".into(), json!(action));
        let plain = serde_json::to_vec(&inner).ok()?;
        let sealed = secrets.encrypt(&Nonce::from(nonce), plain.as_slice()).ok()?;
        let mut request = json!({
            "action": action,
            "message": B64.encode(sealed),
            "nonce": B64.encode(nonce),
            "clientID": "test-client",
        });
        if self.click {
            request
                .as_object_mut()?
                .insert("triggerUnlock".into(), json!("true"));
        }
        let reply = self.exchange(&request)?;
        let Some(message) = reply.get("message") else {
            return Some(reply);
        };
        let nonce: [u8; 24] = B64.decode(reply.get("nonce")?.as_str()?).ok()?.try_into().ok()?;
        let sealed = B64.decode(message.as_str()?).ok()?;
        let plain = secrets.decrypt(&Nonce::from(nonce), sealed.as_slice()).ok()?;
        serde_json::from_slice(&plain).ok()
    }

    fn associate(&mut self) -> Option<Value> {
        let inner = json!({
            "key": B64.encode(self.secret.public_key().as_bytes()),
            "idKey": B64.encode(self.identity.public_key().as_bytes()),
        });
        self.call("associate", inner)
    }

    fn logins(&mut self, url: &str) -> Option<Value> {
        let key = B64.encode(self.identity.public_key().as_bytes());
        let inner = json!({"url": url, "keys": [{"id": NAME, "key": key}]});
        self.call("get-logins", inner)
    }

    fn register_passkey(&mut self) -> Option<Value> {
        let key = B64.encode(self.identity.public_key().as_bytes());
        self.call(
            "passkeys-register",
            json!({
                "origin": "https://login.example.com", "keys": [{"id": NAME, "key": key}],
                "publicKey": {
                    "challenge": "AQIDBA",
                    "rp": {"name": "Example", "id": "example.com"},
                    "user": {"name": "Demo", "displayName": "Demo", "id": "AQID"},
                    "pubKeyCredParams": [{"type":"public-key", "alg":-7}],
                    "authenticatorSelection": {"residentKey":"required", "userVerification":"required"},
                    "timeout": 30000
                }
            }),
        )
    }
}

const NAME: &str = "Test Browser";

fn code(reply: Option<&Value>) -> Option<u64> {
    reply?.get("errorCode")?.as_u64()
}

#[test]
fn the_socket_is_private_and_has_one_owner() -> Outcome<()> {
    let io = |_| "file error";
    let folder = std::env::temp_dir().join(format!("kpz-socket-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let path = folder.join("keepasszero/kpz-b.sock");
    let program = proxy()?;
    let (tx, asked) = mpsc::channel();
    let post: Post = Arc::new(move |event| {
        let _ = tx.send(matches!(event, Event::Bind(_)));
    });
    let start = || Server::start(&path, program.clone(), true, post.clone());

    // A folder others can read is refused, and so is a file in the socket's place.
    let inner = path.parent().ok_or("no folder")?;
    fs::create_dir_all(inner).map_err(io)?;
    fs::set_permissions(inner, fs::Permissions::from_mode(0o755)).map_err(io)?;
    assert!(start().err() == Some(Refused::Failed));
    fs::set_permissions(inner, fs::Permissions::from_mode(0o700)).map_err(io)?;
    fs::write(&path, b"mine").map_err(io)?;
    assert!(start().err() == Some(Refused::Failed));
    assert!(fs::read(&path).is_ok_and(|b| b == b"mine"));
    fs::remove_file(&path).map_err(io)?;
    // The socket of a process that crashed is replaced.
    drop(std::os::unix::net::UnixListener::bind(&path).map_err(io)?);
    let server = start().map_err(|_| "cannot listen")?;
    assert!(mode(&path)? == 0o600 && mode(inner)? == 0o700);
    assert!(start().err() == Some(Refused::InUse));

    // Another program of the user gets nothing; the proxy gets as far as the vault.
    let mut other = std::os::unix::net::UnixStream::connect(&path).map_err(io)?;
    let _ = framing::write_message(&mut other, b"{}");
    assert!(!matches!(framing::read_message(&mut other), Ok(Some(_))));
    assert!(asked.try_recv().is_err());
    let mut client = Client::start(&program, &folder).ok_or("no key exchange")?;
    assert!(code(client.call("get-databasehash", json!({})).as_ref()) == Some(1));
    assert!(asked.recv_timeout(Duration::from_secs(5)) == Ok(true));

    drop(server);
    assert!(!path.exists());
    drop(start().map_err(|_| "cannot listen again")?);
    fs::remove_dir_all(&folder).map_err(io)
}

/// While every window saves or locks nobody answers `Bind`. The connection waits and stays.
#[test]
fn a_connection_waits_for_a_window_that_can_answer() -> Outcome<()> {
    let s = Scratch::new()?;
    // Kept: dropping it locks the vault.
    let opened = read(&s.db)?;
    let vault = opened.vault.clone();
    let runtime = s.db.parent().ok_or("no folder")?.join("run");
    let program = proxy()?;
    let gate = Arc::new(std::sync::Mutex::new(Gate::new(0)));
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (now, count) = (gate.clone(), asked.clone());
    let post: Post = Arc::new(move |event| {
        if let Event::Bind(reply) = event
            && count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % 4 == 3
            && let Ok(gate) = now.lock()
        {
            let (vault, gate) = (vault.clone(), gate.clone());
            let _ = reply.send(Some(Binding { vault, gate }));
        }
    });
    let _server = Server::start(
        &runtime.join("keepasszero/kpz-b.sock"),
        program.clone(),
        true,
        post,
    )
    .map_err(|_| "cannot listen")?;
    let looks = || asked.load(std::sync::atomic::Ordering::SeqCst);
    let mut client = Client::start(&program, &runtime).ok_or("a new connection was cut")?;
    assert!(looks() == 4);
    let mut answered = || {
        let reply = client.call("get-databasehash", json!({}));
        reply.is_some_and(|r| r.get("hash").is_some())
    };
    assert!(answered());
    let old = std::mem::replace(&mut *gate.lock().map_err(|_| "poisoned")?, Gate::new(0));
    old.retire();
    assert!(answered() && looks() == 8);
    Ok(())
}

/// One connection through lock and unlock (D47): it is refused, not cut, only a click asks for
/// the window, and every browser hears of a change once.
#[test]
fn a_connection_outlives_a_lock() -> Outcome<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let s = Scratch::new()?;
    let opened = read(&s.db)?;
    let vault = opened.vault.clone();
    let runtime = s.db.parent().ok_or("no folder")?.join("run");
    let program = proxy()?;
    let gate = Arc::new(std::sync::Mutex::new(None::<Arc<Gate>>));
    let clicks = Arc::new(AtomicUsize::new(0));
    let (now, count) = (gate.clone(), clicks.clone());
    let post: Post = Arc::new(move |event| match event {
        Event::Bind(reply) => {
            let gate = now.lock().ok().and_then(|g| g.clone());
            let vault = vault.clone();
            let _ = reply.send(gate.map(|gate| Binding { vault, gate }));
        }
        Event::Unlock => {
            count.fetch_add(1, Ordering::SeqCst);
        }
        Event::Question(_) | Event::Register(_) | Event::Lock(_) => {}
    });
    let path = runtime.join("keepasszero/kpz-b.sock");
    let server = Server::start(&path, program.clone(), false, post).map_err(|_| "cannot listen")?;
    let mut client = Client::start(&program, &runtime).ok_or("cut while locked")?;
    let mut silent = Client::start(&program, &runtime).ok_or("cut while locked")?;
    let set = |to: Option<Arc<Gate>>| {
        let open = to.is_some();
        if let Ok(mut gate) = gate.lock()
            && let Some(old) = std::mem::replace(&mut *gate, to)
        {
            old.retire();
        }
        server.set_open(open);
    };
    // Locked: nothing but the refusal, and only a click asks for the window.
    for action in ["get-databasehash", "generate-password", "get-database-groups"] {
        assert!(code(client.call(action, json!({})).as_ref()) == Some(1));
    }
    assert!(code(client.associate().as_ref()) == Some(1));
    assert!(clicks.load(Ordering::SeqCst) == 0);
    client.click = true;
    assert!(code(client.call("get-databasehash", json!({})).as_ref()) == Some(1));
    client.click = false;
    assert!(clicks.load(Ordering::SeqCst) == 1);
    for _ in 0..2 {
        set(Some(Gate::new(0)));
        let heard = silent.hear().ok_or("cut")?;
        assert!(heard == json!({"action": "database-unlocked"}));
        let reply = client.call("get-databasehash", json!({})).ok_or("cut")?;
        assert!(reply.get("hash").is_some());
        set(None);
        let heard = silent.hear().ok_or("cut")?;
        assert!(heard == json!({"action": "database-locked"}));
        assert!(code(client.call("get-databasehash", json!({})).as_ref()) == Some(1));
    }
    // More browsers than there is room for: the one that was silent longest goes.
    drop(silent);
    let mut more = Vec::new();
    for _ in 0..8 {
        more.push(Client::start(&program, &runtime).ok_or("refused when full")?);
        assert!(code(client.call("get-databasehash", json!({})).as_ref()) == Some(1));
    }
    assert!(more.first_mut().is_some_and(|c| c.hear().is_none()));
    assert!(
        more.last_mut()
            .is_some_and(|c| code(c.call("x", json!({})).as_ref()).is_some())
    );
    let changes = ["database-unlocked", "database-locked"];
    assert!(
        client
            .told
            .iter()
            .zip(changes.iter().cycle())
            .all(|(a, b)| a == b)
    );
    assert!(client.told.len() >= 3);
    Ok(())
}

/// A process with an open database gets the socket from one that has none, and only then.
#[test]
fn a_process_that_waits_with_an_open_database_is_seen() -> Outcome<()> {
    let folder = std::env::temp_dir().join(format!("kpz-turn-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let path = folder.join("kpz-b.sock");
    assert!(!server::waiting(&path), "no folder yet");
    fs::create_dir_all(&folder).map_err(|_| "file error")?;
    assert!(!server::waiting(&path));
    let first = server::wait_for_turn(&path).ok_or("no mark")?;
    let second = server::wait_for_turn(&path).ok_or("no second mark")?;
    drop(first);
    assert!(server::waiting(&path));
    drop(second);
    assert!(!server::waiting(&path));
    fs::remove_dir_all(&folder).map_err(|_| "file error")
}

/// What the browser changed is saved, and a pairing revoked, although the file changed since.
#[test]
fn browser_changes_and_revoking_merge_with_a_changed_file() -> Outcome<()> {
    use crate::saving::tests::beside_another_writer;
    let s = Scratch::new()?;
    let reader = read(&s.db)?;
    let runtime = s.db.parent().ok_or("no folder")?.join("run");
    let program = proxy()?;
    let vault = reader.vault.clone();
    let gate = Gate::new(0);
    let window = gate.clone();
    let post: Post = Arc::new(move |event| match event {
        Event::Bind(reply) => {
            let (vault, gate) = (vault.clone(), gate.clone());
            let _ = reply.send(Some(Binding { vault, gate }));
        }
        Event::Question(q) => {
            let _ = q.reply.send(Answer::Pair(NAME.into()));
        }
        Event::Register(_) | Event::Lock(_) | Event::Unlock => {}
    });
    let server = Server::start(
        &runtime.join("keepasszero/kpz-b.sock"),
        program.clone(),
        true,
        post,
    )
    .map_err(|_| "cannot listen")?;
    let mut client = Client::start(&program, &runtime).ok_or("no connection")?;
    assert!(client.associate().is_some_and(|r| r.get("id").is_some()));
    // The gate shuts with the reply, before the window that has to lock has done anything.
    assert!(window.is_open());
    let _ = client.call("lock-database", json!({ "action": "lock-database" }));
    assert!(!window.is_open());
    drop((client, server));
    let paired = |r: &Reader| r.vault.browser_associations() == Ok(vec![NAME.to_owned()]);
    let saved = beside_another_writer(&s, &reader, Change::Browser { revoke: None })?;
    assert!(paired(&saved.reader) && paired(&read(&s.db)?));
    let revoke = || Change::Browser {
        revoke: Some(NAME.into()),
    };
    let saved = beside_another_writer(&s, &saved.reader, revoke())?;
    let gone = |r: &Reader| r.vault.browser_associations() == Ok(Vec::new());
    assert!(gone(&saved.reader) && gone(&read(&s.db)?));
    assert!(matches!(
        s.write(&saved.reader, revoke())?.commit(),
        Err(Failure::Retry(_))
    ));
    Ok(())
}

/// Run the picker against the open test vault, including real password verification.
fn passkey_dialogs(ui: &Rc<Desktop>) -> Outcome<()> {
    use kpz_ffi::{BrowserPasskeyRequest, BrowserVerification};
    let gate = ui.answering().ok_or("no vault")?.link.gate.clone();
    let prompt = |verification, suggested_index: Option<u32>| {
        let (reply, answer) = mpsc::channel();
        let waiting = Arc::new(());
        ui.question(Question {
            gate: gate.clone(),
            asked_by: "Test proxy".into(),
            ask: Ask::Passkey(BrowserPasskeyRequest {
                create_for: suggested_index.map(|_| "Website account".into()),
                suggested_index,
                origin: "https://login.shop.example".into(),
                rp_id: "shop.example".into(),
                association: NAME.into(),
                accounts: if suggested_index.is_some() {
                    vec!["New entry in “Browser Passwords”".into(), "Saved login".into()]
                } else {
                    vec!["First".into(), "Second".into()]
                },
                verification,
                timeout_ms: 60_000,
            }),
            reply,
            waiting: Arc::downgrade(&waiting),
        });
        (waiting, answer)
    };
    let dialog = || ui.dialogs.borrow().last().cloned().ok_or("no dialog");
    let sign_in = |win: &gtk::Window| {
        find::<gtk::Button>(win.upcast_ref(), &|b| b.label().as_deref() == Some("Sign In"))
            .ok_or("no sign-in button")
    };
    let select = |win: &gtk::Window| -> Outcome<()> {
        find::<gtk::DropDown>(win.upcast_ref(), &|_| true)
            .ok_or("no accounts")?
            .set_selected(1);
        Ok(())
    };
    // Both suggestions can be overridden. An existing login can be chosen even
    // when the website uses a different name, and a new entry is always possible.
    for (suggested, chosen) in [(0, 1), (1, 0)] {
        let (_waiting, answer) = prompt(BrowserVerification::Discouraged, Some(suggested));
        let win = dialog()?;
        let target = find::<gtk::DropDown>(win.upcast_ref(), &|_| true).ok_or("no targets")?;
        assert!(target.selected() == suggested);
        assert!(find::<gtk::Label>(win.upcast_ref(), &|l| l.text() == "Website account").is_some());
        target.set_selected(chosen);
        find::<gtk::Button>(win.upcast_ref(), &|b| {
            b.label().as_deref() == Some("Create Passkey")
        })
        .ok_or("no create button")?
        .emit_clicked();
        assert!(matches!(answer.try_recv(), Ok(Answer::Passkey(c)) if c.index == chosen && !c.verified));
    }

    let (waiting, answer) = prompt(BrowserVerification::Required, None);
    let win = dialog()?;
    for text in [
        "https://login.shop.example",
        "Passkey for: shop.example",
        "Test proxy",
        NAME,
    ] {
        assert!(find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains(text)).is_some());
    }
    assert!(
        find::<gtk::Button>(win.upcast_ref(), &|b| b.label().as_deref()
            == Some("Allow Until Locked"))
        .is_none()
    );
    let sign = sign_in(&win)?;
    let entry = find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).ok_or("no password")?;
    sign.emit_clicked();
    select(&win)?;
    sign.emit_clicked();
    assert!(win.is_visible() && answer.try_recv().is_err());
    entry.set_text("wrong");
    sign.emit_clicked();
    until(|| sign.is_sensitive());
    assert!(entry.text().is_empty() && answer.try_recv().is_err());
    entry.set_text("demopass");
    sign.emit_clicked();
    until(|| !win.is_visible());
    assert!(matches!(answer.try_recv(), Ok(Answer::Passkey(c)) if c.index == 1 && c.verified));
    drop(waiting);

    let (_waiting, answer) = prompt(BrowserVerification::Preferred, None);
    let win = dialog()?;
    select(&win)?;
    let sign = sign_in(&win)?;
    let entry = find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).ok_or("no password")?;
    entry.set_text("wrong");
    sign.emit_clicked();
    until(|| sign.is_sensitive());
    assert!(win.is_visible() && answer.try_recv().is_err());
    sign.emit_clicked();
    assert!(matches!(answer.try_recv(), Ok(Answer::Passkey(c)) if c.index == 1 && !c.verified));

    let (waiting, answer) = prompt(BrowserVerification::Discouraged, None);
    let win = dialog()?;
    assert!(find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).is_none());
    drop(waiting);
    until(|| !win.is_visible());
    assert!(answer.try_recv().is_err());

    // Locking or saving while verification runs must invalidate even a correct password.
    let (_waiting, answer) = prompt(BrowserVerification::Required, None);
    let win = dialog()?;
    select(&win)?;
    find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true)
        .ok_or("no password")?
        .set_text("demopass");
    sign_in(&win)?.emit_clicked();
    gate.pause();
    until(|| !win.is_visible());
    assert!(answer.try_recv().is_err());
    gate.resume();
    Ok(())
}

/// Everything from turning it on to turning it off, in real windows.
pub fn exercise(app: &gtk::Application) -> Outcome<()> {
    let io = |_| "file error";
    let s = Scratch::new()?;
    let base = s.db.parent().ok_or("no folder")?.to_owned();
    let runtime = base.join("run");
    fs::DirBuilder::new().mode(0o700).create(&runtime).map_err(io)?;
    let places = Places {
        shipped: proxy()?,
        proxy: base.join("data/keepasszero/keepasszero-proxy"),
        config: base.join("config"),
        home: base.clone(),
        socket: Some(runtime.join("keepasszero/kpz-b.sock")),
    };
    fs::create_dir_all(base.join(".mozilla")).map_err(io)?;
    fs::create_dir_all(base.join("config/chromium/NativeMessagingHosts")).map_err(io)?;
    let chromium = places.manifest(manifest::Browser::Chromium);
    let firefox = places.manifest(manifest::Browser::Firefox);
    fs::write(&chromium, br#"{"path":"/other/program"}"#).map_err(io)?;
    HUB.with_borrow_mut(|h| h.places = Some(places.clone()));
    let socket = places.socket.clone().ok_or("no socket")?;

    let config = base.join("settings/settings.json");
    let ui = Desktop::with_root(app, Some(s.db.clone()), s.root.join("r"), Some(config.clone()));
    let win = ui.window.upgrade().ok_or("no window")?;
    let unlock = || {
        ui.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
        until(|| ui.library.borrow().is_some());
    };
    unlock();
    let dialog = || ui.dialogs.borrow().last().cloned().ok_or("no dialog");
    let press = |text: &str| -> Outcome<()> {
        find::<gtk::Button>(dialog()?.upcast_ref(), &|b| b.label().as_deref() == Some(text))
            .ok_or("no button")?
            .emit_clicked();
        Ok(())
    };
    let shows = |text: &str| {
        dialog().is_ok_and(|d| find::<gtk::Label>(d.upcast_ref(), &|l| l.text().contains(text)).is_some())
    };
    let toggle = |on: bool| -> Outcome<()> {
        win.lookup_action("browser").ok_or("no action")?.activate(None);
        let switch = find::<gtk::Switch>(dialog()?.upcast_ref(), &|_| true).ok_or("no switch")?;
        assert!(switch.is_active() != on);
        switch.set_active(on);
        until(|| {
            shows(if on {
                "On. Browsers reach"
            } else {
                "Off. No browser"
            })
        });
        ui.close_dialog(&dialog()?);
        Ok(())
    };

    let id = ui
        .library
        .borrow()
        .as_ref()
        .and_then(|l| Some(l.reader.entries.first()?.id.clone()))
        .ok_or("no entry")?;
    let site = kpz_ffi::EntryEdit::SetField {
        name: "URL".into(),
        value: kpz_ffi::SecretString::new("https://shop.example".into()),
        protect: None,
    };
    ui.change(Change::Edit(id, vec![site]));
    until(|| !ui.busy.get());

    // Off by default: nothing listens and nothing is written.
    assert!(!socket.exists() && !firefox.exists() && !places.proxy.exists());
    toggle(true)?;
    passkey_dialogs(&ui)?;
    assert!(mode(&socket)? == 0o600 && Settings::load(Some(config.clone())).browser);
    assert!(places.registration(manifest::Browser::Firefox) == Registration::Ours);
    assert!(fs::read(&chromium).is_ok_and(|b| b == br#"{"path":"/other/program"}"#));

    // The browser works on its own thread while this one shows the questions.
    let connect = || {
        let (proxy, runtime) = (places.proxy.clone(), runtime.clone());
        let job = std::thread::spawn(move || Client::start(&proxy, &runtime));
        until(|| job.is_finished());
        job.join().ok().flatten().ok_or("no connection")
    };
    type Call = Box<dyn FnOnce(&mut Client) -> Option<Value> + Send>;
    let during = |mut client: Client, call: Call, answer: &dyn Fn() -> Outcome<()>| {
        let job = std::thread::spawn(move || {
            let reply = call(&mut client);
            (client, reply)
        });
        until(|| !ui.dialogs.borrow().is_empty());
        answer()?;
        until(|| job.is_finished());
        job.join().map_err(|_| "client failed")
    };

    let pair = || -> Call { Box::new(Client::associate) };
    let (client, reply) = during(connect()?, pair(), &|| {
        assert!(shows("wants to connect"));
        press("Deny")
    })?;
    assert!(code(reply.as_ref()) == Some(5) && ui.dialogs.borrow().is_empty());
    let (client, reply) = during(client, pair(), &|| {
        find::<gtk::Entry>(dialog()?.upcast_ref(), &|_| true)
            .ok_or("no name")?
            .set_text(NAME);
        press("Pair")
    })?;
    assert!(reply.is_some_and(|r| r.get("id") == Some(&json!(NAME))));

    // The next request comes before the pairing is saved, on the same connection.
    let url = "https://shop.example/login";
    let fill = |url: &str| -> Call {
        let url = url.to_owned();
        Box::new(move |c| c.logins(&url))
    };
    let (client, reply) = during(client, fill(url), &|| {
        assert!(shows("fill saved logins for"));
        press("Allow Once")
    })?;
    let first = reply
        .as_ref()
        .and_then(|r| r.get("entries")?.get(0)?.get("password"));
    assert!(first == Some(&json!("hunter2")));
    until(|| {
        ui.library
            .borrow()
            .as_ref()
            .is_some_and(|l| !l.link.dirty(&l.reader.vault))
            && !ui.busy.get()
    });
    assert!(read(&s.db)?.vault.browser_associations() == Ok(vec![NAME.to_owned()]));

    // Registration is an explicit choice, and a successful response means the
    // credential is already in a freshly reopened file, even before the next tick.
    let register = || -> Call { Box::new(Client::register_passkey) };
    let keys = || {
        read(&s.db)?
            .vault
            .passkeys("example.com".into())
            .map_err(|_| "passkeys")
    };
    // A read-only file should not prompt for the master password.
    let mode_before = mode(&s.db)?;
    fs::set_permissions(&s.db, fs::Permissions::from_mode(0o400)).map_err(io)?;
    let blocked = std::thread::spawn(move || {
        let mut client = client;
        let reply = client.register_passkey();
        (client, reply)
    });
    until(|| blocked.is_finished() || !ui.dialogs.borrow().is_empty());
    assert!(ui.dialogs.borrow().is_empty());
    let (client, reply) = blocked.join().map_err(|_| "read-only client")?;
    fs::set_permissions(&s.db, fs::Permissions::from_mode(mode_before)).map_err(io)?;
    assert!(reply.is_some_and(|r| r.pointer("/response/errorCode").is_some_and(Value::is_string)));
    assert!(keys()?.is_empty());
    let (client, reply) = during(client, register(), &|| {
        assert!(shows("Create a passkey for https://login.example.com?"));
        assert!(shows("Passkey for: example.com") && shows("new entry") && shows(NAME) && shows("Demo"));
        assert!(find::<gtk::DropDown>(dialog()?.upcast_ref(), &|_| true).is_none());
        assert!(press("Sign In").is_err() && press("Allow Until Locked").is_err());
        press("Deny")
    })?;
    assert!(reply.is_some_and(|r| r.pointer("/response/errorCode").is_some_and(Value::is_string)));
    assert!(keys()?.is_empty());
    // The proxy exits while the user is still deciding. Discard its prompt
    // without waiting for the entire website deadline.
    let transient = connect()?;
    let proxy = transient.child.clone();
    let (_, reply) = during(transient, register(), &|| {
        proxy
            .lock()
            .map_err(|_| "proxy")?
            .kill()
            .map_err(|_| "stop proxy")
    })?;
    assert!(reply.is_none());
    until(|| ui.dialogs.borrow().is_empty());
    assert!(keys()?.is_empty());

    // With a matching login the website account is still shown separately, and
    // the proposed destination is the existing login. Saving must preserve it.
    let group = read(&s.db)?.vault.info().map_err(|_| "no root")?.root_group_id;
    let field = |name: &str, value: &str| kpz_ffi::EntryEdit::SetField {
        name: name.into(),
        value: kpz_ffi::SecretString::new(value.into()),
        protect: None,
    };
    ui.change(Change::Fields(
        Target::New(group.clone()),
        vec![
            field("Title", "Test login"),
            field("URL", "https://login.example.com/"),
            field("UserName", "Demo"),
            field("Password", "pencil"),
        ],
    ));
    until(|| !ui.busy.get());
    let before = read(&s.db)?;
    let login = before
        .entries
        .iter()
        .find(|e| e.title.as_deref() == Some("Test login"))
        .ok_or("no login")?
        .id
        .clone();
    let history = before
        .vault
        .entry_history(login.clone())
        .map_err(|_| "no history")?
        .len();
    let approve = || {
        assert!(shows("Save to") && shows("Demo"));
        let target = find::<gtk::DropDown>(dialog()?.upcast_ref(), &|_| true).ok_or("no targets")?;
        assert!(target.selected() == 1);
        press("Create Passkey")?;
        assert!(shows("A master password is required"));
        find::<gtk::PasswordEntry>(dialog()?.upcast_ref(), &|_| true)
            .ok_or("no password")?
            .set_text("demopass");
        press("Create Passkey")
    };
    // Saving refuses a non-private recovery directory. The refused registration
    // must not be in the live vault either, or a later ordinary save could leak it.
    fs::set_permissions(&ui.root, fs::Permissions::from_mode(0o710)).map_err(io)?;
    let (client, reply) = during(client, register(), &approve)?;
    fs::set_permissions(&ui.root, fs::Permissions::from_mode(0o700)).map_err(io)?;
    assert!(reply.is_some_and(|r| r.pointer("/response/errorCode").is_some_and(Value::is_string)));
    assert!(keys()?.is_empty());
    assert!(ui.answering().is_some_and(|lib| {
        lib.reader
            .vault
            .passkeys("example.com".into())
            .is_ok_and(|keys| keys.is_empty())
    }));
    // An unrelated entry arrives on disk while the prompt is open. The merge
    // must keep both that entry and the passkey on the selected login.
    let (client, reply) = during(client, register(), &|| {
        let outside = Change::Fields(Target::New(group.clone()), vec![field("Title", "Outside edit")]);
        s.write(&before, outside)?.commit().map_err(|_| "outside save")?;
        approve()
    })?;
    let reply = reply.ok_or("registration failed")?;
    assert!(
        reply.get("success") == Some(&json!("true"))
            && reply
                .pointer("/response/response/attestationObject")
                .is_some_and(Value::is_string)
    );
    let registered = keys()?;
    let [saved] = registered.as_slice() else {
        return Err("wrong number of passkeys");
    };
    assert!(saved.user_name == "Demo" && saved.user_handle == [1, 2, 3]);
    assert!(saved.entry_id == login);
    let after = read(&s.db)?;
    assert!(after.entries.len() == before.entries.len() + 1);
    assert!(
        after
            .entries
            .iter()
            .any(|e| e.title.as_deref() == Some("Outside edit"))
    );
    assert!(
        after
            .vault
            .reveal(login.clone(), "Password".into())
            .is_ok_and(|v| v == b"pencil")
    );
    assert!(after.vault.entry_history(login).is_ok_and(|h| h.len() > history));
    let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&saved.credential_id);
    assert!(
        reply.pointer("/response/id") == Some(&json!(id))
            && reply.pointer("/response/rawId") == Some(&json!(id))
    );
    let get: Call = Box::new(|c| {
        let key = B64.encode(c.identity.public_key().as_bytes());
        let inner = json!({
            "origin": "https://login.example.com", "keys": [{"id": NAME, "key": key}],
            "publicKey": {"rpId":"example.com", "challenge":"BAUGBw", "userVerification":"discouraged"}
        });
        c.call("passkeys-get", inner)
    });
    let (client, reply) = during(client, get, &|| press("Sign In"))?;
    assert!(reply.is_some_and(|r| {
        r.pointer("/response/id") == Some(&json!(id))
            && r.pointer("/response/response/signature")
                .is_some_and(Value::is_string)
    }));

    // The save replaced the vault, and the same connection goes on with the new one. Denied,
    // and closing the window counts as a refusal too.
    let (client, reply) = during(client, fill(url), &|| press("Deny"))?;
    assert!(code(reply.as_ref()) == Some(15));
    let (client, reply) = during(client, fill(url), &|| {
        ui.close_dialog(&dialog()?);
        Ok(())
    })?;
    assert!(code(reply.as_ref()) == Some(15));

    // A login that was just saved is in the file even when the app locks at once.
    let save: Call = Box::new(|c| {
        let key = B64.encode(c.identity.public_key().as_bytes());
        c.call("test-associate", json!({"id": NAME, "key": key}))?;
        let inner = json!({"url": "https://new.example/", "id": NAME, "login": "me", "password": "made-up"});
        c.call("set-login", inner)
    });
    let (client, reply) = during(client, save, &|| press("Allow Once"))?;
    assert!(reply.is_some_and(|r| r.get("success") == Some(&json!("true"))));
    ui.lock();
    assert!(ui.library.borrow().is_none() && socket.exists() && listening());
    until(|| {
        ui.notice
            .upgrade()
            .is_some_and(|n| n.text() == "Saved and verified")
    });
    let disk = read(&s.db)?;
    assert!(
        disk.entries
            .iter()
            .any(|e| e.title.as_deref() == Some("new.example"))
    );
    drop(disk);
    // The connection stays, hears that nothing is open, and goes on after the next unlock.
    let ask = |mut client: Client, call: Call| {
        let job = std::thread::spawn(move || {
            let reply = call(&mut client);
            (client, reply)
        });
        until(|| job.is_finished());
        job.join().map_err(|_| "client failed")
    };
    let (client, reply) = ask(client, fill(url))?;
    assert!(code(reply.as_ref()) == Some(1) && ui.dialogs.borrow().is_empty());
    let late = connect()?;
    drop(late);
    // Another process has an open database and waits: this one gives the socket up, and takes
    // it again once the other is gone. That cuts the connection.
    unlock();
    let (client, reply) = during(client, fill(url), &|| press("Allow Once"))?;
    assert!(reply.is_some_and(|r| r.get("entries").is_some()));
    let other = server::wait_for_turn(&socket).ok_or("no mark")?;
    update();
    assert!(listening(), "an open database keeps the socket");
    ui.lock();
    assert!(!listening() && !socket.exists());
    drop((client, other));
    until(listening);

    // Locking while the question is open takes it away and answers no.
    unlock();
    let (_, reply) = during(connect()?, fill(url), &|| {
        ui.lock();
        Ok(())
    })?;
    assert!(ui.dialogs.borrow().is_empty());
    assert!(reply.is_none_or(|r| r.get("error").is_some()));

    // A revoked pairing leaves the file; turning it off leaves only the other program's file.
    unlock();
    win.lookup_action("browser").ok_or("no action")?.activate(None);
    assert!(shows(NAME) && shows("cannot reach VaultBadger"));
    ui.commit(
        Change::Browser {
            revoke: Some(NAME.into()),
        },
        |_, done| assert!(done.is_ok()),
    );
    until(|| !ui.busy.get());
    ui.close_dialog(&dialog()?);
    assert!(read(&s.db)?.vault.browser_associations() == Ok(Vec::new()));
    toggle(false)?;
    assert!(!listening() && !socket.exists() && !firefox.exists() && !places.proxy.exists());
    assert!(fs::read(&chromium).is_ok_and(|b| b == br#"{"path":"/other/program"}"#));
    assert!(!Settings::load(Some(config)).browser);
    win.close();
    HUB.with_borrow_mut(|h| h.places = None);
    Ok(())
}
