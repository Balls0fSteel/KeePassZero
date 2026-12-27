//! The mouse chooses and scrolls; it never changes anything. The terminal keeps its own text
//! selection with Shift, and `--no-mouse` leaves the mouse to the terminal altogether.
use super::{App, Page, navigate, screen::Hit, view};
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// Clicks and the wheel, reported in the form that also works beyond column 223. No motion.
pub(super) const ON: &str = "\x1b[?1000h\x1b[?1006h";
pub(super) const OFF: &str = "\x1b[?1006l\x1b[?1000l";

impl App {
    /// Whether the screen changed.
    pub(super) fn mouse(&mut self, event: MouseEvent) -> bool {
        let wheel = match event.kind {
            MouseEventKind::Down(MouseButton::Left) => None,
            MouseEventKind::ScrollUp => Some(KeyCode::Up),
            MouseEventKind::ScrollDown => Some(KeyCode::Down),
            _ => return false,
        };
        // A question is answered with the keyboard only, and what a job says stays.
        let deaf = matches!(self.page, Page::Confirm | Page::Export | Page::Waiting);
        if deaf || event.modifiers.contains(KeyModifiers::SHIFT) {
            return false;
        }
        let (x, y) = (usize::from(event.column), usize::from(event.row));
        // The narrowest thing drawn last is what is seen there.
        let found = |wanted: fn(Hit) -> bool| {
            let at = |r: &&super::screen::Region| r.y == y && x >= r.x && x < r.x + r.width;
            self.hits_map
                .iter()
                .rev()
                .filter(at)
                .map(|r| r.hit)
                .find(|h| wanted(*h))
        };
        let pane = found(|h| matches!(h, Hit::SidePane | Hit::EntryPane | Hit::DetailPane));
        let item = found(|h| !matches!(h, Hit::SidePane | Hit::EntryPane | Hit::DetailPane));
        self.message = "".into();
        self.reveal = None;
        match self.page {
            Page::Entries | Page::Groups | Page::Detail | Page::Search => match (wheel, item, pane) {
                (None, Some(Hit::Side(i)), _) => {
                    self.page = Page::Groups;
                    self.group = i;
                    self.filter();
                }
                (None, Some(Hit::Entry(i)), _) => {
                    // A second click on the chosen entry opens it.
                    let again = self.page == Page::Entries && self.selected == i;
                    self.page = Page::Entries;
                    self.selected = i;
                    self.scroll = 0;
                    if again {
                        self.show_detail();
                    }
                }
                (None, _, Some(Hit::DetailPane)) if self.row().is_some() => self.show_detail(),
                (Some(code), _, Some(Hit::SidePane)) if self.page != Page::Search => {
                    self.page = Page::Groups;
                    navigate(code, &mut self.group, self.side.len());
                    self.filter();
                }
                (Some(code), _, Some(Hit::EntryPane)) => {
                    navigate(code, &mut self.selected, self.hits.len());
                    self.scroll = 0;
                }
                (Some(code), _, Some(Hit::DetailPane)) => {
                    let n = view::details(self).len();
                    navigate(code, &mut self.scroll, n);
                }
                _ => {}
            },
            Page::List => {
                if let Some(list) = &mut self.list {
                    match (wheel, item) {
                        (Some(code), _) => navigate(code, &mut list.at, list.items.len()),
                        (None, Some(Hit::Item(i))) => list.at = i,
                        _ => {}
                    }
                }
            }
            Page::Recovery => match (wheel, item) {
                (Some(code), _) => navigate(code, &mut self.copy, self.copies.len()),
                (None, Some(Hit::Item(i))) => self.copy = i,
                _ => {}
            },
            Page::Help => {
                if let Some(code) = wheel {
                    let n = view::help_length(self, usize::from(self.columns));
                    navigate(code, &mut self.scroll, n);
                }
            }
            Page::Login => {
                if let (None, Some(Hit::Field(i))) = (wheel, item) {
                    self.focus = i;
                    if i >= 3 {
                        self.choose_recent();
                    }
                }
            }
            Page::Sheet => {
                if let (None, Some(Hit::Field(i)), Some(sheet)) = (wheel, item, &mut self.sheet) {
                    sheet.focus = i;
                }
            }
            Page::Edit => {
                if let (None, Some(Hit::Field(i)), Some(form)) = (wheel, item, &mut self.form) {
                    form.focus = i;
                }
            }
            Page::Confirm | Page::Export | Page::Waiting => {}
        }
        true
    }
}
