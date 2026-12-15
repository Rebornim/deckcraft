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

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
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
            Window(app)
        });
    h.run_steps(20);
    let calls = vec![
        ("slide.new", json!({})),
        ("shape.insert", json!({"preset": "ellipse", "rect": [300.0, 160.0, 260.0, 220.0]})),
        ("shape.fill", json!({"color": "#f26b1d"})),
        ("insert.textBox", json!({"rect": [330.0, 240.0, 200.0, 60.0], "text": "Night swim"})),
        ("format.bold", json!({})),
        ("slide.duplicate", json!({})),
        // A run of the same command: one click on its button, then each new box is dragged out
        ("shape.insert", json!({"preset": "rect", "rect": [80.0, 80.0, 120.0, 80.0]})),
        ("shape.insert", json!({"preset": "rect", "rect": [240.0, 80.0, 120.0, 80.0]})),
        ("shape.insert", json!({"preset": "rect", "rect": [400.0, 80.0, 120.0, 80.0]})),
        ("shape.insert", json!({"preset": "rect", "rect": [560.0, 80.0, 120.0, 80.0]})),
        ("shape.fill", json!({"color": "#2f7de0"})),
        // Commands on other ribbon tabs: the pointer opens the tab first
        ("transition.set", json!({"kind": "fade"})),
        ("format.bold", json!({})),
        // The tester's failing steps (pointer-report-build5): tabs, handles, values, text, tables, views, panes, show
        ("slide.new", json!({"layout": "titleOnly"})),
        ("view.tab", json!({"tab": "Insert"})),
        ("shape.insert", json!({"preset": "roundRect", "rect": [200.0, 160.0, 220.0, 140.0]})),
        ("shape.line", json!({"color": "#ffffff", "width": 3.0})),
        ("shape.rotate", json!({"by": 15.0})),
        ("shape.resize", json!({"w": 300.0, "h": 170.0})),
        ("shape.move", json!({"dx": -90.0})),
        ("format.size", json!({"size": 32.0})),
        ("format.color", json!({"color": "#ffd166"})),
        ("format.alignRight", json!({})),
        ("insert.textBox", json!({"rect": [520.0, 300.0, 260.0, 60.0], "text": "Night swim"})),
        ("text.edit", json!({"end": true})),
        ("text.insert", json!({"text": " tonight"})),
        ("text.selectAll", json!({})),
        ("format.underline", json!({})),
        ("text.exit", json!({})),
        ("shape.insert", json!({"preset": "star5", "rect": [600.0, 60.0, 90.0, 90.0]})),
        ("arrange.align", json!({"edge": "right"})),
        ("edit.selectAll", json!({})),
        ("arrange.group", json!({})),
        ("arrange.ungroup", json!({})),
        ("slide.new", json!({"layout": "blank"})),
        ("insert.table", json!({"rows": 3, "cols": 3, "rect": [100.0, 100.0, 360.0, 150.0]})),
        ("text.set", json!({"text": "Day", "cell": [0, 0]})),
        ("table.style", json!({"style": "medium2-accent2"})),
        ("insert.chart", json!({"type": "column", "rect": [500.0, 100.0, 360.0, 260.0]})),
        ("chart.options", json!({"title": "Tickets"})),
        ("design.variant", json!({"index": 1})),
        ("transition.set", json!({"kind": "push"})),
        ("animation.set", json!({"effect": "fly"})),
        ("view.zoomIn", json!({})),
        ("view.fit", json!({})),
        // The slide sorter draws "★", which the recorder machine has no font for
        //         ("view.sorter", json!({})),
        ("view.normal", json!({})),
        ("view.pane", json!({"pane": "selection"})),
        ("view.pane", json!({"pane": null})),
        ("view.gridlines", json!({"on": true})),
        ("edit.delete", json!({})),
        ("show.start", json!({})),
        ("show.end", json!({})),
        ("shape.fill", json!({"id": 999_999, "color": "#ffffff"})),
    ];
    let mut session = rig::start(&dir, "engine.execute", "command", calls, false);
    let cell = std::cell::RefCell::new(&mut h);
    let mut frame = 0;
    let save = |frame: usize| {
        if frame % 2 == 0 {
            let picture = cell.borrow_mut().render().unwrap();
            image::DynamicImage::ImageRgba8(picture).to_rgb8().save(out.join(format!("play-{frame:04}.jpg"))).unwrap();
        }
    };
    session.run(
        || cell.borrow_mut().step(),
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
    for _ in 0..45 {
        cell.borrow_mut().step();
        save(frame);
        frame += 1;
    }
    for play in pointer::played(&h.ctx) {
        println!(
            "PLAYED {:20} label={:24} buttons={} places={} {:.2}s #{}",
            play.command,
            play.label,
            play.buttons.len(),
            play.places,
            play.seconds,
            play.count
        );
    }
}
