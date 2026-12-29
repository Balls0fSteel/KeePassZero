//! How the windows look: the style sheet, the colours for the theme in use, and the small
//! parts that every window is made of.
use super::glyphs::Glyph;
use super::*;
use kpz_ffi::desktop::looks::{CharKind, runs};
use kpz_ffi::desktop::passgen as strength;
use kpz_ffi::{EntryBadge, StrengthEstimate, StrengthRating, entry_badge};
use std::collections::BTreeMap;
use std::fmt::Write;

const APP_ICON: &[u8] =
    include_bytes!("../../../../apple/App-macOS/Assets.xcassets/AppIcon.appiconset/Vault-128x128-2x.png");
/// Sizes and spacing, right with every theme.
const STYLE: &str = include_str!("style.css");
/// Flat buttons and fields in place of those of GTK's own theme. The theme somebody chose, and
/// high contrast, keep their own.
const SKIN: &str = include_str!("skin.css");
/// How much of the height of a screen a window may take.
const SCREEN_PART: i32 = 86;
const KEY_ICON: &str = "dialog-password-symbolic";

thread_local! {
    static COLOURS: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    /// The desktop asks for higher contrast.
    static CONTRAST: Cell<bool> = const { Cell::new(false) };
    /// The accent colour of the desktop, when it says one.
    static ACCENT: Cell<Option<(f64, f64, f64)>> = const { Cell::new(None) };
}

/// Load the style sheets, once for all windows.
pub(super) fn install(display: &gdk::Display) {
    if COLOURS.with_borrow(Option::is_some) {
        return;
    }
    let add = |css: &str, order: u32| {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(css);
        gtk::style_context_add_provider_for_display(
            display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + order,
        );
        provider
    };
    if own_theme() {
        add(SKIN, 0);
    }
    add(STYLE, 1);
    COLOURS.set(Some(add("", 2)));
    colour();
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_theme_name_notify(|_| colour());
        settings.connect_gtk_application_prefer_dark_theme_notify(|_| colour());
    }
}

/// Values outside of 0 to 1 mean that the desktop has no accent.
pub(super) fn set_accent(accent: Option<(f64, f64, f64)>) {
    let known = accent.filter(|(r, g, b)| [r, g, b].iter().all(|v| (0. ..=1.).contains(*v)));
    if ACCENT.replace(known) != known {
        colour();
    }
}

pub(super) fn set_contrast(high: bool) {
    if CONTRAST.replace(high) != high {
        colour();
    }
}

/// Added when the desktop asks for higher contrast: real lines, no faded text, a clear focus.
const CONTRAST_CSS: &str = "\
.dim-label, .caption, .section, .field-name, .sidebar .count, listview.entries .sub, listview.entries .mark { opacity: 1; }
.card { box-shadow: 0 0 0 1px @kpz_fg; }
.card > * { border-top-color: alpha(@kpz_fg, .6); }
paned > separator { background: @kpz_fg; }
entry, passwordentry, spinbutton, dropdown > button, button:not(.flat) { box-shadow: inset 0 0 0 1px @kpz_fg; }
entry:focus-within, passwordentry:focus-within, spinbutton:focus-within { outline: 2px solid @kpz_fg; outline-offset: 1px; }
button:focus-visible, row:focus-visible, switch:focus-visible, checkbutton:focus-visible { outline: 2px solid @kpz_fg; }
";

/// Other themes do not all set a placeholder or a button that is off apart from the rest.
const FOREIGN_CSS: &str = "\
entry > text > placeholder, passwordentry > text > placeholder { opacity: .55; }
button:disabled { opacity: .5; }
";

fn theme_name() -> String {
    let chosen = std::env::var("GTK_THEME").ok().filter(|t| !t.is_empty());
    chosen
        .or_else(|| Some(gtk::Settings::default()?.gtk_theme_name()?.into()))
        .unwrap_or_default()
}

/// The theme that comes with GTK, for which the colours here are made.
fn own_theme() -> bool {
    let name = theme_name();
    // The one with high contrast keeps its own colours and lines.
    if name.contains(":hc") {
        return false;
    }
    let name = name.split(':').next().unwrap_or_default();
    ["", "Default", "Adwaita", "Adwaita-dark", "Empty"].contains(&name)
}

fn is_dark() -> bool {
    let name = theme_name().to_lowercase();
    // A theme from the environment wins over what the app or the desktop prefers.
    name.contains("dark")
        || std::env::var_os("GTK_THEME").is_none()
            && gtk::Settings::default().is_some_and(|s| s.is_gtk_application_prefer_dark_theme())
}

/// Colours for the theme as it is now.
fn colour() {
    let accent = ACCENT.get();
    let dark = is_dark();
    let mut css = String::new();
    let mut define = |name: &str, value: &str| {
        let _ = writeln!(css, "@define-color kpz_{name} {value};");
    };
    if own_theme() {
        let names = [
            "fg", "window", "side", "view", "card", "field", "popover", "segment", "warn", "error", "good",
        ];
        let values = if dark {
            [
                "#f4f4f6", "#242428", "#2b2b30", "#1d1d20", "#313137", "#3a3a41", "#37373d", "#55555f",
                "#f8c04e", "#ff8a80", "#7fd99a",
            ]
        } else {
            [
                "#1f2125", "#f7f7f9", "#eeeef1", "#ffffff", "#ffffff", "#ffffff", "#ffffff", "#ffffff",
                "#8a5200", "#b3261e", "#1d7a3e",
            ]
        };
        for (name, value) in names.iter().zip(values) {
            define(name, value);
        }
        let (r, g, b) = accent.unwrap_or((0.208, 0.518, 0.894));
        let part = |v: f64| (v * 255.).round() as u8;
        define("accent", &format!("rgb({},{},{})", part(r), part(g), part(b)));
        let bright = 0.299 * r + 0.587 * g + 0.114 * b;
        define("accent_fg", if bright > 0.68 { "#1b1b1f" } else { "#ffffff" });
        // As text it needs more contrast than as a surface.
        define(
            "accent_text",
            if dark {
                "mix(@kpz_accent, white, .4)"
            } else {
                "mix(@kpz_accent, black, .2)"
            },
        );
    } else {
        for (name, value) in [
            ("fg", "@theme_fg_color"),
            ("window", "@theme_bg_color"),
            ("side", "@theme_bg_color"),
            ("view", "@theme_base_color"),
            ("card", "@theme_base_color"),
            ("field", "@theme_base_color"),
            ("popover", "@theme_base_color"),
            ("warn", "@warning_color"),
            ("error", "@error_color"),
            ("good", "@success_color"),
            ("accent", "@theme_selected_bg_color"),
            ("accent_fg", "@theme_selected_fg_color"),
            ("accent_text", "@theme_selected_bg_color"),
        ] {
            define(name, value);
        }
    }
    let tint = if dark { "0.34" } else { "0.17" };
    let _ = writeln!(
        css,
        "listview.entries row:selected, columnview.table > listview > row:selected, \
         .sidebar row:selected {{ background: alpha(@kpz_accent, {tint}); }}"
    );
    for (name, (light, night)) in tiles() {
        let badge = if dark { night } else { light };
        let _ = writeln!(
            css,
            ".{name} {{ background-color: #{:06x}; color: #{:06x}; }}",
            badge.background, badge.text
        );
    }
    if !own_theme() {
        css.push_str(FOREIGN_CSS);
    }
    if CONTRAST.get() {
        css.push_str(CONTRAST_CSS);
    }
    COLOURS.with_borrow(|provider| {
        if let Some(provider) = provider {
            provider.load_from_data(&css);
        }
    });
}

fn tile_class(light: &EntryBadge) -> String {
    format!("tile-{:06x}", light.background)
}

/// Every colour pair a tile can have: the core has a few and picks one by the title.
fn tiles() -> BTreeMap<String, (EntryBadge, EntryBadge)> {
    (0..200)
        .map(|n| {
            let badge = |dark| entry_badge(n.to_string(), dark);
            (tile_class(&badge(false)), (badge(false), badge(true)))
        })
        .collect()
}

/// Where the picture of a standard icon comes from.
#[derive(Clone, Copy)]
enum Source {
    /// The desktop's theme.
    Theme(&'static str),
    /// Our own drawing, where the theme has none that fits or has it only once for two.
    Drawn(Glyph),
}
use Source::{Drawn, Theme};

/// The pictures for KeePass's 69 standard icons, by number.
const STANDARD: [Source; 69] = [
    Theme(KEY_ICON),
    Drawn(Glyph::Globe),
    Theme("dialog-warning-symbolic"),
    Theme("network-server-symbolic"),
    Theme("view-pin-symbolic"),
    Theme("system-users-symbolic"),
    Theme("application-x-addon-symbolic"),
    Theme("accessories-text-editor-symbolic"),
    Theme("network-workgroup-symbolic"),
    Theme("x-office-address-book-symbolic"),
    Theme("text-x-generic-symbolic"),
    Theme("camera-photo-symbolic"),
    Theme("network-wireless-symbolic"),
    Drawn(Glyph::KeyRing),
    Drawn(Glyph::Bolt),
    Theme("scanner-symbolic"),
    Theme("star-new-symbolic"),
    Theme("media-optical-symbolic"),
    Theme("video-display-symbolic"),
    Theme("mail-unread-symbolic"),
    Drawn(Glyph::Gear),
    Theme("edit-paste-symbolic"),
    Theme("document-new-symbolic"),
    Theme("focus-windows-symbolic"),
    Theme("uninterruptible-power-supply-symbolic"),
    Drawn(Glyph::Tray),
    Theme("media-floppy-symbolic"),
    Theme("drive-harddisk-symbolic"),
    Drawn(Glyph::UnknownDocument),
    Drawn(Glyph::LockedWindow),
    Theme("utilities-terminal-symbolic"),
    Theme("printer-symbolic"),
    Theme("view-app-grid-symbolic"),
    Theme("media-playback-start-symbolic"),
    Drawn(Glyph::Sliders),
    Drawn(Glyph::Laptop),
    Drawn(Glyph::ArchiveBox),
    Drawn(Glyph::Bank),
    Drawn(Glyph::Tower),
    Theme("document-open-recent-symbolic"),
    Theme("system-search-symbolic"),
    Theme("emoji-flags-symbolic"),
    Drawn(Glyph::Chip),
    Theme("user-trash-symbolic"),
    Theme("x-office-document-symbolic"),
    Theme("window-close-symbolic"),
    Drawn(Glyph::Information),
    Theme("package-x-generic-symbolic"),
    Theme("folder-symbolic"),
    Theme("folder-open-symbolic"),
    Drawn(Glyph::ZippedDocument),
    Theme("changes-allow-symbolic"),
    Drawn(Glyph::LockedDocument),
    Theme("object-select-symbolic"),
    Theme("document-edit-symbolic"),
    Theme("image-x-generic-symbolic"),
    Theme("accessories-dictionary-symbolic"),
    Theme("view-list-symbolic"),
    Drawn(Glyph::PersonWithKey),
    Theme("preferences-system-symbolic"),
    Theme("go-home-symbolic"),
    Drawn(Glyph::Star),
    Drawn(Glyph::PawPrint),
    Theme("emoji-nature-symbolic"),
    Drawn(Glyph::Apple),
    Drawn(Glyph::LetterW),
    Drawn(Glyph::Dollar),
    Theme("application-certificate-symbolic"),
    Theme("phone-symbolic"),
];

/// Show a standard icon in `image`; the key for an unknown one, or where the theme lacks it.
pub(super) fn show_standard(image: &gtk::Image, id: u32) {
    let source = usize::try_from(id).ok().and_then(|i| STANDARD.get(i));
    match source.copied().unwrap_or(Theme(KEY_ICON)) {
        Theme(name) => image.set_from_gicon(&gio::ThemedIcon::from_names(&[name, KEY_ICON])),
        Drawn(glyph) => image.set_paintable(Some(&glyph.paintable())),
    }
}

/// The rounded square that stands for an entry: its letter, its icon or its picture.
#[derive(Clone)]
pub(super) struct Tile {
    pub(super) root: gtk::Box,
}

impl Tile {
    pub(super) fn new(size: i32) -> Self {
        let root = gtk::Box::builder()
            .width_request(size)
            .height_request(size)
            // The parts inside expand, the tile itself keeps its size.
            .hexpand(false)
            .vexpand(false)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        root.add_css_class("tile");
        root.add_css_class(if size > 40 { "large" } else { "small" });
        let letter = gtk::Label::new(None);
        // Our own drawings fill what they get, so the picture takes no more than its size.
        let image = gtk::Image::builder()
            .pixel_size(size / 2)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .build();
        for part in [
            letter.upcast_ref::<gtk::Widget>(),
            image.upcast_ref(),
            picture.upcast_ref(),
        ] {
            part.set_hexpand(true);
            part.set_vexpand(true);
            // The title is right beside it.
            part.update_state(&[gtk::accessible::State::Hidden(true)]);
            root.append(part);
        }
        Self { root }
    }

    /// The tile that a list item was set up with.
    pub(super) fn of(row: &gtk::Box) -> Option<Self> {
        let root = row.first_child().and_downcast::<gtk::Box>()?;
        Some(Self { root })
    }

    pub(super) fn set(&self, title: &str, icon: Option<u32>, picture: Option<&gdk::Texture>) {
        let badge = entry_badge(title.to_owned(), false);
        for class in self.root.css_classes() {
            if class.starts_with("tile-") {
                self.root.remove_css_class(&class);
            }
        }
        let standard = icon.filter(|n| *n != 0 && (*n as usize) < STANDARD.len());
        let letter = standard.is_none() && !badge.letter.is_empty();
        if picture.is_none() {
            self.root.add_css_class(&tile_class(&badge));
        }
        let mut next = self.root.first_child();
        while let Some(part) = next {
            next = part.next_sibling();
            if let Some(text) = part.downcast_ref::<gtk::Label>() {
                text.set_text(&badge.letter);
                text.set_visible(picture.is_none() && letter);
            } else if let Some(image) = part.downcast_ref::<gtk::Image>() {
                show_standard(image, standard.unwrap_or(0));
                image.set_visible(picture.is_none() && !letter);
            } else if let Some(shown) = part.downcast_ref::<gtk::Picture>() {
                shown.set_paintable(picture);
                shown.set_visible(picture.is_some());
            }
        }
    }
}

/// A PNG of a size that an icon can have. The picture comes from the file, so nothing else is
/// handed to the decoder.
pub(super) fn icon_picture(png: &[u8]) -> Option<gdk::Texture> {
    const LIMIT: usize = 512 << 10;
    const SIDE: u32 = 1024;
    let side = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    let fits = png.starts_with(b"\x89PNG\r\n\x1a\n")
        && png.len() <= LIMIT
        && [16, 20]
            .iter()
            .all(|at| side(*at).is_some_and(|n| (1..=SIDE).contains(&n)));
    fits.then(|| gdk::Texture::from_bytes(&glib::Bytes::from(png)).ok())
        .flatten()
}

pub(super) fn app_icon(size: i32) -> gtk::Image {
    let image = gtk::Image::new();
    if let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from_static(APP_ICON)) {
        image.set_paintable(Some(&texture));
    }
    image.set_pixel_size(size);
    image.set_halign(gtk::Align::Center);
    image.update_state(&[gtk::accessible::State::Hidden(true)]);
    image
}

/// An icon with other names for themes that lack the first one.
pub(super) fn icon(names: &[&str]) -> gtk::Image {
    match names.first().and_then(|name| ours(name)) {
        Some(glyph) => gtk::Image::from_paintable(Some(&glyph.paintable())),
        None => gtk::Image::from_gicon(&gio::ThemedIcon::from_names(names)),
    }
}

fn ours(name: &str) -> Option<Glyph> {
    Glyph::instead_of(name, gtk::Widget::default_direction() == gtk::TextDirection::Rtl)
}

/// A button without a frame that shows only an icon.
pub(super) fn icon_button(name: &str, hint: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(name);
    if ours(name).is_some() {
        button.set_child(Some(&icon(&[name])));
        button.add_css_class("image-button");
    }
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(hint));
    button.update_property(&[gtk::accessible::Property::Label(hint)]);
    button
}

/// Rows with lines between them on one quiet surface.
pub(super) fn card() -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("card");
    card
}

/// A card below its name.
pub(super) fn section(form: &gtk::Box, title: &str) -> gtk::Box {
    let part = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if !title.is_empty() {
        part.append(&label(title, "section"));
    }
    let card = card();
    part.append(&card);
    form.append(&part);
    card
}

/// One row of a card: a name, a quieter explanation and what it is about at the end.
pub(super) fn setting(card: &gtk::Box, title: &str, detail: &str, control: Option<&gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("row");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let name = label(title, "body");
    name.set_wrap(true);
    name.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    text.append(&name);
    if !detail.is_empty() {
        let detail = label(detail, "caption");
        detail.set_wrap(true);
        detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        text.append(&detail);
    }
    row.append(&text);
    if let Some(control) = control {
        control.set_valign(gtk::Align::Center);
        // A button has a name of its own, which says what it does; the row's title is about it.
        if control.is::<gtk::Button>() {
            control.update_property(&[gtk::accessible::Property::Description(title)]);
        } else {
            name.set_mnemonic_widget(Some(control));
            control.update_relation(&[gtk::accessible::Relation::LabelledBy(&[name.upcast_ref()])]);
        }
        row.append(control);
    }
    card.append(&row);
    row
}

/// Keep a page in the middle of a wide window, no wider than `width`.
pub(super) fn clamp(page: &gtk::Box, width: i32) {
    let strut = gtk::Box::builder().width_request(width).build();
    // GTK has no maximum width. This takes no height and asks for the width without needing it.
    let ask = gtk::ScrolledWindow::builder()
        .child(&strut)
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .max_content_width(width)
        .can_focus(false)
        .can_target(false)
        .build();
    page.set_halign(gtk::Align::Center);
    page.append(&ask);
}

/// The height a window wants, or what fits on the screen.
pub(super) fn fit(window: Option<&gtk::ApplicationWindow>, height: i32) -> i32 {
    let screen = window.and_then(|w| {
        let display = gtk::prelude::WidgetExt::display(w);
        let monitor = w
            .surface()
            .and_then(|s| display.monitor_at_surface(&s))
            .or_else(|| display.monitors().item(0).and_downcast::<gdk::Monitor>())?;
        Some(monitor.geometry().height())
    });
    screen.map_or(height, |s| height.min(s * SCREEN_PART / 100))
}

/// A page that says why there is nothing here, and what to do.
pub(super) fn empty(icon: &str, title: &str, text: &str) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    page.set_valign(gtk::Align::Center);
    page.set_halign(gtk::Align::Center);
    page.set_vexpand(true);
    pad(&page, 24);
    let image = self::icon(&[icon]);
    image.set_pixel_size(40);
    image.set_margin_bottom(6);
    image.add_css_class("dim-label");
    page.append(&image);
    page.append(&centred(title, "heading"));
    if !text.is_empty() {
        page.append(&centred(text, "dim-label"));
    }
    page
}

/// Let a value break anywhere, but never with a hyphen that is not part of it.
pub(super) fn no_hyphens(label: &gtk::Label) {
    let list = gtk::pango::AttrList::new();
    list.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    label.set_attributes(Some(&list));
}

/// A text in the middle, also when it takes several lines.
pub(super) fn centred(text: &str, style: &str) -> gtk::Label {
    let l = label(text, style);
    l.set_xalign(0.5);
    l.set_justify(gtk::Justification::Center);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_max_width_chars(40);
    l
}

/// A folder as people know it, with `~` for their own.
pub(super) fn folder(path: &Path) -> String {
    let Some(folder) = path.parent() else {
        return String::new();
    };
    match folder.strip_prefix(glib::home_dir()) {
        Ok(rest) if rest.as_os_str().is_empty() => "Home folder".to_owned(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => folder.to_string_lossy().into_owned(),
    }
}

/// Colours of the digits and the symbols of a shown password, on a light and a dark ground.
const DIGITS: [u32; 2] = [0x1a5fb4, 0x99c8ff];
const SYMBOLS: [u32; 2] = [0x9c3d00, 0xffb482];

/// How a shown password looks: no hyphens of our own, digits and symbols coloured. Only
/// places in the text go into the list, never the text. Another theme keeps its one colour.
pub(super) fn password_attributes(text: &str) -> gtk::pango::AttrList {
    let list = gtk::pango::AttrList::new();
    list.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    if !own_theme() {
        return list;
    }
    let dark = usize::from(is_dark());
    for (kind, range) in runs(text) {
        let colour = match kind {
            CharKind::Letter => continue,
            CharKind::Digit => DIGITS,
            CharKind::Symbol => SYMBOLS,
        };
        let colour = colour.get(dark).copied().unwrap_or_default();
        // Pango has 16 bits for each part.
        let part = |shift: u32| u16::from((colour >> shift) as u8) * 257;
        let mut paint = gtk::pango::AttrColor::new_foreground(part(16), part(8), part(0));
        paint.set_start_index(u32::try_from(range.start).unwrap_or(u32::MAX));
        paint.set_end_index(u32::try_from(range.end).unwrap_or(u32::MAX));
        list.insert(paint);
    }
    list
}

/// How strong a password is: a bar, and the same in words.
#[derive(Clone)]
pub(super) struct Strength {
    pub(super) root: gtk::Box,
    bar: gtk::ProgressBar,
    pub(super) text: gtk::Label,
}

impl Strength {
    pub(super) fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let bar = gtk::ProgressBar::new();
        bar.add_css_class("thin");
        bar.add_css_class("strength");
        bar.update_state(&[gtk::accessible::State::Hidden(true)]);
        let text = label("", "caption");
        text.set_wrap(true);
        text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        root.append(&bar);
        root.append(&text);
        Self { root, bar, text }
    }

    pub(super) fn rate(&self, estimate: &StrengthEstimate) {
        let class = match estimate.rating {
            StrengthRating::VeryWeak | StrengthRating::Weak => "bad",
            StrengthRating::Fair => "fair",
            StrengthRating::Strong | StrengthRating::VeryStrong => "good",
        };
        for other in ["bad", "fair", "good"] {
            self.bar.remove_css_class(other);
        }
        self.bar.add_css_class(class);
        self.bar.set_fraction((estimate.bits / 110.).clamp(0.04, 1.));
        self.bar.set_visible(true);
        self.text.set_text(&strength::strength_text(estimate));
        self.root.set_visible(true);
    }

    /// Without a password: a text, or nothing at all.
    pub(super) fn say(&self, text: &str) {
        self.bar.set_visible(false);
        self.text.set_text(text);
        self.root.set_visible(!text.is_empty());
    }
}

pub(super) use kpz_ffi::desktop::otpsetup::grouped;

/// Passwords, codes, usernames and addresses read left to right in every language. With the
/// direction of the interface, `12-34#` would be drawn as `#12-34`.
pub(super) fn ltr(widget: &impl IsA<gtk::Widget>) {
    let widget = widget.upcast_ref::<gtk::Widget>();
    widget.set_direction(gtk::TextDirection::Ltr);
    // The text of a `gtk::Entry` is a widget of its own, which follows the interface.
    if let Some(text) = widget
        .dynamic_cast_ref::<gtk::Editable>()
        .and_then(|e| e.delegate())
    {
        text.set_direction(gtk::TextDirection::Ltr);
    }
    // It still stands where the rest of a right-to-left page does.
    if gtk::Widget::default_direction() == gtk::TextDirection::Rtl {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            label.set_xalign(1.);
        } else if let Some(text) = widget.dynamic_cast_ref::<gtk::Editable>() {
            text.set_alignment(1.);
        }
    }
}

/// What a copy says: what it was and how long it stays.
pub(super) fn copied(what: &str, seconds: u32) -> String {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    copied_on(&desktop, what, seconds)
}

/// KDE's clipboard history keeps the copy: it does not heed the hint that asks it not to.
fn copied_on(desktop: &str, what: &str, seconds: u32) -> String {
    let base = format!("{what} copied. Clears in {seconds} seconds");
    if desktop.split(':').any(|d| d == "KDE") {
        format!("{base}, but KDE's clipboard history keeps it.")
    } else {
        format!("{base}.")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn kde_says_that_its_history_keeps_a_copy() {
        use super::copied_on;
        assert!(copied_on("KDE", "Password", 30).contains("history keeps it"));
        assert_eq!(
            copied_on("ubuntu:GNOME", "Password", 30),
            "Password copied. Clears in 30 seconds."
        );
    }

    #[test]
    fn every_standard_icon_has_a_picture_of_its_own() {
        use super::*;
        let mut theme = vec![];
        let mut drawn = vec![];
        for source in STANDARD {
            match source {
                Theme(name) => {
                    assert!(!theme.contains(&name), "{name}");
                    theme.push(name);
                }
                Drawn(glyph) => {
                    assert!(!drawn.contains(&glyph), "{glyph:?}");
                    drawn.push(glyph);
                }
            }
        }
        // Every drawing is used: for entries, or in place of a themed icon.
        let stand_ins = [
            "starred-symbolic",
            "non-starred-symbolic",
            "user-bookmarks-symbolic",
            "x-office-calendar-symbolic",
            "edit-undo-symbolic",
            "edit-redo-symbolic",
        ]
        .map(|name| Glyph::instead_of(name, false));
        assert!(
            Glyph::ALL
                .iter()
                .all(|g| drawn.contains(g) || stand_ins.contains(&Some(*g)))
        );
    }

    use super::*;

    /// Contrast of two colours as the accessibility guidelines measure it.
    fn contrast(a: u32, b: u32) -> f64 {
        let light = |colour: u32| {
            let part = |shift: u32| {
                let v = f64::from((colour >> shift) as u8) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        };
        let (a, b) = (light(a) + 0.05, light(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn password_colours_are_readable_on_every_surface() {
        // The card and the window, light and dark.
        for (colours, grounds) in [
            ([DIGITS[0], SYMBOLS[0]], [0xffffff, 0xf7f7f9]),
            ([DIGITS[1], SYMBOLS[1]], [0x313137, 0x242428]),
        ] {
            for colour in colours {
                for ground in grounds {
                    assert!(contrast(colour, ground) >= 4.5, "{colour:06x} on {ground:06x}");
                }
            }
        }
    }

    #[test]
    fn codes_are_read_in_groups() {
        for (code, shown) in [
            ("097900", "097 900"),
            ("1234567", "123 4567"),
            ("12345678", "1234 5678"),
            ("123456789", "123 456 789"),
            ("1234567890", "123 456 7890"),
            ("ABCDE", "ABCDE"),
            ("", ""),
        ] {
            assert_eq!(grouped(code), shown);
        }
    }

    #[test]
    fn every_colour_of_a_tile_has_a_class() {
        let known = tiles();
        for title in ["Northwind Bank", "élan", "Code Hosting", "a", "zz", ""] {
            assert!(known.contains_key(&tile_class(&entry_badge(title.into(), false))));
        }
    }

    #[test]
    fn only_small_png_pictures_are_decoded() {
        let head = |w: u32, h: u32| {
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            png.extend(w.to_be_bytes());
            png.extend(h.to_be_bytes());
            png
        };
        assert!(icon_picture(b"GIF89a").is_none() && icon_picture(b"").is_none());
        assert!(icon_picture(&head(60_000, 60_000)).is_none());
        assert!(icon_picture(&head(0, 16)).is_none());
        assert!(icon_picture(&head(16, 16)).is_none(), "cut off");
        assert!(icon_picture(APP_ICON).is_some());
    }
}
