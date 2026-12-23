//! The window and everything in it: which picture is showing, the menus, the keys, and what
//! each command does.

use crate::{adjust, bars::Bars, carving, canvas::{self, Canvas}, colors::Colors, dialogs, effects, figure, icons, io, lists::{self, History, Layers, Strip}, profiles, recent::Recent, rulers::Units, sculpting, panels::{self, Panel, Place}, settings, text::{self, Typist}, view::Pic};
use gtk::{gdk, gio, glib, graphene, prelude::*};
use std::{cell::Cell, cell::RefCell, collections::HashMap, path::PathBuf, rc::{Rc, Weak}, sync::Arc, time::Instant};
use thrivepaint_core::{document::Document, editor::{Editor, Options, Tool}, effect::Effect, files::{self, Kind}, geom::{pt, Mods}, model::{self, figure::GRAY}, ops::Turn, selection::{Combine, Selection}, work, Px};

pub struct App {
    pub win: gtk::ApplicationWindow,
    pub pics: RefCell<Vec<Rc<Pic>>>,
    at: Cell<usize>,
    pub tool: Cell<Tool>,
    last_tool: Cell<Tool>,
    last_key: Cell<(Option<Instant>, char)>,
    pub o: RefCell<Options>,
    /// The colour being changed in the Colors window is the secondary one.
    pub second_slot: Cell<bool>,
    /// 0: stay, 1: the tool before, 2: the pencil.
    pub after_pick: Cell<u8>,
    pub folder: RefCell<Option<PathBuf>>,
    pub canvas: Canvas,
    pub typist: Typist,
    pub over: gtk::Overlay,
    pub bars: Bars,
    pub colors: Colors,
    pub history: History,
    pub layers: Layers,
    pub strip: Strip,
    panels: [Panel; 4],
    tool_buttons: Vec<(Tool, gtk::ToggleButton)>,
    panel_buttons: Vec<gtk::ToggleButton>,
    start: gtk::Box,
    actions: HashMap<&'static str, gio::SimpleAction>,
    keys: HashMap<(gdk::Key, gdk::ModifierType), &'static str>,
    setting: Cell<bool>,
    /// An adjustment's or an effect's window is open.
    pub trying: Cell<bool>,
    /// For a moment nothing may happen: an effect is being repeated.
    held_up: Cell<bool>,
    /// Home or End, and when: pressed again soon, it goes to the corner.
    view_twice: Cell<Option<(gdk::Key, Instant)>>,
    /// The clipboard holds a selection, as Copy Selection puts it there.
    clip_selection: Cell<bool>,
    /// View > Pixel Grid, Rulers, and the units the rulers and the status bar are in.
    pub grid: Cell<bool>,
    pub rulers: Cell<bool>,
    pub units: Cell<Units>,
    /// The pixel the pointer was last on.
    place: Cell<Option<(i32, i32)>>,
    /// File > Open Recent.
    pub recent: Recent,
    /// The selection when the tool was picked: once it is another, the status bar says where it is.
    sel_seen: RefCell<Option<(Weak<Pic>, Option<Arc<Selection>>)>>,
    /// The effect that was used last, and its place at the top of the menu.
    pub last_effect: RefCell<Option<Effect>>,
    repeat: gio::Menu,
    /// What was last set in each effect's window.
    pub effect_values: RefCell<HashMap<&'static str, Vec<f64>>>,
    /// How each kind of file was last saved. Kept from one day to the next.
    pub save_options: RefCell<Vec<(Kind, files::Options)>>,
    /// The same for 3D models.
    pub model_options: RefCell<Vec<(model::Kind, model::Keep)>>,
    /// The settings of 3D models, once the window is built.
    pub figure: std::cell::OnceCell<figure::Bar>,
    pub carving: std::cell::OnceCell<carving::Bar>,
    pub sculpting: std::cell::OnceCell<sculpting::Bar>,
    later: RefCell<Option<glib::SourceId>>,
}

/// Every command in the menus: its name in the program, in the menu, and its keys (the first
/// is the one the menu shows). An empty name is a line between groups, or the title of a menu
/// in the menu, which goes on to the next one; in place of keys such a title may name what says
/// whether it can be opened.
type Command = (&'static str, &'static str, &'static [&'static str]);
const MENUS: [(&str, &[Command]); 8] = [
    ("_File", &[
        ("new", "_New…", &["<Control>n"]),
        ("open", "_Open…", &["<Control>o"]),
        ("", "Open _Recent", &["recent-menu"]),
        ("custom:recent-0", "", &[]),
        ("custom:recent-1", "", &[]),
        ("custom:recent-2", "", &[]),
        ("custom:recent-3", "", &[]),
        ("custom:recent-4", "", &[]),
        ("custom:recent-5", "", &[]),
        ("custom:recent-6", "", &[]),
        ("custom:recent-7", "", &[]),
        ("custom:recent-8", "", &[]),
        ("custom:recent-9", "", &[]),
        ("", "-", &[]),
        ("recent-clear", "_Clear this list", &[]),
        ("", "Ac_quire", &["acquire-menu"]),
        ("scan", "From _Scanner…", &[]),
        ("", "", &[]),
        ("save", "_Save", &["<Control>s"]),
        ("save-as", "Save _As…", &["<Control><Shift>s"]),
        ("save-all", "Save A_ll", &["<Control><Alt>s"]),
        ("save-model", "Save 3D _Model As…", &[]),
        ("", "", &[]),
        ("print", "_Print…", &["<Control>p"]),
        ("", "", &[]),
        ("close", "_Close", &["<Control>w", "<Control>F4"]),
        ("about", "A_bout thrivePaint", &[]),
        ("quit", "E_xit", &["<Control>q"]),
    ]),
    ("_Edit", &[
        ("undo", "_Undo", &["<Control>z"]),
        ("redo", "_Redo", &["<Control>y"]),
        ("", "", &[]),
        ("cut", "Cu_t", &["<Control>x", "<Shift>Delete"]),
        ("copy", "_Copy", &["<Control>c", "<Control>Insert"]),
        ("copy-merged", "Copy _Flattened", &["<Control><Shift>c"]),
        ("paste", "_Paste", &["<Control>v", "<Shift>Insert"]),
        ("paste-layer", "Paste into New _Layer", &["<Control><Shift>v"]),
        ("paste-new", "Paste into New _Image", &["<Control><Alt>v"]),
        ("", "", &[]),
        ("copy-selection", "Copy _Selection", &["<Control><Alt><Shift>c"]),
        ("", "Paste Selecti_on", &["paste-selection-menu"]),
        ("paste-selection", "_Replace", &["<Control><Alt><Shift>v"]),
        ("paste-selection-add", "_Add (union)", &[]),
        ("paste-selection-exclude", "_Exclude", &[]),
        ("paste-selection-intersect", "_Intersect", &[]),
        ("paste-selection-invert", "In_vert (\"xor\")", &[]),
        ("", "", &[]),
        ("erase", "_Erase Selection", &["Delete"]),
        ("fill", "_Fill Selection", &["BackSpace"]),
        ("invert", "In_vert Selection", &["<Control>i"]),
        ("all", "Select _All", &["<Control>a"]),
        ("deselect", "_Deselect", &["<Control>d"]),
    ]),
    ("_View", &[
        ("zoom-in", "Zoom _In", &["<Control>plus", "<Control>equal", "<Control><Shift>plus", "<Control>KP_Add"]),
        ("zoom-out", "Zoom _Out", &["<Control>minus", "<Control>KP_Subtract"]),
        ("fit", "Zoom to _Window", &["<Control>b"]),
        ("zoom-selection", "Zoom to _Selection", &["<Control><Shift>b"]),
        ("actual", "_Actual Size", &["<Control>0", "<Control>KP_0"]),
        ("", "", &[]),
        ("pixel-grid", "Pixel _Grid", &[]),
        ("rulers", "_Rulers", &[]),
        ("", "", &[]),
        ("units-px", "Pi_xels", &[]),
        ("units-in", "Inch_es", &[]),
        ("units-cm", "Centi_meters", &[]),
        ("", "", &[]),
        ("next", "_Next Image", &["<Control>Tab", "<Control>Page_Down"]),
        ("previous", "_Previous Image", &["<Control><Shift>Tab", "<Control>Page_Up"]),
        ("", "", &[]),
        ("panel-0", "_Tools", &["F5"]),
        ("panel-1", "_History", &["F6"]),
        ("panel-2", "_Layers", &["F7"]),
        ("panel-3", "_Colors", &["F8"]),
        ("panels-reset", "_Put the Windows Back", &[]),
    ]),
    ("_Image", &[
        ("crop", "Cro_p to Selection", &["<Control><Shift>x"]),
        ("resize", "_Resize…", &["<Control>r"]),
        ("canvas-size", "Canvas _Size…", &["<Control><Shift>r"]),
        ("", "", &[]),
        ("flip-across", "Flip _Horizontal", &[]),
        ("flip-down", "Flip _Vertical", &[]),
        ("", "", &[]),
        ("turn-right", "Rotate 90° _Clockwise", &["<Control>h"]),
        ("turn-left", "Rotate 90° Counter-Clock_wise", &["<Control>g"]),
        ("turn-half", "Rotate _180°", &["<Control>j"]),
        ("", "", &[]),
        ("color-profile", "Color Pr_ofile…", &[]),
        ("", "", &[]),
        ("flatten", "_Flatten", &["<Control><Shift>f"]),
    ]),
    ("_Layers", &[
        ("layer-add", "Add _New Layer", &["<Control><Shift>n"]),
        ("layer-delete", "D_elete Layer", &["<Control><Shift>Delete"]),
        ("layer-duplicate", "_Duplicate Layer", &["<Control><Shift>d"]),
        ("layer-merge", "_Merge Layer Down", &["<Control>m"]),
        ("layer-import", "_Import From File…", &[]),
        ("", "", &[]),
        ("layer-flip-across", "Flip _Horizontal", &[]),
        ("layer-flip-down", "Flip _Vertical", &[]),
        ("layer-turn-half", "_Rotate 180°", &[]),
        ("layer-rotate-zoom", "Rotate / _Zoom…", &["<Control><Shift>z"]),
        ("", "", &[]),
        ("go-up", "Go to Layer _Above", &["<Alt>Page_Up"]),
        ("go-down", "Go to Layer _Below", &["<Alt>Page_Down"]),
        ("go-top", "Go to _Top Layer", &["<Control><Alt>Page_Up"]),
        ("go-bottom", "Go to B_ottom Layer", &["<Control><Alt>Page_Down"]),
        ("", "", &[]),
        ("layer-up", "Move Layer _Up", &["<Alt><Shift>Page_Up"]),
        ("layer-down", "Move Layer Do_wn", &["<Alt><Shift>Page_Down"]),
        ("layer-top", "Move Layer to Top", &["<Control><Alt><Shift>Page_Up"]),
        ("layer-bottom", "Move Layer to Bottom", &["<Control><Alt><Shift>Page_Down"]),
        ("", "", &[]),
        ("layer-visible", "Show or Hide Layer", &["<Control>comma"]),
        ("layer-properties", "Layer _Properties…", &["F4"]),
    ]),
    ("3_D", &[
        ("model-open", "_Open 3D Model…", &[]),
        ("save-model", "_Save 3D Model As…", &[]),
        ("", "", &[]),
        ("model-from-layer", "3D _Model From Layer", &[]),
        ("model-paint", "Pain_t onto 3D Model Below", &[]),
        ("model-flat", "3D Model to Pi_cture", &[]),
        ("", "", &[]),
        ("model-lay", "_Lay Flat on a Face", &[]),
        ("", "Rotate by 90_°", &[]),
        ("model-turn-x", "Around _X", &[]),
        ("model-turn-y", "Around _Y", &[]),
        ("model-turn-z", "Around _Z", &[]),
        ("", "M_irror", &[]),
        ("model-mirror-x", "Along _X", &[]),
        ("model-mirror-y", "Along _Y", &[]),
        ("model-mirror-z", "Along _Z", &[]),
        ("", "", &[]),
        ("model-repair", "_Repair", &[]),
        ("model-split", "S_plit into Parts", &[]),
        ("model-colors", "Split into Layers _by Color", &[]),
        ("model-melt", "_Join All Parts", &[]),
        ("model-simplify", "Si_mplify…", &[]),
        ("model-drop", "_Delete Part", &[]),
    ]),
    ("_Adjustments", &[
        ("auto-level", "_Auto-Level", &["<Control><Shift>l"]),
        ("black-white", "Black and _White", &["<Control><Shift>g"]),
        ("brightness", "_Brightness / Contrast…", &["<Control><Shift>t"]),
        ("curves", "_Curves…", &["<Control><Shift>m"]),
        ("exposure", "_Exposure…", &[]),
        ("highlights", "Highlights / Sha_dows…", &[]),
        ("hue", "_Hue / Saturation…", &["<Control><Shift>u"]),
        ("invert-alpha", "Invert Al_pha", &["<Control><Alt>i"]),
        ("invert-colors", "_Invert Colors", &["<Control><Shift>i"]),
        ("levels", "_Levels…", &["<Control>l"]),
        ("posterize", "P_osterize…", &["<Control><Shift>p"]),
        ("sepia", "_Sepia…", &["<Control><Shift>e"]),
        ("temperature", "_Temperature / Tint…", &[]),
    ]),
    ("Effe_cts", &[
        ("", "_Artistic", &[]),
        ("ink-sketch", "_Ink Sketch…", &[]),
        ("linocut", "_Linocut…", &[]),
        ("mosaic", "_Mosaic…", &[]),
        ("oil-painting", "_Oil Painting…", &[]),
        ("pencil-sketch", "_Pencil Sketch…", &[]),
        ("pointillism", "Poi_ntillism…", &[]),
        ("stained-glass", "_Stained Glass…", &[]),
        ("", "_Blurs", &[]),
        ("bokeh", "_Bokeh Blur…", &[]),
        ("fragment", "_Fragment Blur…", &[]),
        ("gaussian", "_Gaussian Blur…", &[]),
        ("median", "_Median Blur…", &[]),
        ("motion", "M_otion Blur…", &[]),
        ("radial", "_Radial Blur…", &[]),
        ("sketch", "S_ketch Blur…", &[]),
        ("square", "S_quare Blur…", &[]),
        ("surface", "_Surface Blur…", &[]),
        ("zoom", "_Zoom Blur…", &[]),
        ("", "_Color", &[]),
        ("ordered-dither", "_Ordered Dither…", &[]),
        ("quantize", "_Quantize / Dither…", &[]),
        ("", "_Distort", &[]),
        ("bulge", "_Bulge…", &[]),
        ("crystalize", "_Crystalize…", &[]),
        ("dents", "_Dents…", &[]),
        ("frosted-glass", "_Frosted Glass…", &[]),
        ("morphology", "_Morphology…", &[]),
        ("pixelate", "_Pixelate…", &[]),
        ("polar-inversion", "P_olar Inversion…", &[]),
        ("spherize", "_Spherize…", &[]),
        ("tile-reflection", "_Tile Reflection…", &[]),
        ("twist", "Tw_ist…", &[]),
        ("waves", "_Waves…", &[]),
        ("", "_Noise", &[]),
        ("add-noise", "_Add Noise…", &[]),
        ("reduce-noise", "_Reduce Noise…", &[]),
        ("", "_Object", &[]),
        ("drop-shadow", "_Drop Shadow…", &[]),
        ("", "_Photo", &[]),
        ("glow", "_Glow…", &[]),
        ("red-eye", "_Red Eye Removal…", &[]),
        ("sharpen", "_Sharpen…", &[]),
        ("soften", "Soften _Portrait…", &[]),
        ("straighten", "S_traighten…", &[]),
        ("vignette", "_Vignette…", &[]),
        ("", "_Render", &[]),
        ("clouds", "_Clouds…", &[]),
        ("julia", "_Julia Fractal…", &[]),
        ("mandelbrot", "_Mandelbrot Fractal…", &[]),
        ("turbulence", "_Turbulence…", &[]),
        ("", "_Stylize", &[]),
        ("edge-detect", "_Edge Detect…", &[]),
        ("emboss", "E_mboss…", &[]),
        ("halftone", "_Halftone…", &[]),
        ("outline", "_Outline…", &[]),
        ("relief", "_Relief…", &[]),
    ]),
];
/// Commands that are ticked in the menu when they are on.
const TICKED: [&str; 5] = ["pixel-grid", "rulers", "units-px", "units-in", "units-cm"];
/// Commands that are in no menu, or not yet.
const OTHER: [Command; 29] = [
    ("repeat", "", &["<Control>f"]),
    ("fill-second", "", &["<Shift>BackSpace"]),
    ("finish", "", &["Return", "KP_Enter"]),
    ("escape", "", &["Escape"]),
    ("swap", "", &["x"]),
    ("slot", "", &["c"]),
    ("shape-next", "", &["a"]),
    ("shape-before", "", &["<Shift>a"]),
    ("cap-start", "", &["comma"]),
    ("dash", "", &["period"]),
    ("cap-end", "", &["slash"]),
    ("thinner", "", &["bracketleft"]),
    ("thicker", "", &["bracketright"]),
    ("thinner-5", "", &["<Control>bracketleft"]),
    ("thicker-5", "", &["<Control>bracketright"]),
    ("rewind", "", &["<Control><Alt>z"]),
    ("forward", "", &["<Control><Alt>y"]),
    ("tool-menu", "", &["<Alt>t"]),
    ("settings", "", &["<Alt>x"]),
    ("panel-reset-0", "", &["<Control><Shift>F5"]),
    ("panel-reset-1", "", &["<Control><Shift>F6"]),
    ("panel-reset-2", "", &["<Control><Shift>F7"]),
    ("panel-reset-3", "", &["<Control><Shift>F8"]),
    ("tab-left", "", &["<Control><Shift>Page_Up"]),
    ("tab-right", "", &["<Control><Shift>Page_Down"]),
    // The menu of the picture's tab, and what is in it.
    ("tab-menu", "", &["<Alt>minus"]),
    ("tab-name", "", &[]),
    ("copy-path", "", &[]),
    ("open-folder", "", &[]),
];

fn commands() -> impl Iterator<Item = &'static Command> {
    MENUS.iter().flat_map(|m| m.1).filter(|c| !c.0.is_empty() && !c.0.starts_with("custom:")).chain(OTHER.iter())
}

const MASK: gdk::ModifierType = gdk::ModifierType::CONTROL_MASK.union(gdk::ModifierType::SHIFT_MASK).union(gdk::ModifierType::ALT_MASK);

impl App {
    pub fn new(gapp: &gtk::Application) -> Rc<App> {
        let win = gtk::ApplicationWindow::builder().application(gapp).title("thrivePaint").default_width(1280).default_height(820).css_classes(["paint"]).build();
        let panels = [Panel::new("Tools", false, false, 0), Panel::new("History", true, false, 220), Panel::new("Layers", true, true, 300), Panel::new("Colors", false, true, 0)];
        let colors = Colors::new(&panels[3].body);
        let mut actions = HashMap::new();
        let mut keys = HashMap::new();
        for (id, _, accels) in commands() {
            // Some are in two menus.
            if actions.contains_key(id) {
                continue;
            }
            // Ticked or not in the menu.
            let action = if TICKED.contains(id) { gio::SimpleAction::new_stateful(id, None, &false.to_variant()) } else { gio::SimpleAction::new(id, None) };
            win.add_action(&action);
            actions.insert(*id, action);
            for k in *accels {
                let (key, mods) = gtk::accelerator_parse(*k).expect("a key");
                keys.insert((key, mods), *id);
            }
        }
        for (_, _, opens) in MENUS.iter().flat_map(|m| m.1).filter(|c| c.0.is_empty() && !c.1.is_empty() && c.1 != "-") {
            for id in *opens {
                // While it is off, the menu in the menu is gray. Opening it doesn't use it.
                let action = gio::SimpleAction::new(id, None);
                win.add_action(&action);
                actions.insert(*id, action);
            }
        }
        let start = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).halign(gtk::Align::Center).valign(gtk::Align::Center).css_classes(["dim"]).build();
        start.append(&icons::icon("Paintbrush", 64));
        start.append(&gtk::Label::builder().label("Ctrl+N makes a new picture, Ctrl+O opens one.\nOr drop a file here.").justify(gtk::Justification::Center).build());
        let app = Rc::new(App {
            win,
            pics: RefCell::default(),
            at: Cell::new(0),
            tool: Cell::new(settings::now().start_tool),
            last_tool: Cell::new(settings::now().start_tool),
            last_key: Cell::new((None, ' ')),
            o: RefCell::new(settings::toolbar().0),
            second_slot: Cell::new(false),
            after_pick: Cell::new(settings::toolbar().1),
            folder: RefCell::new(glib::user_special_dir(glib::UserDirectory::Pictures)),
            canvas: Canvas::new(),
            typist: Typist::new(),
            over: gtk::Overlay::new(),
            bars: Bars::new(),
            colors,
            history: History::new(),
            layers: Layers::new(),
            strip: Strip::new(),
            panels,
            tool_buttons: Tool::ALL.iter().map(|t| (*t, icons::toggle(t.label(), &format!("{} ({})", t.label(), t.key().to_uppercase())))).collect(),
            panel_buttons: [("tools", "Tools (F5)"), ("history", "History (F6)"), ("layers", "Layers (F7)"), ("colors", "Colors (F8)")].iter().map(|(i, t)| icons::toggle(i, t)).collect(),
            start,
            actions,
            keys,
            setting: Cell::new(false),
            trying: Cell::new(false),
            held_up: Cell::new(false),
            clip_selection: Cell::new(false),
            grid: Cell::new(false),
            rulers: Cell::new(false),
            units: Cell::new(Units::Pixels),
            place: Cell::new(None),
            sel_seen: RefCell::default(),
            recent: Recent::new(),
            view_twice: Cell::new(None),
            last_effect: RefCell::default(),
            repeat: gio::Menu::new(),
            effect_values: RefCell::default(),
            save_options: RefCell::default(),
            model_options: RefCell::default(),
            figure: std::cell::OnceCell::new(),
            carving: std::cell::OnceCell::new(),
            sculpting: std::cell::OnceCell::new(),
            later: RefCell::default(),
        });
        app.build();
        io::watch_clipboard(&app);
        app
    }

    /// The clipboard holds a selection, or no longer: Paste Selection can be used, or not.
    pub fn clip_selection(&self, there: bool) {
        self.clip_selection.set(there);
        for (id, a) in self.actions.iter().filter(|(id, _)| id.starts_with("paste-selection")) {
            a.set_enabled(self.can(id));
        }
    }

    pub fn panels(&self) -> Vec<&Panel> {
        self.panels.iter().collect()
    }

    fn build(self: &Rc<Self>) {
        for (id, action) in &self.actions {
            let (a, id) = (self.clone(), *id);
            action.connect_activate(move |_, _| a.run(id));
        }
        let bar = gio::Menu::new();
        for (name, items) in MENUS {
            let menu = gio::Menu::new();
            let mut section = gio::Menu::new();
            if name == "Effe_cts" {
                menu.append_section(None, &self.repeat);
            }
            menu.append_section(None, &section);
            let mut top = section.clone();
            let mut sub = section.clone();
            for (id, label, keys) in items {
                match (*id, *label) {
                    ("", "") => {
                        section = gio::Menu::new();
                        menu.append_section(None, &section);
                        top = section.clone();
                    }
                    // A line inside the menu in the menu.
                    ("", "-") => {
                        section = gio::Menu::new();
                        sub.append_section(None, &section);
                    }
                    (id, _) if id.starts_with("custom:") => {
                        let item = gio::MenuItem::new(None, None);
                        item.set_attribute_value("custom", Some(&id["custom:".len()..].to_variant()));
                        section.append_item(&item);
                    }
                    ("", title) => {
                        section = gio::Menu::new();
                        sub = section.clone();
                        let item = gio::MenuItem::new_submenu(Some(title), &section);
                        if let Some(opens) = keys.first() {
                            item.set_attribute_value("action", Some(&format!("win.{opens}").to_variant()));
                        }
                        top.append_item(&item);
                    }
                    _ => section.append_item(&menu_item(id, label, keys)),
                }
            }
            bar.append_submenu(Some(name), &menu);
        }

        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let menus = gtk::PopoverMenuBar::from_model(Some(&bar));
        left.append(&menus);
        Recent::wire(self, &menus);
        // Closing a menu gives the keys back, unless it closed because the next one opened.
        let lists: Rc<Vec<gtk::Popover>> = Rc::new(std::iter::successors(menus.first_child(), |w| w.next_sibling()).filter_map(|w| crate::bars::part_of(&w)).collect());
        for l in lists.iter() {
            let (a, lists) = (self.clone(), lists.clone());
            l.connect_closed(move |_| {
                if !lists.iter().any(|l| l.is_visible()) {
                    a.keys_to_canvas();
                }
            });
        }
        let tools = gtk::Box::builder().css_classes(["toolbar"]).build();
        for (icon, tip, id) in [
            ("new", "New (Ctrl+N)", "new"),
            ("open", "Open (Ctrl+O)", "open"),
            ("save", "Save (Ctrl+S)", "save"),
            ("print", "Print (Ctrl+P)", "print"),
            ("", "", ""),
            ("cut", "Cut (Ctrl+X)", "cut"),
            ("copy", "Copy (Ctrl+C)", "copy"),
            ("paste", "Paste (Ctrl+V)", "paste"),
            ("crop", "Crop to the selection (Ctrl+Shift+X)", "crop"),
            ("deselect", "Deselect (Ctrl+D)", "deselect"),
            ("", "", ""),
            ("undo", "Undo (Ctrl+Z)", "undo"),
            ("redo", "Redo (Ctrl+Y)", "redo"),
        ] {
            if id.is_empty() {
                tools.append(&gtk::Separator::new(gtk::Orientation::Vertical));
            } else {
                tools.append(&self.command_button(icon, tip, id));
            }
        }
        tools.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        for (id, tip) in [("pixel-grid", "Pixel Grid"), ("rulers", "Rulers")] {
            let b = icons::toggle(id, tip);
            b.set_action_name(Some(&format!("win.{id}")));
            tools.append(&b);
        }
        left.append(&tools);
        let top = gtk::Box::builder().css_classes(["head"]).build();
        top.append(&left);
        top.append(&self.strip.scroll);
        let toggles = gtk::Box::builder().valign(gtk::Align::Start).css_classes(["toolbar"]).build();
        for (i, b) in self.panel_buttons.iter().enumerate() {
            let a = self.clone();
            b.connect_toggled(move |b| {
                if !a.setting.get() {
                    a.show_panel(i, b.is_active());
                }
            });
            toggles.append(b);
        }
        let a = self.clone();
        toggles.append(&icons::button("settings", "Settings", move || settings::open(&a)));
        let a = self.clone();
        toggles.append(&icons::button("about", "About thrivePaint", move || crate::about::open(&a)));
        top.append(&toggles);

        let grid = gtk::Grid::new();
        grid.attach(&self.canvas.corner, 0, 0, 1, 1);
        grid.attach(&self.canvas.top, 1, 0, 1, 1);
        grid.attach(&self.canvas.side, 0, 1, 1, 1);
        grid.attach(&self.canvas.sheet, 1, 1, 1, 1);
        grid.attach(&self.canvas.down, 2, 1, 1, 1);
        grid.attach(&self.canvas.across, 1, 2, 1, 1);
        self.over.set_child(Some(&grid));
        self.over.add_overlay(&self.start);
        self.over.set_css_classes(&["desk"]);

        let two = gtk::Grid::builder().css_classes(["tool-grid"]).column_homogeneous(true).build();
        for (i, (t, b)) in self.tool_buttons.iter().enumerate() {
            two.attach(b, i as i32 % 2, i as i32 / 2, 1, 1);
            let (a, t) = (self.clone(), *t);
            b.connect_clicked(move |_| a.set_tool(t));
        }
        self.panels[0].body.append(&two);
        History::wire(self, &self.panels[1].body);
        Layers::wire(self, &self.panels[2].body);
        crate::colors::wire(self);
        panels::wire(self);
        canvas::wire(self);
        Bars::wire(self);
        carving::wire(self);
        sculpting::wire(self);
        figure::wire(self);
        text::wire(self);

        let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
        all.append(&top);
        all.append(&self.bars.row);
        all.append(&self.over);
        all.append(&self.bars.status);
        self.win.set_child(Some(&all));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let a = self.clone();
        keys.connect_key_pressed(move |c, k, _, m| a.key(c.current_event(), k, m));
        let a = self.clone();
        keys.connect_key_released(move |c, k, _, m| {
            if let Some(e) = c.current_event() {
                a.typist.key_up(&e);
            }
            a.held(k, m, false);
        });
        self.win.add_controller(keys);

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let a = self.clone();
        drop.connect_drop(move |_, v, _, _| {
            let Ok(list) = v.get::<gdk::FileList>() else { return false };
            let (a, paths) = (a.clone(), list.files().iter().filter_map(|f| f.path()).collect());
            glib::spawn_future_local(async move { io::open(&a, paths).await });
            true
        });
        self.win.add_controller(drop);

        let a = self.clone();
        self.win.connect_close_request(move |_| {
            let a = a.clone();
            glib::spawn_future_local(async move { a.quit().await });
            glib::Propagation::Stop
        });
        self.load_places();
        self.show_view_options();
        settings::wire(self);
        self.set_tool(settings::now().start_tool);
        self.colors.show(self);
        self.changed();
        self.canvas.sheet.grab_focus();
    }

    /// A button that is grey whenever its command can't be given.
    pub fn command_button(self: &Rc<Self>, icon: &str, tip: &str, id: &'static str) -> gtk::Button {
        let b = gtk::Button::builder().child(&icons::icon(icon, 20)).tooltip_text(tip).focus_on_click(false).css_classes(["flat", "tool"]).build();
        match id {
            // With Ctrl held these two go all the way.
            "layer-up" | "layer-down" => {
                let a = self.clone();
                b.connect_clicked(move |b| {
                    let ctrl = b.display().default_seat().and_then(|s| s.keyboard()).is_some_and(|k| k.modifier_state().contains(gdk::ModifierType::CONTROL_MASK));
                    a.run(match (id, ctrl) {
                        ("layer-up", true) => "layer-top",
                        ("layer-down", true) => "layer-bottom",
                        _ => id,
                    });
                });
                self.actions[id].bind_property("enabled", &b, "sensitive").sync_create().build();
            }
            _ => b.set_action_name(Some(&format!("win.{id}"))),
        }
        b
    }

    /// The keys belong to the canvas again, as after any use of the toolbar.
    pub fn keys_to_canvas(self: &Rc<Self>) {
        let a = self.clone();
        // As soon as this click or key is dealt with, before the next one is looked at.
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            a.canvas.sheet.grab_focus();
            glib::ControlFlow::Break
        });
    }

    /// Enter in a number box, or a click on its plus or minus, puts the keys back on the canvas.
    pub fn back_to_canvas(self: &Rc<Self>, s: &gtk::SpinButton) {
        let up = gtk::EventControllerLegacy::new();
        up.set_propagation_phase(gtk::PropagationPhase::Capture);
        let a = self.clone();
        let on_button = Cell::new(false);
        up.connect_event(move |c, e| {
            match e.event_type() {
                gdk::EventType::ButtonPress | gdk::EventType::TouchBegin => {
                    let spin = c.widget().expect("it is on one");
                    let at = e.position().and_then(|(x, y)| {
                        let native = spin.native()?;
                        let (tx, ty) = native.surface_transform();
                        native.compute_point(&spin, &graphene::Point::new((x - tx) as f32, (y - ty) as f32))
                    });
                    let hit = at.and_then(|p| spin.pick(p.x() as f64, p.y() as f64, gtk::PickFlags::DEFAULT));
                    on_button.set(hit.is_some_and(|w| w.is::<gtk::Button>() || w.ancestor(gtk::Button::static_type()).is_some()));
                }
                gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd if on_button.get() => a.keys_to_canvas(),
                _ => {}
            }
            glib::Propagation::Proceed
        });
        s.add_controller(up);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (a, s2) = (self.clone(), s.clone());
        keys.connect_key_pressed(move |_, k, _, _| {
            if matches!(k, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::Escape) {
                s2.update();
                a.canvas.sheet.grab_focus();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        s.add_controller(keys);
    }

    // ---- keys ----

    fn held(self: &Rc<Self>, k: gdk::Key, m: gdk::ModifierType, down: bool) {
        use gdk::Key as K;
        let mut now = Mods {
            shift: m.contains(gdk::ModifierType::SHIFT_MASK),
            ctrl: m.contains(gdk::ModifierType::CONTROL_MASK),
            alt: m.contains(gdk::ModifierType::ALT_MASK),
        };
        let mut space = self.canvas.space();
        match k {
            K::Shift_L | K::Shift_R => now.shift = down,
            K::Control_L | K::Control_R => now.ctrl = down,
            K::Alt_L | K::Alt_R | K::Meta_L => now.alt = down,
            K::space => space = down,
            _ => {}
        }
        canvas::keys_changed(self, now, space);
    }

    fn key(self: &Rc<Self>, e: Option<gdk::Event>, k: gdk::Key, m: gdk::ModifierType) -> glib::Propagation {
        if self.held_up.get() {
            return glib::Propagation::Stop;
        }
        if !matches!(k, gdk::Key::Home | gdk::Key::End) {
            self.view_twice.set(None);
        }
        let focus = gtk::prelude::GtkWindowExt::focus(&self.win);
        let typing = focus.as_ref().is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::TextView>());
        // An open menu or list has the keys to itself.
        if focus.as_ref().is_some_and(|w| w.ancestor(gtk::Popover::static_type()).is_some()) {
            return glib::Propagation::Proceed;
        }
        let m = m & MASK;
        let plain = !m.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
        let function = (gdk::Key::F1..=gdk::Key::F12).contains(&k);
        let on_canvas = focus.as_ref().is_none_or(|w| *w == self.canvas.sheet);
        if typing {
            // Letters, arrows, copy and paste belong to the text.
            let keep = matches!(k.to_lower(), gdk::Key::a | gdk::Key::c | gdk::Key::v | gdk::Key::x | gdk::Key::z | gdk::Key::y);
            if plain && !function || keep {
                return glib::Propagation::Proceed;
            }
        }
        if on_canvas && !function && !self.canvas.busy() && text::key(self, e.as_ref(), k, m) {
            return glib::Propagation::Stop;
        }
        if !typing {
            self.held(k, m, true);
        }
        if plain && !function && !on_canvas {
            return glib::Propagation::Proceed;
        }
        let by = if m.contains(gdk::ModifierType::CONTROL_MASK) { 10.0 } else { 1.0 };
        let arrow = match k {
            gdk::Key::Left => Some((-by, 0.0)),
            gdk::Key::Right => Some((by, 0.0)),
            gdk::Key::Up => Some((0.0, -by)),
            gdk::Key::Down => Some((0.0, by)),
            _ => None,
        };
        if self.canvas.busy() {
            if k == gdk::Key::Escape {
                self.run("escape");
            } else if let Some((dx, dy)) = arrow {
                canvas::push(self, dx, dy);
            }
            return glib::Propagation::Stop;
        }
        if let (Some((dx, dy)), Some(pic)) = (arrow, self.pic()) {
            if self.canvas.space() {
                canvas::change_view(self, |v, _, doc| v.pan(dx * 8.0, dy * 8.0, doc));
            } else if pic.ed.borrow_mut().nudge(self.tool.get(), &self.o.borrow(), dx, dy) {
                self.changed();
            }
            return glib::Propagation::Stop;
        }
        // Shifted letters come as capitals, shifted Tab under its own name.
        let key = if k == gdk::Key::ISO_Left_Tab { gdk::Key::Tab } else { k.to_lower() };
        if let Some(id) = self.keys.get(&(key, m)) {
            if self.can(id) {
                self.run(id);
            }
            return glib::Propagation::Stop;
        }
        let Some(c) = key.to_unicode() else { return self.view_key(k, m) };
        if !plain {
            // Ctrl or Alt and 1 to 9: that open picture.
            if let (Some(n), gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) = (c.to_digit(10).filter(|n| *n > 0), m) {
                let p = self.pics.borrow().get(n as usize - 1).cloned();
                if let Some(p) = p {
                    self.go_to_pic(&p);
                }
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        let of: Vec<Tool> = Tool::ALL.into_iter().filter(|t| t.key() == c).collect();
        if of.is_empty() {
            return if c == ' ' { glib::Propagation::Stop } else { glib::Propagation::Proceed };
        }
        let (when, last) = self.last_key.replace((Some(Instant::now()), c));
        let again = last == c && when.is_some_and(|w| w.elapsed().as_millis() < 1000);
        let at = of.iter().position(|t| *t == self.tool.get());
        let back = m.contains(gdk::ModifierType::SHIFT_MASK);
        let next = match at {
            Some(i) if again => (i + if back { of.len() - 1 } else { 1 }) % of.len(),
            _ => 0,
        };
        self.set_tool(of[next]);
        glib::Propagation::Stop
    }

    /// Page Up, Home and so on move the view.
    fn view_key(self: &Rc<Self>, k: gdk::Key, m: gdk::ModifierType) -> glib::Propagation {
        use gdk::Key as K;
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        let size = self.canvas.size();
        let was = self.view_twice.replace(matches!(k, K::Home | K::End).then(|| (k, Instant::now())));
        // Pressed twice, the same corner the manual says.
        let twice = !shift && !ctrl && was.is_some_and(|(key, at)| key == k && at.elapsed().as_millis() < 1500);
        if twice {
            self.view_twice.set(None);
        }
        let (w, h) = (size.0 * 0.9, size.1 * 0.9);
        let z = self.pic().map_or(1.0, |p| p.view.get().zoom);
        let half = pt(size.0 / 2.0 / z, size.1 / 2.0 / z);
        canvas::change_view(self, |v, _, doc| match k {
            K::Page_Up if shift => v.pan(-w, 0.0, doc),
            K::Page_Down if shift => v.pan(w, 0.0, doc),
            K::Page_Up => v.pan(0.0, -h, doc),
            K::Page_Down => v.pan(0.0, h, doc),
            K::Home if ctrl => v.centre = pt(0.0, 0.0),
            K::End if ctrl => v.centre = pt(doc.0, doc.1),
            K::Home if shift || twice => v.centre = half,
            K::End if shift || twice => v.centre = pt(doc.0, doc.1) - half,
            K::Home => v.centre.x = half.x,
            K::End => v.centre.x = doc.0 - half.x,
            _ => {}
        });
        if matches!(k, K::Page_Up | K::Page_Down | K::Home | K::End) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
    }

    // ---- pictures ----

    pub fn pic(&self) -> Option<Rc<Pic>> {
        self.pics.borrow().get(self.at.get()).cloned()
    }

    pub fn add_pic(self: &Rc<Self>, p: Pic) {
        self.leave_pic();
        let mut pics = self.pics.borrow_mut();
        // The empty picture it started with makes way for the first file.
        if (p.path.borrow().is_some() || p.title.is_some()) && pics.len() == 1 && pics[0].untouched() {
            pics.clear();
        }
        pics.push(Rc::new(p));
        self.at.set(pics.len() - 1);
        drop(pics);
        self.changed();
        canvas::show_view(self);
    }

    pub fn add_new(self: &Rc<Self>, doc: Document, how: &'static str) {
        let mut ed = Editor::new(doc, how);
        if how == "New Image" {
            // An empty picture is nothing to ask about.
            ed.mark_saved();
        }
        self.add_pic(Pic::new(ed, None, None));
    }

    pub fn leave_pic(&self) {
        if let Some(p) = self.pic() {
            let mut e = p.ed.borrow_mut();
            e.release(&self.o.borrow());
            e.put_down();
            self.typist.attend(false);
        }
    }

    pub fn go_to_pic(self: &Rc<Self>, p: &Rc<Pic>) {
        let i = self.pics.borrow().iter().position(|q| Rc::ptr_eq(p, q));
        if let Some(i) = i.filter(|i| *i != self.at.get()) {
            self.leave_pic();
            self.at.set(i);
            self.changed();
            canvas::show_view(self);
            self.canvas.redraw();
        }
    }

    pub fn close_pic(self: &Rc<Self>, p: &Rc<Pic>) {
        let (a, p) = (self.clone(), p.clone());
        glib::spawn_future_local(async move {
            if io::may_close(&a, &p).await {
                let i = a.pics.borrow().iter().position(|q| Rc::ptr_eq(&p, q));
                if let Some(i) = i {
                    a.pics.borrow_mut().remove(i);
                    let n = a.pics.borrow().len();
                    if a.at.get() > i || a.at.get() >= n {
                        a.at.set(a.at.get().saturating_sub(1));
                    }
                    a.changed();
                    canvas::show_view(&a);
                    a.tidy();
                }
            }
        });
    }

    /// An effect was used: the menu can repeat it.
    pub fn used(&self, e: Effect) {
        self.repeat.remove_all();
        self.repeat.append_item(&menu_item("repeat", &format!("R_epeat {}", e.name()), &["<Control>f"]));
        self.last_effect.replace(Some(e));
    }

    /// Keys and the mouse do nothing for a moment.
    pub fn hold(&self, on: bool) {
        self.held_up.set(on);
        if let Some(all) = self.win.child() {
            all.set_can_target(!on);
        }
    }

    /// After something big has gone: once everyone has let go of it, its memory goes back.
    pub fn tidy(&self) {
        glib::timeout_add_local_once(std::time::Duration::from_secs(1), || drop(gio::spawn_blocking(work::tidy)));
    }

    async fn quit(self: Rc<Self>) {
        let all: Vec<_> = self.pics.borrow().clone();
        for p in all {
            if !io::may_close(&self, &p).await {
                return;
            }
        }
        self.save_places();
        self.win.destroy();
    }

    // ---- what the window shows ----

    pub fn set_tool(self: &Rc<Self>, t: Tool) {
        self.sel_seen.replace(self.pic().map(|p| (Rc::downgrade(&p), p.ed.borrow().doc.selection.clone())));
        let was = self.tool.replace(t);
        if was != t {
            self.last_tool.set(was);
            if let Some(p) = self.pic() {
                p.ed.borrow_mut().put_down();
            }
        }
        for (of, b) in &self.tool_buttons {
            b.set_active(*of == t);
        }
        self.bars.show_options(t, &self.o.borrow().clone());
        self.bars.show_finish(false);
        self.typist.attend(false);
        self.canvas.redraw();
        self.show_status();
        if was != t && (was.on_models() || t.on_models()) {
            self.changed();
        }
    }

    /// Changes a setting. What was drawn last and is still open follows.
    pub fn set(self: &Rc<Self>, f: impl FnOnce(&mut Options)) {
        if self.bars.setting() {
            return;
        }
        f(&mut self.o.borrow_mut());
        let (t, o) = (self.tool.get(), self.o.borrow().clone());
        self.bars.show_groups(t, &o);
        if t == Tool::Sculpt {
            self.show_status();
        }
        if self.pic().is_some_and(|p| p.ed.borrow_mut().selection_quality(o.smooth_selection)) {
            self.changed();
        }
        if t == Tool::Text {
            text::relay(self);
        } else if self.pic().is_some_and(|p| p.ed.borrow_mut().tune(&o)) {
            if matches!(t, Tool::Solid | Tool::Cut) {
                // One setting can bring another with it.
                carving::follow(self);
            }
            self.changed();
        }
        self.canvas.redraw();
    }

    /// After going back or forward: the controls show how what is open now was made.
    pub fn show_settings(self: &Rc<Self>) {
        let t = self.tool.get();
        self.typist.pause();
        let of = self.pic().and_then(|p| p.ed.borrow().open().map(|x| x.o.clone()));
        if let Some(of) = of {
            self.o.borrow_mut().take(t, &of);
            self.bars.show_options(t, &self.o.borrow().clone());
            self.colors.show(self);
        }
    }

    /// Which controls the toolbar shows, after something that changes that besides the tool.
    pub fn show_toolbar(&self) {
        let (t, o) = (self.tool.get(), self.o.borrow().clone());
        self.bars.show_groups(t, &o);
    }

    pub fn show_status(&self) {
        let pic = self.pic();
        let said = pic.as_ref().and_then(|p| {
            let e = p.ed.borrow();
            let now = e.doc.selection.clone();
            let mut seen = self.sel_seen.borrow_mut();
            // The first look at this picture: what is selected in it is not news.
            if !seen.as_ref().is_some_and(|(of, _)| of.upgrade().is_some_and(|of| Rc::ptr_eq(&of, p))) {
                *seen = Some((Rc::downgrade(p), now.clone()));
            }
            let other = |s: &Arc<Selection>| !seen.as_ref().and_then(|(_, was)| was.as_ref()).is_some_and(|was| Arc::ptr_eq(was, s));
            let line = |s: &Arc<Selection>| self.units.get().selection(s, e.doc.dpi);
            match (e.selecting(), e.status(), now.as_ref()) {
                (true, _, Some(s)) => Some(line(s)),
                (_, Some(t), _) => Some(t),
                (_, None, Some(s)) if other(s) => Some(line(s)),
                _ => None,
            }
        });
        self.bars.show_status(&said.unwrap_or_else(|| figure::hint(self).unwrap_or(self.tool.get().hint()).into()));
    }

    /// A file was opened or saved: File > Open Recent has it first.
    pub fn note_recent(&self, pic: &Pic) {
        let Some(path) = pic.path.borrow().clone() else { return };
        let thumb = if pic.small_of.get() == pic.ed.borrow().stamp { pic.small.borrow().clone() } else { None };
        self.recent.note(&path, thumb);
        self.actions["recent-menu"].set_enabled(true);
    }

    /// A 3D model was opened from a file: it has no small picture in the list.
    pub fn note_path(&self, path: &std::path::Path) {
        self.recent.note(path, None);
        self.actions["recent-menu"].set_enabled(true);
    }

    /// The pixel under the pointer, in the units chosen.
    pub fn show_place(&self, at: Option<(i32, i32)>) {
        self.place.set(at);
        let dpi = self.pic().map_or(96.0, |p| p.ed.borrow().doc.dpi);
        self.bars.show_place(&at.map(|at| self.units.get().place(at, dpi)).unwrap_or_default());
    }

    /// The picture's size in the status bar, in the units chosen.
    fn show_size(&self) {
        let text = self.pic().map(|p| self.units.get().size(p.size(), p.ed.borrow().doc.dpi));
        self.bars.show_size(&text.unwrap_or_default());
    }

    /// After View > Pixel Grid, Rulers or the units changed.
    pub fn show_view_options(&self) {
        let u = self.units.get();
        let set = |id: &str, on: bool| {
            if let Some(a) = self.actions.get(id) {
                a.set_state(&on.to_variant());
            }
        };
        set("pixel-grid", self.grid.get());
        set("rulers", self.rulers.get());
        for one in Units::ALL {
            set(one.id(), one == u);
        }
        let c = &self.canvas;
        for r in [&c.top, &c.side, &c.corner] {
            r.set_visible(self.rulers.get());
        }
        self.bars.show_units(u);
        self.show_size();
        self.show_place(self.place.get());
        self.show_status();
        c.redraw();
    }

    /// After anything happened to a picture: everything that shows it looks again.
    pub fn changed(self: &Rc<Self>) {
        let pic = self.pic();
        // One selection quality for every picture.
        if let Some(p) = &pic {
            let smooth = self.o.borrow().smooth_selection;
            p.ed.borrow_mut().selection_quality(smooth);
        }
        // The 3D model on the layer being worked on is in hand as soon as there is one.
        if self.tool.get() == Tool::Model && !self.trying.get() && pic.as_ref().is_some_and(|p| p.ed.borrow_mut().pick_up()) {
            self.show_settings();
        }
        figure::show(self);
        carving::show(self);
        self.canvas.redraw();
        self.start.set_visible(pic.is_none());
        self.history.show(pic.as_ref());
        self.layers.show(self, pic.as_ref());
        self.strip.show(self);
        self.show_size();
        self.bars.show_finish(pic.as_ref().is_some_and(|p| p.ed.borrow().unfinished()));
        self.typist.attend(text::now(self).is_some());
        self.win.set_title(Some(&match &pic {
            Some(p) => format!("{}{} - thrivePaint", p.name(), if p.is_saved() { "" } else { "*" }),
            None => "thrivePaint".into(),
        }));
        for (id, a) in &self.actions {
            a.set_enabled(self.can(id));
        }
        self.show_status();
        // The small pictures can wait until the hand rests.
        if let Some(s) = self.later.take() {
            s.remove();
        }
        let a = self.clone();
        self.later.replace(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
            a.later.take();
            Layers::thumbs(&a);
            Strip::thumbs(&a);
        })));
    }

    /// The picture got another size: look at all of it again if it was all there.
    pub fn resized(self: &Rc<Self>) {
        self.changed();
        canvas::change_view(self, |v, size, doc| {
            if v.fit { v.fit_again(size, doc) } else { v.settle(size, doc) }
        });
    }

    fn can(&self, id: &str) -> bool {
        match id {
            "new" | "open" | "model-open" | "quit" | "about" | "paste" | "paste-new" | "swap" | "slot" | "thinner" | "thicker" | "thinner-5" | "thicker-5" => return true,
            "shape-next" | "shape-before" => return self.tool.get() == Tool::Shapes,
            "cap-start" | "cap-end" => return self.tool.get() == Tool::Line,
            "dash" => return matches!(self.tool.get(), Tool::Line | Tool::Shapes),
            _ if id.starts_with("panel") => return true,
            "tool-menu" | "settings" => return true,
            _ if TICKED.contains(&id) => return true,
            "recent-menu" => return self.recent.any(),
            "recent-clear" | "acquire-menu" => return true,
            "scan" => return crate::scan::can(),
            "tab-name" => return false,
            _ => {}
        }
        let Some(p) = self.pic() else { return false };
        let e = p.ed.borrow();
        let (n, i) = (e.doc.layers.len(), e.doc.active);
        match id {
            "undo" => e.history.can_undo() || e.working().is_some(),
            "rewind" => e.history.can_undo(),
            "redo" | "forward" => e.history.can_redo(),
            "deselect" | "crop" | "zoom-selection" | "copy-selection" => e.doc.selection.is_some(),
            _ if id.starts_with("paste-selection") => self.clip_selection.get(),
            "layer-delete" | "flatten" => n > 1,
            "layer-merge" | "layer-down" | "layer-bottom" | "go-down" | "go-bottom" => i > 0,
            "layer-up" | "layer-top" | "go-up" | "go-top" => i + 1 < n,
            "next" | "previous" | "tab-left" | "tab-right" => self.pics.borrow().len() > 1,
            "copy-path" | "open-folder" => p.path.borrow().is_some(),
            "repeat" => self.last_effect.borrow().is_some(),
            "save-model" => e.model().is_some(),
            "model-paint" => i > 0 && e.doc.layers[i - 1].figure().is_some(),
            "model-flat" => e.doc.layer().figure().is_some(),
            "model-from-layer" => e.doc.layer().figure().is_none(),
            _ if id.starts_with("model-") => e.model().is_some(),
            _ => true,
        }
    }

    // ---- colours ----

    pub fn color(&self, first: bool) -> Px {
        let o = self.o.borrow();
        if first { o.primary } else { o.secondary }
    }

    pub fn set_color(self: &Rc<Self>, first: bool, px: Px) {
        self.recolor(first, |o| *(if first { &mut o.primary } else { &mut o.secondary }) = px);
    }

    pub fn swap_colors(self: &Rc<Self>) {
        self.recolor(true, |o| std::mem::swap(&mut o.primary, &mut o.secondary));
    }

    /// Black and white; a 3D model gets back the colors it came with.
    pub fn reset_colors(self: &Rc<Self>) {
        self.recolor(false, |o| {
            (o.primary, o.secondary) = ([0, 0, 0, 255], [255; 4]);
            (o.model.style.color, o.model.style.own_colors) = (GRAY, true);
        });
    }

    /// `first`: the primary color is another one, and a 3D model in hand takes it on.
    fn recolor(self: &Rc<Self>, first: bool, f: impl FnOnce(&mut Options)) {
        let model = self.tool.get() == Tool::Model;
        self.set(|o| {
            f(o);
            if first && model {
                (o.model.style.color, o.model.style.own_colors) = ([o.primary[0], o.primary[1], o.primary[2], 255], false);
            }
        });
        if model {
            self.bars.show_options(Tool::Model, &self.o.borrow().clone());
        }
        self.colors.show(self);
    }

    /// The Color Picker has picked.
    pub fn picked(self: &Rc<Self>) {
        match self.after_pick.get() {
            1 => self.set_tool(self.last_tool.get()),
            2 => self.set_tool(Tool::Pencil),
            _ => {}
        }
    }

    // ---- commands ----

    pub fn run(self: &Rc<Self>, id: &str) {
        if self.run_window(id) {
            return;
        }
        let Some(pic) = self.pic() else { return };
        let tool = self.tool.get();
        {
            let mut e = pic.ed.borrow_mut();
            let (n, i) = (e.doc.layers.len(), e.doc.active);
            match id {
                "undo" => e.undo(tool),
                "redo" => e.redo(tool),
                "rewind" => e.go_to(0, tool),
                "forward" => {
                    let last = e.history.steps().len() - 1;
                    e.go_to(last, tool);
                }
                "cut" => io::put(self, e.cut()),
                "copy" => io::put(self, e.copy(false)),
                "copy-merged" => io::put(self, e.copy(true)),
                "copy-selection" => {
                    if let Some(s) = &e.doc.selection {
                        self.win.clipboard().set_text(&s.to_text());
                    }
                }
                "erase" => e.erase_selection(),
                "fill" => e.fill_selection(self.color(true)),
                "fill-second" => e.fill_selection(self.color(false)),
                "invert" => e.invert_selection(),
                "all" => e.select_all(),
                "deselect" => e.deselect(),
                // What is still open is finished first; the next Enter lets go of the selection.
                "finish" if e.unfinished() => e.put_down(),
                "finish" => e.deselect(),
                "escape" if e.busy() => {
                    e.cancel(tool);
                    self.canvas.let_go();
                }
                "escape" if e.call_off(tool) => {}
                "escape" => e.put_down(),
                "crop" => e.crop(),
                "flip-across" => e.turn(Turn::FlipAcross),
                "flip-down" => e.turn(Turn::FlipDown),
                "turn-right" => e.turn(Turn::Right),
                "turn-left" => e.turn(Turn::Left),
                "turn-half" => e.turn(Turn::Half),
                "flatten" => e.flatten(),
                "layer-add" => e.add_layer(),
                "layer-delete" => e.delete_layer(),
                "layer-duplicate" => e.duplicate_layer(),
                "layer-merge" => e.merge_down(),
                "model-paint" => drop(e.paint_below()),
                "model-flat" => drop(e.flatten_model()),
                "layer-flip-across" => e.turn_layer(Turn::FlipAcross),
                "layer-flip-down" => e.turn_layer(Turn::FlipDown),
                "layer-turn-half" => e.turn_layer(Turn::Half),
                "go-up" => e.set_active((i + 1).min(n - 1)),
                "go-down" => e.set_active(i.saturating_sub(1)),
                "go-top" => e.set_active(n - 1),
                "go-bottom" => e.set_active(0),
                "layer-up" => e.move_layer(i, (i + 1).min(n - 1)),
                "layer-down" => e.move_layer(i, i.saturating_sub(1)),
                "layer-top" => e.move_layer(i, n - 1),
                "layer-bottom" => e.move_layer(i, 0),
                "layer-visible" => {
                    let on = !e.doc.layer().visible;
                    e.set_layer(i, if on { "Show Layer" } else { "Hide Layer" }, |l| l.visible = on);
                }
                _ => {
                    if let Some(a) = adjust::at_once(id) {
                        e.adjust(&a);
                    }
                }
            }
        }
        if matches!(id, "undo" | "redo" | "rewind" | "forward") {
            self.show_settings();
        }
        if matches!(id, "crop" | "turn-right" | "turn-left" | "undo" | "redo" | "rewind" | "forward") {
            self.resized();
        } else {
            self.changed();
        }
    }

    /// Commands that don't change a picture. Says whether this was one.
    fn run_window(self: &Rc<Self>, id: &str) -> bool {
        let middle = pt(self.canvas.size().0 / 2.0, self.canvas.size().1 / 2.0);
        let later = |f: std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>| {
            glib::spawn_future_local(f);
        };
        match id {
            "new" => {
                let a = self.clone();
                later(Box::pin(async move {
                    // As big as what is on the clipboard, if that is a picture.
                    let size = io::get(&a).await.map_or((800, 600), |(w, h, _)| (w, h));
                    dialogs::new_image(&a, size);
                }));
            }
            "open" => io::open_dialog(self),
            "layer-import" => io::import_dialog(self),
            "save" | "save-as" => {
                if let Some(p) = self.pic() {
                    let (a, again) = (self.clone(), id == "save-as");
                    later(Box::pin(async move {
                        io::save(&a, &p, again).await;
                    }));
                }
            }
            "save-model" => {
                if let Some(p) = self.pic() {
                    let a = self.clone();
                    later(Box::pin(async move { io::save_model_as(&a, &p).await }));
                }
            }
            "save-all" => {
                let a = self.clone();
                later(Box::pin(async move {
                    let all: Vec<_> = a.pics.borrow().clone();
                    for p in all {
                        if !p.is_saved() {
                            a.go_to_pic(&p);
                            if !io::save(&a, &p, false).await {
                                return;
                            }
                        }
                    }
                }));
            }
            "close" => {
                if let Some(p) = self.pic() {
                    self.close_pic(&p);
                }
            }
            "quit" => self.win.close(),
            "about" => crate::about::open(self),
            "paste" if text::paste(self) => {}
            "paste" => io::paste(self, io::Into::Layer),
            "paste-layer" => io::paste(self, io::Into::NewLayer),
            "paste-new" => io::paste(self, io::Into::NewImage),
            "paste-selection" => io::paste_selection(self, Combine::Replace),
            "paste-selection-add" => io::paste_selection(self, Combine::Add),
            "paste-selection-exclude" => io::paste_selection(self, Combine::Subtract),
            "paste-selection-intersect" => io::paste_selection(self, Combine::Intersect),
            "paste-selection-invert" => io::paste_selection(self, Combine::Invert),
            "zoom-in" => canvas::change_view(self, |v, size, doc| v.zoom_at(size, middle, v.next(true), doc)),
            "zoom-out" => canvas::change_view(self, |v, size, doc| v.zoom_at(size, middle, v.next(false), doc)),
            "actual" => canvas::change_view(self, |v, size, doc| v.zoom_at(size, middle, 1.0, doc)),
            "fit" => canvas::change_view(self, |v, size, doc| match v.before.take() {
                Some((zoom, centre)) if v.fit => (v.zoom, v.centre, v.fit) = (zoom, centre, false),
                _ => {
                    v.before = Some((v.zoom, v.centre));
                    v.fit_to(size, doc, false);
                    v.fit = true;
                }
            }),
            "zoom-selection" => canvas::zoom_to_selection(self),
            "next" | "previous" => {
                let n = self.pics.borrow().len();
                if n > 1 {
                    let to = (self.at.get() + if id == "next" { 1 } else { n - 1 }) % n;
                    let p = self.pics.borrow()[to].clone();
                    self.go_to_pic(&p);
                }
            }
            "panel-0" | "panel-1" | "panel-2" | "panel-3" => {
                let i = (id.as_bytes()[6] - b'0') as usize;
                self.show_panel(i, !self.panels[i].place.get().shown);
            }
            "panel-reset-0" | "panel-reset-1" | "panel-reset-2" | "panel-reset-3" => {
                let i = (id.as_bytes()[12] - b'0') as usize;
                self.panels[i].reset();
                self.show_panel(i, true);
            }
            "tool-menu" => {
                self.bars.tool.activate();
            }
            "settings" => settings::open(self),
            "tab-left" | "tab-right" => {
                let (n, i) = (self.pics.borrow().len(), self.at.get());
                let to = if id == "tab-left" { i.checked_sub(1) } else { (i + 1 < n).then_some(i + 1) };
                if let Some(j) = to {
                    self.pics.borrow_mut().swap(i, j);
                    self.at.set(j);
                    self.changed();
                }
            }
            "tab-menu" => {
                if let Some(tab) = self.strip.now() {
                    lists::tab_menu(self, &tab);
                }
            }
            "copy-path" | "open-folder" => {
                let Some(path) = self.pic().and_then(|p| p.path.borrow().clone()) else { return true };
                if id == "copy-path" {
                    self.win.clipboard().set_text(&path.to_string_lossy());
                } else {
                    gtk::FileLauncher::new(Some(&gio::File::for_path(&path))).open_containing_folder(Some(&self.win), gio::Cancellable::NONE, |_| {});
                }
            }
            "print" => crate::printing::print(self),
            "scan" => crate::scan::open(self),
            "recent-clear" => {
                self.recent.clear();
                self.actions["recent-menu"].set_enabled(false);
            }
            "pixel-grid" => {
                self.grid.set(!self.grid.get());
                self.show_view_options();
            }
            "rulers" => {
                self.rulers.set(!self.rulers.get());
                self.show_view_options();
            }
            _ if Units::of_id(id).is_some() => {
                self.units.set(Units::of_id(id).unwrap_or_default());
                self.show_view_options();
            }
            "panels-reset" => {
                self.panels.iter().for_each(|p| p.reset());
                self.over.queue_allocate();
                self.show_panel(0, true);
            }
            "resize" => dialogs::resize(self),
            "canvas-size" => dialogs::canvas_size(self),
            "color-profile" => profiles::color_profile(self),
            "layer-properties" => dialogs::layer_properties(self),
            "brightness" | "curves" | "exposure" | "highlights" | "hue" | "levels" | "posterize" | "sepia" | "temperature" => adjust::open(self, id),
            "repeat" => effects::repeat(self),
            _ if carving::run(self, id) || effects::open(self, id) => {}
            "swap" => self.swap_colors(),
            "slot" => {
                self.second_slot.set(!self.second_slot.get());
                self.colors.show(self);
            }
            "shape-next" => self.bars.shape.step(1),
            "shape-before" => self.bars.shape.step(-1),
            "cap-start" => self.bars.caps.0.step(1),
            "dash" => self.bars.dash.step(1),
            "cap-end" => self.bars.caps.1.step(1),
            "thinner" => self.thicker(-1.0),
            "thicker" => self.thicker(1.0),
            "thinner-5" => self.thicker(-5.0),
            "thicker-5" => self.thicker(5.0),
            _ => return false,
        }
        true
    }

    /// The brush in hand gets that much wider.
    fn thicker(&self, by: f64) {
        let own = self.sculpting.get().filter(|_| self.tool.get() == Tool::Sculpt);
        let size = own.map_or(&self.bars.size, |b| &b.width);
        size.set_value(size.value() + by);
    }

    // ---- the floating windows ----

    pub fn show_panel(&self, i: usize, on: bool) {
        self.panels[i].show(on);
        self.setting.set(true);
        for (b, p) in self.panel_buttons.iter().zip(&self.panels) {
            b.set_active(p.place.get().shown);
        }
        self.setting.set(false);
        self.over.queue_allocate();
    }

    fn settings_file() -> PathBuf {
        glib::user_config_dir().join("thrivepaint").join("window.ini")
    }

    fn save_places(&self) {
        let f = glib::KeyFile::new();
        f.set_integer("window", "width", self.win.width());
        f.set_integer("window", "height", self.win.height());
        f.set_boolean("window", "maximized", self.win.is_maximized());
        f.set_boolean("view", "pixel grid", self.grid.get());
        f.set_boolean("view", "rulers", self.rulers.get());
        f.set_string("view", "units", self.units.get().short());
        for p in &self.panels {
            let at = p.place.get();
            let list = [at.right as i32, at.bottom as i32, at.x, at.y, at.h, at.shown as i32];
            f.set_string(p.name, "place", &list.map(|n| n.to_string()).join(" "));
        }
        for (kind, o) in self.save_options.borrow().iter() {
            f.set_string("saving", kind.endings()[0], &o.to_line());
        }
        for (kind, k) in self.model_options.borrow().iter() {
            f.set_string("saving models", kind.endings()[0], &format!("{} {} {}", k.colors as u32, k.filaments, k.texture));
        }
        let to = App::settings_file();
        if let Some(dir) = to.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = f.save_to_file(&to) {
            eprintln!("thrivepaint: {}: {e}", to.display());
        }
    }

    fn load_places(&self) {
        let f = glib::KeyFile::new();
        if f.load_from_file(App::settings_file(), glib::KeyFileFlags::NONE).is_ok() {
            if let (Ok(w), Ok(h)) = (f.integer("window", "width"), f.integer("window", "height")) {
                self.win.set_default_size(w.max(400), h.max(300));
            }
            if f.boolean("window", "maximized").unwrap_or(false) {
                self.win.maximize();
            }
            self.grid.set(f.boolean("view", "pixel grid").unwrap_or(false));
            self.rulers.set(f.boolean("view", "rulers").unwrap_or(false));
            let units = f.string("view", "units").ok();
            self.units.set(Units::ALL.into_iter().find(|u| units.as_deref() == Some(u.short())).unwrap_or_default());
            let was = Kind::ALL.iter().filter_map(|k| Some((*k, files::Options::of_line(*k, &f.string("saving", k.endings()[0]).ok()?)?)));
            self.save_options.replace(was.collect());
            let was = model::Kind::SAVES.iter().filter_map(|k| {
                let line = f.string("saving models", k.endings()[0]).ok()?;
                let list: Vec<u32> = line.split(' ').filter_map(|n| n.parse().ok()).collect();
                let [colors, filaments, texture] = list[..] else { return None };
                Some((*k, model::Keep { colors: colors != 0, filaments: filaments.clamp(1, 16) as u8, texture: texture.clamp(256, 8192), ..Default::default() }))
            });
            self.model_options.replace(was.collect());
            for p in &self.panels {
                if let Ok(line) = f.string(p.name, "place") {
                    let list: Vec<i32> = line.split(' ').filter_map(|n| n.parse().ok()).collect();
                    if let [right, bottom, x, y, h, shown] = list[..] {
                        p.place.set(Place { right: right != 0, bottom: bottom != 0, x, y, h, shown: true });
                        p.show(shown != 0);
                    }
                }
            }
        }
        self.show_panel(0, self.panels[0].place.get().shown);
    }
}

pub fn menu_item(id: &str, label: &str, keys: &[&str]) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(&format!("win.{id}")));
    if let Some(k) = keys.first() {
        item.set_attribute_value("accel", Some(&k.to_variant()));
    }
    item
}

/// Does something that takes a while beside the window. An error means that it broke off.
pub async fn later<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ()> {
    gio::spawn_blocking(move || work::aside(f)).await.map_err(drop)
}
