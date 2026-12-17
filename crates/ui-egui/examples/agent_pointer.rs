//! Trial: an agent session through DeckCraft's real agent link, recorded frame by frame. DeckCraft itself is unchanged.
use craft::automation;
#[path = "rig/mod.rs"]
mod rig;
use std::sync::Arc;

use automation::agents::{AgentSettings, AgentSwitch};
use automation::pointer;
use deckcraft_ui_egui::SlideApp;
use deckcraft_ui_egui::agents::Agents;
use deckcraft_ui_egui::platform::Platform;
use serde_json::json;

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

/// Signs in as an agent's client does.
fn connect(addr: std::net::SocketAddr, token: &str) -> automation::client::ControlClient {
    automation::client::ControlClient::connect(addr, token).expect("signed in")
}

/// The bulk scenes' deck, built before the agent comes: nine stars among circles and squares on the first slide,
/// eleven title slides after it. Returns the stars.
fn bulk_deck(app: &mut SlideApp) -> Vec<u64> {
    let run = |app: &mut SlideApp, command: &str, params: serde_json::Value| app.session.execute(command, &params).unwrap_or_default();
    run(app, "slide.layout", json!({"layout": "blank"}));
    let kinds = "sesrsersesrssress";
    let mut stars = Vec::new();
    for (j, kind) in kinds.chars().enumerate() {
        let wobble = ((j * 37 + 11) % 23) as f64;
        let size = 56.0 + wobble;
        let x = 50.0 + (j % 6) as f64 * 145.0 + wobble;
        let y = 50.0 + (j / 6) as f64 * 150.0 + ((j * 13) % 29) as f64;
        let (preset, color) = match kind {
            's' => ("star5", "#D6B04A"),
            'e' => ("ellipse", "#9AA0A8"),
            _ => ("roundRect", "#C5C9CF"),
        };
        let id = run(app, "shape.insert", json!({"preset": preset, "rect": [x, y, size, size]}))["id"].as_u64().unwrap_or(0);
        run(app, "shape.fill", json!({"color": color, "ids": [id]}));
        run(app, "shape.line", json!({"none": true, "ids": [id]}));
        if kind == 's' {
            stars.push(id);
        }
    }
    let titles = [
        "Night swim",
        "The long table",
        "Tide charts",
        "Salt and stone",
        "Morning ferry",
        "Lantern walk",
        "North pier",
        "Boat sheds",
        "Low water",
        "Gull rock",
        "Home port",
    ];
    for title in titles {
        run(app, "slide.new", json!({"layout": "title"}));
        let placeholder = app
            .session
            .active()
            .and_then(|state| state.doc.slides.get(state.selection.slide)?.shapes.iter().find(|shape| shape.ph.is_some()).map(|shape| shape.id.0));
        if let Some(id) = placeholder {
            run(app, "text.set", json!({"id": id, "text": title}));
        }
    }
    run(app, "slide.go", json!({"index": 0}));
    run(app, "edit.deselect", json!({}));
    run(app, "view.tab", json!({"tab": "Home"}));
    stars
}

/// The bulk scenes: one command on nine stars (box them, one Fill), Push on twelve selected slides (box the grid,
/// Push), and a run of six icons (the first two in full, then quick).
fn bulk_calls(stars: &[u64]) -> Vec<(&'static str, serde_json::Value)> {
    let mut calls = vec![
        ("shape.fill", json!({"color": "#3577C9", "ids": stars})),
        ("view.sorter", json!({})),
        ("slide.selectSlides", json!({"indices": (0..12).collect::<Vec<_>>()})),
        ("transition.set", json!({"kind": "push"})),
        ("view.normal", json!({})),
        ("slide.go", json!({"index": 11})),
    ];
    for (k, name) in ["star", "heart", "bell", "bookmark", "flag", "arrow-up"].iter().enumerate() {
        calls.push(("insert.icon", json!({"name": name, "rect": [90.0 + k as f64 * 135.0, 330.0, 96.0, 96.0]})));
    }
    calls
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    let bulk = std::env::args().nth(2).as_deref() == Some("bulk");
    let stars = Arc::new(std::sync::Mutex::new(Vec::new()));
    let made = stars.clone();
    std::fs::create_dir_all(&out).unwrap();
    let dir = out.join("settings");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let link = dir.clone();
    let mut h: egui_kittest::Harness<'_, Window> =
        egui_kittest::Harness::builder().with_size(egui::vec2(1440.0, 900.0)).wgpu().with_step_dt(rig::DT).build_eframe(move |cc| {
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
            let folder = link.join("files");
            std::fs::create_dir_all(&folder).unwrap();
            let agents =
                Agents::new(Some(link), "DeckCraft trial".into(), AgentSwitch::fixed(true, true), AgentSettings::default(), Box::new(|_| Ok(())));
            app.with_agents(agents.with_default_folder(Some(folder)));
            app.session.execute("file.new", &json!({})).ok();
            if bulk {
                *made.lock().unwrap() = bulk_deck(&mut app);
            }
            Window(app)
        });
    // The recorder machine lacks fonts for a few glyphs (the sorter's star): draw boxes instead of stopping
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    h.run_steps(20);
    // The tester's 61-step tour (pointer-report-bulk2), in its order, with what it found wrong
    let old = vec![
        ("file.new", json!({})),
        ("view.tab", json!({"tab": "Insert"})),
        // The Home tab, not the toolbar's Home in the top corner
        ("slide.new", json!({"layout": "titleOnly"})),
        ("slide.go", json!({"index": 1})),
        // Each insert appears only once the pointer lands
        ("shape.insert", json!({"preset": "roundRect", "rect": [200.0, 160.0, 220.0, 140.0]})),
        ("shape.fill", json!({"color": "#2f7de0"})),
        ("shape.line", json!({"color": "#ffffff", "width": 3.0})),
        ("shape.effects", json!({"shadow": "outer"})),
        ("shape.rotate", json!({"by": 15.0})),
        ("shape.move", json!({"dx": -90.0})),
        // The corner handle, dragged
        ("shape.resize", json!({"w": 300.0, "h": 170.0})),
        ("format.bold", json!({})),
        ("format.italic", json!({})),
        ("format.size", json!({"size": 32.0})),
        ("format.color", json!({"color": "#ffd166"})),
        // Home, Align Right, the box
        ("format.align", json!({"align": "right"})),
        ("insert.textBox", json!({"rect": [520.0, 300.0, 260.0, 60.0], "text": "Night swim"})),
        // The caret, the typing, a sweep, a click clear of the box
        ("text.edit", json!({"end": true})),
        ("text.insert", json!({"text": " tonight"})),
        ("text.selectAll", json!({})),
        ("format.underline", json!({})),
        ("text.exit", json!({})),
        ("shape.insert", json!({"preset": "star5", "rect": [600.0, 60.0, 90.0, 90.0]})),
        ("insert.icon", json!({"name": "heart", "rect": [720.0, 60.0, 72.0, 72.0]})),
        ("arrange.align", json!({"edge": "right"})),
        // Each member, then Group; Ungroup's button, then the group
        ("edit.selectAll", json!({})),
        ("arrange.group", json!({})),
        ("arrange.ungroup", json!({})),
        ("slide.new", json!({"layout": "blank"})),
        ("insert.table", json!({"rows": 3, "cols": 3, "rect": [100.0, 100.0, 360.0, 150.0]})),
        ("text.set", json!({"text": "Day", "cell": [0, 0]})),
        ("table.style", json!({"style": "medium2-accent2"})),
        ("insert.chart", json!({"type": "column", "rect": [500.0, 100.0, 360.0, 260.0]})),
        ("chart.options", json!({"title": "Tickets"})),
        // One landing, not four stops
        ("insert.smartArt", json!({"kind": "cycle"})),
        ("design.variant", json!({"index": 1})),
        ("transition.set", json!({"kind": "push"})),
        ("view.zoomIn", json!({})),
        ("view.fit", json!({})),
        ("view.normal", json!({})),
        // Its own button, then the pane
        ("view.pane", json!({"pane": "selection"})),
        ("view.pane", json!({"pane": null})),
        ("view.gridlines", json!({"on": true})),
        ("view.gridlines", json!({"on": false})),
        // Delete: on the star first, then it goes
        ("shape.insert", json!({"preset": "star5", "rect": [600.0, 330.0, 90.0, 90.0]})),
        ("edit.delete", json!({})),
        // No hidden thumbnail, a click on the show, then Esc
        ("show.start", json!({})),
        ("show.next", json!({})),
        ("show.end", json!({})),
        // The error, where the pointer is
        ("shape.fill", json!({"id": 999_999, "color": "#ffffff"})),
    ];
    let calls = if bulk { bulk_calls(&stars.lock().unwrap()) } else { old };
    let mut session = rig::start(&dir, "engine.execute", "command", calls, false);
    let cell = std::cell::RefCell::new(&mut h);
    let mut frame = 0;
    let every = if bulk { 1 } else { 2 };
    let save = |frame: usize| {
        if frame.is_multiple_of(every) {
            let picture = cell.borrow_mut().render().unwrap();
            image::DynamicImage::ImageRgba8(picture).to_rgb8().save(out.join(format!("play-{frame:04}.jpg"))).unwrap();
        }
    };
    session.run(
        || {
            let mut h = cell.borrow_mut();
            h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
            h.step();
        },
        |reply| {
            if let Some((command, reply)) = reply {
                println!("REPLY f{frame:04} {command}: {}", reply.map_or_else(|e| format!("ERROR {e}"), |_| "ok".into()));
                let (at, changed) = pointer::now_at(&cell.borrow().ctx);
                println!("   pointer {at:?} last changed {changed:?}");
            }
            save(frame);
            frame += 1;
        },
    );
    for _ in 0..if bulk { 120 } else { 45 } {
        cell.borrow_mut().step();
        save(frame);
        frame += 1;
    }
    for play in pointer::played(&h.ctx) {
        println!(
            "PLAYED {:20} label={:24} buttons={} places={} boxes={} {:.2}s #{}{}",
            play.command,
            play.label,
            play.buttons.len(),
            play.places,
            play.boxes,
            play.seconds,
            play.count,
            if play.quick { " quick" } else { "" }
        );
    }
    notarget(&pointer::played(&h.ctx));
}

/// Each command whose pointer found nothing to go to (it stayed put instead of going somewhere else), and their count:
/// the line to count in every recording
fn notarget(log: &[pointer::Played]) {
    let missed: Vec<&pointer::Played> = log.iter().filter(|play| !play.missed.is_empty()).collect();
    for play in &missed {
        println!("NOTARGET {} label={} missed={}", play.command, play.label, play.missed.join("; "));
    }
    println!("NOTARGET total {} of {} commands", missed.len(), log.len());
}
