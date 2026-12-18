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

/// The shapes the round-5 scenes work on
struct Dc5 {
    a: u64,
    b: u64,
    c: u64,
    table: u64,
}

/// The round-5 scenes' deck: two boxes, a text box and a table on the first slide, an empty second slide for the
/// agent's diagram and chart, a title to find on the third
fn dc5_deck(app: &mut SlideApp) -> Dc5 {
    let mut run = |command: &str, params: serde_json::Value| app.session.execute(command, &params).unwrap_or_default();
    let id = |value: serde_json::Value| value["id"].as_u64().unwrap_or(0);
    run("slide.layout", json!({"layout": "blank"}));
    let a = id(run("shape.insert", json!({"preset": "rect", "rect": [80.0, 70.0, 160.0, 100.0]})));
    let b = id(run("shape.insert", json!({"preset": "rect", "rect": [200.0, 120.0, 160.0, 100.0]})));
    let c = id(run("insert.textBox", json!({"rect": [560.0, 80.0, 300.0, 60.0], "text": "Harbour lights"})));
    let table = id(run("insert.table", json!({"rows": 3, "cols": 3, "rect": [80.0, 260.0, 420.0, 150.0]})));
    run("slide.new", json!({"layout": "blank"}));
    run("slide.new", json!({"layout": "title"}));
    let title = app
        .session
        .active()
        .and_then(|state| state.doc.slides.get(state.selection.slide)?.shapes.iter().find(|shape| shape.ph.is_some()).map(|shape| shape.id.0));
    let mut run = |command: &str, params: serde_json::Value| app.session.execute(command, &params).unwrap_or_default();
    if let Some(title) = title {
        run("text.set", json!({"id": title, "text": "Tide charts"}));
    }
    run("slide.go", json!({"index": 0}));
    run("edit.select", json!({"ids": [table]}));
    run("view.tab", json!({"tab": "Home"}));
    Dc5 { a, b, c, table }
}

/// The round-5 scenes: the steps the bulk-3 test found wrong, in the order of its report
fn dc5_calls(d: &Dc5) -> Vec<(&'static str, serde_json::Value)> {
    let Dc5 { a, b, c, table } = *d;
    vec![
        ("tool.set", json!({"kind": "ink"})),
        ("tool.set", json!({"kind": "select"})),
        ("table.insertRowBelow", json!({"id": table, "row": 1})),
        ("table.insertColumnRight", json!({"id": table, "col": 0})),
        ("table.deleteRow", json!({"id": table, "row": 3})),
        ("table.deleteColumn", json!({"id": table, "col": 1})),
        ("table.merge", json!({"id": table, "from": [0, 0], "to": [0, 1]})),
        ("table.cellAlign", json!({"id": table, "anchor": "middle"})),
        ("table.borders", json!({"id": table, "which": "all"})),
        ("table.options", json!({"id": table, "bandedRows": false})),
        ("table.drawLine", json!({"id": table, "from": [300.0, 300.0], "to": [300.0, 400.0]})),
        ("table.eraseLine", json!({"id": table, "at": [300.0, 350.0]})),
        ("shape.fill", json!({"id": a, "color": "#1971C2"})),
        ("shape.lock", json!({"ids": [b]})),
        ("shape.lock", json!({"ids": [b]})),
        ("shape.visible", json!({"ids": [b], "visible": false})),
        ("shape.visible", json!({"ids": [b], "visible": true})),
        ("shape.rename", json!({"id": b, "name": "Badge"})),
        ("view.pane", json!({"pane": null})),
        ("shape.change", json!({"id": a, "preset": "ellipse"})),
        ("edit.select", json!({"ids": [a, b]})),
        ("shape.merge", json!({"op": "union"})),
        ("edit.copy", json!({})),
        ("edit.pasteSpecial", json!({"as": "picture"})),
        ("edit.select", json!({"ids": [c]})),
        ("format.fontDialog", json!({"size": 28.0, "bold": true})),
        ("format.paragraphDialog", json!({"spaceBefore": 6.0})),
        ("format.spacing", json!({"pt": 3.0})),
        ("slide.new", json!({"layout": "titleOnly", "title": "Harbour"})),
        ("slide.layout", json!({"layout": "title"})),
        ("section.add", json!({"name": "Intro"})),
        ("design.background", json!({"style": 3})),
        ("design.hideBackgroundGraphics", json!({"hide": true})),
        ("design.hideBackgroundGraphics", json!({"hide": false})),
        ("view.pane", json!({"pane": null})),
        ("transition.set", json!({"kind": "push"})),
        ("transition.options", json!({"option": "u"})),
        ("slide.go", json!({"index": 1})),
        // The diagram and the chart come selected: their commands work on the selection
        ("insert.smartArt", json!({"kind": "cycle"})),
        ("smartArt.addNode", json!({"text": "Fourth"})),
        ("smartArt.layout", json!({"kind": "process"})),
        ("smartArt.colors", json!({"colors": "colorful"})),
        ("smartArt.style", json!({"style": "intense"})),
        ("insert.chart", json!({"type": "column", "rect": [560.0, 250.0, 300.0, 200.0]})),
        ("chart.type", json!({"type": "Pie"})),
        ("text.replace", json!({"text": "Tide", "with": "Wave"})),
        ("slide.fromOutline", json!({"text": "Alpha\nBeta"})),
        ("slide.selectRange", json!({"from": 0, "to": 2})),
        ("slide.go", json!({"index": 0})),
        ("shape.connect", json!({"from": c, "to": table})),
        ("shape.insert", json!({"preset": "star5", "rect": [640.0, 330.0, 120.0, 120.0]})),
        ("shape.editPoints", json!({"on": true})),
        ("shape.deletePoint", json!({"index": 2})),
        ("shape.editPoints", json!({"on": false})),
        ("view.ruler", json!({})),
        ("view.collapseRibbon", json!({})),
        ("view.collapseRibbon", json!({})),
        ("view.reading", json!({})),
        ("view.normal", json!({})),
        ("show.start", json!({})),
        ("show.next", json!({})),
        ("show.end", json!({})),
    ]
}

/// The round-6 scene's shapes
struct Dc6 {
    rect: u64,
    star: u64,
    text: u64,
    table: u64,
}

/// The round-6 scene: a box, a star and a text box on the first slide, a table on the second, a title on the third
fn dc6_deck(app: &mut SlideApp) -> Dc6 {
    let mut run = |command: &str, params: serde_json::Value| app.session.execute(command, &params).unwrap_or_default();
    let id = |value: serde_json::Value| value["id"].as_u64().unwrap_or(0);
    run("slide.layout", json!({"layout": "blank"}));
    let rect = id(run("shape.insert", json!({"preset": "rect", "rect": [80.0, 70.0, 160.0, 100.0]})));
    let star = id(run("shape.insert", json!({"preset": "star5", "rect": [600.0, 60.0, 90.0, 90.0]})));
    let text = id(run("insert.textBox", json!({"rect": [520.0, 300.0, 260.0, 60.0], "text": "Night swim"})));
    run("slide.new", json!({"layout": "blank"}));
    let table = id(run("insert.table", json!({"rows": 3, "cols": 3, "rect": [100.0, 100.0, 420.0, 150.0]})));
    run("slide.go", json!({"index": 0}));
    run("edit.deselect", json!({}));
    run("view.tab", json!({"tab": "Home"}));
    Dc6 { rect, star, text, table }
}

/// The round-6 calls: the bulk-5 report's worst steps, done through the window, with setup steps between them
fn dc6_calls(d: &Dc6) -> Vec<(&'static str, serde_json::Value)> {
    let Dc6 { rect, star, text, table } = *d;
    vec![
        ("view.tab", json!({"tab": "Insert"})),
        ("shape.insert", json!({"preset": "roundRect", "rect": [200.0, 160.0, 220.0, 140.0]})),
        ("shape.fill", json!({"color": "#1971C2"})),
        ("shape.fill", json!({"color": "#FF0000"})),
        ("shape.line", json!({"color": "#00B050"})),
        ("arrange.sendBackward", json!({})),
        ("arrange.bringForward", json!({})),
        ("arrange.bringToFront", json!({"id": star})),
        ("edit.select", json!({"ids": [rect, star]})),
        ("arrange.group", json!({})),
        ("arrange.ungroup", json!({})),
        ("edit.select", json!({"ids": [text]})),
        ("format.size", json!({"size": 32.0})),
        ("format.bold", json!({})),
        ("format.fontDialog", json!({"size": 28.0, "bold": false, "italic": true})),
        ("format.caps", json!({"caps": "small"})),
        ("format.align", json!({"align": "right"})),
        ("text.edit", json!({"end": true})),
        ("text.insert", json!({"text": " tonight"})),
        ("text.exit", json!({})),
        ("insert.textBox", json!({"rect": [100.0, 380.0, 300.0, 50.0], "text": "Typed by the agent"})),
        ("insert.textBox", json!({"text": "Typed in the window"})),
        ("shape.effects", json!({"shadow": "outer"})),
        ("slide.go", json!({"index": 1})),
        ("table.insertRowBelow", json!({"id": table, "row": 1})),
        ("table.insertColumnRight", json!({"id": table, "col": 0})),
        ("table.deleteRow", json!({"id": table, "row": 3})),
        ("table.deleteColumn", json!({"id": table, "col": 1})),
        ("slide.new", json!({"layout": "titleOnly"})),
        ("slide.new", json!({"layout": "blank"})),
        ("view.tab", json!({"tab": "Design"})),
        ("view.tab", json!({"tab": "Home"})),
        ("slide.go", json!({"index": 0})),
        ("shape.fill", json!({"id": 999_999, "color": "#FFFFFF"})),
    ]
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    let bulk = std::env::args().nth(2).as_deref() == Some("bulk");
    let dc5 = std::env::args().nth(2).as_deref() == Some("dc5");
    let dc6 = std::env::args().nth(2).as_deref() == Some("dc6");
    let scene6 = Arc::new(std::sync::Mutex::new(None));
    let built6 = scene6.clone();
    let stars = Arc::new(std::sync::Mutex::new(Vec::new()));
    let made = stars.clone();
    let scene = Arc::new(std::sync::Mutex::new(None));
    let built = scene.clone();
    std::fs::create_dir_all(&out).unwrap();
    let dir = out.join("settings");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let link = dir.clone();
    let mut h: egui_kittest::Harness<'_, Window> =
        egui_kittest::Harness::builder().with_size(egui::vec2(1920.0, 1009.0)).wgpu().with_step_dt(rig::DT).build_eframe(move |cc| {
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
            if dc5 {
                *built.lock().unwrap() = Some(dc5_deck(&mut app));
            }
            if dc6 {
                *built6.lock().unwrap() = Some(dc6_deck(&mut app));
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
    let calls = match (scene.lock().unwrap().as_ref(), scene6.lock().unwrap().as_ref()) {
        (Some(scene), _) => dc5_calls(scene),
        (_, Some(scene)) => dc6_calls(scene),
        _ if bulk => bulk_calls(&stars.lock().unwrap()),
        _ => old,
    };
    // An agent's pace: the next command a moment after the answer (live, about two seconds from command to command)
    let gap = if dc6 { 30 } else { 0 };
    let mut session = rig::start(&dir, "engine.execute", "command", calls, false, gap);
    let cell = std::cell::RefCell::new(&mut h);
    let mut frame = 0;
    let every = if bulk {
        1
    } else if dc6 {
        3
    } else {
        2
    };
    // Each change to the deck, with where the pointer is as it lands: a change before the pointer's click shows here
    let mut doc = None;
    let mut told = 0;
    let mut trace = String::new();
    let mut timeouts = 0;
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
                if reply.as_ref().is_err_and(|e| e.contains("timeout")) {
                    timeouts += 1;
                    assert!(timeouts < 3, "{command} and the command before it timed out");
                }
                println!("REPLY f{frame:04} {command}: {}", reply.map_or_else(|e| format!("ERROR {e}"), |_| "ok".into()));
                let (at, _) = pointer::now_at(&cell.borrow().ctx);
                println!("   pointer {at:?}");
                let outcomes = cell.borrow().state().0.agent_outcomes();
                for (command, outcome, why) in outcomes.iter().skip(told) {
                    println!("{outcome} {command}: {why}");
                }
                told = outcomes.len();
            }
            let now = cell.borrow().state().0.session.active().map(|state| Arc::as_ptr(&state.doc) as usize);
            if doc.is_some() && now != doc {
                let (at, _) = pointer::now_at(&cell.borrow().ctx);
                let acting = pointer::acting(&cell.borrow().ctx).map(|(_, command, _)| command);
                println!("CHANGE f{frame:04} pointer {at:?} during the show of {acting:?}");
            }
            doc = now;
            if dc6 {
                let h = cell.borrow();
                let now = h.state().0.agent_trace(&h.ctx);
                if now != trace {
                    let (at, _) = pointer::now_at(&h.ctx);
                    println!("TRACE f{frame:04} pointer {at:?} {now}");
                    trace = now;
                }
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
    let outcomes = h.state().0.agent_outcomes();
    for kind in ["ROUTED", "NOROUTE", "MISMATCH", "INPUT"] {
        println!("OUTCOME {kind} {} of {}", outcomes.iter().filter(|(_, outcome, _)| *outcome == kind).count(), outcomes.len());
    }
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
