# How thrivePaint is made

Notes for whoever works on it: where things are, and why they are done the way they are. How to build it
and try it out is in the [README](README.md).

A paint program for thriveOS with Paint.NET's layout, tools and shortcuts, written from
nothing. Not a port and not a fork: what it does comes from Paint.NET's change log and
manual, the `.pdn` format from Microsoft's public description of it (MS-NRBF). No decompiled
code, and none of Paint.NET's icons, logo or name.

- `core/`: the picture itself, with no window in it: layers and the 14 blend modes, the
  brush, selections, moving pixels, undo, files. `core/src/editor.rs` is what every tool does
  with the mouse; `core/src/open.rs` is what can still be changed after it was drawn (a shape,
  a line, a gradient, a fill, a text, what the Magic Wand found). `core/src/adjust.rs` has the
  13 adjustments: what each does to a pixel, and where that rule comes from;
  `core/src/effect.rs` the effects, which make a pixel out of others round it, on top of
  `blur.rs` (soft and even blurs), `smear.rs` (blurs along a way), `rank.rs` (by the order
  of the values), `warp.rs` (every pixel from another place: the Distort menu), `style.rs`
  (Stylize), `render.rs` (Render), `art.rs` with `tiles.rs` (Artistic; the second one is
  Mosaic and Stained Glass), `dither.rs` (Color) and `noise.rs` (chance, the same for the
  same seed). `core/src/files/` is opening and saving: `mod.rs` tells the kinds apart and has
  what can be set for each, `write.rs` writes PNG, BMP, GIF, TIFF and TGA, `native.c` with
  `native.rs` has WebP, AVIF, HEIC, JPEG XL and JPEG XR, reads TIFF and writes JPEG, all by Debian's own
  libraries, `dds.rs` is DDS, with its block encoders in `bc.rs`, and `exif.rs` keeps what a file says
  about its picture. `.pdn` is in `core/src/pdn/`.
  `core/src/card.rs` with `card.wgsl` works the slowest effects out on the graphics card (Vulkan, by wgpu;
  the `gpu` feature, which the app turns on).
  `core/src/color.rs` with `color.c` is color profiles, by Little CMS, and HDR pictures brought down to
  the colors of an ordinary screen.
  `core/src/model/` is 3D models on a layer: a file for each kind it reads itself (STL, OBJ,
  3MF, PLY, OFF, AMF), `solid.rs` (what is round and what is an edge), `see.rs` (draws it, on the
  processor), `figure.rs` (one that stands in a picture: from where it is seen, where it is, how
  large, and what a hand does to it) and `beside.rs`, which asks the programs of `readers/` for the other kinds.
  `paint.rs` is the paint on a model's surface, `front.rs` the model as a tool has it under its hand
  (what is seen, without the light on it), `fill.rs` the Paint Bucket on it, and `write/` saves it.
  `shape/` changes the shape of one: `form.rs` the shapes there are, `whole.rs` makes a closed solid of what
  is broken, `flat.rs` makes one of a drawing, `carve.rs` is the shape or the cut a hand has hold of, `work.rs`
  does it, `put.rs` puts the model together again with the colors and the paint it had, and `job.rs` runs all
  that beside the window. `editor/carving.rs` is the editor's side of it.
  `sculpt/` is the brush that pulls, pushes, grabs, smooths and simplifies: `clay.rs` the model while it is worked
  on (triangles that can be cut finer and joined), `dab.rs` one touch of the brush, `fewer.rs` how triangles are
  saved, `near.rs` what is near a place, `mod.rs` the stroke and its drawing. `editor/sculpting.rs` is the
  editor's side.
- `app/`: the window (GTK 4). `canvas.rs` draws the picture and reads the mouse; `app.rs` has
  the menus, the keys and the commands; `options.rs` the row of settings under them; `text.rs`
  the typing, laid out by Pango and handed to `core` as pixels; `adjust.rs` the windows of the
  Adjustments menu and `effects.rs` those of the Effects menu (a table: what can be set, how
  far it goes, where it starts), both made of `controls.rs` and run by `trial.rs`. `io.rs`
  asks for files, `saving.rs` is the Save Options window, `profiles.rs` the Color Profile window
  (Image menu), `settings.rs` the Settings window (the gear at the top right) and what it sets, `about.rs` the About window (the "?" beside it: version, what it is built on, and a System page with the graphics card, processor, memory and Debian, to copy when something goes wrong), `figure.rs` what belongs to the 3D Model
  tool: its row of settings, reading a file beside the window, and drawing while a hand turns.
  `model_saving.rs` is the window that saves one, with a look at what stands in the file. `carving.rs` has the
  rows of 3D Shape and 3D Cut, the 3D menu, how large a model is, and the card that says work is going on.
  `sculpting.rs` has the row of 3D Sculpt. `dialogs.rs` has the windows of the File, Image and Layers menus,
  `rulers.rs` the rulers and the pixel grid, `recent.rs` Open Recent, `printing.rs` Print, `scan.rs` Acquire >
  From Scanner, `palettes.rs` the palettes of the Colors window, and `wrap.rs` lays out the rows of controls on
  Settings > Tools.
- `readers/`: small C++ programs. Two read a 3D model with Debian's libraries and write it in
  one plain form (`src/out.h`): `read-scene` with Assimp (glTF, FBX, DAE, 3DS, Blender),
  `read-cad` with Open CASCADE (STEP, IGES, VRML). `join-solids` cuts solids and puts them together
  with Manifold (Apache 2.0), which Debian doesn't have: the Dockerfile builds it from its makers' file.
- `rig/`: a desktop nobody sees (labwc, headless) and a hand for it, to try the program on.

## Good to know

- **Something still open is drawn afresh from the layer as it was** (`Open::base`) after every
  change, and every step of the history keeps its own `Open`: undo back to a shape and it can
  be changed again, with the toolbar and the colors as they were.
- Every control in the settings row writes through `App::set` and is put back by its closure in
  `Bars::shows`. A new setting needs both, and a line in `Options::take`.
- After any control the keys belong to the canvas again (`App::keys_to_canvas`); without it the
  next letter typed goes to a button instead of into the text.
- Recolor moves every pixel by the same amount in each channel, as Paint.NET does (measured in
  its manual's own before and after pictures).
- **Alt and drag moves the window on thriveOS** (labwc's default), so Alt to subtract from a
  selection never reaches the program there; the button in the tool's row does.
- The adjustments' rules were measured: the same setting on the manual's "before" picture,
  compared with its "after". Where the manual shows nothing, the comment there says what was
  chosen instead.
- The effects were measured the same way. They work in light and not in stored colors where
  Paint.NET does (`light.rs`), and past the edge of the picture there is nothing, so a blurred
  photo gets a see-through rim, as there. What was chosen here: no Quality sliders (there is
  only the best), how far a motion blur reaches, the threshold of Sharpen, the lighting of
  Soften Portrait, and that a window starts with what was last set in it.
- A wide blur is worked out from fewer, larger pixels (`Around::shrink`), a long smear in two
  rounds (`smear::plan`). `as_few_as_it_takes` and `in_two_rounds_as_in_one` hold that to the
  full thing.
- **A distortion** says for a place where it comes from (`moved`, with a map). That is asked at
  the corners of the pixels; from how far those land apart follows how many samples a pixel
  takes each way, from the picture itself or from a smaller copy of it where it shrinks a lot.
  `Way::breaks` says that the map jumps somewhere (the edge of a tile): there every sample is
  asked for itself.
- What goes by chance takes a `seed`: the same one gives the same picture, also in a window
  that is opened again; Randomize and Ctrl+F (`Effect::again`) take another.
- The fractals count many places side by side (`render::counted`), and who is done makes room
  for the next. On x86 that is compiled twice, once for AVX2, and picked as it runs.
- What was chosen here in the second round of effects: Spherize below 0, three of the eight
  patterns of Waves, all patterns of Halftone but the dots, Edge Detect's strength, and no Size
  for Turbulence (a selection says that). (Waves, Spherize and Halftone's dots were held
  against the Paint.NET blog's lossless pictures afterwards.)
- What was chosen here in the third: Pencil Sketch's Range, Linocut's Contour and Cross-hatch,
  where Pointillism puts its second dots, every pattern of Ordered Dither but the Bayer ones,
  and how Quantize finds its colors (octree: the pairs that cost least are put together;
  median cut: Heckbert's, the fullest and widest box first).
- **A mosaic** (`tiles.rs`) is a few tiles that come back every so many pixels
  (`Again`); Amphitheater, Cobblestone and Penrose are laid out on their own. Which tile a pixel is in is worked out
  for a whole row at once (`Cut`): where the row crosses the tiles' edges. Two tiles that
  share an edge must get the very same numbers for it, or a row between them belongs to
  neither (`no_gaps`, `every_pixel_once`).
- An effect can take seconds on a big photo. It asks `Stop` at every tile; `Trial` stops it
  when something else is wanted, and OK waits for it without holding up the program.
- **While such a window is open** the picture is shown without the blue of the selection
  (`App::trying`): one judges colors by it. The result is worked out beside the window, the
  latest setting wins, and the one shown last is the one OK keeps.
- Long work goes through `app::later`: threads of its own, so that drawing never waits for it.
- **What a window's signals hold of each other is weak** (`glib::clone!` with `#[weak]`), and
  one signal of its OK button holds the rest. Otherwise the window never goes, nor the picture
  it was about.
- Seen from far off, the picture is drawn from squares at a half, a quarter and so on of its
  size (`view::Blocks`), so that a photo of 48 megapixels costs what the screen shows of it.
- A cached drawing must never be recognised by an address alone: a freed selection's address
  is soon another's. Keep the thing itself (`Ants` in `canvas.rs`).
- GTK draws a scaled texture in the units it is asked in, then stretches that to the screen.
  Ask in the screen's own pixels (`on_glass`), or a scaled screen gets a blurred picture
  with lines in it.
- A window too tall for the screen scrolls (`effects::open`). Its scroll bar is always there:
  GTK doesn't count one that comes when needed in the width, and cuts off the labels.
- CSS class names `top`, `bottom`, `left` and `right` are GTK's own (the fade at the edge of a
  scrolled list).
- **The newer kinds of files go through Debian's C libraries** (libheif, libjxl, libwebp,
  libtiff, libjpeg-turbo): a hole in one of them is mended by `apt upgrade`, and not by a new
  thrivePaint. The C in `native.c` is ours and as little as it takes; its structures have twins in
  `native.rs`. HEIC and AVIF are written by plug-ins of libheif that are packages of their own.
- What a file says about its picture (camera, place, color profile, print size) stays, whatever
  kind it is saved as. A document has it as a `.pdn` has it, an entry for each (`Document::notes`),
  XMP as number 700 and the profile as 34675. What stops being true is left out: how to turn the
  picture (it is turned as it is opened), a thumbnail, what speaks of a second picture or a film.
- **Auto-detect** takes the fewest bits that lose nothing. A picture with up to 256 colors keeps
  them as they are, see-through ones too in a PNG.
- HEIC's quality isn't x265's own: 90 here is its 65, about as good as an AVIF at 85.
  Chosen here as well: how JPEG XL, WebP and HEIC start, and that thrivePaint remembers how each
  kind was last saved.
- A file can have more than one picture in it (TIFF, GIF, HEIC, WebP). Only the first is opened,
  and the first Save over it asks.
- Writing an AVIF or HEIC can't be stopped halfway, so OK in Save Options waits for the file
  that is being made already.
- **TIFFs of floats** are light, as Windows takes them: 32-bit floats become Display P3 (the picture
  gets that profile), half floats sRGB, past 1 clipped. 32-bit whole numbers are read as ordinary colors.
- **DDS** saves in Paint.NET's 30 formats, with its options and the headers its files have. The block
  encoders are ours (`bc.rs`): BC1 to BC3 come a little closer to the picture than Paint.NET's, BC6H as
  close, BC7 1 to 3 dB further on smooth sweeps of color (only its modes 6 and 5). Opening takes nearly
  every DDS there is, BC1 to BC7 through the `bcdec_rs` crate. Mip maps are each made from the whole
  picture, in light; Paint.NET's smallest are darker.
- **JPEG XR** goes through Microsoft's own codec (Debian's libjxr). Each Quality's numbers were measured
  from Paint.NET's own files. libjxr stops the program on some damaged files (Debian builds it with its
  assertions), so a file is read in a forked copy of the program that hands the pixels back.
- **A picture keeps its color profile**, and is shown converted to sRGB (the screen is taken to be
  sRGB); its pixels stay as they are. Image > Color Profile converts (the colors stay, the numbers
  change: as in Paint.NET, a matrix, then clipped) or assigns (the numbers stay). The five that are
  always there (sRGB, Adobe RGB, Display P3, Rec. 2020, ProPhoto) are made by `color.c`, the same bytes
  every time, and a file that has one of them gets its name back (`Known::like`).
- **HDR pictures** (PQ or HLG, in PNG, AVIF, HEIC and JPEG XL) are brought down as they are opened, as
  Paint.NET does, measured against it patch by patch: 203 nits is white, the brightest the file says it
  has (else 10 000 for PQ, 1000 for HLG) comes down by Reinhard on the strongest channel, into Display
  P3, which is then the picture's profile. Paint.NET opens HEIC through Windows, which does it
  otherwise; here HEIC is brought down as the rest.
- **Settings** are kept in `settings.ini` beside `window.ini`, the moment one changes. Paint.NET's
  pages, less Updates and Plugin Errors (nothing to do here), Language and Color Scheme. **Tools** has
  every item of the toolbar, in Paint.NET's groups, each changing the toolbar thrivePaint starts with.
  Those controls are the toolbar's own, made for another target (`options::Holds`), so the page and the
  row can't drift apart; GTK's flow box lines things up in columns, hence `wrap.rs`. The colors and the 3D
  tools always start as they come. Without the graphics card is GTK's Cairo renderer
  (`GSK_RENDERER=cairo`), set before GTK starts (`settings::start`).
- **The graphics card works out** Bulge, Dents, Polar Inversion, Spherize, Tile Reflection, Twist and
  Waves, and Fragment, Motion, Radial and Zoom Blur (`card.rs`): the same samples, edges and light as on
  the processor, in 32-bit floats, so they look the same without being equal bit for bit
  (`as_on_the_processor` holds them to it). Anything else, a card that can't, or one that fails, is the
  processor. Settings > Graphics picks the card (the fastest, one by name, or the processor), as Paint.NET's
  page does. Mesa's lavapipe counts as no card: it is the processor again, and slower at it. For tests,
  `THRIVEPAINT_GPU=any` lets it count and `off` turns the card off. On an RTX 3060 against an i9-11900K, at
  8000 × 6000: Zoom Blur 4.3 s → 0.23 s, Radial Blur 180° 14 s → 0.46 s, Waves' spiral 16 s → 1.7 s. The
  card opens the first time an effect window does (`card::warm`), in under a second.
- **The checkerboard**: the light squares are its brightness times 255, the dark ones three quarters of
  that, from 0.25 to 1 (Paint.NET's numbers, measured: 0.75, the default, is 191 and 143).
- **Pen pressure** makes the tip that part of its size: half the pressure, half the width, as Paint.NET
  does (measured with a pen made by Windows' own synthetic input). Between two places the size goes
  evenly, in pieces that each change by a quarter of a pixel at most (`Stroke::line`). The toolbar's
  button for it shows only when the screen lists a pen or one has drawn.
- What was chosen here: how fast drawing past the window's edge scrolls (150 pixels of the window a
  second, and 15 more for each one further out).
- **Selection quality** is one setting for every selection, the one there and the ones Undo brings back,
  as in Paint.NET. **Path smoothing** runs a centripetal Catmull-Rom spline through every point the mouse
  or pen reported (Paint.NET's own description of its). **Gamma Corrected** on Move Selected Pixels, on at
  first, resamples them as light.
- **Copy Selection** writes Paint.NET's clipboard text, so selections go between the two programs.
- Ctrl+Shift+Z is Layers > Rotate / Zoom, as in Paint.NET, and not a second key for Redo (Ctrl+Y).
  The 3D menu's key is Alt+D: Alt+3 picks the third picture.
- Acquire > From Scanner is SANE's `scanimage`: what a scanner offers is read from `scanimage -A`. Grey where
  it isn't installed.
- GTK builds a menu in a menu as a popover of its own, which the menu bar's `add_child` doesn't look in:
  Open Recent puts its rows into that popover directly.
- `.pdn` is written as 5.100 does, object for object. Files back to 3.5 open.
- **A 3D model stands on a layer of its own** and stays one: with the 3D Model tool it can be turned,
  rolled, moved and resized again at any time. Its file is never written to. `app/src/figure.rs` has it
  drawn roughly while it moves and finely (16 places to a pixel) once it rests.
- **A picture of nothing but 3D models** (one opened from its file) is only there to hold them: the
  canvas shows no checkerboard and no shadow, and the picture is a square round the model as large as it
  reaches however it is turned (`Figure::room`), so turning never cuts it off. Moved or made larger past
  that, the picture grows round it at once, also while the hand still holds it (`ops::make_room`,
  `Editor::room_while_held`), and the window keeps showing what it showed (`Document::at`). The picture
  never gets smaller by itself, nor larger than 16,384 pixels a side. Seen from another side the model
  keeps its size, and "As large as fits" makes it as large as fits however it is turned. A step that gives
  the picture another size itself (Canvas Size, Crop, Resize) is left as it is until the model is next
  changed. Saved as a picture it is that square, transparent round the model.
- **And it is seen in a 3D view**: the models are drawn for the window's own pixels
  (`Figure::shoot`), not as the picture's pixels made larger, so they stay sharp at any zoom and show past
  the picture's edge, on the grey of OrcaSlicer's 3D view in its dark look (#54545A, matched by looking at
  Orca, whose code is AGPL and isn't used). The graphics card draws them (`model/card.rs`, `card.wgsl`:
  see.rs's corners, light and colours, four places to a pixel, sixteen at rest), so turning follows the
  hand; it draws what the processor would (a test compares them). Paint on a model, a picture on its
  surface and an outline are still the processor's, also at the window's pixels. With the 3D Model tool
  the mouse is a slicer's: left drag turns, the right button moves the view, the wheel zooms toward the
  pointer (Orca's own default zooms toward the middle). While a tool paints on a model, or anything else is
  done to it, the picture's pixels show it as before (`Editor::seen_models`), on the same grey. The
  picture's pixels are still drawn beside the view: they are what is saved and painted on.
- **3D > Split into Layers by Color**: a layer for each color the model's file gives it, the first
  at the bottom, named after it ("Gray", "White"; two grays also by their number). Each layer holds the
  whole model and shows its own color only (`Pose::only`); the others still hide what is behind them, on
  the graphics card too (a color's fourth number is 0 there), so a white eye turned away doesn't show
  through the back of the head. The layers are linked (`Pose::link`): whatever is done to one of them,
  turned, moved, resized, painted on or changed in shape, is done to all (`open::follow_link`, as a model
  is stood on its layer; the Layer menu's flips and turns at the step, from whichever was changed). Each
  keeps its own look (One Color, smooth, outline) and its own layer settings. A 3MF's part names aren't
  read, so they can't name the layers. **Saved, they are one model again**, whichever of them is
  picked: each color of its file as the layer that shows it has it (One Color, or the file's own), hidden
  or not (`Editor::model_to_save`, `Figure::dressed`: a color and a yes/no for each of the file's colors).
  A color whose layer was deleted is as the picked one has it.
- **Tools paint on its surface**, and none of them knows it: the editor gives them the layer as it would
  look with no light on it (`Front::bare`), and what they changed there is laid onto the triangles seen
  in those places (`Editor::lay`). Nothing gets onto what is hidden or turned away. The paint is small
  places on each triangle, kept in pieces that steps of the history share, as the tiles of a picture.
- The Paint Bucket goes over the surface itself, also where it isn't seen, and stops at edges (Edges,
  30° at first). An adjustment changes the colors all round when nothing is selected. Both go by what is
  seen as soon as something is selected.
- **An effect makes a picture of it** (there is no blurring a surface), and so does Layers > 3D Model to
  Picture. A layer has the model only as long as its pixels are exactly the ones the model drew
  (`Layer::figure`); Undo brings it back. What turns, flips, resizes or crops the whole picture or the
  layer takes the model along (`ops.rs`).
- **No picture keeps the model**, `.pdn` neither: only what it looks like. The program says so after
  saving. The model is saved as one: 3MF, STL, OBJ, PLY or glTF, whatever it came from.
- **3MF has the paint twice**: the colors themselves, as the standard has them, and which of up to 16
  filaments each place gets, as OrcaSlicer and Bambu Studio write it (`paint_color`; `write/cut.rs`).
  There is no `project_settings.config` in it: one with less than everything made OrcaSlicer ask about
  it and forget which printer was chosen. An OBJ and a glTF get a picture laid over them
  (`write/atlas.rs`), a PLY has more and smaller triangles instead. An STL has no colors.
- The save window shows the file itself, read back from what would be written. An OBJ doesn't say which
  way is up, so one with Z up says it in its first line, which only thrivePaint reads.
- A drawing that comes after the step it belongs to changes that step and makes none
  (`History::each_layer_now`); `Editor::sharpen` draws finely on the spot where something is about to
  be done with the pixels. In a very large picture (8000 × 6000) that can take a few seconds.
- **The large libraries are in programs of their own** (`readers/`): they take no time when
  thrivePaint starts, Cancel ends them at once, and a damaged file that brings one down takes
  nothing else along. Open CASCADE is only recommended by the package; without it a STEP file says
  which package it needs.
- **3D Shape** puts a shape (or another model) on a model, takes it out, or keeps what is in both; **3D Cut** cuts
  it. Both stay open like any shape: pull at the handles, change the numbers, Enter finishes. Every size is in
  millimeters, whatever the file counts in (one that says nothing counts in millimeters).
- **Each change is worked out from the model as it was before the shape** (`Carve::base`), never from the last
  result. It runs beside the window (`Job`); what is asked for meanwhile takes its place, and Undo or Cancel
  calls it off. Nothing is in the history before it is done.
- **A model in a file is often no closed solid.** `whole.rs` closes holes, turns faces round that look inwards and
  drops what is there twice; what it did is said, and Repair does only that. A triangle that comes out of the work
  knows which one it is a piece of (`Piece::from`), and takes its color, picture and paint from there (`put.rs`).
- New surfaces get the color that is along most of their edge (`rim.rs`), the one that was clicked if that has a
  fair share of it, or the primary color. Another model that is added keeps its own.
- **3D Model From Layer** goes round what is opaque, to half a pixel, and leaves the pixels on top as a picture if
  there is more than one color. It is 100 mm at its longer side and 5 mm high at first: the size in the row says
  so and can be changed.
- **3D Sculpt** works on a model with a brush: Pull, Push (the right button does the other one), Grab, Smooth and
  Simplify. It follows the mouse, and one stroke is one step in the history. Beside the model a drag turns it and
  the right button rolls it, as with 3D Cut, so there is no going back and forth between tools. A selection
  holds the brush back, as any other.
- **The brush brings its own triangles**: where there are too few for its width they are cut finer, and the new
  corners go onto the round surface the model is drawn with (`Clay::bulge`), or a ball of few triangles would get
  flat spots. A model that isn't drawn round stays flat there. Colors, pictures and paint go along.
- The touches of one move are looked up one after the other, each on the model as the last one left it. Looked up
  all at once, the later ones land on triangles that are gone.
- **Simplify measures both ways**: how far what is left is from what was there, and whether what was there is still
  near what is left. The first alone let it close windows and holes. A new edge is checked all along (what has both
  ends near the same triangle is near it in between), and long old sides hold a few points of their own, or narrow
  slits through something thick would close. "Within" is that distance in millimeters; on 24 models from all over
  it came to 8 % more at most. Whole Model does it all over, beside the window: a million triangles take a while
  (46 s here).
- What was chosen here: how many touches a brush makes along its way and how strong each is (`NEXT`, `MUCH`), and
  how fine the triangles under it get. Nothing to go by: Paint.NET has no such tool.
- What was chosen here: how far a shape reaches below the surface it stands on so that it holds on a round one
  (`Carve::below`), 96 corners to a circle, and that a cut moves the sides 5 mm apart.
- Blender's own files open up to Blender 2.9: Debian's Assimp doesn't know the form they have
  had since. `new_blender` tells them apart and names glTF as the way.
- **Round or an edge** is told by the angle between two faces (32°), and points that coincide
  are one, since STL says neither. A face as thin as a needle has no direction worth the name
  and takes the one of its neighbour (`solid.rs`).
- A 3MF from a slicer has its colors in places of their own: which filament a part or a painted
  triangle has is in the slicer's notes (`Metadata/`), the color of each filament in another file.
- In `see.rs`, ask whether something is there (`NONE`) before asking how deep it lies: the number
  for nothing is so small once divided that a processor takes a hundred times as long for it.
