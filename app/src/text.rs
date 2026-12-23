//! Typing on the canvas: the words are laid out with the system's fonts and handed to the
//! picture as pixels, afresh after every key.

use crate::{app::App, canvas};
use gtk::{cairo, gdk, glib, pango, prelude::*};
use std::{cell::Cell, rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use thrivepaint_core::{editor::{Align, Fit, Options, Tool}, geom::{pt, Pt}, open::{Stamp, Text}, Px};

/// What was done last: more of the same joins its step.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    Nothing,
    Typed,
    Rubbed,
    Set,
}

pub struct Typist {
    /// Puts together accents, and brings up an on-screen keyboard.
    im: gtk::IMMulticontext,
    last: Cell<Last>,
    /// Where the caret wants to be when it goes up and down past short lines.
    goal: Cell<Option<i32>>,
    on: Cell<bool>,
}

impl Typist {
    pub fn new() -> Typist {
        let im = gtk::IMMulticontext::new();
        im.set_use_preedit(false);
        Typist { im, last: Cell::new(Last::Nothing), goal: Cell::new(None), on: Cell::new(false) }
    }

    /// After anything that isn't typing: the next key begins a new step.
    pub fn pause(&self) {
        self.last.set(Last::Nothing);
        self.goal.set(None);
    }

    /// Whether there is a text to type into now.
    pub fn attend(&self, on: bool) {
        if self.on.replace(on) != on {
            if on { self.im.focus_in() } else { self.im.focus_out() }
            self.im.reset();
            self.pause();
        }
    }

    pub fn key_up(&self, e: &gdk::Event) {
        if self.on.get() {
            self.im.filter_keypress(e);
        }
    }
}

pub fn wire(app: &Rc<App>) {
    let im = &app.typist.im;
    im.set_client_widget(Some(&app.canvas.sheet));
    let a = app.clone();
    im.connect_commit(move |_, s| insert(&a, s, Last::Typed));
}

/// The text being typed.
pub fn now(app: &App) -> Option<Text> {
    (app.tool.get() == Tool::Text).then(|| app.pic()?.ed.borrow().text().cloned()).flatten()
}

fn layout(o: &Options, dpi: f64, words: &str) -> pango::Layout {
    let l = &o.letters;
    let context = pangocairo::FontMap::default().create_context();
    let mut how = cairo::FontOptions::new().expect("memory");
    how.set_antialias(if o.tip.smooth { cairo::Antialias::Gray } else { cairo::Antialias::None });
    how.set_hint_style(match l.fit {
        Fit::Smooth => cairo::HintStyle::None,
        Fit::Sharp => cairo::HintStyle::Slight,
        Fit::Sharpest => cairo::HintStyle::Full,
    });
    how.set_hint_metrics(if l.fit == Fit::Sharpest { cairo::HintMetrics::On } else { cairo::HintMetrics::Off });
    pangocairo::functions::context_set_font_options(&context, Some(&how));
    context.set_round_glyph_positions(l.fit == Fit::Sharpest);
    let mut font = pango::FontDescription::new();
    font.set_family(&l.family);
    font.set_weight(if l.bold { pango::Weight::Bold } else { pango::Weight::Normal });
    font.set_style(if l.italic { pango::Style::Italic } else { pango::Style::Normal });
    // A point is a seventy-second of an inch.
    let px = (l.size * if l.fixed { 96.0 } else { dpi.clamp(1.0, 10_000.0) } / 72.0).clamp(1.0, 8000.0);
    font.set_absolute_size(px * pango::SCALE as f64);
    let layout = pango::Layout::new(&context);
    layout.set_font_description(Some(&font));
    layout.set_alignment(match l.align {
        Align::Left => pango::Alignment::Left,
        Align::Center => pango::Alignment::Center,
        Align::Right => pango::Alignment::Right,
    });
    layout.set_text(words);
    layout
}

/// The lines under and through the words, one of each for a whole line of text. Pango's own go
/// by every font a line falls back on, so under an emoji they would jump into the next line.
fn rules(l: &pango::Layout, o: &Options) -> Vec<[f64; 4]> {
    let font = l.context().metrics(l.font_description().as_ref(), None);
    let px = |v: i32| v as f64 / pango::SCALE as f64;
    let (mut all, mut lines) = (vec![], l.iter());
    loop {
        let (row, base) = (lines.line_extents().1, px(lines.baseline()));
        let kinds = [(o.letters.underline, font.underline_position(), font.underline_thickness()), (o.letters.strike, font.strikethrough_position(), font.strikethrough_thickness())];
        for (_, up, thick) in kinds.into_iter().filter(|k| k.0 && row.width() > 0) {
            all.push([px(row.x()), (base - px(up)).round(), px(row.width()), px(thick).round().max(1.0)]);
        }
        if !lines.next_line() {
            return all;
        }
    }
}

/// The words as pixels, with everything the canvas has to know about them.
fn make(o: &Options, dpi: f64, at: Pt, words: String, caret: usize) -> Text {
    let l = layout(o, dpi, &words);
    let (ink, room) = l.pixel_extents();
    let shift = match o.letters.align {
        Align::Left => 0,
        Align::Center => -room.width() / 2,
        Align::Right => -room.width(),
    };
    let c = l.cursor_pos(caret as i32).0;
    let unit = pango::SCALE as f64;
    let foot = pt(shift as f64 + c.x() as f64 / unit, (c.y() + c.height()) as f64 / unit);
    let top_left = pt((shift + room.x()) as f64, room.y() as f64);
    let rules = rules(&l, o);
    let stamp = if ink.width() > 0 && ink.height() > 0 || !rules.is_empty() { stamp(&l, o, &rules, ink, room, shift) } else { Stamp::default() };
    let room = (top_left, top_left + pt(room.width() as f64, room.height() as f64));
    Text { at, words, caret, stamp: Arc::new(stamp), room, foot, tall: c.height() as f64 / unit }
}

fn stamp(l: &pango::Layout, o: &Options, rules: &[[f64; 4]], ink: pango::Rectangle, room: pango::Rectangle, shift: i32) -> Stamp {
    let (x0, y0) = (ink.x().min(room.x()) - 2, ink.y().min(room.y()) - 2);
    let x1 = (ink.x() + ink.width()).max(room.x() + room.width()) + 2;
    let lowest = rules.iter().map(|r| (r[1] + r[3]) as i32).max().unwrap_or(0);
    let y1 = (ink.y() + ink.height()).max(room.y() + room.height()).max(lowest) + 2;
    // No further than cairo can go.
    let (w, h) = ((x1 - x0).min(32_000), (y1 - y0).min(32_000));
    let c = o.primary;
    let draw = || -> Result<(usize, Vec<u8>), cairo::Error> {
        let mut s = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?;
        {
            let cr = cairo::Context::new(&s)?;
            cr.set_antialias(if o.tip.smooth { cairo::Antialias::Gray } else { cairo::Antialias::None });
            cr.set_source_rgb(c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0);
            cr.move_to(-x0 as f64, -y0 as f64);
            pangocairo::functions::show_layout(&cr, l);
            for r in rules {
                cr.rectangle(r[0] - x0 as f64, r[1] - y0 as f64, r[2], r[3]);
            }
            cr.fill()?;
        }
        s.flush();
        let across = s.stride() as usize;
        let data = s.data().map_err(|_| cairo::Error::SurfaceFinished)?.to_vec();
        Ok((across, data))
    };
    let (across, data) = match draw() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("thrivepaint: text: {e}");
            return Stamp::default();
        }
    };
    let mut px: Vec<Px> = Vec::with_capacity((w * h) as usize);
    for row in data.chunks(across).take(h as usize) {
        px.extend(row[..w as usize * 4].chunks_exact(4).map(|p| {
            let [b, g, r, a] = u32::from_ne_bytes([p[0], p[1], p[2], p[3]]).to_le_bytes();
            if a == 0 {
                return [0; 4];
            }
            let got = [r, g, b];
            // The colour asked for, exactly, unless the letter brought its own (an emoji).
            if (0..3).all(|i| (got[i] as i32 - (c[i] as i32 * a as i32 + 127) / 255).abs() <= 2) {
                return [c[0], c[1], c[2], a];
            }
            let whole = |v: u8| ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            [whole(r), whole(g), whole(b), a]
        }));
    }
    Stamp { x: x0 + shift, y: y0, w, px }
}

fn put(app: &Rc<App>, words: String, caret: usize, last: Last, join: bool) {
    let (Some(t), Some(pic)) = (now(app), app.pic()) else { return };
    let o = app.o.borrow().clone();
    let dpi = pic.ed.borrow().doc.dpi;
    let was = app.typist.last.replace(last);
    app.typist.goal.set(None);
    pic.ed.borrow_mut().set_text(make(&o, dpi, t.at, words, caret), &o, join && was == last && last != Last::Nothing);
    app.changed();
    if last != Last::Set {
        in_view(app);
    }
}

fn insert(app: &Rc<App>, s: &str, last: Last) {
    let Some(t) = now(app) else { return };
    let s: String = s.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
    if s.is_empty() {
        return;
    }
    let mut words = t.words;
    // Every word is a step of its own.
    let begins = words[..t.caret].ends_with(char::is_whitespace) && !s.starts_with(char::is_whitespace);
    words.insert_str(t.caret, &s);
    put(app, words, t.caret + s.len(), last, !begins);
}

/// The settings or the colour changed.
pub fn relay(app: &Rc<App>) {
    if let Some(t) = now(app) {
        put(app, t.words, t.caret, Last::Set, true);
    }
}

/// Begins a text there, or puts the caret there if it is in the one being typed.
pub fn click(app: &Rc<App>, p: Pt) {
    let Some(pic) = app.pic() else { return };
    let o = app.o.borrow().clone();
    let dpi = pic.ed.borrow().doc.dpi;
    if let Some(t) = now(app) {
        let q = p - t.at;
        let (a, b) = t.room;
        if !t.words.is_empty() && q.x >= a.x - 2.0 && q.x <= b.x + 2.0 && q.y >= a.y && q.y < b.y {
            let unit = pango::SCALE as f64;
            let to = nearest(&layout(&o, dpi, &t.words), &t.words, ((q.x - a.x) * unit) as i32, (q.y * unit) as i32);
            return go(app, to, None);
        }
    }
    // The place clicked is the middle of the first line.
    let tall = make(&o, dpi, p, String::new(), 0).tall;
    pic.ed.borrow_mut().begin_text(p - pt(0.0, tall / 2.0), &o);
    let Some(at) = now(app).map(|t| t.at) else { return };
    pic.ed.borrow_mut().set_text(make(&o, dpi, at, String::new(), 0), &o, false);
    app.typist.attend(false);
    app.changed();
}

/// The byte a place in the laid out text is nearest to.
fn nearest(l: &pango::Layout, words: &str, x: i32, y: i32) -> usize {
    let (_, i, after) = l.xy_to_index(x, y);
    let i = (i.max(0) as usize).min(words.len());
    words[i..].char_indices().nth(after.max(0) as usize).map_or(words.len(), |(n, _)| i + n)
}

/// Only the caret goes somewhere.
fn go(app: &Rc<App>, to: usize, goal: Option<i32>) {
    let Some(t) = now(app) else { return };
    put(app, t.words, to, Last::Nothing, false);
    app.typist.goal.set(goal);
}

/// The next place for the caret that way, or with `word` the next beginning of a word.
fn stop(words: &str, from: usize, on: bool, word: bool) -> usize {
    let mut places: Vec<usize> = if word {
        words.unicode_word_indices().map(|(i, _)| i).collect()
    } else {
        words.grapheme_indices(true).map(|(i, _)| i).collect()
    };
    places.push(words.len());
    if on {
        places.into_iter().find(|p| *p > from).unwrap_or(words.len())
    } else {
        places.into_iter().rev().find(|p| *p < from).unwrap_or(0)
    }
}

/// A key while there is a text to type into. Says whether it was for the text.
pub fn key(app: &Rc<App>, e: Option<&gdk::Event>, k: gdk::Key, m: gdk::ModifierType) -> bool {
    use gdk::Key as K;
    let (Some(t), Some(pic)) = (now(app), app.pic()) else { return false };
    if e.is_some_and(|e| app.typist.im.filter_keypress(e)) {
        return true;
    }
    let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
    if m.contains(gdk::ModifierType::ALT_MASK) {
        return false;
    }
    let (words, at) = (&t.words, t.caret);
    let l = layout(&app.o.borrow(), pic.ed.borrow().doc.dpi, words);
    match k {
        K::Return | K::KP_Enter if !ctrl => insert(app, "\n", Last::Typed),
        K::Tab if !ctrl => insert(app, "\t", Last::Typed),
        K::BackSpace | K::Delete | K::KP_Delete => {
            let to = stop(words, at, k != K::BackSpace, ctrl);
            let (a, b) = (at.min(to), at.max(to));
            if a < b {
                put(app, format!("{}{}", &words[..a], &words[b..]), a, Last::Rubbed, true);
            }
        }
        K::Left | K::KP_Left => go(app, stop(words, at, false, ctrl), None),
        K::Right | K::KP_Right => go(app, stop(words, at, true, ctrl), None),
        K::Home | K::KP_Home => go(app, if ctrl { 0 } else { words[..at].rfind('\n').map_or(0, |i| i + 1) }, None),
        K::End | K::KP_End => go(app, if ctrl { words.len() } else { words[at..].find('\n').map_or(words.len(), |i| at + i) }, None),
        K::Up | K::Down | K::KP_Up | K::KP_Down => {
            let c = l.cursor_pos(at as i32).0;
            let x = app.typist.goal.get().unwrap_or(c.x());
            let y = if matches!(k, K::Up | K::KP_Up) { c.y() - c.height() / 2 } else { c.y() + c.height() * 3 / 2 };
            if y >= 0 && y < l.size().1 {
                go(app, nearest(&l, words, x, y), Some(x));
            }
        }
        // Every other letter has been typed by now, or is waiting for the one after its accent.
        _ => return !ctrl && k.to_unicode().is_some_and(|c| !c.is_control()),
    }
    true
}

/// Puts what is on the clipboard into the text, if that is words. Says whether it will.
pub fn paste(app: &Rc<App>) -> bool {
    let clip = app.win.clipboard();
    if now(app).is_none() || !clip.formats().contains_type(String::static_type()) {
        return false;
    }
    let a = app.clone();
    glib::spawn_future_local(async move {
        if let Ok(Some(s)) = clip.read_text_future().await {
            insert(&a, &s.replace("\r\n", "\n").replace('\r', "\n"), Last::Nothing);
        }
    });
    true
}

/// Keeps the caret on screen.
fn in_view(app: &Rc<App>) {
    let (Some(t), Some(pic)) = (now(app), app.pic()) else { return };
    let (v, size) = (pic.view.get(), app.canvas.size());
    let o = v.origin(size);
    let p = t.at + t.foot;
    let (x, y, tall) = (o.x + p.x * v.zoom, o.y + p.y * v.zoom, t.tall * v.zoom);
    let off = |from: f64, to: f64, all: f64| {
        let edge = (all / 4.0).min(60.0);
        if to > all - edge { to - all + edge } else if from < edge { from - edge } else { 0.0 }
    };
    let (dx, dy) = (off(x, x, size.0), off(y - tall, y, size.1));
    if (dx, dy) != (0.0, 0.0) {
        canvas::change_view(app, |v, _, doc| v.pan(dx, dy, doc));
    }
}
