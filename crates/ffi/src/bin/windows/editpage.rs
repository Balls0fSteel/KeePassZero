//! Where the controls of the entry form go: cards as on the Mac, for the title and its icon,
//! the sign-in, the notes, the tags and expiry date, and the custom fields. A child of
//! `layout`, whose places it uses.
use super::*;
use crate::widgets::{self, Cards};

impl Window {
    pub(super) fn edit_page(&self, w: i32, h: i32) -> Vec<Placed> {
        let foot = h - FORM_FOOT;
        self.panes.edges.set(Edges {
            bar: px(BAR),
            first: 0,
            second: 0,
            foot: px(foot),
        });
        // A low window keeps the cards closer together.
        let low = h < 700;
        let (pad, gap) = if low { (8, 8) } else { (12, 10) };
        let row = 36 - if low { 2 } else { 0 };
        let between = if low { 4 } else { 8 };
        let wide = (w - 48).min(680);
        let x = (w - wide) / 2;
        const LABEL: i32 = 116;
        let (lx, inner) = (x + 16, wide - 32);
        let (left, width) = (lx + LABEL, inner - LABEL);
        let writing = self.writing.is_some();
        let mut p = vec![
            at(self.title, x + 16, 10, wide - 60, 36),
            at(self.lock, w - 12 - SIGN, 12, SIGN, SIGN),
        ];
        let mut cards = Cards::default();
        let mut card = |top: i32, height: i32| {
            cards.cards.push(draw::rect(px(x), px(top), px(wide), px(height)));
            top + height + gap
        };
        let fields = !self.custom.is_empty();
        // What the notes get is what the others leave.
        let title_h = row + 2 * pad;
        let sign_h = 3 * row + 2 * between + 26 + 2 * pad;
        let tags_h = row + 2 * pad;
        let list = if fields {
            if h >= 760 {
                108
            } else if low {
                44
            } else {
                76
            }
        } else {
            0
        };
        let custom_h = 30 + if fields { list + 4 } else { 0 } + 2 * pad;
        let top = BAR + if low { 8 } else { 14 };
        let others = title_h + sign_h + tags_h + custom_h + 4 * gap;
        let notes = (foot - top - others - 2 * pad - 8).clamp(40, 130);
        let label = |control: Control, y: i32| at(control, lx, y + (row - 20) / 2, LABEL - 12, 22);

        // The title and its icon.
        let mut y = top;
        if let Some((name, control)) = self.fields.first() {
            let at_y = y + pad;
            p.push(label(*name, at_y));
            p.push(at(self.icon_button, left, at_y, row, row));
            p.push(field(*control, left + row + 8, at_y, width - row - 8, row, 0));
        }
        y = card(y, title_h);

        /// The height of the eye: inside the frame of the password, focus or not.
        const EYE: i32 = 28;
        // The sign-in: user name, password and website.
        let mut at_y = y + pad;
        for i in [1, 3, 2] {
            let Some((name, control)) = self.fields.get(i) else {
                continue;
            };
            p.push(label(*name, at_y));
            if i == 3 {
                p.push(field(*control, left, at_y, width - 124, row, 34));
                p.push(at(
                    self.form_eye,
                    left + width - 124 - SIGN - 2,
                    at_y + (row - EYE) / 2,
                    SIGN,
                    EYE,
                ));
                p.push(at(self.generate, left + width - 112, at_y, 112, row));
                p.push(at(self.strength, left, at_y + row + 2, width - 124, 26));
                at_y += row + 26 + between;
            } else {
                p.push(field(*control, left, at_y, width, row, 0));
                at_y += row + between;
            }
        }
        y = card(y, sign_h);

        if let Some((name, control)) = self.fields.get(4) {
            p.push(label(*name, y + pad));
            p.push(field(*control, left, y + pad, width, notes, 0));
        }
        y = card(y, notes + 2 * pad);

        // Tags, then "Expires" with its switch and the date.
        const DATE: i32 = 176;
        let switch = widgets::SWITCH.0 + 6;
        let half = width - DATE - switch - 56 - 16 - 8;
        let at_y = y + pad;
        p.extend([
            label(self.tags_label, at_y),
            field(self.tags, left, at_y, half, row, 0),
            at(
                self.expires_label,
                left + half + 16,
                at_y + (row - 20) / 2,
                56,
                22,
            ),
            at(
                self.expires_on,
                left + half + 16 + 56,
                at_y + (row - 28) / 2,
                switch,
                28,
            ),
            at(self.expires, left + width - DATE, at_y, DATE, row),
        ]);
        y = card(y, tags_h);

        let at_y = y + pad;
        p.push(at(self.cf_label, lx, at_y + 4, LABEL - 12, 22));
        let mut buttons = at_y;
        if fields {
            p.push(at(self.cf_list, left + 4, at_y + 4, width - 8, list - 8));
            buttons += list + 4;
        }
        p.push(at(self.cf_add, left - 4, buttons, 82, 30));
        if fields {
            p.extend([
                at(self.cf_edit, left + 82, buttons, 66, 30),
                at(self.cf_remove, left + 152, buttons, 78, 30),
                at(self.cf_protect, left + 234, buttons, 120, 30),
            ]);
        }
        card(y, custom_h);
        widgets::set_cards(self.root, cards);

        let end = x + wide;
        let mut room = wide;
        if writing {
            if self.key_in_use() {
                room -= 168;
                p.push(at(self.hw_cancel, end - 152, foot + 12, 152, 36));
            }
        } else {
            room -= 240;
            p.extend([
                at(self.discard, end - 224, foot + 12, 104, 36),
                at(self.save, end - 112, foot + 12, 112, 36),
            ]);
        }
        p.push(at(self.status, x, foot + 10, room, 40));
        p
    }
}
