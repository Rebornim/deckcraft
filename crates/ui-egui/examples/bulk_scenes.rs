//! Trial: pictures of bulk jobs in DeckCraft for the agent pointer's effect demo. Each scene is built with real
//! commands in a fresh window (no agent, no pointer), pictured before, while its things are selected and after the
//! real bulk command ran, with the screen places of its shapes, thumbnails and controls. DeckCraft itself is unchanged.
//!
//! `bulk_scenes <out> [scene]` writes `<scene>-<shot>.jpg` and `<scene>.json` for every scene, and `index.json`.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::behavior::kurbo;
use craft::ui::runtime::egui::access::Declared;
use craft::ui::runtime::windows::WindowHost;
use deckcraft_ui_egui::SlideApp;
use deckcraft_ui_egui::platform::Platform;
use egui::{Pos2, Rect};
use serde_json::{Map, Value, json};

struct Window(SlideApp);

impl eframe::App for Window {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.0.raw_input_hook(ctx, raw);
    }
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.0.logic(ctx);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.0.ui(ui);
    }
}

type H = egui_kittest::Harness<'static, Window>;

const W: f32 = 1600.0;
const HT: f32 = 900.0;

fn window(size: egui::Vec2) -> H {
    let mut h: H = egui_kittest::Harness::builder().with_size(size).wgpu().with_step_dt(1.0 / 30.0).build_eframe(move |cc| {
        let clipboard = craft::platform::clipboard::Clipboard::new(craft::platform::clipboard::MemoryClipboard::default());
        let platform = Platform {
            install: craft::ui::runtime::InstallSpec::new(Default::default(), Arc::new(craft::window::system::SystemWindows))
                .app_id("deckcraft")
                .clipboard(clipboard),
            host: craft::host::Host::builder(craft::host::AppInfo { id: "deckcraft", name: "DeckCraft", version: "trial" })
                .files(Arc::new(craft::host::ScriptedFiles::new()))
                .build(),
            settings: craft::settings::Location::Memory,
            intake: None,
            audio_out: None,
            control: None,
            frame: craft::window::policy::Frame::Native,
            at_exit: None,
        };
        let mut app = SlideApp::new(&cc.egui_ctx, platform).expect("window");
        app.session.execute("file.new", &json!({})).ok();
        Window(app)
    });
    // The recorder machine lacks fonts for a few glyphs (the sorter's star): draw boxes instead of stopping
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    WindowHost::of(&h.ctx).keep_access_tree();
    h.run_steps(20);
    h
}

fn r4(rect: Rect) -> Value {
    let f = |v: f32| (v * 10.0).round() / 10.0;
    json!([f(rect.min.x), f(rect.min.y), f(rect.max.x), f(rect.max.y)])
}

struct Scene {
    id: &'static str,
    out: PathBuf,
    h: H,
    shots: Vec<Value>,
    log: Vec<Value>,
    info: Map<String, Value>,
    size: egui::Vec2,
}

impl Scene {
    fn new(id: &'static str, out: &Path) -> Self {
        // The Picture Format ribbon's Size group (Width, Height) runs past a 1600 px window: that scene gets a wider one
        let size = if id == "width" { egui::vec2(1900.0, HT) } else { egui::vec2(W, HT) };
        Self { id, out: out.to_path_buf(), h: window(size), shots: Vec::new(), log: Vec::new(), info: Map::new(), size }
    }

    fn app(&self) -> &SlideApp {
        &self.h.state().0
    }

    /// Runs a command the way the window does, and notes it.
    fn run(&mut self, command: &str, params: Value) -> Value {
        let reply = self.h.state_mut().0.run(command, params.clone());
        self.h.run_steps(2);
        match reply {
            Ok(value) => {
                self.log.push(json!({"command": command, "params": params, "ok": true}));
                value
            }
            Err(error) => {
                println!("[{}] ERROR {command} {params}: {error}", self.id);
                self.log.push(json!({"command": command, "params": params, "ok": false, "error": error}));
                Value::Null
            }
        }
    }

    /// The slide sorter, its tiles drawn large enough to read.
    fn sorter(&mut self, zoom: f32) {
        self.run("view.sorter", json!({}));
        self.h.state_mut().0.ui.sorter_zoom = zoom;
        self.settle(4);
    }

    fn note(&mut self, key: &str, value: Value) {
        self.info.insert(key.to_owned(), value);
    }

    fn settle(&mut self, steps: usize) {
        self.h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
        for _ in 0..steps {
            self.h.step();
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    }

    /// Pictures the window and notes where everything is.
    fn shot(&mut self, name: &str) {
        self.settle(24);
        let picture = match self.h.render() {
            Ok(picture) => picture,
            Err(error) => {
                println!("[{}] RENDER FAILED {name}: {error}", self.id);
                return;
            }
        };
        let file = format!("{}-{name}.jpg", self.id);
        let rgb = image::DynamicImage::ImageRgba8(picture).to_rgb8();
        let saved = std::fs::File::create(self.out.join(&file)).map_err(|e| e.to_string()).and_then(|f| {
            let mut writer = std::io::BufWriter::new(f);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 92).encode_image(&rgb).map_err(|e| e.to_string())
        });
        if let Err(error) = saved {
            println!("[{}] SAVE FAILED {name}: {error}", self.id);
        }
        let ctx = self.h.ctx.clone();
        let app = self.app();
        let state = app.session.active();
        let slide = state.map(|s| s.selection.slide);
        let selected: Vec<u32> = state.map(|s| s.selection.shapes.iter().map(|id| id.0).collect()).unwrap_or_default();
        let slides_selected: Vec<usize> =
            state.map(|s| s.selection.slides.iter().filter_map(|id| s.doc.slide_index(*id)).collect()).unwrap_or_default();
        let record = json!({
            "name": name,
            "file": file,
            "slide": slide,
            "slideRect": app.slide_rect().map(r4),
            "canvas": app.canvas_rect().map(r4),
            "tab": app.ui.tab,
            "selected": selected,
            "slidesSelected": slides_selected,
            "shapes": shapes(app),
            "thumbs": thumbs(app, &ctx),
            "controls": controls(&ctx, self.size),
        });
        println!("[{}] SHOT {name}: {} shapes, slide {:?}", self.id, record["shapes"].as_array().map_or(0, Vec::len), slide);
        self.shots.push(record);
    }

    /// Clicks the control named `name` as a person would, and says whether it was there.
    fn click(&mut self, name: &str) -> bool {
        self.settle(4);
        let Some(rect) = find(&self.h.ctx, name, self.size) else {
            println!("[{}] NO CONTROL {name:?}", self.id);
            return false;
        };
        self.press(rect.center());
        true
    }

    fn press(&mut self, at: Pos2) {
        self.h.event(egui::Event::PointerMoved(at));
        self.h.step();
        self.h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
        self.h.step();
        self.h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
        self.h.step();
        self.h.remove_cursor();
        self.h.step();
    }

    fn escape(&mut self) {
        self.h.key_press(egui::Key::Escape);
        self.settle(4);
    }

    /// Turns the mouse wheel over a place, as a person scrolls a list: `dy` points down the list.
    fn wheel(&mut self, at: Pos2, dy: f32) {
        self.h.event(egui::Event::PointerMoved(at));
        self.h.step();
        self.h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -dy),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        self.settle(40);
        self.h.remove_cursor();
        self.settle(6);
    }

    /// Where the clickable control `name` is now, if it is on the screen.
    fn place(&self, name: &str) -> Option<Rect> {
        find(&self.h.ctx, name, self.size)
    }

    /// The shapes of the current slide, top level, in drawing order.
    fn shape_ids(&self) -> Vec<u32> {
        let Some(state) = self.app().session.active() else { return Vec::new() };
        state.doc.slides.get(state.selection.slide).map(|slide| slide.shapes.iter().map(|shape| shape.id.0).collect()).unwrap_or_default()
    }

    /// The placeholders of the current slide.
    fn placeholders(&self) -> Vec<u32> {
        let Some(state) = self.app().session.active() else { return Vec::new() };
        state
            .doc
            .slides
            .get(state.selection.slide)
            .map(|slide| slide.shapes.iter().filter(|shape| shape.ph.is_some()).map(|shape| shape.id.0).collect())
            .unwrap_or_default()
    }

    fn insert(&mut self, preset: &str, rect: [f64; 4], color: &str) -> u32 {
        let id = self.run("shape.insert", json!({"preset": preset, "rect": rect}))["id"].as_u64().unwrap_or(0) as u32;
        self.run("shape.fill", json!({"color": color, "ids": [id]}));
        self.run("shape.line", json!({"none": true, "ids": [id]}));
        id
    }

    fn finish(self) -> Value {
        let files: Vec<Value> = self.shots.iter().map(|s| s["file"].clone()).collect();
        let record = json!({"scene": self.id, "app": "deckcraft", "size": [self.size.x, self.size.y], "info": self.info, "log": self.log, "shots": self.shots});
        let _ = std::fs::write(self.out.join(format!("{}.json", self.id)), serde_json::to_string_pretty(&record).unwrap_or_default());
        json!({"scene": self.id, "shots": files})
    }
}

/// Every named thing the window drew, as the access tree has it: its name, bounds and whether it is clicked.
fn controls(ctx: &egui::Context, size: egui::Vec2) -> Vec<Value> {
    let host = WindowHost::of(ctx);
    let Some(tree) = host.access_tree_view(egui::ViewportId::ROOT) else { return Vec::new() };
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    tree.keys()
        .into_iter()
        .filter_map(|key| {
            let name = tree.name_of(key)?.trim().to_owned();
            let rect = tree.bounds_of(key)?;
            if name.is_empty() || !rect.is_finite() || !rect.is_positive() || !screen.intersects(rect) {
                return None;
            }
            let click = tree.declares_key(key, Declared::Click);
            Some(json!({"n": name, "r": r4(rect), "c": click}))
        })
        .collect()
}

/// The clickable control named `name` (case aside), the first one drawn.
fn find(ctx: &egui::Context, name: &str, size: egui::Vec2) -> Option<Rect> {
    let host = WindowHost::of(ctx);
    let tree = host.access_tree_view(egui::ViewportId::ROOT)?;
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let wanted = name.to_lowercase();
    tree.keys()
        .into_iter()
        .filter(|key| tree.declares_key(*key, Declared::Click))
        .filter_map(|key| Some((tree.name_of(key)?.trim().to_lowercase(), tree.bounds_of(key)?)))
        .find(|(found, rect)| *found == wanted && rect.is_finite() && rect.is_positive() && screen.contains(rect.center()))
        .map(|(_, rect)| rect)
}

/// The shapes of the current slide on the screen.
fn shapes(app: &SlideApp) -> Vec<Value> {
    let Some(state) = app.session.active() else { return Vec::new() };
    if app.canvas_rect().is_none() {
        return Vec::new();
    }
    let Some(slide) = state.doc.slides.get(state.selection.slide) else { return Vec::new() };
    slide
        .shapes
        .iter()
        .map(|shape| {
            let x = deckcraft_engine::cmd::xfrm_of(&state.doc, &state.selection, shape);
            let quad = app.canvas_view.quad(kurbo::Rect::new(x.x, x.y, x.x + x.w, x.y + x.h));
            json!({"id": shape.id.0, "name": shape.name, "ph": shape.ph.is_some(), "r": r4(Rect::from_points(&quad))})
        })
        .collect()
}

/// The slide thumbnails the window drew, by slide number (from 0).
fn thumbs(app: &SlideApp, ctx: &egui::Context) -> Vec<Value> {
    let Some(state) = app.session.active() else { return Vec::new() };
    let shown = ctx.data(|data| data.get_temp::<Vec<(u64, Rect)>>(egui::Id::unique("agent pointer thumbs"))).unwrap_or_default();
    shown
        .into_iter()
        .filter_map(|(key, rect)| {
            let index = state.doc.slides.iter().position(|slide| u64::from(slide.id.0) == key)?;
            Some(json!({"slide": index, "r": r4(rect)}))
        })
        .collect()
}

/// A small numbered generator, so every run builds the same scenes.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / ((1u64 << 31) as f64)
    }
}

fn blank(sc: &mut Scene) {
    sc.run("slide.layout", json!({"layout": "blank"}));
}

/// Recolour every star: 17 shapes, 7 of them stars, scattered between circles and squares.
fn stars(sc: &mut Scene) {
    blank(sc);
    sc.run("view.tab", json!({"tab": "Home"}));
    let mut dice = Dice(11);
    let kinds = "sesrsersesrssress";
    let mut stars = Vec::new();
    let mut others = Vec::new();
    for (j, kind) in kinds.chars().enumerate() {
        let size = 52.0 + dice.next() * 26.0;
        let x = 40.0 + (j % 6) as f64 * 150.0 + dice.next() * 40.0;
        let y = 40.0 + (j / 6) as f64 * 160.0 + dice.next() * 50.0;
        let (preset, color) = match kind {
            's' => ("star5", "#D6B04A"),
            'e' => ("ellipse", "#9AA0A8"),
            _ => ("roundRect", "#C5C9CF"),
        };
        let id = sc.insert(preset, [x, y, size, size], color);
        if kind == 's' { stars.push(id) } else { others.push(id) }
    }
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(stars));
    sc.note("others", json!(others));
    sc.note("color", json!("#3577C9"));
    sc.shot("before");
    // Format painter source: the first star alone, filled first
    sc.run("edit.select", json!({"ids": stars}));
    sc.shot("sel");
    sc.run("shape.fill", json!({"color": "#3577C9", "ids": stars}));
    sc.shot("after_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
    // The Shape Fill menu, as a person opens it
    sc.run("edit.select", json!({"ids": [stars[0]]}));
    if sc.click("Shape Fill options") || sc.click("Shape Fill") {
        sc.shot("menu");
        sc.escape();
    }
}

/// Align 8 shapes to the left edge: the leftmost one already sits on it.
fn align(sc: &mut Scene) {
    blank(sc);
    let widths = [150.0, 90.0, 200.0, 120.0, 170.0, 100.0, 140.0, 110.0];
    let offsets = [130.0, 60.0, 180.0, 0.0, 95.0, 210.0, 30.0, 150.0];
    let mut ids = Vec::new();
    for k in 0..8 {
        let color = if k % 2 == 1 { "#AEB3BA" } else { "#C9CBD0" };
        ids.push(sc.insert("roundRect", [120.0 + offsets[k], 40.0 + k as f64 * 58.0, widths[k], 40.0], color));
    }
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(ids));
    sc.note("anchor", json!(ids[3]));
    sc.shot("before");
    sc.run("edit.select", json!({"ids": ids}));
    // Selecting does not switch tabs: the Shape Format tab is clicked after
    sc.shot("sel_home");
    sc.run("view.tab", json!({"tab": "Shape Format"}));
    sc.shot("sel");
    if sc.click("Align") {
        sc.shot("menu");
        sc.escape();
    }
    sc.run("arrange.align", json!({"edge": "left", "to": "selection", "ids": ids}));
    sc.shot("after_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

/// Distribute 6 shapes evenly: to the slide's width, and between the two ends.
fn distribute(sc: &mut Scene) {
    blank(sc);
    let xs = [150.0, 220.0, 330.0, 400.0, 470.0, 560.0];
    let mut ids = Vec::new();
    for (k, x) in xs.iter().enumerate() {
        let (preset, color) = if k % 2 == 1 { ("roundRect", "#AEB3BA") } else { ("ellipse", "#C9CBD0") };
        ids.push(sc.insert(preset, [*x, 230.0, 70.0, 70.0], color));
    }
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(ids));
    sc.shot("before");
    sc.run("edit.select", json!({"ids": ids}));
    // Selecting does not switch tabs: the Shape Format tab is clicked after
    sc.shot("sel_home");
    sc.run("view.tab", json!({"tab": "Shape Format"}));
    sc.shot("sel");
    if sc.click("Align") {
        sc.shot("menu");
        sc.escape();
    }
    sc.run("arrange.distribute", json!({"dir": "horizontal", "to": "slide", "ids": ids}));
    sc.shot("after_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
    sc.run("edit.undo", json!({}));
    sc.run("edit.select", json!({"ids": ids}));
    sc.run("arrange.distribute", json!({"dir": "horizontal", "to": "selection", "ids": ids}));
    sc.shot("after_sel2");
    sc.run("edit.deselect", json!({}));
    sc.shot("after2");
}

/// Resize 5 pictures to the width of a sixth.
fn width(sc: &mut Scene) {
    blank(sc);
    let places = [
        (40.0, 40.0, 220.0, [207u8, 221, 232]),
        (330.0, 30.0, 160.0, [227, 214, 196]),
        (580.0, 50.0, 300.0, [212, 226, 208]),
        (40.0, 280.0, 300.0, [224, 212, 222]),
        (400.0, 300.0, 150.0, [216, 220, 227]),
        (620.0, 290.0, 250.0, [230, 220, 200]),
    ];
    let folder = sc.out.join("settings");
    let _ = std::fs::create_dir_all(&folder);
    let mut ids = Vec::new();
    for (k, (x, y, w, tint)) in places.iter().enumerate() {
        let h = w * 0.66;
        let path = folder.join(format!("picture-{k}.png"));
        let tint = *tint;
        let picture = image::RgbImage::from_fn(300, 198, |px, py| {
            let (u, v) = (px as f32 / 300.0, py as f32 / 198.0);
            let hill = v > 0.55 + 0.18 * (u * 7.0 + k as f32).sin() * (1.0 - u * 0.5);
            let sun = ((u - 0.78).powi(2) + (v - 0.25).powi(2)).sqrt() < 0.07;
            let shade = |c: u8, by: f32| (f32::from(c) * by).clamp(0.0, 255.0) as u8;
            if sun {
                image::Rgb([250, 248, 240])
            } else if hill {
                image::Rgb([shade(tint[0], 0.62), shade(tint[1], 0.66), shade(tint[2], 0.7)])
            } else {
                image::Rgb([shade(tint[0], 1.0 - v * 0.12), shade(tint[1], 1.0 - v * 0.1), shade(tint[2], 1.0 - v * 0.05)])
            }
        });
        let _ = picture.save(&path);
        let reply = sc.run("insert.picture", json!({"path": path.to_string_lossy(), "rect": [x, y, w, h]}));
        let id = match reply["id"].as_u64() {
            Some(id) => id as u32,
            None => sc.insert("rect", [*x, *y, *w, h], &format!("#{:02X}{:02X}{:02X}", tint[0], tint[1], tint[2])),
        };
        ids.push(id);
    }
    sc.run("edit.deselect", json!({}));
    let targets: Vec<u32> = ids[1..].to_vec();
    sc.note("reference", json!(ids[0]));
    sc.note("targets", json!(targets));
    sc.note("width", json!(220.0));
    sc.shot("before");
    sc.run("edit.select", json!({"ids": targets}));
    sc.shot("sel_home");
    sc.run("view.tab", json!({"tab": "Picture Format"}));
    sc.shot("sel");
    sc.run("shape.resize", json!({"w": 220.0, "lockAspect": true, "ids": targets}));
    sc.shot("after_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

const TITLES: [&str; 12] =
    ["Harbour lights", "Night swim", "The long table", "Tide charts", "Salt and stone", "Morning ferry", "Lantern walk", "North pier", "Boat sheds", "Low water", "Gull rock", "Home port"];

/// Slides with a title and two lines of text.
fn text_slides(sc: &mut Scene, count: usize, layout: &str) {
    for k in 0..count {
        if k > 0 {
            sc.run("slide.new", json!({"layout": layout}));
        } else {
            sc.run("slide.layout", json!({"layout": layout}));
        }
        let ph = sc.placeholders();
        if let Some(title) = ph.first() {
            sc.run("text.set", json!({"id": title, "text": TITLES[k % TITLES.len()]}));
        }
        if let Some(body) = ph.get(1) {
            sc.run("text.set", json!({"id": body, "text": "Meet at the slip at six\nBring a lamp and warm socks"}));
        }
    }
    sc.run("slide.go", json!({"index": 0}));
}

/// Change the font in every text box of 10 slides, through the theme's fonts.
fn font(sc: &mut Scene) {
    text_slides(sc, 10, "titleAndContent");
    let schemes: Vec<Value> = deckcraft_model::theme::builtin_font_schemes()
        .into_iter()
        .map(|scheme| json!({"name": scheme.name, "major": scheme.major.latin, "minor": scheme.minor.latin}))
        .collect();
    sc.note("schemes", json!(schemes));
    let faces = sc.run("font.rescan", json!({}));
    sc.note("fonts", faces);
    sc.sorter(2.0);
    sc.run("view.tab", json!({"tab": "Design"}));
    sc.shot("before");
    if sc.click("Fonts") {
        sc.shot("menu");
        sc.escape();
    }
    sc.run("design.fonts", json!({"name": "Times / Arial"}));
    sc.shot("after");
    // The same result seen from the Home tab, where the Font box is (the one-by-one way ends there)
    sc.run("view.tab", json!({"tab": "Home"}));
    sc.shot("after_home");
    sc.run("view.tab", json!({"tab": "Design"}));
    sc.run("edit.undo", json!({}));
    // The other real way: Home › Replace Fonts, every use of the theme's font at once
    sc.run("view.tab", json!({"tab": "Home"}));
    sc.shot("before_home");
    if sc.click("Replace Fonts…") {
        sc.shot("replace_dialog");
        sc.escape();
    }
    sc.run("font.replace", json!({"from": "Inter", "to": "Liberation Serif"}));
    sc.shot("after_replace");
    sc.run("view.normal", json!({}));
    sc.shot("after_replace_normal");
    sc.run("edit.undo", json!({}));
    sc.shot("before_normal");
}

/// Delete the empty placeholders of 6 slides: the titles and filled boxes stay.
fn empties(sc: &mut Scene) {
    let layouts = ["twoContent", "comparison", "titleAndContent", "twoContent", "comparison", "titleAndContent"];
    let mut per_slide = Vec::new();
    for (k, layout) in layouts.iter().enumerate() {
        if k > 0 {
            sc.run("slide.new", json!({"layout": layout}));
        } else {
            sc.run("slide.layout", json!({"layout": layout}));
        }
        let ph = sc.placeholders();
        let mut empty = Vec::new();
        for (i, id) in ph.iter().enumerate() {
            if i == 0 {
                sc.run("text.set", json!({"id": id, "text": TITLES[k]}));
            } else if (i + k) % 3 == 1 {
                sc.run("text.set", json!({"id": id, "text": "Meet at the slip at six\nBring a lamp"}));
            } else {
                empty.push(*id);
            }
        }
        per_slide.push(json!({"slide": k, "empty": empty}));
    }
    sc.note("slides", json!(per_slide));
    sc.run("view.tab", json!({"tab": "Home"}));
    for k in 0..layouts.len() {
        sc.run("slide.go", json!({"index": k}));
        sc.run("edit.deselect", json!({}));
        sc.shot(&format!("s{k}_before"));
        let empty = per_slide[k]["empty"].clone();
        sc.run("edit.select", json!({"ids": empty}));
        sc.shot(&format!("s{k}_sel"));
        sc.run("edit.delete", json!({"ids": empty}));
        sc.shot(&format!("s{k}_after"));
    }
}

/// One title per slide, big enough to read in the sorter.
fn title_slides(sc: &mut Scene, titles: &[String]) {
    for (k, title) in titles.iter().enumerate() {
        if k > 0 {
            sc.run("slide.new", json!({"layout": "title"}));
        } else {
            sc.run("slide.layout", json!({"layout": "title"}));
        }
        let ph = sc.placeholders();
        if let Some(id) = ph.first() {
            sc.run("text.set", json!({"id": id, "text": title}));
        }
        if let Some(id) = ph.get(1) {
            sc.run("text.set", json!({"id": id, "text": "Harbour talks"}));
        }
    }
    sc.run("slide.go", json!({"index": 0}));
}

/// The Push transition on all 12 slides.
fn transitions(sc: &mut Scene) {
    let titles: Vec<String> = TITLES.iter().map(|t| (*t).to_owned()).collect();
    title_slides(sc, &titles);
    sc.sorter(2.0);
    sc.run("view.tab", json!({"tab": "Transitions"}));
    sc.shot("before");
    sc.run("slide.selectSlides", json!({"indices": (0..12).collect::<Vec<_>>()}));
    sc.shot("sel");
    sc.run("transition.set", json!({"kind": "push"}));
    sc.shot("after_sel");
    sc.run("slide.selectSlides", json!({"indices": [0]}));
    sc.shot("after");
    // The other real way: the first slide, then Apply To All
    sc.run("edit.undo", json!({}));
    sc.run("slide.selectSlides", json!({"indices": [0]}));
    sc.run("transition.set", json!({"kind": "push", "index": 0}));
    sc.shot("first");
}

/// Sort 8 slides by their number: one move at a time, as there is no sort command.
fn sort(sc: &mut Scene) {
    let order = [5usize, 2, 7, 0, 4, 6, 1, 3];
    let titles: Vec<String> = order.iter().map(|n| format!("Step {}", n + 1)).collect();
    title_slides(sc, &titles);
    sc.sorter(2.6);
    sc.run("view.tab", json!({"tab": "Home"}));
    sc.shot("before");
    let mut now: Vec<usize> = order.to_vec();
    let mut moves = Vec::new();
    for target in 0..order.len() {
        let Some(from) = now.iter().position(|n| *n == target) else { continue };
        if from == target {
            continue;
        }
        let item = now.remove(from);
        now.insert(target, item);
        sc.run("slide.move", json!({"from": from, "to": target}));
        let name = format!("m{}", moves.len());
        moves.push(json!({"from": from, "to": target, "shot": name}));
        sc.shot(&name);
    }
    sc.note("order", json!(order));
    sc.note("moves", json!(moves));
}

/// Replace a word in 30 places.
fn replace(sc: &mut Scene) {
    blank(sc);
    let filler = ["the boats", "go out at", "dawn and", "come back", "with nets", "full of", "silver", "fish to", "sell on", "the quay"];
    let mut dice = Dice(21);
    let mut columns = Vec::new();
    for c in 0..3 {
        let mut lines = Vec::new();
        for l in 0..12 {
            let mut words: Vec<&str> = Vec::new();
            for k in 0..3 {
                words.push(filler[(dice.next() * filler.len() as f64) as usize % filler.len()]);
                // Ten lines of each column hold the word once
                if l != 3 + c && l != 8 && k == (l + c) % 3 {
                    words.push("draft");
                }
            }
            lines.push(words.join(" "));
        }
        columns.push(lines.join("\n"));
        let id = sc.run("insert.textBox", json!({"rect": [40.0 + c as f64 * 300.0, 40.0, 280.0, 460.0], "text": columns[c]}))["id"].as_u64();
        sc.run("text.exit", json!({}));
        if let Some(id) = id {
            sc.run("edit.select", json!({"ids": [id]}));
            sc.run("format.size", json!({"size": 15.0}));
        }
    }
    sc.run("edit.deselect", json!({}));
    sc.run("view.tab", json!({"tab": "Home"}));
    let found = sc.run("text.find", json!({"text": "draft", "wholeWords": true}));
    sc.note("matches", found);
    sc.shot("before");
    // Home › Replace (Ctrl+H) opens Find and Replace
    sc.run("app.replace", json!({}));
    sc.shot("dialog");
    sc.escape();
    sc.run("text.replace", json!({"text": "draft", "with": "final", "wholeWords": true}));
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

/// Insert 6 icons in a row: one command each.
fn icons(sc: &mut Scene) {
    blank(sc);
    sc.run("view.tab", json!({"tab": "Insert"}));
    let gallery = sc.run("insert.icons", json!({}));
    let names: Vec<String> = gallery.as_array().map(|all| all.iter().filter_map(|i| i["name"].as_str().map(str::to_owned)).collect()).unwrap_or_default();
    sc.note("gallery", json!(names));
    // Six icons the Icons sheet shows without scrolling (Arrows, Marks and Communication rows)
    let wanted = ["star", "heart", "bell", "bookmark", "flag", "arrow-up"];
    let mut picked: Vec<String> = wanted.iter().filter(|w| names.iter().any(|n| n == *w)).map(|w| (*w).to_owned()).collect();
    for name in &names {
        if picked.len() >= 6 {
            break;
        }
        if !picked.contains(name) {
            picked.push(name.clone());
        }
    }
    sc.note("icons", json!(picked));
    sc.shot("before");
    if sc.click("Icons") {
        sc.shot("sheet");
        sc.escape();
    }
    let mut ids = Vec::new();
    for (k, name) in picked.iter().enumerate() {
        let reply = sc.run("insert.icon", json!({"name": name, "rect": [90.0 + k as f64 * 135.0, 210.0, 96.0, 96.0]}));
        ids.push(reply["id"].clone());
    }
    sc.note("targets", json!(ids));
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

/// Four charts, one palette: the theme's colours, or each chart's own.
fn charts(sc: &mut Scene) {
    blank(sc);
    let mut ids = Vec::new();
    for k in 0..4 {
        let (x, y) = (40.0 + (k % 2) as f64 * 450.0, 30.0 + (k / 2) as f64 * 250.0);
        let series: Vec<Value> = (0..3)
            .map(|s| json!({"name": format!("Series {}", s + 1), "values": (0..4).map(|c| 2.0 + ((k * 7 + s * 3 + c * 5) % 9) as f64).collect::<Vec<_>>()}))
            .collect();
        let reply = sc.run(
            "insert.chart",
            json!({"type": "column", "rect": [x, y, 420.0, 230.0], "categories": ["Q1", "Q2", "Q3", "Q4"], "series": series}),
        );
        ids.push(reply["id"].clone());
    }
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(ids));
    let schemes: Vec<String> = deckcraft_model::theme::builtin_color_schemes().into_iter().map(|s| s.name).collect();
    sc.note("schemes", json!(schemes));
    sc.run("view.tab", json!({"tab": "Design"}));
    sc.shot("before");
    if sc.click("Colors") {
        sc.shot("menu");
        sc.escape();
    }
    sc.run("design.colors", json!({"name": "Harbor"}));
    sc.shot("after_theme");
    sc.run("edit.undo", json!({}));
    for id in &ids {
        sc.run("edit.select", json!({"ids": [id]}));
        sc.run("chart.options", json!({"palette": "monochrome1", "id": id}));
    }
    sc.run("view.tab", json!({"tab": "Chart Design"}));
    sc.shot("after_palette_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after_palette");
}

/// Recolour 60 stars among 80 shapes: far too many to visit one by one.
fn many(sc: &mut Scene) {
    blank(sc);
    sc.run("view.tab", json!({"tab": "Home"}));
    let mut dice = Dice(31);
    // Twenty places of the eighty hold a circle, picked by the dice
    let mut circles: Vec<usize> = Vec::new();
    while circles.len() < 20 {
        let k = (dice.next() * 80.0) as usize % 80;
        if !circles.contains(&k) {
            circles.push(k);
        }
    }
    let mut stars = Vec::new();
    let mut others = Vec::new();
    for j in 0..80 {
        let x = 30.0 + (j % 10) as f64 * 90.0 + dice.next() * 14.0;
        let y = 20.0 + (j / 10) as f64 * 63.0 + dice.next() * 10.0;
        let star = !circles.contains(&j);
        let (preset, color) = if star { ("star5", "#D6B04A") } else { ("ellipse", "#9AA0A8") };
        let id = sc.insert(preset, [x, y, 40.0, 40.0], color);
        if star { stars.push(id) } else { others.push(id) }
    }
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(stars));
    sc.note("others", json!(others));
    sc.shot("before");
    sc.run("edit.select", json!({"ids": stars}));
    sc.shot("sel");
    sc.run("shape.fill", json!({"color": "#3577C9", "ids": stars}));
    sc.shot("after_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
    sc.run("edit.select", json!({"ids": [stars[0]]}));
    if sc.click("Shape Fill options") || sc.click("Shape Fill") {
        sc.shot("menu");
        sc.escape();
    }
}

/// Push on 30 slides: the sorter holds more slides than the window shows, so it scrolls.
fn roll(sc: &mut Scene) {
    let titles: Vec<String> = (0..30).map(|k| format!("{} {}", TITLES[k % TITLES.len()], k / TITLES.len() + 1)).collect();
    title_slides(sc, &titles);
    sc.sorter(2.0);
    sc.run("view.tab", json!({"tab": "Transitions"}));
    sc.shot("before");
    // The wheel turns over the grid's first tile; each turn moves the grid a fixed amount, so every pass stops at the same places
    let at = sc.place("1").map_or(Pos2::new(W * 0.5, HT * 0.55), |r| r.center());
    sc.note("wheelAt", json!([at.x, at.y]));
    const STEP: f32 = 330.0;
    let mut rolls = 0;
    for k in 1..=6 {
        let last = sc.place("30");
        let shown = last.is_some_and(|r| r.max.y < HT - 30.0);
        if shown {
            break;
        }
        sc.wheel(at, STEP);
        rolls = k;
        sc.shot(&format!("before_{k}"));
    }
    sc.note("rolls", json!(rolls));
    sc.note("step", json!(STEP));
    let all: Vec<usize> = (0..30).collect();
    sc.wheel(at, -100_000.0);
    sc.run("slide.selectSlides", json!({"indices": all}));
    // Selecting reveals the lead slide (the last), so the grid goes back to its top before the picture
    sc.settle(20);
    sc.wheel(at, -100_000.0);
    sc.shot("sel");
    for k in 1..=rolls {
        sc.wheel(at, STEP);
        sc.shot(&format!("sel_{k}"));
    }
    sc.wheel(at, -100_000.0);
    sc.run("transition.set", json!({"kind": "push"}));
    sc.shot("after_sel");
    for k in 1..=rolls {
        sc.wheel(at, STEP);
        sc.shot(&format!("after_sel_{k}"));
    }
    // The one-by-one way ends with the last slide picked
    sc.run("slide.selectSlides", json!({"indices": [29]}));
    sc.settle(20);
    sc.wheel(at, -100_000.0);
    sc.shot("after");
    for k in 1..=rolls {
        sc.wheel(at, STEP);
        sc.shot(&format!("after_{k}"));
    }
}

/// Align 8 shapes left when one of them is locked: the command moves the other seven and leaves the locked one.
fn locked(sc: &mut Scene) {
    blank(sc);
    let widths = [150.0, 90.0, 200.0, 120.0, 170.0, 100.0, 140.0, 110.0];
    let offsets = [130.0, 60.0, 180.0, 0.0, 95.0, 210.0, 30.0, 150.0];
    let mut ids = Vec::new();
    for k in 0..8 {
        let color = if k % 2 == 1 { "#AEB3BA" } else { "#C9CBD0" };
        ids.push(sc.insert("roundRect", [120.0 + offsets[k], 40.0 + k as f64 * 58.0, widths[k], 40.0], color));
    }
    sc.run("shape.lock", json!({"ids": [ids[5]], "locked": true}));
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(ids));
    sc.note("locked", json!(ids[5]));
    sc.shot("before");
    sc.run("edit.select", json!({"ids": ids}));
    // Selecting does not switch tabs: the Shape Format tab is clicked after
    sc.shot("sel_home");
    sc.run("view.tab", json!({"tab": "Shape Format"}));
    sc.shot("sel");
    if sc.click("Align") {
        sc.shot("menu");
        sc.escape();
    }
    let reply = sc.run("arrange.align", json!({"edge": "left", "to": "selection", "ids": ids}));
    sc.note("reply", reply);
    sc.shot("after_sel");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

/// Three commands on one selection: align left, space evenly top to bottom, then one fill.
fn chain(sc: &mut Scene) {
    blank(sc);
    let places = [(230.0, 30.0, 150.0), (120.0, 92.0, 90.0), (310.0, 178.0, 200.0), (160.0, 250.0, 120.0), (270.0, 372.0, 170.0), (140.0, 440.0, 110.0)];
    let mut ids = Vec::new();
    for (k, (x, y, w)) in places.iter().enumerate() {
        let color = if k % 2 == 1 { "#AEB3BA" } else { "#C9CBD0" };
        ids.push(sc.insert("roundRect", [*x, *y, *w, 44.0], color));
    }
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(ids));
    sc.shot("before");
    sc.run("edit.select", json!({"ids": ids}));
    // Selecting does not switch tabs: the Shape Format tab is clicked after
    sc.shot("sel_home");
    sc.run("view.tab", json!({"tab": "Shape Format"}));
    sc.shot("sel");
    if sc.click("Align") {
        sc.shot("menu");
        sc.escape();
    }
    sc.run("arrange.align", json!({"edge": "left", "to": "selection", "ids": ids}));
    sc.shot("a1");
    sc.run("arrange.distribute", json!({"dir": "vertical", "to": "selection", "ids": ids}));
    sc.shot("a2");
    if sc.click("Shape Fill options") {
        sc.note("fillTab", json!("Shape Format"));
        sc.shot("fillmenu");
        sc.escape();
    } else {
        sc.run("view.tab", json!({"tab": "Home"}));
        sc.note("fillTab", json!("Home"));
        sc.shot("a2_home");
        if sc.click("Shape Fill options") {
            sc.shot("fillmenu");
            sc.escape();
        }
    }
    sc.run("shape.fill", json!({"color": "#3577C9", "ids": ids}));
    sc.shot("a3");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

/// Undo an align: the eight shapes stand aligned, then one Undo puts every one back.
fn undo(sc: &mut Scene) {
    blank(sc);
    let widths = [150.0, 90.0, 200.0, 120.0, 170.0, 100.0, 140.0, 110.0];
    let offsets = [130.0, 60.0, 180.0, 0.0, 95.0, 210.0, 30.0, 150.0];
    let mut ids = Vec::new();
    for k in 0..8 {
        let color = if k % 2 == 1 { "#AEB3BA" } else { "#C9CBD0" };
        ids.push(sc.insert("roundRect", [120.0 + offsets[k], 40.0 + k as f64 * 58.0, widths[k], 40.0], color));
    }
    sc.run("edit.select", json!({"ids": ids}));
    sc.run("arrange.align", json!({"edge": "left", "to": "selection", "ids": ids}));
    sc.run("edit.deselect", json!({}));
    sc.note("targets", json!(ids));
    sc.shot("before");
    sc.run("edit.undo", json!({}));
    sc.shot("undone");
    sc.run("edit.deselect", json!({}));
    sc.shot("after");
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("output folder"));
    // One scene by name, or several in BULK_ONLY (comma separated), so a rerun pictures only what changed
    let only: Option<Vec<String>> = std::env::args().nth(2).or_else(|| std::env::var("BULK_ONLY").ok()).map(|v| v.split(',').map(|s| s.trim().to_owned()).collect());
    std::fs::create_dir_all(&out).unwrap();
    let scenes: [(&'static str, fn(&mut Scene)); 16] = [
        ("stars", stars),
        ("align", align),
        ("dist", distribute),
        ("width", width),
        ("font", font),
        ("empties", empties),
        ("trans", transitions),
        ("sort", sort),
        ("find", replace),
        ("icons", icons),
        ("charts", charts),
        ("many", many),
        ("roll", roll),
        ("locked", locked),
        ("chain", chain),
        ("undo", undo),
    ];
    let mut index = Vec::new();
    for (id, build) in scenes {
        if only.as_ref().is_some_and(|only| !only.iter().any(|o| o == id)) {
            continue;
        }
        let start = std::time::Instant::now();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut sc = Scene::new(id, &out);
            build(&mut sc);
            sc.finish()
        }));
        match done {
            Ok(record) => index.push(record),
            Err(_) => {
                println!("SCENE {id} PANICKED");
                index.push(json!({"scene": id, "panicked": true}));
            }
        }
        println!("SCENE {id} took {:.1}s", start.elapsed().as_secs_f32());
    }
    let _ = std::fs::write(out.join("index.json"), serde_json::to_string_pretty(&json!(index)).unwrap_or_default());
}
