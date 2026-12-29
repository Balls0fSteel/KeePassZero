//! Our own symbolic pictures for the standard icons that the desktop's theme has no fitting or
//! distinct one for. Each is a few basic shapes on a 16 by 16 grid, in one colour, which GTK
//! takes from the style like that of a themed icon.
use gtk4::cairo::{Context, Error, FillRule, LineCap, LineJoin, Operator};
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{self as gtk, gdk, glib, graphene};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Glyph {
    #[default]
    Globe,
    KeyRing,
    Bolt,
    Gear,
    Tray,
    UnknownDocument,
    LockedWindow,
    Sliders,
    Laptop,
    ArchiveBox,
    Bank,
    Tower,
    Chip,
    Information,
    ZippedDocument,
    LockedDocument,
    PersonWithKey,
    PawPrint,
    Apple,
    LetterW,
    Dollar,
    // Not for entries: signs that desktop themes draw in colour, or one like another.
    Star,
    StarOutline,
    Tag,
    Calendar,
    Undo,
    Redo,
}

/// The corners of a five-pointed star.
fn star() -> [(f64, f64); 10] {
    std::array::from_fn(|i| {
        let r = if i % 2 == 0 { 7.4 } else { 3.3 };
        let (y, x) = (i as f64 * PI / 5. - FRAC_PI_2).sin_cos();
        (8. + r * x, 8.4 + r * y)
    })
}

/// An arrow that turns back to the left.
fn back(c: &Context) -> Result<(), Error> {
    c.set_line_width(1.8);
    c.move_to(5., 5.5);
    c.line_to(9.5, 5.5);
    c.arc(9.5, 9.5, 4., -FRAC_PI_2, FRAC_PI_2);
    c.line_to(6., 13.5);
    c.stroke()?;
    shape(c, &[(1.2, 5.5), (6., 1.5), (6., 9.5)])
}

fn line(c: &Context, points: &[(f64, f64)]) -> Result<(), Error> {
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            c.move_to(x, y);
        } else {
            c.line_to(x, y);
        }
    }
    c.stroke()
}

fn shape(c: &Context, points: &[(f64, f64)]) -> Result<(), Error> {
    for &(x, y) in points {
        c.line_to(x, y);
    }
    c.close_path();
    c.fill()
}

fn ring(c: &Context, x: f64, y: f64, r: f64) -> Result<(), Error> {
    c.new_sub_path();
    c.arc(x, y, r, 0., TAU);
    c.stroke()
}

fn dot(c: &Context, x: f64, y: f64, r: f64) -> Result<(), Error> {
    c.new_sub_path();
    c.arc(x, y, r, 0., TAU);
    c.fill()
}

fn oval(c: &Context, x: f64, y: f64, (rx, ry): (f64, f64)) -> Result<(), Error> {
    c.save()?;
    c.translate(x, y);
    c.scale(rx, ry);
    c.new_sub_path();
    c.arc(0., 0., 1., 0., TAU);
    c.restore()?;
    Ok(())
}

fn rounded(c: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    c.new_sub_path();
    c.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.);
    c.arc(x + w - r, y + h - r, r, 0., FRAC_PI_2);
    c.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    c.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
    c.close_path();
}

/// A sheet of paper with a folded corner, as an outline.
fn sheet(c: &Context) -> Result<(), Error> {
    line(
        c,
        &[
            (9.5, 1.5),
            (3.5, 1.5),
            (3.5, 14.5),
            (12.5, 14.5),
            (12.5, 4.5),
            (9.5, 1.5),
        ],
    )
}

/// A padlock whose body starts at `(x, y)`.
fn padlock(c: &Context, x: f64, y: f64) -> Result<(), Error> {
    c.set_line_width(1.2);
    c.new_sub_path();
    c.arc(x + 2.5, y, 1.6, PI, TAU);
    c.stroke()?;
    rounded(c, x, y, 5., 4., 0.8);
    c.fill()
}

/// Cut out what is drawn next.
fn cut(c: &Context, draw: impl FnOnce(&Context) -> Result<(), Error>) -> Result<(), Error> {
    c.save()?;
    c.set_operator(Operator::Clear);
    draw(c)?;
    c.restore()
}

impl Glyph {
    /// Our own picture for a themed icon that does not look the same on every desktop.
    /// `mirrored` for a right-to-left language, where the arrows of undo and redo turn round.
    pub(super) fn instead_of(name: &str, mirrored: bool) -> Option<Self> {
        Some(match name {
            "starred-symbolic" => Self::Star,
            "non-starred-symbolic" => Self::StarOutline,
            "user-bookmarks-symbolic" => Self::Tag,
            "x-office-calendar-symbolic" => Self::Calendar,
            "edit-undo-symbolic" if !mirrored => Self::Undo,
            "edit-redo-symbolic" if mirrored => Self::Undo,
            "edit-undo-symbolic" | "edit-redo-symbolic" => Self::Redo,
            _ => return None,
        })
    }

    #[cfg(test)]
    pub(super) const ALL: [Self; 27] = [
        Self::Globe,
        Self::KeyRing,
        Self::Bolt,
        Self::Gear,
        Self::Tray,
        Self::UnknownDocument,
        Self::LockedWindow,
        Self::Sliders,
        Self::Laptop,
        Self::ArchiveBox,
        Self::Bank,
        Self::Tower,
        Self::Chip,
        Self::Information,
        Self::ZippedDocument,
        Self::LockedDocument,
        Self::PersonWithKey,
        Self::PawPrint,
        Self::Apple,
        Self::LetterW,
        Self::Dollar,
        Self::Star,
        Self::StarOutline,
        Self::Tag,
        Self::Calendar,
        Self::Undo,
        Self::Redo,
    ];

    /// Draw on the 16 by 16 grid with the colour that is set.
    fn draw(self, c: &Context) -> Result<(), Error> {
        c.set_line_width(1.5);
        c.set_line_cap(LineCap::Round);
        c.set_line_join(LineJoin::Round);
        match self {
            Self::Star => shape(c, &star()),
            Self::StarOutline => {
                c.set_line_width(1.2);
                for (x, y) in star() {
                    c.line_to(x, y);
                }
                c.close_path();
                c.stroke()
            }
            Self::Tag => {
                shape(c, &[(1.5, 1.5), (8., 1.5), (14.8, 8.3), (8.3, 14.8), (1.5, 8.)])?;
                cut(c, |c| dot(c, 5., 5., 1.5))
            }
            Self::Calendar => {
                rounded(c, 2., 3., 12., 11.5, 1.5);
                c.stroke()?;
                line(c, &[(2., 6.8), (14., 6.8)])?;
                for x in [5., 11.] {
                    line(c, &[(x, 1.5), (x, 3.5)])?;
                }
                for (x, y) in [(5., 9.5), (8., 9.5), (11., 9.5), (5., 12.), (8., 12.)] {
                    dot(c, x, y, 0.9)?;
                }
                Ok(())
            }
            Self::Undo => back(c),
            Self::Redo => {
                c.translate(16., 0.);
                c.scale(-1., 1.);
                back(c)
            }
            Self::Globe => {
                ring(c, 8., 8., 6.5)?;
                oval(c, 8., 8., (3., 6.5))?;
                c.stroke()?;
                line(c, &[(1.5, 8.), (14.5, 8.)])
            }
            Self::KeyRing => {
                c.set_line_width(1.3);
                ring(c, 5.2, 5.2, 4.3)?;
                dot(c, 9., 9., 3.4)?;
                c.set_line_width(2.2);
                line(c, &[(10.5, 10.5), (14.3, 14.3)])?;
                line(c, &[(13., 13.), (11.6, 14.4)])?;
                cut(c, |c| dot(c, 8.2, 8.2, 1.1))
            }
            Self::Bolt => shape(
                c,
                &[
                    (9.5, 0.5),
                    (3., 9.),
                    (7.2, 9.),
                    (6., 15.5),
                    (13., 6.5),
                    (8.6, 6.5),
                ],
            ),
            Self::Gear => {
                c.set_line_width(2.4);
                for tooth in 0..8 {
                    let (y, x) = (f64::from(tooth) * PI / 4.).sin_cos();
                    line(c, &[(8. + 4.5 * x, 8. + 4.5 * y), (8. + 6. * x, 8. + 6. * y)])?;
                }
                dot(c, 8., 8., 5.)?;
                cut(c, |c| dot(c, 8., 8., 2.2))
            }
            Self::Tray => {
                line(
                    c,
                    &[
                        (1.5, 9.),
                        (4., 2.5),
                        (12., 2.5),
                        (14.5, 9.),
                        (14.5, 13.5),
                        (1.5, 13.5),
                        (1.5, 9.),
                    ],
                )?;
                line(
                    c,
                    &[(1.5, 9.), (5., 9.), (6., 11.), (10., 11.), (11., 9.), (14.5, 9.)],
                )
            }
            Self::UnknownDocument => {
                sheet(c)?;
                c.new_sub_path();
                c.arc(8., 7.3, 1.8, PI, TAU + FRAC_PI_2);
                c.line_to(8., 10.);
                c.stroke()?;
                dot(c, 8., 12.2, 0.9)
            }
            Self::LockedWindow => {
                line(
                    c,
                    &[(6.5, 13.5), (1.5, 13.5), (1.5, 2.5), (14.5, 2.5), (14.5, 6.)],
                )?;
                line(c, &[(1.5, 5.5), (14.5, 5.5)])?;
                padlock(c, 9.5, 11.)
            }
            Self::Sliders => {
                for (y, x) in [(3., 10.5), (8., 5.), (13., 9.)] {
                    line(c, &[(1.5, y), (14.5, y)])?;
                    dot(c, x, y, 2.2)?;
                }
                Ok(())
            }
            Self::Laptop => {
                rounded(c, 3., 3., 10., 7.5, 1.);
                c.stroke()?;
                line(c, &[(1.2, 13.), (14.8, 13.)])
            }
            Self::ArchiveBox => {
                rounded(c, 1., 2., 14., 4., 0.8);
                c.fill()?;
                rounded(c, 2., 7., 12., 7.5, 0.8);
                c.fill()?;
                cut(c, |c| {
                    c.set_line_width(1.6);
                    line(c, &[(6.2, 9.5), (9.8, 9.5)])
                })
            }
            Self::Bank => {
                shape(c, &[(8., 0.8), (15., 4.5), (15., 5.8), (1., 5.8), (1., 4.5)])?;
                for x in [3.5, 8., 12.5] {
                    line(c, &[(x, 7.8), (x, 11.8)])?;
                }
                c.rectangle(1., 13.2, 14., 1.8);
                c.fill()
            }
            Self::Tower => {
                rounded(c, 4., 1.5, 8., 13., 1.2);
                c.stroke()?;
                line(c, &[(6.5, 4.5), (9.5, 4.5)])?;
                line(c, &[(6.5, 7.), (9.5, 7.)])?;
                dot(c, 8., 11.5, 1.2)
            }
            Self::Chip => {
                rounded(c, 4., 4., 8., 8., 1.);
                c.stroke()?;
                c.rectangle(6.5, 6.5, 3., 3.);
                c.fill()?;
                c.set_line_width(1.2);
                for at in [6., 10.] {
                    line(c, &[(at, 1.), (at, 3.)])?;
                    line(c, &[(at, 13.), (at, 15.)])?;
                    line(c, &[(1., at), (3., at)])?;
                    line(c, &[(13., at), (15., at)])?;
                }
                Ok(())
            }
            Self::Information => {
                dot(c, 8., 8., 7.)?;
                cut(c, |c| {
                    dot(c, 8., 4.6, 1.2)?;
                    c.set_line_width(2.);
                    line(c, &[(8., 7.5), (8., 11.5)])
                })
            }
            Self::ZippedDocument => {
                sheet(c)?;
                for (i, y) in [3., 5., 7., 9.].into_iter().enumerate() {
                    c.rectangle(if i % 2 == 0 { 5.5 } else { 7. }, y, 1.5, 1.8);
                }
                c.rectangle(5.5, 11., 3., 2.);
                c.fill()
            }
            Self::LockedDocument => {
                line(
                    c,
                    &[
                        (5.5, 14.5),
                        (2.5, 14.5),
                        (2.5, 1.5),
                        (8.5, 1.5),
                        (11.5, 4.5),
                        (11.5, 6.),
                    ],
                )?;
                line(c, &[(5., 5.5), (8., 5.5)])?;
                padlock(c, 9., 11.)
            }
            Self::PersonWithKey => {
                dot(c, 6., 4.2, 3.)?;
                c.new_sub_path();
                c.arc(6., 14.5, 5., PI, TAU);
                c.fill()?;
                c.set_line_width(1.3);
                ring(c, 12.8, 6.8, 1.8)?;
                line(c, &[(12.8, 8.8), (12.8, 14.5), (14.5, 14.5)])?;
                line(c, &[(12.8, 12.), (14.2, 12.)])
            }
            Self::PawPrint => {
                oval(c, 8., 11., (4., 3.3))?;
                c.fill()?;
                for (x, y) in [(2.8, 7.5), (5.6, 3.8), (10.4, 3.8), (13.2, 7.5)] {
                    oval(c, x, y, (1.6, 2.))?;
                    c.fill()?;
                }
                Ok(())
            }
            Self::Apple => {
                c.set_fill_rule(FillRule::Winding);
                dot(c, 5.6, 8.4, 3.9)?;
                dot(c, 10.4, 8.4, 3.9)?;
                shape(c, &[(2., 9.5), (14., 9.5), (11., 14.8), (8., 13.8), (5., 14.8)])?;
                c.set_line_width(1.3);
                line(c, &[(8., 6.), (8.4, 2.8)])?;
                oval(c, 11., 2.6, (2.2, 1.3))?;
                c.fill()
            }
            Self::LetterW => {
                c.set_line_width(1.9);
                line(c, &[(1.5, 3.), (4.5, 13.), (8., 5.5), (11.5, 13.), (14.5, 3.)])
            }
            Self::Dollar => {
                c.set_line_width(1.7);
                c.move_to(11.5, 4.5);
                c.curve_to(9.5, 2.5, 4.5, 3., 4.8, 5.8);
                c.curve_to(5., 8.5, 11.5, 7.5, 11.3, 10.5);
                c.curve_to(11.2, 13.2, 6., 13.5, 4.3, 11.3);
                c.stroke()?;
                line(c, &[(8., 1.), (8., 15.)])
            }
        }
    }

    /// Draw it in one colour into a square of `side`.
    pub(super) fn paint(self, c: &Context, side: f64, colour: &gdk::RGBA) -> Result<(), Error> {
        c.save()?;
        c.scale(side / 16., side / 16.);
        let part = |v: f32| f64::from(v);
        c.set_source_rgba(
            part(colour.red()),
            part(colour.green()),
            part(colour.blue()),
            part(colour.alpha()),
        );
        self.draw(c)?;
        c.restore()
    }

    /// The picture as GTK shows it, in the colour of the text around it.
    pub(super) fn paintable(self) -> gdk::Paintable {
        let picture: Picture = glib::Object::new();
        picture.imp().0.set(self);
        picture.upcast()
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Picture(pub(super) Cell<Glyph>);

    #[glib::object_subclass]
    impl ObjectSubclass for Picture {
        const NAME: &'static str = "KpzGlyph";
        type Type = super::Picture;
        type Interfaces = (gdk::Paintable, gtk::SymbolicPaintable);
    }

    impl ObjectImpl for Picture {}

    impl Picture {
        fn draw(&self, snapshot: &gdk::Snapshot, width: f64, height: f64, colour: &gdk::RGBA) {
            let Some(snapshot) = snapshot.downcast_ref::<gtk::Snapshot>() else {
                return;
            };
            let side = width.min(height) as f32;
            let c = snapshot.append_cairo(&graphene::Rect::new(0., 0., side, side));
            // A picture that fails to draw stays empty.
            let _ = self.0.get().paint(&c, f64::from(side), colour);
        }
    }

    impl PaintableImpl for Picture {
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            self.draw(snapshot, width, height, &gdk::RGBA::new(0.5, 0.5, 0.5, 1.));
        }

        fn intrinsic_width(&self) -> i32 {
            16
        }

        fn intrinsic_height(&self) -> i32 {
            16
        }
    }

    impl SymbolicPaintableImpl for Picture {
        fn snapshot_symbolic(&self, snapshot: &gdk::Snapshot, width: f64, height: f64, colors: &[gdk::RGBA]) {
            let grey = gdk::RGBA::new(0.5, 0.5, 0.5, 1.);
            self.draw(snapshot, width, height, colors.first().unwrap_or(&grey));
        }
    }
}

glib::wrapper! {
    pub struct Picture(ObjectSubclass<imp::Picture>)
        @implements gdk::Paintable, gtk::SymbolicPaintable;
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk4::cairo::{Format, ImageSurface};

    #[test]
    fn every_drawing_shows_something_of_its_own() -> Result<(), Box<dyn std::error::Error>> {
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for glyph in Glyph::ALL {
            let mut surface = ImageSurface::create(Format::ARgb32, 32, 32)?;
            {
                let c = Context::new(&surface)?;
                glyph.paint(&c, 32., &gdk::RGBA::BLACK)?;
            }
            let data = surface.data()?.to_vec();
            let inked = data
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p.iter().any(|b| *b > 127))
                .count();
            assert!((40..800).contains(&inked), "{glyph:?}: {inked}");
            assert!(!seen.contains(&data), "{glyph:?}");
            seen.push(data);
        }
        Ok(())
    }
}
