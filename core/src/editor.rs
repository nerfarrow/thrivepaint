//! One open picture and everything that can be done to it: what each tool does with the mouse,
//! the commands in the menus, and the steps back.

use crate::adjust::{Adjust, Subject};
use crate::blend::{acc_of, over, px_of, BlendMode};
use crate::brush::{Ink, Source, Stroke, Tip};
use crate::document::{Document, Layer};
use crate::flood::Like;
use crate::geom::{pt, Mods, Pt, Rect};
use crate::gradient;
use crate::history::History;
use crate::model::{sculpt, shape::{work::many, Set}, Detail, Drawn, Figure, Front, Looks, Sculptor};
use crate::open::{follow_link, stand, Curve, Hold, Item, Open, Text};
use crate::ops::{self, Turn};
use crate::pattern::Fill;
use crate::raster::{Raster, TILE};
use crate::selection::{ellipse_outline, rect_outline, Combine, Selection};
use crate::shapes::ShapeKind;
use crate::stroke::{Cap, Dash};
use crate::transform::{Floating, Frame, Grip, Sampling};
use crate::{effect::Stop, Px};
use std::sync::Arc;

mod carving;
mod sculpting;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    RectSelect,
    MovePixels,
    LassoSelect,
    MoveSelection,
    EllipseSelect,
    Zoom,
    MagicWand,
    Pan,
    PaintBucket,
    Gradient,
    Paintbrush,
    Eraser,
    Pencil,
    ColorPicker,
    CloneStamp,
    Recolor,
    Text,
    Line,
    Shapes,
    Model,
    /// Puts shapes on 3D models and takes them out of them.
    Solid,
    /// Cuts 3D models.
    Cut,
    /// Works on their surface with a brush.
    Sculpt,
}

impl Tool {
    /// In the order of the Tools window, two to a row.
    pub const ALL: [Tool; 23] = [
        Tool::RectSelect,
        Tool::MovePixels,
        Tool::LassoSelect,
        Tool::MoveSelection,
        Tool::EllipseSelect,
        Tool::Zoom,
        Tool::MagicWand,
        Tool::Pan,
        Tool::PaintBucket,
        Tool::Gradient,
        Tool::Paintbrush,
        Tool::Eraser,
        Tool::Pencil,
        Tool::ColorPicker,
        Tool::CloneStamp,
        Tool::Recolor,
        Tool::Text,
        Tool::Line,
        Tool::Shapes,
        Tool::Model,
        Tool::Solid,
        Tool::Cut,
        Tool::Sculpt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::RectSelect => "Rectangle Select",
            Tool::MovePixels => "Move Selected Pixels",
            Tool::LassoSelect => "Lasso Select",
            Tool::MoveSelection => "Move Selection",
            Tool::EllipseSelect => "Ellipse Select",
            Tool::Zoom => "Zoom",
            Tool::Pan => "Pan",
            Tool::Paintbrush => "Paintbrush",
            Tool::Eraser => "Eraser",
            Tool::Pencil => "Pencil",
            Tool::ColorPicker => "Color Picker",
            Tool::MagicWand => "Magic Wand",
            Tool::PaintBucket => "Paint Bucket",
            Tool::Gradient => "Gradient",
            Tool::CloneStamp => "Clone Stamp",
            Tool::Recolor => "Recolor",
            Tool::Text => "Text",
            Tool::Line => "Line / Curve",
            Tool::Shapes => "Shapes",
            Tool::Model => "3D Model",
            Tool::Solid => "3D Shape",
            Tool::Cut => "3D Cut",
            Tool::Sculpt => "3D Sculpt",
        }
    }

    /// Pressing a key again goes on to the next tool that has it.
    pub fn key(self) -> char {
        match self {
            Tool::RectSelect | Tool::LassoSelect | Tool::EllipseSelect | Tool::MagicWand => 's',
            Tool::MovePixels | Tool::MoveSelection => 'm',
            Tool::Zoom => 'z',
            Tool::Pan => 'h',
            Tool::Paintbrush => 'b',
            Tool::Eraser => 'e',
            Tool::Pencil => 'p',
            Tool::ColorPicker => 'k',
            Tool::PaintBucket => 'f',
            Tool::Gradient => 'g',
            Tool::CloneStamp => 'l',
            Tool::Recolor => 'r',
            Tool::Text => 't',
            Tool::Line | Tool::Shapes => 'o',
            Tool::Model | Tool::Solid | Tool::Cut | Tool::Sculpt => '3',
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::RectSelect => "Drag to select a rectangle. Shift keeps it square, Ctrl adds, Alt subtracts; hold the other button too to move it.",
            Tool::LassoSelect => "Drag round what you want to select. Ctrl adds, Alt subtracts.",
            Tool::EllipseSelect => "Drag to select an ellipse. Shift makes it a circle, Ctrl adds, Alt subtracts; hold the other button too to move it.",
            Tool::MovePixels => "Drag to move what is selected. Drag a corner to resize it, outside a corner or with the right button to turn it. Ctrl moves a copy.",
            Tool::MoveSelection => "Drag to move the selection without its pixels. Drag a corner to resize it, outside a corner or with the right button to turn it.",
            Tool::Zoom => "Click to zoom in, right-click to zoom out, or drag round what you want to see.",
            Tool::Pan => "Drag to move the view. With any other tool, hold Space or use the middle button.",
            Tool::Paintbrush => "Draws with the primary color; the right button uses the secondary one.",
            Tool::Eraser => "Rubs out to see-through.",
            Tool::Pencil => "Draws single pixels with the primary color; the right button uses the secondary one.",
            Tool::ColorPicker => "Click a color to make it the primary one; the right button makes it the secondary one. Ctrl looks at all layers.",
            Tool::MagicWand => "Click to select everything of that color that touches it. Shift looks everywhere, Ctrl adds, Alt subtracts. Enter finishes.",
            Tool::PaintBucket => "Click to fill what has that color; the right button uses the secondary color. Shift fills it everywhere, Ctrl looks at all layers. Enter finishes.",
            Tool::Gradient => "Drag from the primary color to the secondary; the right button goes the other way. Shift keeps to steady angles. Enter finishes.",
            Tool::CloneStamp => "Ctrl and click where to copy from, then draw where it should go.",
            Tool::Recolor => "Draws over one color with another and keeps the shading.",
            Tool::Text => "Click where the text should start and type. Esc finishes.",
            Tool::Line => "Drag to draw a line, then drag its handles to bend it. Right-drag turns it, Shift keeps to steady angles. Enter finishes.",
            Tool::Shapes => "Drag to draw the shape; A goes to the next one. Shift keeps it even, the right button turns it. Enter finishes.",
            Tool::Model => "Drag to turn the model (Shift: in steps), with the right button to roll it, with Ctrl to move it. A corner resizes it.",
            Tool::Solid => "Click the 3D model to put the shape there, or drag its size. Shift: in the middle of the face. Drag beside the model to turn it. Enter finishes.",
            Tool::Cut => "Drag a line across the 3D model to cut it there. Shift keeps to steady angles. Right-drag beside the model turns it. Enter finishes.",
            Tool::Sculpt => "Draw over the 3D model to change its shape. The right button does the opposite, Shift smooths. Drag beside the model to turn it.",
        }
    }

    pub fn selects(self) -> bool {
        matches!(self, Tool::RectSelect | Tool::LassoSelect | Tool::EllipseSelect | Tool::MagicWand)
    }

    /// Follows the mouse with a round tip or pixel by pixel.
    pub fn strokes(self) -> bool {
        self.has_tip() || matches!(self, Tool::Pencil | Tool::Sculpt)
    }

    /// What it makes can be changed until it is finished.
    pub fn stays_open(self) -> bool {
        matches!(self, Tool::MagicWand | Tool::PaintBucket | Tool::Gradient | Tool::Text | Tool::Line | Tool::Shapes | Tool::Model | Tool::Solid | Tool::Cut)
    }

    /// Only there for 3D models.
    pub fn on_models(self) -> bool {
        matches!(self, Tool::Model | Tool::Solid | Tool::Cut | Tool::Sculpt)
    }

    pub fn moves(self) -> bool {
        matches!(self, Tool::MovePixels | Tool::MoveSelection)
    }

    pub fn has_tip(self) -> bool {
        matches!(self, Tool::Paintbrush | Tool::Eraser | Tool::CloneStamp | Tool::Recolor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

/// How the Rectangle Select tool sizes what it selects.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Shape {
    #[default]
    Any,
    Ratio(f64, f64),
    Size(f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DrawMode {
    #[default]
    Outline,
    Filled,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// How letters are fitted to the pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fit {
    /// As the font draws them.
    #[default]
    Smooth,
    /// Level lines land on whole pixels.
    Sharp,
    /// So do upright ones, and the gaps between letters.
    Sharpest,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Letters {
    pub family: String,
    /// In points.
    pub size: f64,
    /// As if the picture were 96 dots to the inch, whatever it says.
    pub fixed: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub align: Align,
    pub fit: Fit,
}

impl Default for Letters {
    fn default() -> Letters {
        Letters { family: "Sans".into(), size: 12.0, fixed: false, bold: false, italic: false, underline: false, strike: false, align: Align::Left, fit: Fit::Smooth }
    }
}

/// Everything set in the toolbar and the Colors window. One set for all open pictures.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub primary: Px,
    pub secondary: Px,
    pub tip: Tip,
    /// A pen's pressure sets how big the tip is.
    pub pressure: bool,
    /// `None` is Overwrite.
    pub blend: Option<BlendMode>,
    pub combine: Combine,
    /// Every selection's edge is antialiased; off, it takes whole pixels. One setting for all of
    /// them, whenever they were made (Paint.NET's selection quality).
    pub smooth_selection: bool,
    pub size: Shape,
    pub sampling: Sampling,
    /// Moved pixels are resampled as light ("Gamma Corrected"), not as their stored numbers.
    pub gamma: bool,
    /// The Color Picker looks at the whole picture instead of the layer.
    pub pick_all: bool,
    /// Across, in pixels: 1, 3, 5, 11, 31 or 51.
    pub pick_size: i32,
    pub shape: ShapeKind,
    pub draw: DrawMode,
    /// How round the Rounded Rectangle's corners are, in pixels.
    pub corner: f64,
    pub dash: Dash,
    /// The start of a line and its end.
    pub caps: (Cap, Cap),
    pub curve: Curve,
    pub fill: Fill,
    /// 0 is only the same colour, 1 any.
    pub tolerance: f64,
    /// Fill or select that colour everywhere, not only where it touches.
    pub global: bool,
    /// Tell see-through pixels apart by the colour they'd have.
    pub straight: bool,
    /// On a 3D model a fill stops where the surface turns by more than so many degrees. 180: nowhere.
    pub edge: f64,
    pub gradient: gradient::Kind,
    pub repeat: gradient::Repeat,
    /// The gradient only fades what is there.
    pub fade: bool,
    /// Recolor replaces the secondary colour, not the one clicked.
    pub recolor_second: bool,
    pub letters: Letters,
    pub model: Looks,
    /// For shapes on them and cuts through them.
    pub carve: Set,
    /// For the brush that changes their shape.
    pub sculpt: sculpt::Set,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            tip: Tip { size: 2.0, hardness: 0.75, spacing: 0.15, smooth: true, spline: true },
            pressure: true,
            blend: Some(BlendMode::Normal),
            combine: Combine::Replace,
            smooth_selection: true,
            size: Shape::Any,
            sampling: Sampling::Bicubic,
            gamma: true,
            pick_all: false,
            pick_size: 1,
            shape: ShapeKind::Rectangle,
            draw: DrawMode::Outline,
            corner: 10.0,
            dash: Dash::Solid,
            caps: (Cap::Flat, Cap::Flat),
            curve: Curve::Spline,
            fill: Fill(0),
            tolerance: 0.5,
            global: false,
            straight: false,
            edge: 30.0,
            gradient: gradient::Kind::Linear,
            repeat: gradient::Repeat::No,
            fade: false,
            recolor_second: false,
            letters: Letters::default(),
            model: Looks::default(),
            carve: Set::default(),
            sculpt: sculpt::Set::default(),
        }
    }
}

impl Options {
    /// Takes over what something this tool made depends on, and nothing else.
    pub fn take(&mut self, t: Tool, s: &Options) {
        if !t.stays_open() {
            return;
        }
        if t == Tool::Model {
            self.model = s.model;
            return;
        }
        if t.on_models() {
            self.carve = s.carve.clone();
            if s.carve.primary {
                self.primary = s.primary;
            }
            return;
        }
        if t != Tool::MagicWand {
            (self.primary, self.blend, self.tip.smooth) = (s.primary, s.blend, s.tip.smooth);
            if t != Tool::Text {
                self.secondary = s.secondary;
            }
        }
        if matches!(t, Tool::MagicWand | Tool::PaintBucket) {
            (self.tolerance, self.global, self.straight, self.pick_all) = (s.tolerance, s.global, s.straight, s.pick_all);
        }
        if matches!(t, Tool::Shapes | Tool::Line) {
            (self.tip.size, self.dash) = (s.tip.size, s.dash);
        }
        if matches!(t, Tool::Shapes | Tool::Line | Tool::PaintBucket) {
            self.fill = s.fill;
        }
        match t {
            Tool::PaintBucket => self.edge = s.edge,
            Tool::Shapes => (self.shape, self.draw, self.corner) = (s.shape, s.draw, s.corner),
            Tool::Line => (self.caps, self.curve) = (s.caps, s.curve),
            Tool::Gradient => (self.gradient, self.repeat, self.fade) = (s.gradient, s.repeat, s.fade),
            Tool::Text => self.letters = s.letters.clone(),
            _ => {}
        }
    }

    /// Only that, the rest as it comes.
    pub fn about(&self, t: Tool) -> Options {
        let mut o = Options::default();
        o.take(t, self);
        o
    }
}

/// Where the Clone Stamp copies from.
#[derive(Clone, Copy, Debug)]
pub struct CloneFrom {
    layer: usize,
    pub at: Pt,
    /// From where you draw to where it comes from, once drawing has begun.
    pub by: Option<(i32, i32)>,
}

/// What the mouse is in the middle of doing.
enum Live {
    Idle,
    Draw { tool: Tool, stroke: Stroke, before: Raster, ink: Ink, source: Option<Source> },
    Select { tool: Tool, start: Pt, last: Pt, points: Vec<Pt>, how: Combine, old: Option<Arc<Selection>>, dragged: bool },
    Move { tool: Tool, start: Pt, from: Frame, grip: Grip, dragged: bool },
    /// `fresh` when it was begun by this very drag.
    Hold { hold: Hold, start: Pt, from: Item, fresh: bool, dragged: bool },
    Sculpt(Box<Sculptor>),
}

/// Painted on a 3D model, and not on its surface yet.
struct Wet {
    layer: usize,
    /// The model without it.
    front: Arc<Front>,
    /// What can be seen of its surface, with it.
    work: Raster,
}

pub struct Editor {
    pub doc: Document,
    /// Whether selections have antialiased edges (`Options::smooth_selection`).
    smooth_selection: bool,
    pub history: History,
    live: Live,
    wet: Option<Wet>,
    /// The model on the layer being worked on, ready to be painted on, and the one that what is still
    /// open is painted on.
    front: Option<Arc<Front>>,
    held: Option<Arc<Front>>,
    floating: Option<Floating>,
    /// The frame round a selection being moved by itself, and the selection it started as.
    outline: Option<(Frame, Arc<Selection>)>,
    /// What was drawn last and can still be changed.
    open: Option<Open>,
    pub clone_from: Option<CloneFrom>,
    /// How hard a pen presses, 0 to 1, if the tip's size goes by it: set before each press and drag.
    pub pen: Option<f64>,
    /// The last step was a nudge with the arrow keys: the next one joins it.
    nudging: bool,
    /// The same for a setting, so that a slider makes one step.
    tuning: bool,
    /// The same for the angles of a 3D model.
    posing: bool,
    /// The shape of a model is being worked on.
    pending: Option<carving::Pending>,
    said: Option<String>,
    /// A model is turned with another tool than its own.
    lent: bool,
    saved: Option<u64>,
    dirty: Rect,
    /// Goes up whenever layers, selection or steps change, so that panels know to look again.
    pub stamp: u64,
}

impl Editor {
    pub fn new(doc: Document, how: &'static str) -> Editor {
        Editor {
            smooth_selection: true,
            dirty: doc.bounds(),
            history: History::new(how, doc.clone()),
            doc,
            live: Live::Idle,
            wet: None,
            front: None,
            held: None,
            floating: None,
            outline: None,
            open: None,
            clone_from: None,
            pen: None,
            nudging: false,
            tuning: false,
            posing: false,
            pending: None,
            said: None,
            lent: false,
            saved: None,
            stamp: 1,
        }
    }

    // ---- what the window asks ----

    /// The part that has to be drawn again since the last time this was asked.
    pub fn take_dirty(&mut self) -> Rect {
        self.mold();
        std::mem::take(&mut self.dirty).and(self.doc.bounds())
    }

    pub fn is_saved(&self) -> bool {
        self.saved == Some(self.history.now().id)
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.history.now().id);
        self.stamp += 1;
    }

    /// Since it was saved 3D models were only looked at from elsewhere: a file that has the model itself,
    /// and not what it looks like, is as good as ever.
    pub fn only_turned(&self) -> bool {
        let steps = self.history.steps();
        let Some(was) = steps.iter().position(|s| self.saved == Some(s.id)) else { return false };
        let now = self.history.at();
        steps[was.min(now) + 1..=was.max(now)].iter().all(|s| matches!(s.name, "Turn 3D Model" | "Roll 3D Model" | "Resize 3D Model" | "Move 3D Model"))
    }

    /// The model that is saved as one, and its layer: the one being worked on, or else the uppermost there is.
    pub fn model(&self) -> Option<(usize, &Arc<Figure>)> {
        let of = |i: usize| Some((i, self.doc.layers.get(i)?.figure()?));
        of(self.doc.active).or_else(|| (0..self.doc.layers.len()).rev().find_map(of))
    }

    /// That model as it is written to a file: where it was split into layers by color, whole, each
    /// color of its file as the layer that shows it has it.
    pub fn model_to_save(&self) -> Option<Arc<Figure>> {
        let (_, f) = self.model()?;
        if f.pose.link == 0 {
            return Some(f.clone());
        }
        let mates: Vec<&Figure> = self.doc.layers.iter().filter_map(|l| l.figure().map(|g| &**g)).collect();
        Some(Arc::new(f.dressed(&mates)))
    }

    /// The 3D models to be drawn for the screen as they stand: layer, model and how opaque, the
    /// bottom one first. Nothing while anything else than turning, moving or resizing one goes on,
    /// where the picture holds anything but models, or one is laid over the rest otherwise than plainly:
    /// then the picture's pixels show it, as they show what is done to it.
    pub fn seen_models(&self) -> Option<Vec<(usize, Arc<Figure>, f32)>> {
        let held = match &self.live {
            Live::Idle => true,
            Live::Hold { from, .. } => matches!(from, Item::Model(_)),
            _ => false,
        };
        let quiet = self.floating.is_none() && self.wet.is_none() && self.outline.is_none() && self.pending.is_none();
        if !held || !quiet || !self.doc.only_models() || !self.open.as_ref().is_none_or(|x| matches!(x.item, Item::Model(_))) {
            return None;
        }
        let mut seen = vec![];
        for (i, l) in self.doc.layers.iter().enumerate().filter(|(_, l)| l.visible && l.opacity > 0) {
            if l.mode != BlendMode::Normal {
                return None;
            }
            seen.push((i, l.figure()?.clone(), l.opacity as f32 / 255.0));
        }
        Some(seen)
    }

    /// The picture is one of 3D models only, also while something is done to one of them that only
    /// its pixels show yet, such as a stroke of the brush.
    pub fn of_models(&self) -> bool {
        let doing = self.busy() || self.wet.is_some() || self.open.is_some() || self.floating.is_some();
        let at = self.wet.as_ref().map_or(self.doc.active, |w| w.layer);
        self.doc.layers.iter().enumerate().all(|(i, l)| l.figure().is_some() || doing && i == at && l.model.is_some())
    }

    /// There is nothing in the picture but one model.
    pub fn only_model(&self) -> bool {
        self.doc.layers.len() == 1 && self.doc.layer().figure().is_some()
    }

    pub fn busy(&self) -> bool {
        !matches!(self.live, Live::Idle)
    }

    pub fn has_floating(&self) -> bool {
        self.floating.is_some()
    }

    /// Something is waiting to be finished. A 3D model never is: it stays one.
    pub fn unfinished(&self) -> bool {
        self.floating.is_some() || self.open.is_some() && self.figure().is_none()
    }

    pub fn open(&self) -> Option<&Open> {
        self.open.as_ref()
    }

    /// Something is being drawn out for the first time, or a model turned: handles would only be in the way.
    pub fn beginning(&self) -> bool {
        matches!(self.live, Live::Hold { hold: Hold::New | Hold::Spin, .. }) || self.busy() && self.figure().is_some_and(|f| f.corners().is_none())
    }

    /// The box with handles to show for a move tool.
    pub fn frame(&self, tool: Tool) -> Option<Frame> {
        match tool {
            Tool::MovePixels => Some(match (&self.floating, &self.doc.selection) {
                (Some(f), _) => f.frame,
                (None, Some(s)) => Frame::new(s.extent()),
                (None, None) => Frame::new((pt(0.0, 0.0), pt(self.doc.w as f64, self.doc.h as f64))),
            }),
            Tool::MoveSelection => match &self.outline {
                Some((f, _)) => Some(*f),
                None => self.doc.selection.as_ref().map(|s| Frame::new(s.extent())),
            },
            _ => None,
        }
    }

    /// What to say at the bottom while something is going on.
    /// A selection is being drawn: the status bar says how big it is.
    pub fn selecting(&self) -> bool {
        matches!(self.live, Live::Select { dragged: true, .. }) || matches!(self.live, Live::Hold { dragged: true, .. }) && matches!(self.open.as_ref().map(|o| &o.item), Some(Item::Wand { .. }))
    }

    pub fn status(&self) -> Option<String> {
        match &self.live {
            Live::Select { dragged: true, .. } => {
                let b = self.doc.selection.as_ref()?.bounds();
                Some(format!("Selection top left: {}, {}. Size: {} × {}", b.x0, b.y0, b.w(), b.h()))
            }
            Live::Move { tool, grip, dragged: true, .. } => {
                let f = self.frame(*tool)?;
                let (a, b) = f.from;
                Some(match grip {
                    Grip::Turn => format!("Angle: {:.2}°", -f.angle.to_degrees()),
                    Grip::Nub(..) => format!("Size: {:.0} × {:.0}", (b.x - a.x) * f.sx.abs(), (b.y - a.y) * f.sy.abs()),
                    _ => {
                        let d = f.centre - a.mid(b);
                        format!("Moved by {:.0}, {:.0}", d.x, d.y)
                    }
                })
            }
            Live::Sculpt(s) => Some(format!("{} triangles", many(s.triangles()))),
            Live::Hold { dragged: true, hold, start, from, .. } => Some(match &self.open.as_ref()?.item {
                Item::Shape { frame, .. } => {
                    let (a, b) = frame.from;
                    match hold {
                        Hold::Frame(Grip::Turn) => format!("Angle: {:.2}°", -frame.angle.to_degrees()),
                        _ => format!("Size: {:.0} × {:.0}", (b.x - a.x) * frame.sx.abs(), (b.y - a.y) * frame.sy.abs()),
                    }
                }
                Item::Line { p, .. } if *hold == Hold::New => ruler(p[0], p[3]),
                Item::Model(f) if *hold == Hold::Spin => format!("Turned: {:.1}°. Seen from above: {:.1}°", f.pose.turn, f.pose.tilt),
                Item::Model(f) if *hold == Hold::Turn => format!("Rolled: {:.1}°", f.pose.roll),
                Item::Model(f) if *hold != Hold::Move => {
                    let c = f.corners()?;
                    format!("Size: {:.0} × {:.0}", c[2].x - c[0].x, c[2].y - c[0].y)
                }
                Item::Carve(c) if *hold != Hold::Spin => c.status(),
                Item::Carve(_) => return None,
                Item::Gradient { a, b, .. } if *hold != Hold::Move => ruler(*a, *b),
                Item::Wand { .. } => {
                    let b = self.doc.selection.as_ref()?.bounds();
                    format!("Selection top left: {}, {}. Size: {} × {}", b.x0, b.y0, b.w(), b.h())
                }
                now if *hold == Hold::Move => {
                    let d = now.handle(0.0) - from.handle(0.0);
                    format!("Moved by {:.0}, {:.0}", d.x, d.y)
                }
                _ => return Some(format!("From {:.0}, {:.0}", start.x, start.y)),
            }),
            _ => None,
        }
    }

    // ---- the mouse ----

    /// `reach` is how many pixels of the picture count as "on" a handle.
    pub fn press(&mut self, tool: Tool, o: &Options, p: Pt, b: Button, m: Mods, reach: f64) {
        if self.busy() {
            return;
        }
        if !self.take_again(tool, p, b, reach) {
            self.finish();
        }
        self.nudging = false;
        self.tuning = false;
        self.posing = false;
        if tool == Tool::Model {
            self.reach_for(p, b, reach);
        } else if self.doc.layer().figure().is_none() || tool == Tool::MovePixels && self.doc.selection.is_none() {
            self.sharpen();
        }
        if tool != Tool::MovePixels {
            self.floating = None;
        }
        if tool != Tool::MoveSelection {
            self.outline = None;
        }
        if matches!(tool, Tool::Solid | Tool::Cut) {
            return self.press_carve(tool, o, p, b, m, reach);
        }
        if tool == Tool::Sculpt {
            return self.press_sculpt(o, p, b, m);
        }
        let from = self.open.as_ref().map(|o| o.item.clone());
        match self.open.as_ref().filter(|x| x.item.tool() == tool).and_then(|x| x.hold(p, b, reach)) {
            Some(Hold::Swap) => {
                if let Some(Open { item: Item::Gradient { right, .. }, .. }) = &mut self.open {
                    *right = !*right;
                }
                self.redraw_open();
                return self.step("Change Gradient");
            }
            Some(hold) => {
                let from = from.expect("there is something to hold");
                let hold = if tool == Tool::Model && m.ctrl && !matches!(hold, Hold::Nub(_)) { Hold::Move } else { hold };
                self.live = Live::Hold { hold, start: p, from, fresh: false, dragged: false };
                return;
            }
            // What was there is finished.
            None => self.open = None,
        }
        let color = if b == Button::Left { o.primary } else { o.secondary };
        match tool {
            Tool::RectSelect | Tool::LassoSelect | Tool::EllipseSelect => {
                let how = combine_by(b, m, o);
                let old = self.doc.selection.clone();
                self.live = Live::Select { tool, start: p, last: p, points: vec![p], how, old, dragged: false };
            }
            Tool::CloneStamp if m.ctrl => {
                self.clone_from = Some(CloneFrom { layer: self.doc.active, at: p, by: None });
                self.stamp += 1;
            }
            Tool::CloneStamp if self.clone_from.is_none_or(|c| c.layer >= self.doc.layers.len()) => {}
            Tool::Paintbrush | Tool::Eraser | Tool::Pencil | Tool::CloneStamp | Tool::Recolor => {
                let front = self.front();
                let before = front.as_ref().map_or_else(|| self.doc.layer().px.clone(), |f| f.bare().clone());
                let mut source = None;
                if let (Tool::CloneStamp, Some(c)) = (tool, &mut self.clone_from) {
                    let by = *c.by.get_or_insert(((c.at.x - p.x).round() as i32, (c.at.y - p.y).round() as i32));
                    let px = if c.layer == self.doc.active { before.clone() } else { self.doc.layers[c.layer].px.clone() };
                    source = Some(Source { px, by, alpha: color[3] });
                }
                let ink = match (tool, o.blend) {
                    (Tool::Eraser, _) => Ink::Erase(color[3] as f32 / 255.0),
                    (Tool::Recolor, _) => {
                        let other = if b == Button::Left { o.secondary } else { o.primary };
                        let from = if o.recolor_second { other } else { before.get(p.x.floor() as i32, p.y.floor() as i32) };
                        Ink::Recolor { like: Like::new(from, o.tolerance, o.straight), from, to: color }
                    }
                    (_, Some(mode)) => Ink::Paint(color, mode),
                    (_, None) => Ink::Overwrite(color),
                };
                // A pattern: the brush puts the other color between its dots, the eraser leaves them.
                let (fill, gaps) = match tool {
                    Tool::Paintbrush => {
                        let other = if b == Button::Left { o.secondary } else { o.primary };
                        (o.fill, Some(o.blend.map_or(Ink::Overwrite(other), |m| Ink::Paint(other, m))))
                    }
                    Tool::Eraser => (o.fill, None),
                    _ => (Fill(0), None),
                };
                let stroke = Stroke::new(o.tip, self.doc.w, self.doc.h).patterned(fill, gaps);
                self.wet = front.map(|front| Wet { layer: self.doc.active, front, work: before.clone() });
                self.live = Live::Draw { tool, stroke, before, ink, source };
                self.draw_to(p);
            }
            Tool::MovePixels | Tool::MoveSelection => {
                let Some(frame) = self.frame(tool) else { return };
                let grip = if b == Button::Right { Grip::Turn } else { frame.grip(p, reach).unwrap_or(Grip::Move) };
                if tool == Tool::MovePixels {
                    self.lift();
                    if let Some(f) = self.floating.as_mut() {
                        f.linear = o.gamma;
                    }
                    if let Some(f) = self.floating.as_mut().filter(|_| m.ctrl && grip != Grip::Pivot) {
                        f.leave_copy(o.sampling);
                    }
                } else if self.outline.is_none() {
                    self.outline = self.doc.selection.clone().map(|s| (frame, s));
                }
                self.live = Live::Move { tool, start: p, from: frame, grip, dragged: false };
            }
            Tool::Shapes | Tool::Line | Tool::Gradient | Tool::PaintBucket | Tool::MagicWand => {
                let right = b == Button::Right;
                let (item, hold) = match tool {
                    Tool::Shapes => (Item::Shape { frame: Frame::new((p, p)), right }, Hold::New),
                    Tool::Line => (Item::Line { p: [p; 4], right }, Hold::New),
                    Tool::Gradient => (Item::Gradient { a: p, b: p, right }, Hold::New),
                    Tool::PaintBucket => (Item::Fill { at: p, right, global: m.shift, image: m.ctrl, found: None }, Hold::Move),
                    _ => (Item::Wand { at: p, global: m.shift, how: combine_by(b, m, o) }, Hold::Move),
                };
                self.begin(item.clone(), o);
                self.live = Live::Hold { hold, start: p, from: item, fresh: true, dragged: false };
                // A click is enough for these two.
                if hold == Hold::Move {
                    self.redraw_open();
                }
            }
            // Text is begun with `begin_text`, by whoever sets the letters, and a model comes from a file.
            Tool::Text | Tool::Model | Tool::Solid | Tool::Cut | Tool::Sculpt | Tool::Zoom | Tool::Pan | Tool::ColorPicker => {}
        }
    }

    // ---- what is still open ----

    fn begin(&mut self, item: Item, o: &Options) {
        let x = Open::new(item, &self.doc, o);
        self.open = Some(match self.front() {
            Some(f) => x.onto(f.figure().clone(), f.bare()),
            None => x,
        });
    }

    fn redraw_open(&mut self) {
        let Some(mut o) = self.open.take() else { return };
        if !self.fill_model(&mut o) {
            let (px, r) = o.draw(&mut self.doc);
            if let Some(px) = px {
                self.lay(o.layer, o.on.as_ref(), px);
            }
            self.dirty = self.dirty.or(r);
        }
        self.open = Some(o);
        self.stamp += 1;
    }

    /// Settings changed: what is still open follows. Says whether there was anything to do.
    pub fn tune(&mut self, o: &Options) -> bool {
        if self.busy() {
            return false;
        }
        let Some(open) = &mut self.open else { return false };
        let t = open.item.tool();
        if o.about(t) == open.o.about(t) {
            return false;
        }
        if matches!(open.item, Item::Carve(_)) {
            return self.tune_carve(o);
        }
        open.o = o.clone();
        let name = open.item.step(None);
        self.redraw_open();
        self.step_or_join(name, self.tuning);
        self.tuning = true;
        true
    }

    /// Makes a step, or changes the last one if it was the same kind of thing.
    fn step_or_join(&mut self, name: &'static str, join: bool) {
        if join {
            self.bake();
            self.follow_links();
            if same_size(&self.history.now().doc, &self.doc) {
                self.make_room();
            }
            self.history.amend(self.doc.clone(), self.floating.clone(), self.kept());
            self.stamp += 1;
        } else {
            self.step(name);
        }
    }

    /// Layers linked to a model that was changed otherwise than by standing it on its layer, such as by the
    /// Layer menu's flips and turns, follow it. The one that changed is not what the last step had.
    fn follow_links(&mut self) {
        let before: Vec<*const Figure> = self.history.now().doc.layers.iter().filter_map(|l| l.model.as_ref()).map(Arc::as_ptr).collect();
        for i in 0..self.doc.layers.len() {
            let changed = self.doc.layers[i].figure().is_some_and(|f| f.pose.link != 0 && !before.contains(&Arc::as_ptr(f)));
            if changed {
                self.dirty = self.dirty.or(follow_link(&mut self.doc, i));
            }
        }
    }

    /// One layer for each color the model in hand has from its file, in place of its own, the first
    /// color at the bottom. Each of them is all of the model and shows its own color, and the others hide
    /// what lies behind them; they turn, move and change as one. Says how many there are: 0 if there is no
    /// model or it has fewer than two colors.
    pub fn split_colors(&mut self) -> usize {
        if self.busy() {
            return 0;
        }
        self.settle();
        let i = self.doc.active;
        let Some(f) = self.doc.layers[i].figure().cloned() else { return 0 };
        let tones = f.tones();
        if tones.len() < 2 {
            return 0;
        }
        let link = 1 + self.doc.layers.iter().filter_map(|l| l.figure()).map(|f| f.pose.link).max().unwrap_or(0);
        let was = self.doc.layers.remove(i);
        let n = tones.len();
        for (k, (tone, name)) in tones.into_iter().enumerate() {
            let mut l = Layer::of_model(name, f.of_tone(tone, link));
            (l.visible, l.opacity, l.mode) = (was.visible, was.opacity, was.mode);
            self.doc.layers.insert(i + k, Arc::new(l));
        }
        self.doc.active = i + n - 1;
        self.all_dirty("Split into Layers by Color");
        self.pick_up();
        n
    }

    /// What a step remembers of what is open. A model is on its layer already.
    fn kept(&self) -> Option<Open> {
        let mut x = self.open.clone().filter(|x| !matches!(x.item, Item::Model(_)))?;
        x.spread = None;
        if let Item::Carve(c) = &mut x.item {
            c.front = None;
        }
        Some(x)
    }

    // ---- painting on 3D models ----

    /// The model on the layer being worked on, ready to be painted on.
    fn front(&mut self) -> Option<Arc<Front>> {
        let f = self.doc.layer().figure()?.clone();
        let x = self.front_of(&f);
        self.front = Some(x.clone());
        Some(x)
    }

    fn front_of(&mut self, f: &Arc<Figure>) -> Arc<Front> {
        if let Some(x) = [&self.front, &self.held].into_iter().flatten().find(|x| x.figure().same(f)) {
            // It may have been drawn better since.
            return if f.done() && !x.figure().done() { Arc::new(x.looking(f)) } else { x.clone() };
        }
        let mut f = Figure::clone(f);
        let d = f.draw((self.doc.w, self.doc.h), Detail::Fine, &Stop::default()).expect("nobody stops it");
        let x = Arc::new(f.show(d).expect("drawn just as it stands"));
        self.held = Some(x.clone());
        x
    }

    /// Whether the model on the layer being worked on can be painted on without drawing it first.
    pub fn ready(&self) -> bool {
        self.busy() || self.doc.layer().figure().is_none_or(|f| [&self.front, &self.held].into_iter().flatten().any(|x| x.figure().same(f)))
    }

    /// What was made of a layer goes there: as its pixels, or as color on the model it was made on.
    fn lay(&mut self, layer: usize, on: Option<&Arc<Figure>>, work: Raster) {
        let Some(on) = on else {
            Arc::make_mut(&mut self.doc.layers[layer]).px = work;
            return;
        };
        let front = self.front_of(on);
        let mut px = front.figure().px().clone();
        front.show(&work, &mut px, work.changed_from(front.bare()));
        let was = std::mem::replace(&mut Arc::make_mut(&mut self.doc.layers[layer]).px, px);
        self.dirty = self.dirty.or(was.changed_from(&self.doc.layers[layer].px));
        self.held = Some(front.clone());
        self.wet = Some(Wet { layer, front, work });
    }

    /// Where a stroke changed what it draws on, the layer shows it.
    fn wash(&mut self, r: Rect) {
        if let Some(w) = &self.wet {
            w.front.show(&w.work, &mut Arc::make_mut(&mut self.doc.layers[w.layer]).px, r);
        }
        self.dirty = self.dirty.or(r);
    }

    /// What was painted on a model goes onto its surface. Says whether that changed anything.
    fn bake(&mut self) -> bool {
        let Some(w) = self.wet.take() else { return true };
        let new = w.front.painted(&w.work).map(Arc::new);
        let changed = new.is_some();
        self.put_front(w.layer, new.unwrap_or(w.front));
        changed
    }

    /// The model looks like that now.
    fn put_front(&mut self, layer: usize, front: Arc<Front>) {
        self.dirty = self.dirty.or(stand(&mut self.doc, layer, front.figure()));
        if layer == self.doc.active {
            self.front = Some(front);
        }
        self.stamp += 1;
    }

    /// A fill on a model goes by its surface, also where it isn't seen, unless it is to stay within
    /// something selected or has a pattern. Says whether it was one.
    fn fill_model(&mut self, x: &mut Open) -> bool {
        let (Some(on), Item::Fill { at, right, global, .. }) = (&x.on, &x.item) else { return false };
        if x.only.is_some() || x.o.fill != Fill(0) {
            return false;
        }
        let (front, o) = (self.front_of(on), &x.o);
        let at = (at.x.floor() as i32, at.y.floor() as i32);
        let asked = ((at, o.tolerance.to_bits(), [o.global | *global, o.straight, false, false]), o.edge.to_bits());
        if x.spread.as_ref().is_none_or(|s| s.0 != asked) {
            x.spread = Some((asked, front.spread(at, |c| Like::new(c, o.tolerance, o.straight), o.global | *global, o.edge).map(Arc::new)));
        }
        let c = if *right { o.secondary } else { o.primary };
        let ink = o.blend.map_or(Ink::Overwrite(c), |m| Ink::Paint(c, m));
        let new = match &x.spread {
            Some((_, Some(to))) => Arc::new(front.inked(to, ink)),
            _ => front.clone(),
        };
        self.held = Some(front);
        self.wet = None;
        self.put_front(x.layer, new);
        true
    }

    /// Takes what is selected off the layer, or all of it, to be moved.
    fn lift(&mut self) {
        if self.floating.is_some() {
            return;
        }
        let front = if self.doc.selection.is_some() { self.front() } else { None };
        self.floating = Some(match front {
            Some(x) => Floating::lift(self.doc.active, x.bare(), self.doc.selection.clone()).onto(x.figure().clone()),
            None => {
                self.sharpen();
                Floating::of(&self.doc)
            }
        });
    }

    /// The layer above a model goes onto that model as paint, the way it lies over it.
    pub fn paint_below(&mut self) -> bool {
        self.settle();
        let i = self.doc.active;
        if i == 0 || self.doc.layers[i - 1].figure().is_none() {
            return false;
        }
        let top = self.doc.layers.remove(i);
        self.doc.active = i - 1;
        let front = self.front().expect("there is one");
        let mut work = front.bare().clone();
        if top.visible {
            work.edit_held(work.bounds(), |x, y, row| {
                let mut from = [[0; 4]; TILE];
                top.px.read_row(x, y, &mut from[..row.len()]);
                for (o, c) in row.iter_mut().zip(from).filter(|(o, c)| o[3] > 0 && c[3] > 0) {
                    *o = px_of(over(top.mode, acc_of(*o), c, top.opacity as f32 / 255.0));
                }
            });
        }
        self.lay(i - 1, Some(front.figure()), work);
        self.all_dirty("Paint onto 3D Model");
        true
    }

    /// From here on the model is an ordinary picture.
    pub fn flatten_model(&mut self) -> bool {
        self.settle();
        if self.doc.layer().figure().is_none() {
            return false;
        }
        self.doc.layer_mut().model = None;
        self.step("3D Model to Picture");
        true
    }

    // ---- 3D models ----

    /// There was one, and it was drawn over: what is left of it is pixels.
    pub fn drawn_over(&self) -> bool {
        let any = |d: &Document| d.layers.iter().any(|l| l.figure().is_some());
        !any(&self.doc) && self.history.steps()[..self.history.at()].iter().any(|s| any(&s.doc))
    }

    /// The one in hand.
    pub fn figure(&self) -> Option<&Figure> {
        match &self.open.as_ref()?.item {
            Item::Model(f) => Some(f),
            _ => None,
        }
    }

    /// Takes hold of the model on the layer being worked on. Says whether there was one to take.
    pub fn pick_up(&mut self) -> bool {
        if self.busy() || self.open.is_some() {
            return false;
        }
        let Some(f) = self.doc.layer().figure() else { return false };
        self.open = Some(Open::figure(f, &self.doc));
        self.stamp += 1;
        true
    }

    /// Goes to the layer whose model is under the pointer, unless it has hold of one there already.
    fn reach_for(&mut self, p: Pt, b: Button, reach: f64) {
        let Document { layers, active, .. } = &self.doc;
        let there = |l: &Layer| l.visible && l.figure().is_some();
        let under = |l: &Layer| there(l) && l.px.get(p.x.floor() as i32, p.y.floor() as i32)[3] > 0;
        let on_handle = self.open.as_ref().and_then(|x| x.hold(p, b, reach)).is_some_and(|h| !matches!(h, Hold::Spin | Hold::Turn));
        if !on_handle && !under(&layers[*active]) {
            let held = there(&layers[*active]);
            let to = layers.iter().rposition(|l| under(l)).or_else(|| layers.iter().rposition(|l| there(l)).filter(|_| !held));
            to.into_iter().for_each(|i| self.set_active(i));
        }
        self.pick_up();
    }

    /// A model on a layer of its own, above the one being worked on.
    pub fn add_model(&mut self, name: String, f: Figure) {
        self.settle();
        let l = Layer::of_model(name, f);
        self.doc.active += 1;
        self.doc.layers.insert(self.doc.active, Arc::new(l));
        self.all_dirty("3D Model");
        self.pick_up();
    }

    /// Changes the model in hand. `join` is whether that can be part of the last step.
    pub fn pose(&mut self, name: &'static str, join: bool, f: impl FnOnce(&mut Figure)) -> bool {
        if self.busy() {
            return false;
        }
        self.finish();
        let only = self.doc.only_models();
        let Some(Open { item: Item::Model(now), .. }) = &mut self.open else { return false };
        if only {
            now.keep_size();
        }
        let was = now.pose;
        f(now);
        if now.pose == was {
            return false;
        }
        self.redraw_open();
        self.step_or_join(name, join && self.posing && self.history.now().name == name);
        self.posing = true;
        true
    }

    /// A model whose layer doesn't look yet as it should, or only roughly so, and which layer that is.
    pub fn undrawn(&self) -> Option<(usize, &Arc<Figure>)> {
        if matches!(self.live, Live::Move { .. } | Live::Draw { .. } | Live::Sculpt(_)) {
            return None;
        }
        let n = self.doc.layers.len();
        (0..n).map(|i| (self.doc.active + i) % n).find_map(|i| Some((i, self.doc.layers[i].figure().filter(|f| !f.done())?)))
    }

    /// The next model that has to be drawn: one that doesn't look yet as it should, or else the one on the
    /// layer being worked on, so that painting on it begins at once.
    pub fn wanted(&self) -> Option<(usize, &Arc<Figure>)> {
        self.undrawn().or_else(|| Some((self.doc.active, self.doc.layer().figure().filter(|_| !self.ready() && !self.sculpting())?)))
    }

    /// What `Figure::draw` made of the model on a layer goes there. No step: nothing else was done.
    pub fn show_drawn(&mut self, i: usize, d: Drawn) {
        let Some(f) = self.doc.layers.get(i).and_then(|l| l.figure()).filter(|f| f.fits(&d)) else { return };
        let was = f.clone();
        let mut f = Figure::clone(f);
        let front = f.show(d).map(Arc::new);
        if i == self.doc.active && front.is_some() {
            self.front = front;
            // It looked like that already.
            if was.done() {
                return;
            }
        }
        self.dirty = self.dirty.or(stand(&mut self.doc, i, &f));
        self.history.each_layer_now(|j, l| {
            if j == i && !matches!(self.live, Live::Hold { .. }) && l.figure().is_some_and(|g| g.same(&was)) {
                *l = self.doc.layers[i].clone();
            }
        });
        if let Some(x) = self.open.as_mut().filter(|x| x.layer == i) {
            if let Item::Model(now) = &mut x.item {
                *now = f;
            }
        }
        self.stamp += 1;
    }

    /// Draws every model as well as it goes, before something else is done with the picture.
    pub fn sharpen(&mut self) {
        self.finish();
        for _ in 0..self.doc.layers.len() {
            let Some((i, f)) = self.undrawn() else { return };
            if let Some(d) = f.draw((self.doc.w, self.doc.h), Detail::Fine, &Stop::default()) {
                self.show_drawn(i, d);
            }
        }
    }

    /// Starts an empty text at a place. Nothing is drawn until something is typed.
    pub fn begin_text(&mut self, at: Pt, o: &Options) {
        self.put_down();
        let t = Text { at: pt(at.x.round(), at.y.round()), ..Text::default() };
        self.begin(Item::Text(t), o);
        self.stamp += 1;
    }

    pub fn text(&self) -> Option<&Text> {
        match &self.open.as_ref()?.item {
            Item::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Other words, a moved caret or other letters. `join` is whether it is part of the last step.
    pub fn set_text(&mut self, to: Text, o: &Options, join: bool) {
        let Some(open) = &mut self.open else { return };
        let Item::Text(was) = &open.item else { return };
        let same = was.words == to.words && (to.words.is_empty() || o.about(Tool::Text) == open.o.about(Tool::Text));
        let first = was.words.is_empty() && self.history.now().open.as_ref().is_none_or(|o| !matches!(&o.item, Item::Text(t) if t.at == to.at));
        let name = if was.words != to.words { "Text" } else { "Change Text" };
        open.item = Item::Text(to);
        open.o = o.clone();
        if same {
            // Only the caret went somewhere.
            self.stamp += 1;
            return;
        }
        self.redraw_open();
        // Moved in between: what comes after that is a step of its own again.
        self.step_or_join(name, join && !first && self.history.now().name == name);
    }

    /// `both` is whether the other mouse button is held too.
    pub fn drag(&mut self, o: &Options, p: Pt, m: Mods, both: bool) {
        let all = self.doc.bounds();
        match &mut self.live {
            Live::Idle => {}
            Live::Draw { .. } => self.draw_to(p),
            Live::Sculpt(s) => s.to(p),
            Live::Select { tool, start, last, points, how, old, dragged } => {
                let by = p - *last;
                *last = p;
                if both {
                    *start = *start + by;
                    points.iter_mut().for_each(|q| *q = *q + by);
                } else {
                    points.push(p);
                }
                *dragged = true;
                let smooth = o.smooth_selection;
                let new = match tool {
                    Tool::LassoSelect => Selection::new(vec![points.clone()], all, smooth),
                    _ => {
                        let r = drag_rect(*start, p, m.shift, if *tool == Tool::RectSelect { o.size } else { Shape::Any }, all);
                        if r.is_empty() {
                            None
                        } else if *tool == Tool::RectSelect {
                            Selection::new(vec![rect_outline(r.and(all))], all, true)
                        } else {
                            let outline = ellipse_outline(pt(r.x0 as f64, r.y0 as f64), pt(r.x1 as f64, r.y1 as f64));
                            Selection::new(vec![outline], all, smooth)
                        }
                    }
                };
                // Only what is in the picture counts, so its frame later fits what you see.
                let new = match new {
                    Some(s) if s.bounds().and(all) != s.bounds() => Selection::combine(Some(&s), Selection::rect(all, all), Combine::Intersect, all),
                    s => s,
                };
                self.doc.selection = Selection::combine(old.as_deref(), new, *how, all).map(Arc::new);
            }
            Live::Move { tool, start, from, grip, dragged } => {
                if !*dragged && start.dist(p) == 0.0 {
                    return;
                }
                *dragged = true;
                let frame = from.dragged(*grip, *start, p, m);
                let tool = *tool;
                // A big picture being turned: keep up with the hand first, do it well at the end.
                let how = if o.sampling != Sampling::Nearest && self.doc.w * self.doc.h > 2_000_000 { Sampling::Bilinear } else { o.sampling };
                self.set_frame(tool, frame, how);
            }
            Live::Hold { hold, start, from, dragged, .. } => {
                if !*dragged && start.dist(p) == 0.0 {
                    return;
                }
                *dragged = true;
                let mut to = from.dragged(*hold, *start, p, m, o);
                if let Some(x) = &mut self.open {
                    if let (Item::Model(to), Item::Model(now)) = (&mut to, &x.item) {
                        to.go_on_from(now);
                    }
                    x.item = to;
                }
                let hold = *hold;
                self.room_while_held();
                if !self.carve_follows(hold) {
                    self.redraw_open();
                }
            }
        }
    }

    pub fn release(&mut self, o: &Options) {
        match std::mem::replace(&mut self.live, Live::Idle) {
            Live::Idle => {}
            Live::Hold { fresh, dragged, hold, .. } => {
                if self.let_carve_go(hold, fresh, dragged) {
                    return;
                }
                let name = self.open.as_ref().map_or("", |x| if fresh { x.item.tool().label() } else { x.item.step(Some(hold)) });
                if dragged || fresh && hold != Hold::New {
                    self.step(name);
                } else if fresh {
                    // A click that went nowhere draws nothing.
                    self.open = None;
                }
            }
            Live::Draw { tool, mut stroke, before, ink, source } => {
                if tool != Tool::Pencil {
                    let r = stroke.finish();
                    let only = self.doc.selection.clone();
                    stroke.apply_from(self.paper(), &before, r, ink, only.as_deref().map(|s| s.mask()), source.as_ref());
                    self.wash(r);
                }
                let touched = stroke.touched;
                if self.wet.is_some() {
                    // Beside a model there is nothing to paint on.
                    if self.bake() {
                        self.step(tool.label());
                    }
                } else if !touched.is_empty() {
                    self.doc.layer_mut().px.tidy(touched);
                    self.step(tool.label());
                }
            }
            Live::Sculpt(s) => self.sculpted(*s),
            Live::Select { dragged: true, tool, .. } => self.step(tool.label()),
            Live::Select { how, old, .. } => {
                // A click that went nowhere lets go of what was selected.
                if how == Combine::Replace && old.is_some() {
                    self.doc.selection = None;
                    self.step("Deselect");
                }
            }
            Live::Move { dragged: false, .. } => {}
            Live::Move { tool, .. } => {
                if let (Tool::MovePixels, Some(f)) = (tool, &self.floating) {
                    let frame = f.frame;
                    self.set_frame(tool, frame, o.sampling);
                }
                self.step(tool.label());
            }
        }
    }

    /// Forgets the drag that is going on: the picture is as it was before it.
    pub fn cancel(&mut self, tool: Tool) {
        if self.busy() {
            self.live = Live::Idle;
            self.wet = None;
            self.lent = false;
            self.go_to(self.history.at(), tool);
        }
    }

    fn draw_to(&mut self, p: Pt) {
        let Live::Draw { tool, stroke, before, ink, source } = &mut self.live else { return };
        let r = if *tool == Tool::Pencil { stroke.pixels_to(p) } else { stroke.to_pressed(p, self.pen.unwrap_or(1.0)) };
        let only = self.doc.selection.clone();
        let to = match &mut self.wet {
            Some(w) => &mut w.work,
            None => &mut Arc::make_mut(&mut self.doc.layers[self.doc.active]).px,
        };
        stroke.apply_from(to, before, r, *ink, only.as_deref().map(|s| s.mask()), source.as_ref());
        self.wash(r);
    }

    /// What a stroke draws on.
    fn paper(&mut self) -> &mut Raster {
        match &mut self.wet {
            Some(w) => &mut w.work,
            None => &mut self.doc.layer_mut().px,
        }
    }

    fn set_frame(&mut self, tool: Tool, frame: Frame, how: Sampling) {
        if tool == Tool::MoveSelection {
            if let Some((f, s)) = &mut self.outline {
                *f = frame;
                self.doc.selection = s.moved(frame.affine()).map(Arc::new);
            }
        } else if let Some(f) = &mut self.floating {
            let was = f.landing();
            f.frame = frame;
            let (px, i) = (f.put_down(how), f.layer);
            self.dirty = self.dirty.or(was).or(f.landing());
            if self.doc.selection.is_some() {
                self.doc.selection = f.selection();
            }
            let (model, on) = (f.model(&px), f.on.clone());
            self.lay(i, on.as_ref(), px);
            if model.is_some() {
                Arc::make_mut(&mut self.doc.layers[i]).model = model;
            }
        }
        self.stamp += 1;
    }

    /// Moves what a move tool has hold of with the arrow keys. Says whether there was anything.
    pub fn nudge(&mut self, tool: Tool, o: &Options, dx: f64, dy: f64) -> bool {
        if self.busy() {
            return false;
        }
        let joins = self.nudging;
        if matches!(self.open.as_ref().map(|x| &x.item), Some(Item::Carve(_))) && matches!(tool, Tool::Solid | Tool::Cut) {
            self.nudge_carve(pt(dx, dy), joins);
            return true;
        }
        if let Some(x) = self.open.as_mut().filter(|x| x.item.tool() == tool) {
            x.item = x.item.moved(pt(dx, dy));
            let name = x.item.step(Some(Hold::Move));
            self.redraw_open();
            self.step_or_join(name, joins);
            self.nudging = true;
            return true;
        }
        if !tool.moves() {
            return false;
        }
        let Some(mut frame) = self.frame(tool) else { return false };
        if tool == Tool::MovePixels {
            self.lift();
            if let Some(f) = self.floating.as_mut() {
                f.linear = o.gamma;
            }
        } else if self.outline.is_none() {
            self.outline = self.doc.selection.clone().map(|s| (frame, s));
        }
        frame.centre = frame.centre + pt(dx, dy);
        self.set_frame(tool, frame, o.sampling);
        self.step_or_join(tool.label(), joins);
        self.nudging = true;
        true
    }

    /// The colour at `p`, for the Color Picker. `None` outside the picture.
    pub fn pick(&mut self, p: Pt, o: &Options, all: bool) -> Option<Px> {
        let (x, y) = (p.x.floor() as i32, p.y.floor() as i32);
        if !self.doc.bounds().contains(x, y) {
            return None;
        }
        let n = o.pick_size / 2;
        let r = Rect::new(x - n, y - n, x + n + 1, y + n + 1).and(self.doc.bounds());
        let mut px = vec![[0; 4]; (r.w() * r.h()) as usize];
        if all || o.pick_all {
            self.doc.compose(r, &mut px, r.w() as usize);
        } else {
            // Of a model its own color, not what the light makes of it.
            let front = self.front();
            let from = front.as_ref().map_or(&self.doc.layer().px, |f| f.bare());
            for (y, row) in (r.y0..).zip(px.chunks_mut(r.w() as usize)) {
                from.read_row(r.x0, y, row);
            }
        }
        if let [one] = px[..] {
            return Some(one);
        }
        let mut sum = [0.0f32; 4];
        for a in px.iter().map(|p| acc_of(*p)) {
            for i in 0..4 {
                sum[i] += a[i] / px.len() as f32;
            }
        }
        Some(px_of(sum))
    }

    // ---- steps ----

    /// Remembers the picture as it is now as a new step.
    /// Paint.NET's selection quality: one setting for every selection, the one there now, ones
    /// made later and ones brought back by Undo. Says whether the one there changed.
    pub fn selection_quality(&mut self, smooth: bool) -> bool {
        self.smooth_selection = smooth;
        if self.busy() {
            return false;
        }
        self.resmooth()
    }

    fn resmooth(&mut self) -> bool {
        match &self.doc.selection {
            Some(s) if s.smooth() != self.smooth_selection && !s.on_pixels() => {
                self.doc.selection = Some(Arc::new(s.with_quality(self.smooth_selection)));
                self.stamp += 1;
                true
            }
            _ => false,
        }
    }

    /// A picture of nothing but 3D models grows round them (`ops::make_room`), when nothing is going on
    /// that holds places in it. The model in hand goes along.
    fn make_room(&mut self) {
        let idle = matches!(self.live, Live::Idle) && self.floating.is_none() && self.wet.is_none() && self.outline.is_none() && self.pending.is_none();
        if !idle || !self.open.as_ref().is_none_or(|x| matches!(x.item, Item::Model(_))) {
            return;
        }
        let was = self.doc.at;
        if !ops::make_room(&mut self.doc, false) {
            return;
        }
        let by = pt((was.0 - self.doc.at.0) as f64, (was.1 - self.doc.at.1) as f64);
        if let Some(x) = self.open.take() {
            self.open = self.doc.layers.get(x.layer).and_then(|l| l.figure()).map(|f| {
                let mut o = Open::figure(f, &self.doc);
                (o.layer, o.o) = (x.layer, x.o);
                o
            });
        }
        if let Some(c) = &mut self.clone_from {
            c.at = c.at + by;
        }
        (self.front, self.held) = (None, None);
        self.dirty = self.doc.bounds();
        self.stamp += 1;
    }

    /// A model alone in its picture that is moved or made larger has the picture grow round it at once,
    /// so that it is never cut off. What the hand began with goes along.
    fn room_while_held(&mut self) {
        let Some(Open { item: Item::Model(now), .. }) = &self.open else { return };
        let need = self.doc.bounds().or(now.room());
        let was = self.doc.at;
        if !self.doc.only_models() || need == self.doc.bounds() || !ops::grow_to(&mut self.doc, need) {
            return;
        }
        let (dx, dy) = (was.0 - self.doc.at.0, was.1 - self.doc.at.1);
        let size = (self.doc.w, self.doc.h);
        let moved = |f: &Figure| f.moved_by(pt(dx as f64, dy as f64), ops::moved(f.px(), size, dx, dy, None));
        if let Live::Hold { start, from, .. } = &mut self.live {
            *start = *start + pt(dx as f64, dy as f64);
            if let Item::Model(f) = from {
                *f = moved(f);
            }
        }
        if let Some(x) = self.open.take() {
            self.open = match &x.item {
                Item::Model(f) => {
                    let mut o = Open::figure(&moved(f), &self.doc);
                    (o.layer, o.o) = (x.layer, x.o);
                    Some(o)
                }
                _ => Some(x),
            };
        }
        if let Some(c) = &mut self.clone_from {
            c.at = c.at + pt(dx as f64, dy as f64);
        }
        (self.front, self.held) = (None, None);
        self.dirty = self.doc.bounds();
        self.stamp += 1;
    }

    fn step(&mut self, name: &'static str) {
        self.resmooth();
        self.bake();
        // Drawn over: no longer a model, and nothing keeps its file in memory.
        for l in self.doc.layers.iter_mut().filter(|l| l.model.is_some() && l.figure().is_none()) {
            Arc::make_mut(l).model = None;
        }
        self.follow_links();
        // A step that gave the picture another size is what someone wanted of the picture itself.
        if same_size(&self.history.now().doc, &self.doc) {
            self.make_room();
        }
        self.history.push(name, self.doc.clone(), self.floating.clone(), self.kept());
        self.nudging = false;
        self.tuning = false;
        self.posing = false;
        self.stamp += 1;
    }

    pub fn go_to(&mut self, step: usize, tool: Tool) {
        if self.busy() || step >= self.history.steps().len() {
            return;
        }
        self.pending = None;
        self.wet = None;
        // Taken back on the layer where it was done, which need not be the one of the step before.
        let back = (step < self.history.at()).then(|| self.history.steps()[step + 1].doc.clone());
        let s = self.history.go(step);
        let (mut doc, floating, open) = (s.doc.clone(), s.floating.clone(), s.open.clone());
        if let Some(b) = back.filter(|b| same_order(b, &doc)) {
            doc.active = b.active;
        }
        self.dirty = self.dirty.or(differ(&self.doc, &doc));
        let was = std::mem::replace(&mut self.doc, doc).active;
        self.resmooth();
        // Pixels that were loose then can be moved on, if the tool for it is at hand.
        self.floating = floating.filter(|_| tool == Tool::MovePixels);
        self.open = open.filter(|o| o.item.tool() == tool);
        self.outline = None;
        self.nudging = false;
        self.tuning = false;
        self.posing = false;
        self.stamp += 1;
        if tool == Tool::Model {
            // The one in hand stays in hand.
            if self.doc.layers.get(was).is_some_and(|l| l.figure().is_some()) {
                self.doc.active = was;
            }
            self.pick_up();
        }
    }

    #[cfg(test)]
    fn undo_all(&mut self, tool: Tool) -> bool {
        while self.history.can_undo() {
            self.undo(tool);
        }
        true
    }

    pub fn undo(&mut self, tool: Tool) {
        // What isn't done yet is no step.
        if self.call_off(tool) {
            return;
        }
        if self.history.can_undo() {
            self.go_to(self.history.at() - 1, tool);
        }
    }

    pub fn redo(&mut self, tool: Tool) {
        if self.history.can_redo() {
            self.go_to(self.history.at() + 1, tool);
        }
    }

    /// Ends whatever is still open: loose pixels, a frame, a shape, a text.
    pub fn put_down(&mut self) {
        self.finish();
        self.floating = None;
        self.open = None;
        self.held = None;
        self.outline = None;
        self.nudging = false;
        self.tuning = false;
        self.posing = false;
    }

    fn settle(&mut self) {
        self.release(&Options::default());
        self.put_down();
        self.sharpen();
    }

    // ---- selecting ----

    pub fn select_all(&mut self) {
        self.settle();
        self.doc.selection = Selection::rect(self.doc.bounds(), self.doc.bounds()).map(Arc::new);
        self.step("Select All");
    }

    pub fn deselect(&mut self) {
        self.settle();
        if self.doc.selection.take().is_some() {
            self.step("Deselect");
        }
    }

    /// Edit > Paste Selection: outlines from the clipboard, instead of the selection or joined with it.
    pub fn paste_selection(&mut self, outlines: Vec<Vec<Pt>>, how: Combine) {
        self.settle();
        let all = self.doc.bounds();
        let smooth = outlines.iter().flatten().any(|p| p.x.fract() != 0.0 || p.y.fract() != 0.0);
        let old = self.doc.selection.take();
        self.doc.selection = Selection::combine(old.as_deref(), Selection::new(outlines, all, smooth), how, all).map(Arc::new);
        self.step("Paste Selection");
    }

    pub fn invert_selection(&mut self) {
        self.settle();
        let all = self.doc.bounds();
        self.doc.selection = match &self.doc.selection {
            Some(s) => s.inverted(),
            None => Selection::rect(all, all),
        }
        .map(Arc::new);
        self.step("Invert Selection");
    }

    /// Every selected pixel through `f`, faded where it is only partly selected.
    fn each_selected(&mut self, ink: Ink, name: &'static str) {
        let s = self.doc.selection.clone();
        let mask = s.as_deref().map(|s| s.mask());
        let area = mask.map_or(self.doc.bounds(), |m| m.area);
        let front = self.front();
        if let (Some(f), None) = (&front, mask) {
            // All of a model, also what isn't seen. Rubbed out it has the colors again that it came with.
            let rubs = matches!(ink, Ink::Erase(_));
            if !rubs || f.figure().is_painted() {
                let new = if rubs { f.plain() } else { f.all_inked(ink) };
                self.put_front(self.doc.active, Arc::new(new));
                self.step(name);
            }
            return;
        }
        self.wet = front.map(|front| Wet { layer: self.doc.active, work: front.bare().clone(), front });
        self.paper().edit(area, |x, y, row| {
            for (x, p) in (x..).zip(row) {
                let k = mask.map_or(255, |m| m.get(x, y)) as f32 / 255.0;
                *p = crate::brush::ink_px(ink, *p, k);
            }
        });
        self.paper().tidy(area);
        self.wash(area);
        self.step(name);
    }

    pub fn erase_selection(&mut self) {
        self.settle();
        let was = self.history.now().id;
        self.each_selected(Ink::Erase(1.0), "Erase Selection");
        if self.history.now().id != was && self.doc.selection.take().is_some() {
            // One step: the pixels and the selection go together.
            self.history.amend(self.doc.clone(), None, None);
        }
    }

    pub fn fill_selection(&mut self, color: Px) {
        self.settle();
        self.each_selected(Ink::Paint(color, BlendMode::Normal), "Fill Selection");
    }

    // ---- the clipboard ----

    /// What is selected of the layer, or with `merged` of the picture as it looks.
    pub fn copy(&mut self, merged: bool) -> (u32, u32, Vec<Px>) {
        self.sharpen();
        if merged {
            ops::cut_out(&self.doc, &self.doc.flat())
        } else {
            ops::cut_out(&self.doc, &self.doc.layer().px)
        }
    }

    pub fn cut(&mut self) -> (u32, u32, Vec<Px>) {
        self.settle();
        let out = self.copy(false);
        let was = self.history.now().id;
        self.erase_selection();
        if self.history.now().id != was {
            self.history.rename("Cut");
        }
        self.stamp += 1;
        out
    }

    /// Pasted pixels stay loose: the caller switches to the tool that moves them.
    /// `view` is the part of the picture on screen; they land in it.
    pub fn paste(&mut self, w: u32, h: u32, px: Vec<Px>, view: Rect) {
        self.settle();
        let at = landing_spot(w, h, self.doc.bounds(), view);
        let i = self.doc.active;
        let f = match self.front() {
            Some(x) => Floating::pasted(i, x.bare(), at, w, h, px).onto(x.figure().clone()),
            None => Floating::pasted(i, &self.doc.layers[i].px, at, w, h, px),
        };
        self.drop_in(f, "Paste");
    }

    pub fn paste_layer(&mut self, w: u32, h: u32, px: Vec<Px>, view: Rect) {
        self.settle();
        self.insert_layer(Raster::new(self.doc.w, self.doc.h));
        let at = landing_spot(w, h, self.doc.bounds(), view);
        let i = self.doc.active;
        let f = Floating::pasted(i, &self.doc.layers[i].px, at, w, h, px);
        self.drop_in(f, "Paste into New Layer");
    }

    fn drop_in(&mut self, f: Floating, name: &'static str) {
        let i = f.layer;
        self.doc.selection = f.selection();
        self.lay(i, f.on.as_ref(), f.put_down(Sampling::Nearest));
        self.dirty = self.dirty.or(f.landing());
        self.floating = Some(f);
        self.step(name);
    }

    // ---- layers ----

    fn insert_layer(&mut self, px: Raster) {
        let l = Layer::new(self.doc.fresh_name(), px);
        self.doc.active += 1;
        self.doc.layers.insert(self.doc.active, Arc::new(l));
    }

    fn all_dirty(&mut self, name: &'static str) {
        self.dirty = self.doc.bounds();
        self.step(name);
    }

    pub fn set_active(&mut self, i: usize) {
        if i < self.doc.layers.len() && i != self.doc.active {
            self.settle();
            self.doc.active = i;
            self.stamp += 1;
        }
    }

    pub fn add_layer(&mut self) {
        self.settle();
        self.insert_layer(Raster::new(self.doc.w, self.doc.h));
        self.step("New Layer");
    }

    /// Layers from other files, above the active one. The canvas grows if one of them is larger.
    pub fn import(&mut self, layers: Vec<Layer>) {
        self.settle();
        let (w, h) = (self.doc.w, self.doc.h);
        let most = |now: u32, of: fn(Rect) -> i32| layers.iter().map(|l| of(l.px.bounds()) as u32).fold(now, u32::max);
        let (wide, high) = (most(w, |r| r.w()), most(h, |r| r.h()));
        if (wide, high) != (w, h) {
            ops::canvas_size(&mut self.doc, wide, high, (0, 0), [0; 4]);
        }
        for mut l in layers {
            if l.px.bounds() != self.doc.bounds() {
                let mut px = Raster::new(wide, high);
                px.edit(l.px.bounds(), |x, y, row| l.px.read_row(x, y, row));
                px.tidy(px.bounds());
                l.px = px;
            }
            l.background = false;
            self.doc.active += 1;
            self.doc.layers.insert(self.doc.active, Arc::new(l));
        }
        self.all_dirty("Import From File");
    }

    pub fn duplicate_layer(&mut self) {
        self.settle();
        let mut l = self.doc.layer().clone();
        l.name = self.doc.fresh_name();
        l.background = false;
        self.doc.active += 1;
        self.doc.layers.insert(self.doc.active, Arc::new(l));
        self.all_dirty("Duplicate Layer");
    }

    pub fn delete_layer(&mut self) {
        if self.doc.layers.len() > 1 {
            self.settle();
            self.doc.layers.remove(self.doc.active);
            self.doc.active = self.doc.active.saturating_sub(1);
            self.all_dirty("Delete Layer");
        }
    }

    pub fn merge_down(&mut self) {
        self.settle();
        if ops::merge_down(&mut self.doc) {
            self.all_dirty("Merge Layer Down");
        }
    }

    /// Puts the layer being worked on at place `to`, 0 being the bottom.
    pub fn move_layer(&mut self, from: usize, to: usize) {
        let to = to.min(self.doc.layers.len() - 1);
        if from == to || from >= self.doc.layers.len() {
            return;
        }
        self.settle();
        let l = self.doc.layers.remove(from);
        self.doc.layers.insert(to, l);
        self.doc.active = to;
        self.all_dirty(if to > from { "Move Layer Up" } else { "Move Layer Down" });
    }

    /// Changes a layer's name, visibility, opacity or blending.
    pub fn set_layer(&mut self, i: usize, name: &'static str, f: impl FnOnce(&mut Layer)) {
        self.settle();
        f(Arc::make_mut(&mut self.doc.layers[i]));
        self.all_dirty(name);
    }

    /// The same without a step, to see what it would look like; `stop_trying` takes it back.
    pub fn try_layer(&mut self, i: usize, f: impl FnOnce(&mut Layer)) {
        self.settle();
        f(Arc::make_mut(&mut self.doc.layers[i]));
        self.dirty = self.doc.bounds();
    }

    pub fn stop_trying(&mut self) {
        let active = self.doc.active;
        self.doc = self.history.now().doc.clone();
        self.doc.active = active;
        self.dirty = self.doc.bounds();
        self.stamp += 1;
    }

    // ---- adjustments ----

    /// What an adjustment starts from. Whatever is still open is finished first.
    pub fn subject(&mut self) -> Subject {
        self.settle();
        Subject::of(&self.doc)
    }

    /// Shows other pixels in the layer without a step; `stop_trying` takes them back.
    pub fn try_pixels(&mut self, px: Raster) {
        self.settle();
        self.dirty = self.dirty.or(px.changed_from(&self.doc.layer().px));
        self.doc.layer_mut().px = px;
    }

    /// The same for good, as one step.
    pub fn set_pixels(&mut self, name: &'static str, px: Raster) {
        self.try_pixels(px);
        self.step(name);
    }

    /// What an adjustment starts from: the layer, or the colors of the surface of a 3D model.
    pub fn colors(&mut self) -> Subject {
        let s = self.subject();
        match self.front() {
            Some(f) => s.but(f.bare().clone()),
            None => s,
        }
    }

    /// Shows what an adjustment made of those, without a step; `stop_trying` takes it back.
    pub fn try_colors(&mut self, px: Raster) {
        // It is still there while something is tried on it, if only by name.
        let Some(on) = self.doc.layer().model.clone() else { return self.try_pixels(px) };
        self.lay(self.doc.active, Some(&on), px);
        self.wet = None;
        self.dirty = self.doc.bounds();
    }

    /// The same for good, as one step. On a model with nothing selected also what isn't seen of it changes.
    pub fn set_colors(&mut self, a: &Adjust, px: Raster) {
        self.settle();
        let Some(f) = self.front() else { return self.set_pixels(a.name(), px) };
        if self.doc.selection.is_some() || a.looks_round() {
            self.lay(self.doc.active, Some(f.figure()), px);
            return self.all_dirty(a.name());
        }
        // What goes by how many pixels have which color goes by those that are seen.
        let a = match a {
            Adjust::AutoLevel => &Adjust::Levels(Subject::all(f.bare().clone()).histogram().auto()),
            a => a,
        };
        self.put_front(self.doc.active, Arc::new(f.recolored(|px| Subject::all(px).with(a))));
        self.all_dirty(a.name());
    }

    pub fn adjust(&mut self, a: &Adjust) {
        let px = self.colors().with(a);
        self.set_colors(a, px);
    }

    pub fn turn_layer(&mut self, t: Turn) {
        self.settle();
        ops::turn_layer(&mut self.doc, t);
        self.all_dirty(t.name());
    }

    // ---- the whole picture ----

    pub fn turn(&mut self, t: Turn) {
        self.settle();
        ops::turn(&mut self.doc, t);
        self.all_dirty(t.name());
    }

    pub fn resize(&mut self, w: u32, h: u32, dpi: f64, how: Sampling, lit: bool) {
        self.settle();
        if (w, h) != (self.doc.w, self.doc.h) {
            ops::resize(&mut self.doc, w, h, how, lit);
        }
        self.doc.dpi = dpi;
        self.all_dirty("Resize");
    }

    pub fn canvas_size(&mut self, w: u32, h: u32, dpi: f64, anchor: (u8, u8), fill: Px) {
        self.settle();
        ops::canvas_size(&mut self.doc, w, h, anchor, fill);
        self.doc.dpi = dpi;
        self.all_dirty("Canvas Size");
    }

    pub fn crop(&mut self) {
        self.settle();
        if ops::crop(&mut self.doc) {
            self.all_dirty("Crop to Selection");
        }
    }

    pub fn flatten(&mut self) {
        self.settle();
        ops::flatten(&mut self.doc);
        self.all_dirty("Flatten");
    }

    /// Image > Color Profile. `convert`: the colors stay what they are and every number changes to say them
    /// in the other profile (none = sRGB), on 3D models too, also where they aren't seen. Otherwise the
    /// numbers stay and are said to be in that profile ("Assign"). A profile that can't be used changes nothing.
    pub fn set_profile(&mut self, icc: Option<&[u8]>, convert: bool) -> bool {
        if icc.is_some_and(|i| crate::color::name(i).is_none()) {
            return false;
        }
        self.settle();
        if convert {
            if let Some(c) = crate::color::Convert::new(self.doc.profile().as_deref(), icc).map(Arc::new) {
                for i in 0..self.doc.layers.len() {
                    if let Some(f) = self.doc.layers[i].figure().cloned() {
                        let (front, c) = (self.front_of(&f), c.clone());
                        let new = front.recolored(move |mut r| {
                            r.edit_held(r.bounds(), |_, _, row| c.run(row));
                            r
                        });
                        self.put_front(i, Arc::new(new));
                    } else {
                        let l = Arc::make_mut(&mut self.doc.layers[i]);
                        l.px.edit_held(l.px.bounds(), |_, _, row| c.run(row));
                    }
                }
            }
        }
        self.doc.set_profile(icc);
        self.all_dirty(if convert { "Convert Color Profile" } else { "Assign Color Profile" });
        true
    }
}

/// Where something pasted goes: the top left of what is on screen, but inside the picture if it fits.
fn landing_spot(w: u32, h: u32, all: Rect, view: Rect) -> (i32, i32) {
    let v = view.and(all);
    let v = if v.is_empty() { all } else { v };
    let one = |at: i32, size: u32, end: i32| at.min(end - size as i32).max(0);
    (one(v.x0, w, all.x1), one(v.y0, h, all.y1))
}

/// The same number of layers, and none of them in another place.
fn same_order(a: &Document, b: &Document) -> bool {
    a.layers.len() == b.layers.len() && a.layers.iter().zip(&b.layers).all(|(l, m)| Arc::ptr_eq(l, m) || !b.layers.iter().any(|m| Arc::ptr_eq(l, m)))
}

/// Where two versions of a picture look different.
fn differ(a: &Document, b: &Document) -> Rect {
    let all = a.bounds().or(b.bounds());
    if (a.w, a.h, a.layers.len()) != (b.w, b.h, b.layers.len()) {
        return all;
    }
    let mut r = Rect::EMPTY;
    for (x, y) in a.layers.iter().zip(&b.layers) {
        if Arc::ptr_eq(x, y) {
            continue;
        }
        if (x.visible, x.opacity, x.mode) != (y.visible, y.opacity, y.mode) {
            return all;
        }
        r = r.or(x.px.changed_from(&y.px));
    }
    r
}

/// How a new selection joins the one that is there: the keys say it, or the toolbar.
fn combine_by(b: Button, m: Mods, o: &Options) -> Combine {
    match (b, m.ctrl, m.alt) {
        (Button::Left, true, _) => Combine::Add,
        (Button::Left, _, true) => Combine::Subtract,
        (Button::Right, true, _) => Combine::Invert,
        (Button::Right, _, true) => Combine::Intersect,
        _ => o.combine,
    }
}

fn ruler(a: Pt, b: Pt) -> String {
    let d = b - a;
    format!("Offset: {:.0}, {:.0}. Length: {:.1}. Angle: {:.1}°", d.x, d.y, a.dist(b), -d.y.atan2(d.x).to_degrees())
}

/// The whole pixels between two corners of a drag.
fn drag_rect(a: Pt, b: Pt, square: bool, shape: Shape, all: Rect) -> Rect {
    let (ax, ay) = (a.x.floor(), a.y.floor());
    let (dx, dy) = (if b.x < a.x { -1.0 } else { 1.0 }, if b.y < a.y { -1.0 } else { 1.0 });
    // The pixel it started in and the one it is in now both belong to it.
    let far = |from: f64, to: f64, d: f64| if d > 0.0 { (to.ceil() - from).max(1.0) } else { from + 1.0 - to.floor() };
    let (mut w, mut h) = (far(ax, b.x, dx), far(ay, b.y, dy));
    match shape {
        Shape::Size(sw, sh) => {
            let place = |v: f64, size: f64, end: i32| (v - size / 2.0).round().min(end as f64 - size).max(0.0);
            let (x, y) = (place(b.x, sw, all.x1), place(b.y, sh, all.y1));
            return Rect::new(x as i32, y as i32, (x + sw.max(1.0)).round() as i32, (y + sh.max(1.0)).round() as i32);
        }
        Shape::Ratio(rw, rh) if rw > 0.0 && rh > 0.0 => {
            if w / rw > h / rh { h = (w * rh / rw).round() } else { w = (h * rw / rh).round() }
        }
        _ if square => {
            w = w.max(h);
            h = w;
        }
        _ => {}
    }
    let side = |at: f64, size: f64, d: f64| if d > 0.0 { (at as i32, (at + size) as i32) } else { ((at + 1.0 - size) as i32, at as i32 + 1) };
    let ((x0, x1), (y0, y1)) = (side(ax, w, dx), side(ay, h, dy));
    Rect::new(x0, y0, x1, y1)
}

fn same_size(a: &Document, b: &Document) -> bool {
    (a.w, a.h) == (b.w, b.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open::Stamp;

    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const WHITE: Px = [255; 4];

    fn editor() -> Editor {
        Editor::new(Document::new(200, 150, WHITE), "New Image")
    }

    fn drag(e: &mut Editor, t: Tool, o: &Options, m: Mods, points: &[(f64, f64)]) {
        let p: Vec<Pt> = points.iter().map(|(x, y)| pt(*x, *y)).collect();
        e.press(t, o, p[0], Button::Left, m, 1.0);
        for q in &p[1..] {
            e.drag(o, *q, m, false);
        }
        e.release(o);
    }

    fn bounds(e: &Editor) -> Option<Rect> {
        e.doc.selection.as_ref().map(|s| s.bounds())
    }

    #[test]
    fn one_selection_quality_for_every_selection() {
        let mut e = editor();
        let o = Options::default();
        drag(&mut e, Tool::EllipseSelect, &o, NONE, &[(20.3, 20.3), (90.7, 70.2)]);
        let soft = |e: &Editor| {
            let m = e.doc.selection.as_ref().expect("selected").mask();
            let mut row = [0u8; 200];
            (0..150).any(|y| {
                m.read_row(0, y, &mut row);
                row.iter().any(|v| *v > 0 && *v < 255)
            })
        };
        assert!(soft(&e));
        assert!(e.selection_quality(false));
        assert!(!soft(&e));
        // Brought back by Undo, it is as the setting says now, not as it was made.
        e.undo(Tool::EllipseSelect);
        assert!(e.doc.selection.is_none());
        e.redo(Tool::EllipseSelect);
        assert!(!soft(&e));
        assert!(e.selection_quality(true));
        assert!(soft(&e));
        // A rectangle on whole pixels is the same either way.
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(10.0, 10.0), (50.0, 40.0)]);
        assert!(!e.selection_quality(false));
    }

    #[test]
    fn undoing_stays_on_the_layer_where_it_was_done() {
        let mut e = editor();
        let o = Options::default();
        let line = |e: &mut Editor, i: usize| {
            e.set_active(i);
            drag(e, Tool::Paintbrush, &o, NONE, &[(20.0, 20.0), (60.0, 20.0)]);
        };
        e.add_layer();
        line(&mut e, 0);
        line(&mut e, 1);
        e.undo(Tool::Paintbrush);
        assert_eq!(e.doc.active, 1);
        e.redo(Tool::Paintbrush);
        assert_eq!(e.doc.active, 1);
        // Elsewhere by now, it goes to where something changes.
        e.set_active(0);
        e.undo(Tool::Paintbrush);
        assert_eq!(e.doc.active, 1);
        e.undo(Tool::Paintbrush);
        assert_eq!(e.doc.active, 0);
        // Moved and gone, the layer that was worked on is the one that is.
        line(&mut e, 1);
        e.move_layer(1, 0);
        assert_eq!(e.doc.active, 0);
        e.undo(Tool::Paintbrush);
        assert_eq!(e.doc.active, 1);
        e.delete_layer();
        assert_eq!(e.doc.active, 0);
        e.undo(Tool::Paintbrush);
        assert_eq!(e.doc.active, 1);
    }

    #[test]
    fn drawing_and_going_back() {
        let mut e = editor();
        let o = Options { tip: Tip { size: 10.0, hardness: 1.0, spacing: 0.15, smooth: true, spline: true }, ..Options::default() };
        e.take_dirty();
        drag(&mut e, Tool::Paintbrush, &o, NONE, &[(20.0, 20.0), (60.0, 20.0)]);
        assert!(e.take_dirty().and(Rect::new(0, 100, 200, 150)).is_empty());
        assert_eq!(e.doc.layer().px.get(40, 20), [0, 0, 0, 255]);
        drag(&mut e, Tool::Eraser, &o, NONE, &[(20.0, 20.0), (60.0, 20.0)]);
        assert_eq!(e.doc.layer().px.get(40, 20), [0; 4]);
        e.undo(Tool::Eraser);
        assert!(!e.take_dirty().is_empty());
        assert_eq!(e.doc.layer().px.get(40, 20), [0, 0, 0, 255]);
        e.undo(Tool::Eraser);
        e.undo(Tool::Eraser);
        assert_eq!(e.doc.layer().px.get(40, 20), WHITE);
        e.redo(Tool::Eraser);
        assert_eq!((e.history.at(), e.history.steps().len()), (1, 3));
        drag(&mut e, Tool::Pencil, &o, NONE, &[(5.0, 5.0)]);
        assert_eq!((e.history.at(), e.history.steps().len(), e.doc.layer().px.get(5, 5)), (2, 3, [0, 0, 0, 255]));
    }

    #[test]
    fn painting_stays_inside_the_selection() {
        let mut e = editor();
        let o = Options { tip: Tip { size: 30.0, hardness: 1.0, spacing: 0.15, smooth: true, spline: true }, ..Options::default() };
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(50.2, 50.7), (99.5, 79.5)]);
        assert_eq!(bounds(&e), Some(Rect::new(50, 50, 100, 80)));
        drag(&mut e, Tool::Paintbrush, &o, NONE, &[(20.0, 50.0), (150.0, 50.0)]);
        assert_eq!((e.doc.layer().px.get(49, 55), e.doc.layer().px.get(50, 55), e.doc.layer().px.get(70, 49)), (WHITE, [0, 0, 0, 255], WHITE));
    }

    #[test]
    fn selecting_the_ways_the_manual_says() {
        let mut e = editor();
        let o = Options::default();
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(10.0, 10.0), (20.0, 20.0)]);
        drag(&mut e, Tool::RectSelect, &o, CTRL, &[(50.0, 10.0), (60.0, 20.0)]);
        assert_eq!(bounds(&e), Some(Rect::new(10, 10, 60, 20)));
        drag(&mut e, Tool::RectSelect, &o, Mods { alt: true, ..NONE }, &[(0.0, 0.0), (30.0, 30.0)]);
        assert_eq!(bounds(&e), Some(Rect::new(50, 10, 60, 20)));
        drag(&mut e, Tool::RectSelect, &o, Mods { shift: true, ..NONE }, &[(100.0, 100.0), (80.0, 90.0)]);
        assert_eq!(bounds(&e), Some(Rect::new(80, 80, 101, 101)));
        // The other button pressed halfway: the whole thing moves instead of growing.
        e.press(Tool::EllipseSelect, &o, pt(10.0, 10.0), Button::Left, NONE, 4.0);
        e.drag(&o, pt(30.0, 30.0), NONE, false);
        e.drag(&o, pt(60.0, 50.0), NONE, true);
        e.release(&o);
        assert_eq!(bounds(&e), Some(Rect::new(40, 30, 60, 50)));
        // Off the edge is cut off, a click lets go, and that can be taken back.
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(190.0, 140.0), (900.0, 900.0)]);
        assert_eq!(bounds(&e), Some(Rect::new(190, 140, 200, 150)));
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(5.0, 5.0)]);
        assert_eq!(bounds(&e), None);
        e.undo(Tool::RectSelect);
        assert_eq!(bounds(&e), Some(Rect::new(190, 140, 200, 150)));
        let o = Options { size: Shape::Ratio(4.0, 3.0), ..o };
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(0.0, 0.0), (80.0, 10.0)]);
        assert_eq!(bounds(&e), Some(Rect::new(0, 0, 80, 60)));
    }

    #[test]
    fn moving_pixels_twice_copies_and_undo() {
        let mut e = editor();
        let o = Options::default();
        let red = [255, 0, 0, 255];
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(10.0, 10.0), (20.0, 20.0)]);
        e.fill_selection(red);
        drag(&mut e, Tool::MovePixels, &o, NONE, &[(12.0, 12.0), (52.0, 12.0)]);
        let get = |e: &Editor, x, y| e.doc.layer().px.get(x, y);
        assert_eq!((get(&e, 55, 15), get(&e, 15, 15), bounds(&e)), (red, [0; 4], Some(Rect::new(50, 10, 60, 20))));
        // Still loose: moving on leaves no second hole.
        drag(&mut e, Tool::MovePixels, &o, NONE, &[(52.0, 12.0), (92.0, 12.0)]);
        assert_eq!((get(&e, 95, 15), get(&e, 55, 15)), (red, WHITE));
        e.undo(Tool::MovePixels);
        assert_eq!((get(&e, 95, 15), get(&e, 55, 15)), (WHITE, red));
        drag(&mut e, Tool::MovePixels, &o, CTRL, &[(52.0, 12.0), (52.0, 62.0)]);
        assert_eq!((get(&e, 55, 15), get(&e, 55, 65)), (red, red));
        for _ in 0..3 {
            assert!(e.nudge(Tool::MovePixels, &o, 10.0, 0.0));
        }
        assert_eq!((get(&e, 85, 65), get(&e, 55, 65)), (red, WHITE));
        e.undo(Tool::MovePixels);
        assert_eq!(get(&e, 55, 65), red);
        // The selection alone, and stretched by its corner.
        drag(&mut e, Tool::MoveSelection, &o, NONE, &[(60.0, 70.0), (80.0, 90.0)]);
        assert_eq!((bounds(&e), get(&e, 55, 65)), (Some(Rect::new(50, 60, 80, 90)), red));
    }

    #[test]
    fn layers_from_other_files() {
        let mut e = editor();
        let o = Options::default();
        e.add_layer();
        e.set_active(0);
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(10.0, 10.0), (20.0, 20.0)]);
        let of = |name: &str, w: u32, h: u32, p: Px| Layer::new(name, Raster::from_pixels(w, h, &vec![p; (w * h) as usize]));
        let (a, b) = ([9, 8, 7, 255], [1, 2, 3, 100]);
        e.import(vec![of("wide", 300, 20, a), of("small", 5, 6, b)]);
        assert_eq!((e.doc.w, e.doc.h, e.doc.active), (300, 150, 2));
        assert_eq!(e.doc.layers.iter().map(|l| l.name.to_string()).collect::<Vec<_>>(), ["Background", "wide", "small", "Layer 2"]);
        let at = |i: usize, x: i32, y: i32| e.doc.layers[i].px.get(x, y);
        assert_eq!((at(1, 299, 19), at(1, 299, 20), at(2, 4, 5), at(2, 5, 5)), (a, [0; 4], b, [0; 4]));
        assert_eq!((at(0, 199, 149), at(0, 200, 149), bounds(&e)), (WHITE, [0; 4], Some(Rect::new(10, 10, 20, 20))), "what was there stays at the top left");
        assert!(e.doc.layers.iter().all(|l| l.px.bounds() == e.doc.bounds()));
        e.undo(Tool::Pan);
        assert_eq!((e.doc.w, e.doc.layers.len(), e.doc.active), (200, 2, 0));
        e.redo(Tool::Pan);
        assert_eq!((e.doc.w, e.doc.layers.len(), e.doc.active), (300, 4, 2));
    }

    #[test]
    fn cut_paste_layers_and_saved() {
        let mut e = editor();
        let o = Options::default();
        e.mark_saved();
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(10.0, 10.0), (20.0, 20.0)]);
        e.fill_selection([1, 2, 3, 255]);
        let (w, h, px) = e.cut();
        assert_eq!((w, h, px[0], bounds(&e), e.history.now().name), (10, 10, [1, 2, 3, 255], None, "Cut"));
        e.paste_layer(w, h, px, Rect::new(40, 40, 200, 150));
        assert_eq!((e.doc.layers.len(), e.doc.active, &*e.doc.layer().name, e.doc.layer().px.get(45, 45)), (2, 1, "Layer 2", [1, 2, 3, 255]));
        assert!(e.has_floating() && !e.is_saved());
        e.merge_down();
        assert_eq!((e.doc.layers.len(), e.doc.layer().px.get(45, 45), e.doc.layer().px.get(15, 15)), (1, [1, 2, 3, 255], [0; 4]));
        e.add_layer();
        e.add_layer();
        e.move_layer(2, 0);
        assert_eq!((e.doc.active, &*e.doc.layers[2].name), (0, "Layer 2"));
        e.delete_layer();
        e.turn(Turn::Right);
        assert_eq!((e.doc.w, e.doc.h), (150, 200));
        while e.history.can_undo() {
            e.undo(Tool::Pan);
        }
        assert!(e.is_saved() && e.doc.w == 200 && e.doc.layer().px.get(15, 15) == WHITE);
    }

    #[test]
    fn picking() {
        let mut e = editor();
        let o = Options::default();
        e.add_layer();
        e.doc.selection = Selection::rect(Rect::new(0, 0, 10, 10), e.doc.bounds()).map(Arc::new);
        e.fill_selection([100, 0, 0, 255]);
        assert_eq!(e.pick(pt(5.5, 5.5), &o, false), Some([100, 0, 0, 255]));
        assert_eq!((e.pick(pt(50.0, 50.0), &o, false), e.pick(pt(50.0, 50.0), &o, true)), (Some([0; 4]), Some(WHITE)));
        assert_eq!(e.pick(pt(-1.0, 5.0), &o, true), None);
        // Three by three on the edge: one column of red, two of white.
        let o = Options { pick_size: 3, ..o };
        assert_eq!(e.pick(pt(10.0, 5.0), &o, true), Some([203, 170, 170, 255]));
    }

    const SHIFT: Mods = Mods { shift: true, ..NONE };
    const K: Px = [0, 0, 0, 255];

    fn click(e: &mut Editor, t: Tool, o: &Options, b: Button, m: Mods, at: (f64, f64)) {
        e.press(t, o, pt(at.0, at.1), b, m, 3.0);
        e.release(o);
    }

    fn at(e: &Editor, x: i32, y: i32) -> Px {
        e.doc.layer().px.get(x, y)
    }

    #[test]
    fn a_shape_can_be_changed_until_it_is_finished() {
        let mut e = editor();
        let mut o = Options { tip: Tip { size: 4.0, ..Options::default().tip }, ..Options::default() };
        click(&mut e, Tool::Shapes, &o, Button::Left, NONE, (30.0, 30.0));
        assert!(!e.unfinished() && e.history.steps().len() == 1);
        drag(&mut e, Tool::Shapes, &o, NONE, &[(20.0, 20.0), (60.0, 50.0)]);
        // The line runs inside the box.
        assert_eq!((at(&e, 20, 20), at(&e, 23, 30), at(&e, 24, 30), at(&e, 59, 49), at(&e, 60, 30)), (K, K, WHITE, K, WHITE));
        assert_eq!(e.history.now().name, "Shapes");
        // Another setting: the same shape, drawn again. A slider makes one step.
        o.draw = DrawMode::Both;
        o.secondary = [255, 0, 0, 255];
        assert!(e.tune(&o));
        o.secondary = [0, 255, 0, 255];
        assert!(e.tune(&o) && !e.tune(&o));
        assert_eq!((at(&e, 40, 35), at(&e, 21, 30), e.history.steps().len()), ([0, 255, 0, 255], K, 3));
        // Brush settings have nothing to do with it.
        o.tip.hardness = 0.1;
        assert!(!e.tune(&o));
        // Taken by the inside and moved; by a corner and made bigger.
        drag(&mut e, Tool::Shapes, &o, NONE, &[(50.0, 40.0), (150.0, 40.0)]);
        assert_eq!((at(&e, 40, 35), at(&e, 140, 35), e.history.now().name), (WHITE, [0, 255, 0, 255], "Move Shape"));
        drag(&mut e, Tool::Shapes, &o, NONE, &[(160.0, 50.0), (170.0, 90.0)]);
        assert_eq!((at(&e, 165, 85), e.history.now().name), ([0, 255, 0, 255], "Resize Shape"));
        assert!(e.nudge(Tool::Shapes, &o, 0.0, 10.0) && e.nudge(Tool::Shapes, &o, 0.0, 10.0));
        assert_eq!((at(&e, 165, 30), at(&e, 165, 105), e.history.steps().len()), (WHITE, [0, 255, 0, 255], 6));
        // Back to where it was still small, and on from there.
        e.go_to(3, Tool::Shapes);
        assert!(e.unfinished() && at(&e, 165, 85) == WHITE);
        e.put_down();
        assert!(!e.tune(&Options::default()) && at(&e, 140, 35) == [0, 255, 0, 255]);
        // With nothing to hold on to, the next one starts; the right button swaps the colours.
        e.press(Tool::Shapes, &o, pt(20.0, 100.0), Button::Right, SHIFT, 3.0);
        e.drag(&o, pt(50.0, 110.0), SHIFT, false);
        e.release(&o);
        assert_eq!((at(&e, 35, 115), at(&e, 20, 115), at(&e, 49, 129), at(&e, 50, 115)), (K, [0, 255, 0, 255], [0, 255, 0, 255], WHITE));
    }

    #[test]
    fn lines_bend_and_stay_in_the_selection() {
        let mut e = editor();
        let mut o = Options { tip: Tip { size: 3.0, ..Options::default().tip }, ..Options::default() };
        drag(&mut e, Tool::Line, &o, NONE, &[(20.2, 50.7), (170.0, 50.0)]);
        assert_eq!((at(&e, 100, 49), at(&e, 100, 51), at(&e, 100, 52), at(&e, 100, 48)), (K, K, WHITE, WHITE));
        // The first of the middle handles.
        drag(&mut e, Tool::Line, &o, NONE, &[(70.0, 50.0), (70.0, 90.0)]);
        assert_eq!((at(&e, 70, 90), at(&e, 70, 50), e.history.now().name), (K, WHITE, "Bend Line"));
        o.curve = Curve::Bezier;
        assert!(e.tune(&o) && at(&e, 70, 90) == WHITE);
        o.curve = Curve::Straight;
        assert!(e.tune(&o) && at(&e, 70, 90) == K);
        e.undo(Tool::Line);
        assert_eq!(at(&e, 70, 50), WHITE);
        // Steady angles, and only inside what is selected.
        e.put_down();
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(0.0, 100.0), (99.0, 149.0)]);
        drag(&mut e, Tool::Line, &o, SHIFT, &[(50.0, 120.0), (150.0, 125.0)]);
        assert_eq!((at(&e, 90, 120), at(&e, 100, 120), at(&e, 50, 120)), (K, WHITE, [127, 127, 127, 255]));
    }

    #[test]
    fn filling_and_moving_the_fill() {
        let mut e = editor();
        let red = [255, 0, 0, 255];
        let mut o = Options { primary: K, ..Options::default() };
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(0.0, 70.0), (200.0, 74.0)]);
        e.fill_selection(K);
        e.deselect();
        o.primary = red;
        o.secondary = [0, 0, 255, 255];
        click(&mut e, Tool::PaintBucket, &o, Button::Left, NONE, (10.0, 10.0));
        assert_eq!((at(&e, 199, 0), at(&e, 100, 71), at(&e, 100, 100), e.history.now().name), (red, K, WHITE, "Paint Bucket"));
        o.primary = [9, 9, 9, 255];
        assert!(e.tune(&o) && at(&e, 50, 50) == [9, 9, 9, 255]);
        // The little square beside the click takes it to the other half.
        let h = e.open().unwrap().item.handle(3.0);
        drag_with(&mut e, Tool::PaintBucket, &o, 3.0, h, h + pt(0.0, 100.0));
        assert_eq!((at(&e, 50, 50), at(&e, 50, 100)), (WHITE, [9, 9, 9, 255]));
        e.undo(Tool::PaintBucket);
        e.undo(Tool::PaintBucket);
        e.undo(Tool::PaintBucket);
        // Everywhere, with the other colour, in two colours.
        o.fill = Fill::all().find(|f| f.label() == "Narrow Vertical").unwrap();
        click(&mut e, Tool::PaintBucket, &o, Button::Right, SHIFT, (10.0, 10.0));
        assert_eq!((at(&e, 50, 50), at(&e, 51, 100)), ([0, 0, 255, 255], [9, 9, 9, 255]));
        // Any colour at all is like it at 100%.
        o.tolerance = 1.0;
        assert!(e.tune(&o) && at(&e, 100, 71) != K);
    }

    fn drag_with(e: &mut Editor, t: Tool, o: &Options, reach: f64, a: Pt, b: Pt) {
        e.press(t, o, a, Button::Left, NONE, reach);
        e.drag(o, b, NONE, false);
        e.release(o);
    }

    #[test]
    fn the_wand_selects_and_can_be_moved() {
        let mut e = editor();
        let mut o = Options::default();
        for (a, b) in [((20.0, 20.0), (40.0, 40.0)), ((100.0, 20.0), (120.0, 60.0))] {
            drag(&mut e, Tool::RectSelect, &o, NONE, &[a, b]);
            e.fill_selection([200, 0, 0, 255]);
        }
        e.deselect();
        o.tolerance = 0.2;
        click(&mut e, Tool::MagicWand, &o, Button::Left, NONE, (25.0, 25.0));
        assert_eq!(bounds(&e), Some(Rect::new(20, 20, 40, 40)));
        let h = e.open().unwrap().item.handle(3.0);
        drag_with(&mut e, Tool::MagicWand, &o, 3.0, h, h + pt(80.0, 0.0));
        assert_eq!(bounds(&e), Some(Rect::new(100, 20, 120, 60)));
        click(&mut e, Tool::MagicWand, &o, Button::Left, CTRL, (25.0, 25.0));
        assert_eq!(bounds(&e), Some(Rect::new(20, 20, 120, 60)));
        // The white round them, then everything.
        click(&mut e, Tool::MagicWand, &o, Button::Left, NONE, (5.0, 5.0));
        let m = e.doc.selection.clone().unwrap();
        assert_eq!((m.mask().get(25, 25), m.mask().get(50, 50), m.contours().len()), (0, 255, 3));
        o.tolerance = 1.0;
        e.tune(&o);
        assert_eq!(e.doc.selection.as_ref().unwrap().contours().len(), 1);
        e.undo(Tool::MagicWand);
        e.undo(Tool::MagicWand);
        assert_eq!(bounds(&e), Some(Rect::new(20, 20, 120, 60)));
    }

    #[test]
    fn gradients_turn_round() {
        let mut e = editor();
        let o = Options::default();
        drag(&mut e, Tool::Gradient, &o, NONE, &[(50.0, 75.0), (150.0, 75.0)]);
        assert_eq!((at(&e, 10, 10), at(&e, 190, 140)), (K, WHITE));
        click(&mut e, Tool::Gradient, &o, Button::Right, NONE, (150.0, 75.0));
        assert_eq!((at(&e, 10, 10), at(&e, 190, 140), e.history.steps().len()), (WHITE, K, 3));
        drag(&mut e, Tool::Gradient, &o, NONE, &[(150.0, 75.0), (50.0, 125.0)]);
        assert_eq!((at(&e, 190, 10), at(&e, 190, 140)), (WHITE, K));
        assert!(e.undo_all(Tool::Gradient) && at(&e, 10, 10) == WHITE);
    }

    #[test]
    fn cloning_and_recoloring() {
        let mut e = editor();
        let red = [200, 20, 20, 255];
        let mut o = Options { tip: Tip { size: 10.0, hardness: 1.0, spacing: 0.15, smooth: true, spline: true }, primary: K, ..Options::default() };
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(20.0, 20.0), (59.0, 39.0)]);
        e.fill_selection(red);
        e.deselect();
        let n = e.history.steps().len();
        // Nowhere to copy from yet.
        click(&mut e, Tool::CloneStamp, &o, Button::Left, NONE, (100.0, 100.0));
        assert_eq!(e.history.steps().len(), n);
        click(&mut e, Tool::CloneStamp, &o, Button::Left, CTRL, (30.0, 30.0));
        drag(&mut e, Tool::CloneStamp, &o, NONE, &[(100.0, 100.0), (120.0, 100.0)]);
        assert_eq!((at(&e, 110, 100), at(&e, 110, 110), at(&e, 30, 30)), (red, WHITE, red));
        // It stays as far apart for the next stroke, onto another layer too.
        e.add_layer();
        drag(&mut e, Tool::CloneStamp, &o, NONE, &[(100.0, 92.0), (120.0, 92.0)]);
        assert_eq!((at(&e, 110, 92), at(&e, 110, 100)), (red, [0; 4]));
        e.delete_layer();
        // One red to green, darker red to darker green, white left alone.
        drag(&mut e, Tool::RectSelect, &o, NONE, &[(40.0, 20.0), (59.0, 39.0)]);
        e.fill_selection([180, 10, 10, 255]);
        e.deselect();
        o.primary = [20, 200, 20, 255];
        o.tolerance = 0.2;
        o.tip.size = 60.0;
        drag(&mut e, Tool::Recolor, &o, NONE, &[(22.0, 30.0), (50.0, 30.0)]);
        assert_eq!((at(&e, 25, 30), at(&e, 45, 30), at(&e, 40, 45)), ([20, 200, 20, 255], [0, 190, 10, 255], WHITE));
    }

    #[test]
    fn text_is_stamped_and_steps_join() {
        let mut e = editor();
        let o = Options { primary: [10, 20, 30, 128], ..Options::default() };
        e.begin_text(pt(50.4, 50.6), &o);
        assert!(e.unfinished() && e.history.steps().len() == 1);
        let say = |words: &str, x: f64| {
            let stamp = Stamp { x: 0, y: -10, w: words.len() as i32, px: vec![[10, 20, 30, 255]; words.len() * 10] };
            Text { at: pt(x, 51.0), words: words.into(), caret: words.len(), stamp: Arc::new(stamp), ..Text::default() }
        };
        e.set_text(say("a", 50.0), &o, true);
        e.set_text(say("ab", 50.0), &o, true);
        assert_eq!((at(&e, 51, 45), at(&e, 52, 45), e.history.steps().len()), ([132, 137, 142, 255], WHITE, 2));
        e.set_text(say("ab c", 50.0), &o, false);
        e.undo(Tool::Text);
        assert_eq!((e.text().unwrap().words.as_str(), at(&e, 53, 45)), ("ab", WHITE));
        e.redo(Tool::Text);
        assert!(e.nudge(Tool::Text, &o, 0.0, 20.0) && at(&e, 51, 45) == WHITE && at(&e, 51, 65) != WHITE);
        // Typing on after a move: undo takes the word back, and leaves the move.
        let moved = e.text().unwrap().at;
        e.set_text(Text { at: moved, ..say("ab cd", 50.0) }, &o, true);
        e.undo(Tool::Text);
        assert_eq!((e.text().unwrap().words.as_str(), e.text().unwrap().at), ("ab c", moved));
        e.put_down();
        assert!(e.text().is_none() && at(&e, 51, 65) != WHITE);
    }
}
