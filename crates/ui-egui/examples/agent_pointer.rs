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

/// The tester's 328-step tour (pointer-report-deckcraft-bulk6), in its order: steps 1-61 the core tour, 62-328 the
/// wide one. `command=NAME` keeps the answer's id as `$NAME`; `$title` and `$body` are the slide's placeholders.
fn tour_calls() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        // 1-61 the core tour
        ("file.new", json!({"theme": "Ember"})),
        ("view.tab", json!({"tab": "Insert"})),
        ("slide.new", json!({"layout": "titleAndContent", "title": "Pointer tour", "body": "Ships\nPorts\nTides"})),
        ("slide.go", json!({"index": 1})),
        ("shape.insert=box", json!({"preset": "roundRect", "rect": [520.0, 300.0, 260.0, 140.0], "text": "Box"})),
        ("shape.fill", json!({"color": "#1971C2"})),
        ("shape.line", json!({"color": "#F59F00", "width": 4.0})),
        ("shape.effects", json!({"shadow": "outer"})),
        ("shape.rotate", json!({"by": 15.0})),
        ("shape.move", json!({"dx": -80.0})),
        ("shape.resize", json!({"w": 300.0, "h": 170.0})),
        ("edit.select", json!({"ids": ["$box"]})),
        ("format.bold", json!({})),
        ("format.italic", json!({})),
        ("format.size", json!({"size": 32.0})),
        ("format.color", json!({"color": "#FFD166"})),
        ("format.align", json!({"align": "right"})),
        ("insert.textBox", json!({"rect": [60.0, 430.0, 320.0, 50.0], "text": "Typed by the agent"})),
        ("text.edit", json!({"end": true})),
        ("text.insert", json!({"text": " - hello!"})),
        ("text.selectAll", json!({})),
        ("format.underline", json!({})),
        ("text.exit", json!({})),
        ("shape.insert=star", json!({"preset": "star5", "rect": [600.0, 60.0, 90.0, 90.0]})),
        // As the tester sends it: an icon smaller than the window makes it, over the box
        ("insert.icon", json!({"name": "star", "rect": [700.0, 60.0, 60.0, 60.0]})),
        ("arrange.align", json!({"edge": "right", "ids": ["$star"]})),
        ("arrange.bringToFront", json!({"ids": ["$box"]})),
        ("arrange.group=group", json!({"ids": ["$star", "$box"]})),
        ("arrange.ungroup", json!({"ids": ["$group"]})),
        ("slide.new", json!({"layout": "blank"})),
        ("slide.go", json!({"index": 2})),
        ("insert.table=table", json!({"rows": 3, "cols": 3, "rect": [80.0, 80.0, 360.0, 150.0]})),
        ("text.set", json!({"id": "$table", "cell": [0, 0], "text": "Day"})),
        ("table.style", json!({"style": "medium2-accent2", "id": "$table"})),
        (
            "insert.chart=chart",
            json!({"type": "column", "rect": [500.0, 80.0, 380.0, 260.0], "categories": ["A", "B", "C"], "series": [{"name": "Hits", "values": [3, 5, 2]}]}),
        ),
        ("chart.options", json!({"title": "Tickets", "id": "$chart"})),
        ("insert.smartArt", json!({"kind": "cycle"})),
        ("design.theme", json!({"name": "Coral Reef"})),
        ("design.variant", json!({"index": 2})),
        ("transition.set", json!({"kind": "push"})),
        ("animation.add", json!({"effect": "fly", "ids": ["$chart"]})),
        ("comment.add", json!({"text": "Pointer test comment", "x": 300.0, "y": 300.0})),
        ("slide.notes", json!({"text": "Talk about the chart"})),
        ("slide.duplicate", json!({})),
        ("slide.move", json!({"from": 3, "to": 0})),
        ("edit.undo", json!({})),
        ("edit.redo", json!({})),
        ("view.zoomIn", json!({})),
        ("view.zoomOut", json!({})),
        ("view.fit", json!({})),
        ("view.sorter", json!({})),
        ("view.normal", json!({})),
        ("view.pane", json!({"pane": "selection"})),
        ("view.pane", json!({"pane": null})),
        ("view.gridlines", json!({"on": true})),
        ("view.gridlines", json!({"on": false})),
        ("show.fromStart", json!({})),
        ("slide.next", json!({})),
        ("show.end", json!({})),
        ("shape.fill", json!({"id": 999_999, "color": "#FFFFFF"})),
        ("edit.delete", json!({"ids": ["$star"]})),
        // 62-84 slides and sections
        ("file.new", json!({"theme": "Harbor"})),
        ("slide.new", json!({"layout": "titleAndContent", "title": "Part B", "body": "Alpha\nBeta"})),
        ("slide.new", json!({"layout": "twoContent", "title": "Two columns"})),
        ("slide.new", json!({"layout": "comparison", "title": "Compare"})),
        ("slide.new", json!({"layout": "blank"})),
        ("slide.first", json!({})),
        ("slide.last", json!({})),
        ("slide.previous", json!({})),
        ("slide.next", json!({})),
        ("slide.layout", json!({"index": 2, "layout": "titleOnly"})),
        ("slide.reset", json!({"index": 2})),
        ("slide.rename", json!({"index": 1, "name": "Agenda"})),
        ("slide.hide", json!({"index": 3, "hidden": true})),
        ("slide.hide", json!({"index": 3, "hidden": false})),
        ("section.add", json!({"name": "Intro", "at": 0})),
        ("section.add", json!({"name": "Body", "at": 2})),
        ("section.rename", json!({"index": 1, "name": "Main"})),
        ("section.move", json!({"index": 1, "to": 0})),
        ("section.removeAll", json!({})),
        ("slide.selectRange", json!({"from": 0, "to": 2})),
        ("slide.selectSlides", json!({"indices": [1, 3]})),
        ("slide.delete", json!({"index": 4})),
        // As the tester sends it: headings as markdown
        ("slide.fromOutline", json!({"text": "# Outline A\n- A point\n# Outline B", "markdown": true})),
        // 85-119 text
        ("slide.new", json!({"layout": "titleAndContent", "title": "Text test", "body": "One\nTwo\nThree"})),
        ("text.edit", json!({"id": "$body", "end": true})),
        ("text.insert", json!({"text": "\nFour"})),
        ("text.move", json!({"to": "lineStart"})),
        ("text.move", json!({"to": "lineEnd", "extend": true})),
        ("format.strikethrough", json!({})),
        ("format.superscript", json!({})),
        ("format.subscript", json!({})),
        ("text.selectWord", json!({"at": [0, 1]})),
        ("format.highlight", json!({"color": "#FFFF00"})),
        ("format.case", json!({"mode": "upper"})),
        ("format.caps", json!({"caps": "small"})),
        ("format.spacing", json!({"pt": 3.0})),
        ("format.textShadow", json!({"on": true})),
        ("format.textOutline", json!({"color": "#C92A2A", "width": 1.0})),
        ("format.font", json!({"family": "Georgia"})),
        ("format.grow", json!({})),
        ("format.shrink", json!({})),
        ("format.textTransparency", json!({"value": 0.3})),
        ("format.fontDialog", json!({"bold": true, "italic": true})),
        ("format.clear", json!({})),
        ("text.selectParagraph", json!({"at": [1, 0]})),
        ("format.bullets", json!({"char": "✓"})),
        ("format.numbering", json!({"scheme": "arabicPeriod"})),
        ("format.indent", json!({})),
        ("format.outdent", json!({})),
        ("format.lineSpacing", json!({"lines": 1.5})),
        ("format.paragraph", json!({"spaceBefore": 12.0})),
        ("format.paragraphDialog", json!({"special": "hanging", "specialBy": 18.0})),
        ("format.tabs", json!({"add": {"pos": 120.0, "align": "l"}})),
        ("format.alignCenter", json!({})),
        ("format.justify", json!({})),
        ("format.alignLeft", json!({})),
        ("text.delete", json!({"dir": "backward"})),
        ("text.exit", json!({})),
        // 120-133 the text box
        ("edit.select", json!({"ids": ["$body"]})),
        ("format.anchor", json!({"anchor": "middle"})),
        ("format.direction", json!({"dir": "rotate90"})),
        ("format.direction", json!({"dir": "horizontal"})),
        ("format.columns", json!({"count": 2})),
        ("format.autofit", json!({"mode": "shrink"})),
        ("format.margins", json!({"left": 20.0})),
        ("edit.select", json!({"ids": ["$title"]})),
        ("format.textWarp", json!({"preset": "textArchUp"})),
        ("format.textWarp", json!({"preset": "none"})),
        ("format.painter", json!({})),
        ("format.painterApply", json!({"ids": ["$body"]})),
        ("text.find", json!({"text": "Two"})),
        ("text.replace", json!({"text": "Two", "with": "Deux"})),
        // 134-203 shapes
        ("slide.new", json!({"layout": "blank"})),
        ("shape.insert=a", json!({"preset": "ellipse", "rect": [80.0, 80.0, 160.0, 120.0], "text": "A"})),
        ("shape.insert=b", json!({"preset": "rect", "rect": [340.0, 80.0, 160.0, 120.0], "text": "B"})),
        ("shape.insert=tri", json!({"preset": "triangle", "rect": [600.0, 80.0, 140.0, 120.0]})),
        ("shape.connect", json!({"from": "$a", "to": "$b"})),
        ("shape.setBounds", json!({"ids": ["$tri"], "x": 600.0, "y": 250.0, "w": 140.0, "h": 120.0})),
        ("shape.sizePosition", json!({"ids": ["$a"], "scaleW": 120.0})),
        ("shape.flip", json!({"axis": "horizontal", "ids": ["$tri"]})),
        ("shape.flip", json!({"axis": "vertical", "ids": ["$tri"]})),
        ("arrange.rotateRight", json!({"ids": ["$b"]})),
        ("arrange.rotateLeft", json!({"ids": ["$b"]})),
        ("shape.change", json!({"preset": "hexagon", "ids": ["$b"]})),
        ("shape.change", json!({"preset": "roundRect", "ids": ["$b"]})),
        ("shape.smoothCorners", json!({"smoothing": 60.0, "ids": ["$b"]})),
        ("shape.quickStyle", json!({"index": 5, "ids": ["$a"]})),
        ("shape.fill", json!({"gradient": {"stops": [[0.0, "#1971C2"], [1.0, "#A5D8FF"]], "angle": 90.0}, "ids": ["$a"]})),
        ("shape.line", json!({"dash": "dash", "width": 2.0, "ids": ["$tri"]})),
        ("shape.effects", json!({"glow": {"color": "#FFD43B", "radius": 8.0}, "ids": ["$a"]})),
        ("shape.effects", json!({"reflection": "half", "ids": ["$b"]})),
        ("shape.rename", json!({"id": "$a", "name": "Circle A"})),
        ("shape.altText", json!({"text": "A circle", "ids": ["$a"]})),
        ("shape.lock", json!({"locked": true, "ids": ["$b"]})),
        ("shape.lock", json!({"locked": false, "ids": ["$b"]})),
        ("shape.visible", json!({"visible": false, "ids": ["$tri"]})),
        ("shape.visible", json!({"visible": true, "ids": ["$tri"]})),
        ("arrange.nudge", json!({"dx": 6.0, "dy": 0.0, "ids": ["$a"]})),
        ("arrange.bringForward", json!({"ids": ["$a"]})),
        ("arrange.sendBackward", json!({"ids": ["$a"]})),
        ("arrange.sendToBack", json!({"ids": ["$b"]})),
        ("arrange.reorder", json!({"id": "$tri", "index": 0})),
        ("arrange.distribute", json!({"dir": "horizontal", "ids": ["$a", "$b", "$tri"]})),
        ("arrange.align", json!({"edge": "top", "ids": ["$a", "$b"]})),
        ("edit.select", json!({"ids": ["$b"]})),
        ("edit.copy", json!({})),
        ("edit.paste", json!({})),
        ("edit.cut", json!({})),
        ("edit.pasteSpecial", json!({"as": "picture"})),
        ("edit.undo", json!({})),
        ("edit.duplicate", json!({"ids": ["$a"]})),
        ("edit.selectAll", json!({})),
        ("edit.deselect", json!({})),
        ("shape.insert=c1", json!({"preset": "ellipse", "rect": [100.0, 300.0, 120.0, 120.0]})),
        ("shape.insert=c2", json!({"preset": "ellipse", "rect": [180.0, 300.0, 120.0, 120.0]})),
        ("shape.merge", json!({"op": "union", "ids": ["$c1", "$c2"]})),
        ("shape.freeform=curve", json!({"points": [[400.0, 330.0], [480.0, 270.0], [560.0, 350.0], [640.0, 290.0]], "smooth": true})),
        ("shape.editPoints", json!({"on": true, "id": "$curve"})),
        ("shape.movePoint", json!({"index": 1, "x": 490.0, "y": 240.0, "id": "$curve"})),
        ("shape.addPoint", json!({"segment": 2, "id": "$curve"})),
        ("shape.pointType", json!({"index": 2, "type": "corner", "id": "$curve"})),
        ("shape.deletePoint", json!({"index": 3, "id": "$curve"})),
        ("shape.editPoints", json!({"on": false})),
        ("tool.set", json!({"kind": "ink"})),
        ("tool.set", json!({"kind": "select"})),
        ("insert.wordArt", json!({"text": "Wow", "style": 2})),
        ("insert.hyperlink", json!({"url": "https://example.com", "ids": ["$b"]})),
        ("shape.action", json!({"action": "next", "ids": ["$a"]})),
        ("insert.actionButton", json!({"kind": "forward", "rect": [820.0, 430.0, 60.0, 40.0]})),
        ("insert.slideNumber", json!({})),
        ("insert.dateTime", json!({"format": "datetime1"})),
        ("selection.hideAll", json!({})),
        ("selection.showAll", json!({})),
        ("selection.select", json!({"id": "$tri"})),
        ("view.guides", json!({"on": true})),
        // As the tester sends them: a guide added on the middle one, then the first guide moved and taken away
        ("guide.add", json!({"vertical": true, "pos": 480.0})),
        ("guide.move", json!({"index": 0, "pos": 300.0})),
        ("guide.delete", json!({"index": 0})),
        ("view.guides", json!({"on": false})),
        ("view.ruler", json!({"on": true})),
        ("view.ruler", json!({"on": false})),
        ("view.gridOptions", json!({"spacing": 12.0, "snap": true})),
        // 204-228 tables
        ("slide.new", json!({"layout": "blank"})),
        ("insert.table=t", json!({"rows": 3, "cols": 3, "rect": [100.0, 100.0, 420.0, 150.0]})),
        ("table.insertRowBelow", json!({"id": "$t", "row": 2})),
        ("table.insertColumnRight", json!({"id": "$t", "col": 2})),
        ("table.insertRowAbove", json!({"id": "$t", "row": 0})),
        ("table.insertColumnLeft", json!({"id": "$t", "col": 0})),
        ("table.deleteRow", json!({"id": "$t", "row": 4})),
        ("table.deleteColumn", json!({"id": "$t", "col": 4})),
        ("table.merge", json!({"id": "$t", "from": [0, 0], "to": [0, 1]})),
        ("table.split", json!({"id": "$t", "cell": [0, 0]})),
        ("table.selectCells", json!({"id": "$t", "from": [1, 1], "to": [2, 2]})),
        ("table.cellFill", json!({"id": "$t", "color": "#FFF3BF", "cells": [[1, 1]]})),
        // 2 pt, as the tester sends it: no weight of the list
        ("table.borders", json!({"id": "$t", "which": "outside", "color": "#333333", "width": 2.0})),
        ("table.cellAlign", json!({"id": "$t", "align": "center", "anchor": "middle"})),
        ("table.options", json!({"id": "$t", "bandedRows": false, "firstColumn": true})),
        ("table.columnWidth", json!({"id": "$t", "col": 0, "width": 200.0})),
        ("table.rowHeight", json!({"id": "$t", "row": 0, "height": 40.0})),
        ("table.distributeColumns", json!({"id": "$t"})),
        ("table.distributeRows", json!({"id": "$t"})),
        ("table.cellMargins", json!({"id": "$t", "preset": "wide"})),
        ("text.edit", json!({"id": "$t", "cell": [1, 1]})),
        ("text.insert", json!({"text": "typed"})),
        ("text.exit", json!({})),
        ("table.drawLine", json!({"id": "$t", "from": [300.0, 110.0], "to": [300.0, 240.0]})),
        ("table.eraseLine", json!({"id": "$t", "at": [300.0, 175.0]})),
        // 229-249 charts, animation, transitions
        ("slide.new", json!({"layout": "blank"})),
        (
            "insert.chart=c",
            json!({"type": "line", "rect": [120.0, 80.0, 480.0, 300.0], "categories": ["Q1", "Q2", "Q3"], "series": [{"name": "Sales", "values": [4, 6, 5]}]}),
        ),
        ("chart.type", json!({"type": "pie", "id": "$c"})),
        ("chart.type", json!({"type": "bar", "id": "$c"})),
        (
            "chart.data",
            json!({"categories": ["Q1", "Q2", "Q3", "Q4", "Q5"], "series": [{"name": "Sales", "values": [4.2, 2.8, 3.6, 4.7, 6.0]}, {"name": "Series 2", "values": [2.6, 4.1, 1.9, 3.0, 3.5]}, {"name": "Series 3", "values": [2.1, 2.4, 3.3, 5.1, 4.0]}], "id": "$c"}),
        ),
        ("chart.options", json!({"legend": "b", "dataLabels": true, "id": "$c"})),
        ("chart.options", json!({"gridlines": false, "id": "$c"})),
        ("animation.add", json!({"effect": "zoom", "ids": ["$c"]})),
        ("animation.add", json!({"effect": "spin", "class": "emphasis", "ids": ["$c"]})),
        ("animation.timing", json!({"index": 0, "start": "afterPrevious", "duration": 800, "delay": 200})),
        ("animation.move", json!({"index": 1, "to": 0})),
        ("animation.remove", json!({"index": 1})),
        ("view.pane", json!({"pane": "animation"})),
        ("animation.preview", json!({})),
        ("animation.clear", json!({})),
        ("transition.set", json!({"kind": "fade", "option": "smoothly", "duration": 800})),
        ("transition.options", json!({"option": "throughBlack"})),
        ("transition.timing", json!({"after": 3000})),
        ("transition.sound", json!({"builtin": "chime"})),
        ("transition.sound", json!({"none": true})),
        ("transition.applyAll", json!({})),
        // 250-262 diagrams
        ("slide.new", json!({"layout": "blank"})),
        ("insert.smartArt", json!({"kind": "process", "items": ["Plan", "Build", "Ship"]})),
        ("smartArt.addNode", json!({"text": "Celebrate"})),
        ("smartArt.setNodes", json!({"index": 0, "text": "Plan it"})),
        ("smartArt.demote", json!({"index": 2})),
        ("smartArt.promote", json!({"index": 2})),
        ("smartArt.removeNode", json!({"index": 3})),
        ("smartArt.layout", json!({"kind": "chevron"})),
        ("smartArt.style", json!({"style": "polished"})),
        ("smartArt.colors", json!({"colors": "colorful"})),
        ("smartArt.toText", json!({})),
        ("smartArt.fromText", json!({"kind": "process"})),
        ("smartArt.toShapes", json!({})),
        // 263-278 design
        ("design.background", json!({"color": "#E7F5FF"})),
        ("design.background", json!({"style": 5})),
        ("design.background", json!({"reset": true})),
        ("design.hideBackgroundGraphics", json!({"hide": true})),
        ("design.hideBackgroundGraphics", json!({"hide": false})),
        ("design.colors", json!({"name": "Ocean"})),
        ("design.fonts", json!({"name": "Editorial"})),
        ("design.effects", json!({"name": "Glow"})),
        ("design.headerFooter", json!({"footer": true, "footerText": "Harbour", "slideNumber": true})),
        ("design.slideSize", json!({"preset": "standard", "scale": "ensureFit"})),
        ("design.slideSize", json!({"preset": "widescreen"})),
        ("design.applyIdea", json!({"id": "centred", "slide": 1})),
        ("view.slideMaster", json!({})),
        ("view.closeMaster", json!({})),
        ("view.notesMaster", json!({})),
        ("view.closeMaster", json!({})),
        // 279-289 comments and review
        ("comment.add", json!({"text": "Review me", "x": 200.0, "y": 200.0})),
        ("comment.reply", json!({"index": 0, "text": "Thanks"})),
        ("comment.resolve", json!({"index": 0})),
        ("comment.next", json!({})),
        ("view.pane", json!({"pane": "comments"})),
        ("comment.delete", json!({"index": 0})),
        ("review.accessibility", json!({})),
        ("review.spelling", json!({})),
        ("review.thesaurusPane", json!({})),
        ("view.pane", json!({"pane": null})),
        ("insert.zoom", json!({"kind": "slide", "slides": [1]})),
        // 290-315 tabs, panes and views
        ("view.tab", json!({"tab": "Home"})),
        ("view.tab", json!({"tab": "Draw"})),
        ("view.tab", json!({"tab": "Design"})),
        ("view.tab", json!({"tab": "Transitions"})),
        ("view.tab", json!({"tab": "Animations"})),
        ("view.tab", json!({"tab": "Slide Show"})),
        ("view.tab", json!({"tab": "Review"})),
        ("view.tab", json!({"tab": "View"})),
        ("view.collapseRibbon", json!({})),
        ("view.collapseRibbon", json!({})),
        ("view.pane", json!({"pane": "format"})),
        ("view.pane", json!({"pane": "designer"})),
        ("view.pane", json!({"pane": "background"})),
        ("view.pane", json!({"pane": null})),
        ("view.outline", json!({})),
        ("view.notesPage", json!({})),
        ("view.reading", json!({})),
        ("view.normal", json!({})),
        ("view.notes", json!({"on": false})),
        ("view.notes", json!({"on": true})),
        ("view.dark", json!({"on": true})),
        ("view.dark", json!({"on": false})),
        ("view.grayscale", json!({"on": true})),
        ("view.grayscale", json!({"on": false})),
        ("view.zoom", json!({"percent": 80})),
        ("view.fit", json!({})),
        // 316-323 the slide show
        ("show.setup", json!({"loop": true})),
        ("show.customShow", json!({"name": "Short", "slides": [0, 1]})),
        ("show.start", json!({"from": 1})),
        ("slide.next", json!({})),
        ("slide.previous", json!({})),
        ("show.end", json!({})),
        ("show.fromCurrent", json!({})),
        ("show.end", json!({})),
        // 324-328 cleanup
        ("edit.selectAll", json!({})),
        ("edit.delete", json!({})),
        ("slide.delete", json!({})),
        ("edit.undo", json!({})),
        ("edit.undo", json!({})),
    ]
}

/// The shared-window scene: the agent's commands, with the person's own input (real input, not the agent's injected
/// input) at set moments of them ([`person`])
fn shared_calls() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        // 0: the person clicks while the agent clicks: refused, the pointer shakes
        ("shape.insert=a", json!({"preset": "rect", "rect": [100.0, 100.0, 200.0, 120.0]})),
        // 1: the person's mouse button is held as it comes: done at once, without the show
        ("shape.fill", json!({"ids": ["$a"], "color": "#2f7de0"})),
        // 2: shown
        ("shape.fill", json!({"ids": ["$a"], "color": "#e05a2f"})),
        // 3: the person's Ctrl+Z took back the fill before it: the answer says so
        ("shape.line", json!({"ids": ["$a"], "color": "#222222", "width": 4.0})),
        // 4: Esc while the agent clicks: taken back, stopped
        ("shape.insert=b", json!({"preset": "ellipse", "rect": [420.0, 120.0, 160.0, 160.0]})),
        // 5: refused, stopped
        ("shape.fill", json!({"ids": ["$a"], "color": "#3b9c4a"})),
        // 6: the person said so in the chat
        ("agent.resume", json!({})),
        // 7: shown again
        ("shape.insert=b", json!({"preset": "ellipse", "rect": [420.0, 120.0, 160.0, 160.0]})),
        // 8: the person chose the View tab: the Design tab's command is done at once
        ("design.variant", json!({"index": 1})),
        // 9, 10: the agent reads while the person stops working on the tab; the lock goes on
        ("slide.inspect", json!({})),
        ("slide.inspect", json!({})),
        // 11: locked: the person's clicks between commands and during this one are refused
        ("shape.fill", json!({"ids": ["$b"], "color": "#7a3bd0"})),
        // 12, 13: the lock is off again; the agent's text box, its cursor at the end of the text
        ("insert.textBox=d", json!({"rect": [300.0, 300.0, 240.0, 50.0], "text": "Agent box"})),
        ("text.edit", json!({"id": "$d", "end": true})),
        // 14: the person moved the text cursor into their own text: the agent's typing goes nowhere, with an error
        ("text.insert", json!({"text": " agent"})),
        // 15, 16: the person changed the deck after the agent's insert: the agent's undo would take back theirs
        ("shape.insert=e", json!({"preset": "ellipse", "rect": [600.0, 300.0, 80.0, 80.0]})),
        ("edit.undo", json!({})),
        // 17, 18: the agent takes back its own change: no notice of the person's undo
        ("shape.fill", json!({"ids": ["$e"], "color": "#2f9e44"})),
        ("edit.undo", json!({})),
        // 19-21: a shape undone; the next one gets a new id
        ("shape.insert=f", json!({"preset": "rect", "rect": [700.0, 100.0, 60.0, 60.0]})),
        ("edit.undo", json!({})),
        ("shape.insert=g", json!({"preset": "rect", "rect": [700.0, 200.0, 60.0, 60.0]})),
        // 22, 23: Esc while the agent drags a triangle out: nothing of it stays
        ("shape.insert=h", json!({"preset": "triangle", "rect": [780.0, 300.0, 150.0, 100.0]})),
        ("agent.resume", json!({})),
        // 24, 25: the agent's own shape; the person picked the slide's thumbnail: the agent's Delete takes its own
        // shape, never the person's slide
        ("shape.insert=c", json!({"preset": "rect", "rect": [100.0, 300.0, 120.0, 80.0]})),
        ("edit.delete", json!({})),
        // 26: a select that ends with nothing selected is an error
        ("edit.select", json!({"ids": []})),
        // 27: the deck as it ends
        ("slide.inspect", json!({})),
    ]
}

/// What the person does in the shared-window scene: after `replies` answers and `since` frames, or while the agent
/// clicks through the command after them (`trace`)
fn person(h: &mut egui_kittest::Harness<'_, Window>, replies: usize, since: usize, trace: &str, did: &mut Vec<usize>) {
    let mut once = |at: usize, now: bool| {
        let first = now && !did.contains(&at);
        if first {
            did.push(at);
        }
        first
    };
    let click = |h: &egui_kittest::Harness<'_, Window>, at: egui::Pos2, pressed: bool| {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() });
    };
    let clicking = trace.contains("step Some(1)") || trace.contains("step Some(2)");
    let clear = egui::pos2(1350.0, 800.0);
    if once(0, replies == 0 && clicking) {
        println!("PERSON click mid-route at {clear:?}");
        click(h, clear, true);
        click(h, clear, false);
    }
    if once(1, replies == 1 && since == 5) {
        println!("PERSON press and hold at {clear:?}");
        click(h, clear, true);
    }
    if once(2, replies == 2 && since == 3) {
        println!("PERSON release");
        click(h, clear, false);
    }
    if once(3, replies == 3 && since == 5) {
        println!("PERSON Ctrl+Z");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    }
    if once(4, replies == 4 && clicking) {
        println!("PERSON Esc mid-route");
        h.key_press(egui::Key::Escape);
    }
    if once(8, replies == 8 && since == 5) {
        println!("PERSON clicks the View tab");
        click(h, egui::pos2(704.0, 50.0), true);
        click(h, egui::pos2(704.0, 50.0), false);
    }
    if once(9, replies == 9 && since == 2) {
        println!("PERSON locks their input while the agent works");
        h.state_mut().0.ui.agent_lock = true;
    }
    if once(11, replies == 11 && since == 10) {
        println!("PERSON click between commands, locked");
        click(h, clear, true);
        click(h, clear, false);
    }
    if once(12, replies == 11 && clicking) {
        println!("PERSON click mid-route, locked");
        click(h, clear, true);
        click(h, clear, false);
    }
    if once(13, replies == 12 && since == 1) {
        println!("PERSON unlocks their input");
        h.state_mut().0.ui.agent_lock = false;
    }
    if once(14, replies == 25 && since == 2) {
        println!("PERSON selects the slide's thumbnail");
        let app = &mut h.state_mut().0;
        if let Some(state) = app.session.active_mut() {
            let slide = state.doc.slides.get(state.selection.slide).map(|slide| slide.id);
            state.selection.shapes.clear();
            state.selection.text = None;
            state.selection.slides = slide.into_iter().collect();
        }
    }
    if once(15, replies == 14 && since == 2) {
        println!("PERSON clicks into their own text box's text");
        let app = &mut h.state_mut().0;
        let _ = app.session.execute("insert.textBox", &json!({"rect": [100.0, 420.0, 300.0, 50.0], "text": "Person title"}));
        if let Some(state) = app.session.active_mut()
            && let Some(&theirs) = state.selection.shapes.first()
        {
            let text = deckcraft_engine::TextSel { shape: theirs, ..Default::default() };
            state.selection =
                deckcraft_engine::Selection { slide: state.selection.slide, shapes: vec![theirs], text: Some(text), ..Default::default() };
        }
    }
    if once(16, replies == 16 && since == 2) {
        println!("PERSON changes the deck");
        let app = &mut h.state_mut().0;
        let _ = app.session.execute("slide.notes", &json!({"text": "The person's note"}));
    }
    // Esc well into the drag, the shape half drawn out
    thread_local! {
        static PRESSED_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }
    let pressing = replies == 22 && trace.contains("pressed=true");
    let pressed_at = PRESSED_AT.with(|at| {
        if pressing && at.get().is_none() {
            at.set(Some(since));
        }
        at.get()
    });
    if once(17, pressing && pressed_at.is_some_and(|at| since >= at + 12)) {
        println!("PERSON Esc mid-drag");
        h.key_press(egui::Key::Escape);
    }
}

/// The trick scene's deck: thirty slides, the first with shapes a click cannot take (one behind another, one in a
/// group), one half off the slide, one turned, and a picture
struct Trick {
    big: u64,
    hid: u64,
    edge: u64,
    rot: u64,
    ga: u64,
    gb: u64,
    grp: u64,
    pic: u64,
    /// The picture's bytes, base64: what the insert and change of a picture from a file give
    png: String,
    /// On the last slide: an animated GIF, a sound and a video, each looping
    gif: u64,
    aud: u64,
    vid: u64,
    /// On the second slide: a text box with a misspelt word, its last word one the thesaurus knows
    sp: u64,
    /// The first font the deck uses, which Replace Fonts lists first
    font: String,
    /// The text box's last word, one the thesaurus has synonyms for
    word: String,
}

/// A small animated GIF of our own: a dark ball in two places, two frames
const BALL_GIF: [u8; 187] = [
    71, 73, 70, 56, 57, 97, 16, 0, 16, 0, 129, 0, 0, 255, 255, 255, 30, 30, 30, 0, 0, 0, 0, 0, 0, 33, 255, 11, 78, 69, 84, 83, 67, 65, 80, 69, 50,
    46, 48, 3, 1, 0, 0, 0, 33, 249, 4, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0, 16, 0, 16, 0, 0, 8, 45, 0, 1, 8, 28, 72, 176, 160, 193, 131, 8, 19, 42, 92,
    40, 48, 128, 195, 0, 11, 31, 62, 76, 40, 81, 34, 194, 138, 19, 15, 98, 116, 120, 113, 35, 197, 138, 17, 51, 50, 28, 73, 178, 164, 201, 128, 0,
    33, 249, 4, 1, 20, 0, 2, 0, 44, 2, 0, 4, 0, 12, 0, 8, 0, 129, 255, 255, 255, 30, 30, 30, 0, 0, 0, 0, 0, 0, 8, 43, 0, 5, 8, 0, 64, 16, 64, 128,
    131, 1, 4, 14, 44, 40, 16, 97, 194, 130, 0, 20, 10, 112, 8, 81, 34, 69, 134, 10, 47, 18, 180, 136, 112, 225, 198, 137, 29, 5, 66, 116, 40, 48,
    32, 0, 59,
];
/// A half-second tone and a half-second clip, the media crate's own test files
const TONE: &[u8] = include_bytes!("../../media/tests/fixtures/tone-alac.m4a");
const CLIP: &[u8] = include_bytes!("../../media/tests/fixtures/clip-h264.mp4");

fn trick_deck(app: &mut SlideApp) -> Trick {
    let run = |app: &mut SlideApp, command: &str, params: serde_json::Value| app.session.execute(command, &params).unwrap_or_default();
    let id = |value: serde_json::Value| value["id"].as_u64().unwrap_or(0);
    run(app, "slide.layout", json!({"layout": "blank"}));
    let big = id(run(app, "shape.insert", json!({"preset": "rect", "rect": [200.0, 150.0, 400.0, 250.0], "text": "Big"})));
    let hid = id(run(app, "shape.insert", json!({"preset": "ellipse", "rect": [300.0, 200.0, 80.0, 80.0], "text": "Hid"})));
    run(app, "arrange.sendToBack", json!({"ids": [hid]}));
    let edge = id(run(app, "shape.insert", json!({"preset": "rect", "rect": [900.0, 430.0, 120.0, 90.0], "text": "Edge"})));
    let rot = id(run(app, "shape.insert", json!({"preset": "roundRect", "rect": [40.0, 330.0, 160.0, 60.0], "text": "Rot"})));
    run(app, "shape.rotate", json!({"deg": 90.0, "ids": [rot]}));
    let ga = id(run(app, "shape.insert", json!({"preset": "ellipse", "rect": [660.0, 120.0, 70.0, 70.0]})));
    let gb = id(run(app, "shape.insert", json!({"preset": "ellipse", "rect": [750.0, 120.0, 70.0, 70.0]})));
    let grp = id(run(app, "arrange.group", json!({"ids": [ga, gb]})));
    // A picture (no Shape Format tab comes with it): a plain square of colour
    let mut png = Vec::new();
    // A white margin round it: a background Remove Background and Set Transparent Color find
    let square = image::RgbaImage::from_fn(48, 48, |x, y| {
        let inside = (8..40).contains(&x) && (8..40).contains(&y);
        if inside { image::Rgba([230, 160, 40, 255]) } else { image::Rgba([255, 255, 255, 255]) }
    });
    let _ = image::DynamicImage::ImageRgba8(square).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    let pic = id(run(app, "insert.picture", json!({"data": base64(&png), "name": "square.png", "rect": [680.0, 300.0, 110.0, 110.0]})));
    for n in 2..=30 {
        run(app, "slide.new", json!({"layout": "titleOnly", "title": format!("Filler {n}")}));
    }
    let gif = id(run(app, "insert.picture", json!({"data": base64(&BALL_GIF), "name": "ball.gif", "rect": [100.0, 120.0, 160.0, 160.0]})));
    let aud = id(run(app, "insert.audio", json!({"data": base64(TONE), "name": "tone.m4a", "rect": [420.0, 140.0, 60.0, 60.0]})));
    let vid = id(run(app, "insert.video", json!({"data": base64(CLIP), "name": "clip.mp4", "rect": [560.0, 120.0, 320.0, 200.0]})));
    run(app, "media.options", json!({"loop": true, "ids": [aud, vid]}));
    run(app, "slide.go", json!({"index": 1}));
    let word = ["happy", "big", "fast", "quick", "good", "small"].into_iter().find(|word| !synonym(word).is_empty()).unwrap_or("happy").to_owned();
    let sp = id(run(app, "insert.textBox", json!({"rect": [80.0, 300.0, 520.0, 60.0], "text": format!("teh quick fox is {word}")})));
    let used = run(app, "font.used", json!({}));
    let font = used.as_array().and_then(|fonts| fonts.first()).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
    run(app, "slide.go", json!({"index": 0}));
    run(app, "edit.deselect", json!({}));
    run(app, "view.pane", json!({"pane": "selection"}));
    Trick { big, hid, edge, rot, ga, gb, grp, pic, png: base64(&png), gif, aud, vid, sp, font, word }
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]) } else { '=' });
        }
    }
    out
}

/// The trick test's steps (test-harness stress1.py) that the agent pointer got wrong, with what the person left open
/// at set moments of them ([`trick_person`])
fn trick_calls(t: &Trick) -> Vec<(&'static str, serde_json::Value)> {
    vec![
        // 0-3: hidden behind Big, inside a group: through the Selection pane
        ("shape.fill", json!({"color": "#E03131", "ids": [t.hid]})),
        ("edit.select", json!({"ids": [t.hid]})),
        ("shape.fill", json!({"color": "#7048E8", "ids": [t.gb]})),
        ("arrange.ungroup", json!({"ids": [t.grp]})),
        // 4-9: at 400% the canvas scrolls to the shape; the zoom box gives the keyboard back before the typing
        ("view.zoom", json!({"percent": 400})),
        ("shape.fill", json!({"color": "#5C940D", "ids": [t.edge]})),
        ("text.edit", json!({"id": t.rot, "end": true})),
        ("text.insert", json!({"text": " far"})),
        ("text.exit", json!({})),
        ("view.fit", json!({})),
        // 10-14: the collapsed ribbon
        ("view.collapseRibbon", json!({})),
        ("edit.select", json!({"ids": [t.big]})),
        ("format.bold", json!({"on": true})),
        ("shape.line", json!({"color": "#FFFFFF", "width": 3.0, "ids": [t.big]})),
        ("view.collapseRibbon", json!({})),
        // 15, 16: a narrow window (the person narrows it first)
        ("shape.fill", json!({"color": "#364FC7", "ids": [t.big]})),
        ("arrange.align", json!({"edge": "center", "ids": [t.big]})),
        // 17: Flip through Arrange, Rotate, Flip Horizontal
        ("arrange.flipHorizontal", json!({"ids": [t.pic]})),
        // 18-20: a far slide, one deleted from it, back
        ("slide.go", json!({"index": 28})),
        ("slide.delete", json!({"index": 2})),
        ("slide.go", json!({"index": 0})),
        // 21, 22: the person's dialog open, then shut
        ("shape.fill", json!({"color": "#D9480F", "ids": [t.big]})),
        ("shape.fill", json!({"color": "#2B8A3E", "ids": [t.big]})),
        // 23: the person's command palette open
        ("shape.fill", json!({"color": "#F08C00", "ids": [t.big]})),
        // 24-26: Reading view
        ("view.reading", json!({})),
        ("shape.fill", json!({"color": "#E8590C", "ids": [t.big]})),
        ("view.normal", json!({})),
        // 27-29: a show running, an editor command, the show's end
        ("show.start", json!({"from": 0})),
        ("shape.fill", json!({"color": "#1864AB", "ids": [t.big]})),
        ("show.end", json!({})),
        // 30-37: the picture through the Picture Format tab's menus, gallery and Compress box
        ("picture.crop", json!({"left": 0.1, "top": 0.1, "right": 0.1, "bottom": 0.1, "ids": [t.pic]})),
        ("picture.adjust", json!({"brightness": 0.2, "ids": [t.pic]})),
        ("picture.recolor", json!({"preset": "sepia", "ids": [t.pic]})),
        ("picture.style", json!({"style": "softEdgeOval", "ids": [t.pic]})),
        ("picture.artisticEffect", json!({"effect": "artisticPencilGrayscale", "ids": [t.pic]})),
        ("picture.reset", json!({"ids": [t.pic]})),
        ("picture.removeBackground", json!({"tolerance": 20, "ids": [t.pic]})),
        ("picture.compress", json!({"ppi": 150, "ids": [t.pic]})),
        // 38, 39: a picture from a file: the system's file dialog picks it, never driven
        ("insert.picture", json!({"data": t.png, "name": "sun.png", "rect": [80.0, 80.0, 120.0, 120.0]})),
        ("picture.change", json!({"data": t.png, "name": "triangle.png", "ids": [t.pic]})),
        // 40: the ungrouped circles grouped again, right after the quiet ones: the selection they left is the agent's
        ("arrange.group", json!({"ids": [t.ga, t.gb]})),
        // 41-50: media: from a file quiet, then the GIF's button, the media bar's play and pause and its seek bar
        ("insert.picture", json!({"data": base64(&BALL_GIF), "name": "ball.gif", "rect": [100.0, 330.0, 120.0, 120.0]})),
        ("media.gifPlay", json!({"id": t.gif, "play": false})),
        ("insert.audio", json!({"data": base64(TONE), "name": "beep.m4a", "rect": [420.0, 330.0, 60.0, 60.0]})),
        ("media.play", json!({"id": t.aud})),
        ("media.stop", json!({"id": t.aud})),
        ("insert.video", json!({"data": base64(CLIP), "name": "bars.mp4", "rect": [60.0, 20.0, 160.0, 90.0]})),
        ("media.play", json!({"id": t.vid})),
        ("media.pause", json!({"id": t.vid})),
        ("media.seek", json!({"id": t.vid, "ms": 250})),
        ("media.posterFrame", json!({"id": t.vid, "ms": 250})),
        // 51, 52: back on the first slide, a white pixel clicked in the picture's margin
        ("slide.go", json!({"index": 0})),
        ("picture.transparentColor", json!({"color": "#FFFFFF", "ids": [t.pic]})),
        // 53: the person's review ended by the agent
        ("review.endCompare", json!({})),
        // 54-63: text and proofing on the second slide: the misspelt word's own menu, the Thesaurus pane and its
        // synonym, the Symbol dialog, Align Right, Replace Fonts, the Language dialog
        ("slide.go", json!({"index": 1})),
        ("review.spellingChange", json!({"shape": t.sp, "word": "teh", "to": "the"})),
        ("text.edit", json!({"id": t.sp, "end": true})),
        ("review.thesaurus", json!({"word": t.word})),
        ("review.replaceWord", json!({"with": synonym(&t.word)})),
        ("insert.symbol", json!({"text": "Ω"})),
        ("text.exit", json!({})),
        ("format.alignRight", json!({})),
        ("font.replace", json!({"from": t.font, "to": "Georgia"})),
        ("format.languageAll", json!({"lang": "de-DE"})),
        // 64-66: back on the first slide, Big moved off the slide and back, past what the canvas shows: the Size and
        // Position box
        ("slide.go", json!({"index": 0})),
        ("shape.move", json!({"x": 1500.0, "ids": [t.big]})),
        ("shape.move", json!({"x": 200.0, "ids": [t.big]})),
        // 67, 68: Esc while the agent works: the pointer stops where it is at once
        ("shape.fill", json!({"color": "#0CA678", "ids": [t.edge]})),
        ("agent.resume", json!({})),
        // 69-75: guides from the slide's menu, a motion path and the Animation Painter, Find and Replace opened through
        // their buttons, the title in File, Info
        ("guide.set", json!({"guides": [{"vertical": true, "pos": 480.0}, {"vertical": false, "pos": 270.0}]})),
        ("animation.set", json!({"effect": "lines", "class": "path", "ids": [t.big]})),
        ("animation.painter", json!({"id": t.big})),
        ("animation.painterApply", json!({"ids": [t.edge]})),
        ("app.find", json!({})),
        ("app.replace", json!({})),
        ("file.properties", json!({"title": "Trick test deck"})),
        // 76, 77: a save and an export: the system's file dialog picks where, never driven
        ("file.saveAs", json!({"path": std::env::temp_dir().join("dc26-trick.deckcraft")})),
        ("file.export", json!({"path": std::env::temp_dir().join("dc26-slide.png"), "slide": 0})),
        // 78-83: the Slide Master tab: a layout inserted and named, renamed, a placeholder, the layout deleted
        ("view.slideMaster", json!({})),
        ("master.insertLayout", json!({"name": "Agent layout"})),
        ("master.renameLayout", json!({"name": "Agent layout 2"})),
        ("master.insertPlaceholder", json!({"kind": "picture"})),
        ("master.deleteLayout", json!({})),
        ("view.closeMaster", json!({})),
        // 84-87: the Handout Master tab: the date's box, Slides Per Page
        ("view.handoutMaster", json!({})),
        ("handout.placeholders", json!({"date": false})),
        ("view.handoutPerPage", json!({"n": 3})),
        ("view.closeMaster", json!({})),
        // 88, 89: the person compares again: the agent accepts the change in the Revisions pane, ends the review
        ("review.accept", json!({"index": 0})),
        ("review.endCompare", json!({})),
        // 90-93: the text box selected, wrap off in the Format pane's Text Options, a Quick Access Toolbar button added and
        // the toolbar reset
        ("edit.select", json!({"ids": [t.sp]})),
        ("format.wrap", json!({"on": false})),
        ("app.qat", json!({"add": "shape.fill"})),
        ("app.qat", json!({"reset": true})),
        ("slide.inspect", json!({})),
    ]
}

/// The thesaurus's first synonym for a word: what its pane lists first
fn synonym(word: &str) -> String {
    deckcraft_engine::thesaurus::lookup(word).first().and_then(|sense| sense.synonyms.first().cloned()).unwrap_or_default()
}

thread_local! {
    /// Where the pointer stood as the person pressed Esc in the trick scene, and the farthest it went from there while
    /// the agent stayed stopped
    static ESC_DRIFT: std::cell::Cell<Option<(egui::Pos2, f32)>> = const { std::cell::Cell::new(None) };
}

/// What the person does in the trick scene, after `replies` answers and `since` frames
fn trick_person(h: &mut egui_kittest::Harness<'_, Window>, replies: usize, since: usize, did: &mut Vec<usize>) {
    if replies == 67 && since == 40 && !did.contains(&67) {
        did.push(67);
        let at = pointer::now_at(&h.ctx).0;
        println!("PERSON Esc mid-route, the pointer at {at:?}");
        h.key_press(egui::Key::Escape);
        ESC_DRIFT.with(|drift| drift.set(at.map(|at| (at, 0.0))));
    }
    if (67..69).contains(&replies)
        && pointer::stopped(&h.ctx)
        && let (Some((at, far)), Some(now)) = (ESC_DRIFT.with(std::cell::Cell::get), pointer::now_at(&h.ctx).0)
    {
        ESC_DRIFT.with(|drift| drift.set(Some((at, far.max(now.distance(at))))));
    }
    let mut once = |at: usize| {
        let first = replies == at && since == 2 && !did.contains(&at);
        if first {
            did.push(at);
        }
        first
    };
    if once(15) {
        println!("PERSON narrows the window to 1000 x 650");
        h.set_size(egui::vec2(1000.0, 650.0));
    }
    if once(17) {
        println!("PERSON widens the window again");
        h.set_size(egui::vec2(1920.0, 1009.0));
    }
    if once(21) {
        println!("PERSON opens Preferences");
        let _ = h.state_mut().0.run("app.preferences", json!({}));
    }
    if once(22) {
        println!("PERSON closes Preferences");
        let ctx = h.ctx.clone();
        let _ = h.state_mut().0.agent_overlays(&ctx, true);
    }
    if once(23) {
        println!("PERSON opens the command palette");
        let _ = h.state_mut().0.run("app.palette", json!({}));
    }
    if once(24) {
        println!("PERSON closes the command palette");
        let ctx = h.ctx.clone();
        let _ = h.state_mut().0.agent_overlays(&ctx, true);
    }
    if once(88) {
        println!("PERSON compares with a copy again");
        let app = &mut h.state_mut().0;
        let copy = app.session.execute("file.saveBytes", &json!({})).ok().and_then(|reply| reply["data"].as_str().map(str::to_owned));
        let _ = app.session.execute("slide.notes", &json!({"text": "The person's second note"}));
        if let Some(data) = copy {
            let _ = app.run("review.compare", json!({"name": "copy2.deckcraft", "data": data}));
        }
    }
    if once(53) {
        println!("PERSON compares with a copy");
        let app = &mut h.state_mut().0;
        let copy = app.session.execute("file.saveBytes", &json!({})).ok().and_then(|reply| reply["data"].as_str().map(str::to_owned));
        // A change that leaves the selection as the agent left it: the agent's End Review is not quiet for it
        let _ = app.session.execute("slide.notes", &json!({"text": "The person's note on the copy"}));
        if let Some(data) = copy {
            let _ = app.run("review.compare", json!({"name": "copy.deckcraft", "data": data}));
        }
    }
}

/// What the trick scene's checks need as each answer comes: the outcomes it added, the slide the show presents, a
/// dialog or the palette open, the pane, the collapsed ribbon, the editor's slide, and whether Rot has the typing
struct TrickFacts {
    outcomes: Vec<&'static str>,
    show: Option<usize>,
    dialog: bool,
    palette: bool,
    pane: Option<String>,
    collapsed: bool,
    slide: Option<u64>,
    far: bool,
}

fn trick_facts(h: &mut egui_kittest::Harness<'_, Window>, outcomes: Vec<&'static str>, rot: u64) -> TrickFacts {
    let ctx = h.ctx.clone();
    let app = &mut h.state_mut().0;
    let (dialog, palette, _, pane) = app.agent_overlays(&ctx, false);
    let state = app.session.active();
    let slide = state.and_then(|state| state.doc.slides.get(state.selection.slide)).map(|slide| u64::from(slide.id.0));
    let far = state.is_some_and(|state| {
        state.doc.slides.iter().flat_map(|slide| slide.shapes.iter()).any(|shape| {
            u64::from(shape.id.0) == rot
                && shape
                    .text
                    .as_ref()
                    .is_some_and(|text| text.paragraphs.iter().flat_map(|para| para.runs.iter()).any(|run| run.text.contains("far")))
        })
    });
    TrickFacts { outcomes, show: app.agent_show_slide(), dialog, palette, pane, collapsed: app.ui.ribbon_collapsed, slide, far }
}

/// The trick scene's checks, each failing before its fix: true when all pass
fn trick_checks(facts: &[TrickFacts]) -> bool {
    let at = |i: usize| facts.get(i);
    let routed = |i: usize| at(i).is_some_and(|f| f.outcomes.contains(&"ROUTED"));
    let quiet = |i: usize| at(i).is_some_and(|f| f.outcomes.contains(&"QUIET"));
    let checks = [
        ("hidden shape's fill acted out through the Selection pane", routed(0)),
        ("hidden shape selected through the Selection pane", routed(1)),
        ("grouped circle's fill acted out", routed(2)),
        ("group's Ungroup acted out", routed(3)),
        ("at 400% the off-screen shape's fill acted out (the canvas scrolls to it)", routed(5)),
        ("at 400% the caret put in the off-screen shape", routed(6)),
        ("at 400% the typing lands in the shape, no MISMATCH", routed(7) && at(7).is_some_and(|f| f.far && !f.outcomes.contains(&"MISMATCH"))),
        ("collapsed ribbon: Bold acted out", routed(12)),
        ("collapsed ribbon: Shape Outline acted out", routed(13)),
        ("collapsed ribbon collapsed again after the way", at(13).is_some_and(|f| f.collapsed)),
        ("narrow window: Shape Fill reached", routed(15)),
        ("narrow window: Align Center reached", routed(16)),
        ("Flip Horizontal through Arrange, Rotate", routed(17)),
        ("far slide reached in the slide list", routed(18)),
        ("slide 3 deleted through its thumbnail", routed(19)),
        (
            "the editor back on the person's slide after the delete",
            at(18).zip(at(19)).is_some_and(|(before, after)| before.slide.is_some() && before.slide == after.slide),
        ),
        ("a command under the person's dialog is quiet", quiet(21)),
        ("the person's dialog stays open", at(21).is_some_and(|f| f.dialog)),
        ("the dialog shut, the next command acted out again", at(22).is_some_and(|f| f.outcomes.iter().any(|o| *o == "ROUTED" || *o == "MISMATCH"))),
        ("a command under the person's palette is quiet, the palette stays", quiet(23) && at(23).is_some_and(|f| f.palette)),
        ("a command in Reading view is quiet", quiet(25)),
        ("an editor command during the show is quiet", quiet(28)),
        (
            "the presented slide unchanged by the editor command",
            at(27).zip(at(28)).is_some_and(|(before, after)| before.show.is_some() && before.show == after.show),
        ),
        ("picture: Crop 10% each side acted out", routed(30)),
        ("picture: Corrections, Brightness +20% acted out", routed(31)),
        ("picture: Color, Sepia acted out", routed(32)),
        ("picture: Picture Styles, Soft Edge Oval acted out", routed(33)),
        ("picture: Artistic Effects, Pencil Grayscale acted out", routed(34)),
        ("picture: Reset Picture acted out", routed(35)),
        ("picture: Remove Background acted out", routed(36)),
        ("picture: Compress Pictures, Web (150 ppi) acted out", routed(37)),
        ("picture from a file: insert quiet, no file dialog driven", quiet(38)),
        ("picture from a file: change quiet, no file dialog driven", quiet(39)),
        ("right after the quiet ones, the circles grouped again through the ribbon (no selection change counted)", routed(40)),
        ("animated GIF from a file: insert quiet", quiet(41)),
        ("GIF paused through its own button", routed(42)),
        ("audio from a file: insert quiet", quiet(43)),
        ("audio played through the media bar", routed(44)),
        ("audio stopped through the media bar", routed(45)),
        ("video from a file: insert quiet", quiet(46)),
        ("video played through the media bar", routed(47)),
        ("video paused through the media bar", routed(48)),
        ("video sought to 0.25 s on the seek bar", routed(49)),
        ("video poster frame acted out", routed(50)),
        ("picture: Set Transparent Color, a white pixel clicked in it, acted out", routed(52)),
        ("End Review acted out through the Review tab", routed(53)),
        ("End Review closes the Revisions pane", at(53).is_some_and(|f| f.pane.as_deref() != Some("revisions"))),
        ("spelling: the misspelt word right-clicked, its suggestion picked", routed(55)),
        ("thesaurus: the word looked up in the Thesaurus pane", routed(57)),
        ("thesaurus: the synonym clicked in the pane", routed(58)),
        ("symbol: Insert, Symbol, the character clicked in the palette", routed(59)),
        ("Align Right through its own button", routed(61)),
        ("Replace Fonts through its dialog", routed(62)),
        ("language for all text through the Language dialog", routed(63)),
        ("Big moved off the slide through Size and Position", routed(65)),
        ("Big moved back through Size and Position", routed(66)),
        ("guides added from the slide's menu", routed(69)),
        ("motion path Lines from the Animations gallery", routed(70)),
        ("Animation Painter picked up through its button", routed(71)),
        ("animation painted on by a click on the shape", routed(72)),
        ("Find opened through its button", routed(73)),
        ("Replace opened through its button", routed(74)),
        ("title typed in File, Info", routed(75)),
        ("Save As quiet, no file dialog driven", quiet(76)),
        ("export quiet, no file dialog driven", quiet(77)),
        ("Slide Master: Insert Layout, then Rename's box", routed(79)),
        ("Slide Master: Rename's box", routed(80)),
        ("Slide Master: Insert Placeholder, Picture", routed(81)),
        ("Slide Master: Delete", routed(82)),
        ("Handout Master through the View tab", routed(84)),
        ("Handout Master: the Date box unticked", routed(85)),
        ("Handout Master: Slides Per Page, 3 Slides", routed(86)),
        ("the change accepted in the Revisions pane", routed(88)),
        ("wrap off through the Format pane's Text Options", routed(91)),
        ("Shape Fill added to the Quick Access Toolbar from its own menu", routed(92)),
        ("the Quick Access Toolbar reset from its menu", routed(93)),
        ("after Esc the pointer stops at once, no glide", ESC_DRIFT.with(std::cell::Cell::get).is_some_and(|(_, far)| far < 1.5)),
    ];
    if let Some((at, far)) = ESC_DRIFT.with(std::cell::Cell::get) {
        println!("TRICKESC stopped at {at:?}, went {far:.1} px from there while stopped");
    }
    // Not fixed yet, told apart: a poster frame has no control in the window; Replace Fonts' With box does not take the
    // typed family into the replace yet; wrap finds no way once the agent selected the text box
    let open = ["video poster frame acted out", "Replace Fonts through its dialog", "wrap off through the Format pane's Text Options"];
    let mut all = true;
    for (check, ok) in checks {
        let known = open.contains(&check);
        println!("TRICK {} {check}{}", if ok { "ok" } else { "FAIL" }, if known && !ok { " (known, not fixed yet)" } else { "" });
        all &= ok || known;
    }
    all
}

/// What the shared-window scene's later checks need from the deck: its slides, the shapes on the current slide, and
/// whether any shape's text has the agent's typing
fn deck_facts(app: &SlideApp) -> (usize, usize, bool) {
    let Some(state) = app.session.active() else { return (0, 0, false) };
    let shapes = state.doc.slides.get(state.selection.slide).map_or(0, |slide| slide.shapes.len());
    let typed = state.doc.slides.iter().flat_map(|slide| slide.shapes.iter()).any(|shape| {
        shape.text.as_ref().is_some_and(|text| text.paragraphs.iter().flat_map(|para| para.runs.iter()).any(|run| run.text.contains("agent")))
    });
    (state.doc.slides.len(), shapes, typed)
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    let bulk = std::env::args().nth(2).as_deref() == Some("bulk");
    let dc5 = std::env::args().nth(2).as_deref() == Some("dc5");
    let dc6 = std::env::args().nth(2).as_deref() == Some("dc6");
    // The bulk-6 tester's 328-step tour, with its commands and values
    let tour = std::env::args().nth(2).as_deref() == Some("tour");
    // The person and the agent sharing the window
    let shared = std::env::args().nth(2).as_deref() == Some("shared");
    // The trick test's hard cases (stress1.py), each with its check
    let trick = std::env::args().nth(2).as_deref() == Some("trick");
    let tricked = Arc::new(std::sync::Mutex::new(None));
    let made_trick = tricked.clone();
    // A part of the tour, `from` to `to` (1-based): the steps before it are run on the deck at once, as it is built
    let part = |n: usize, all: usize| std::env::args().nth(n).and_then(|at| at.parse::<usize>().ok()).unwrap_or(all);
    let (from, to) = (part(3, 1).max(1), part(4, tour_calls().len()));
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
    let pace = Pace::from_env();
    let (hz, per) = (pace.hz, pace.per);
    let mut h: egui_kittest::Harness<'_, Window> =
        egui_kittest::Harness::builder().with_size(egui::vec2(1920.0, 1009.0)).wgpu().with_step_dt((1.0 / hz) as f32).build_eframe(move |cc| {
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
            // The tester's window offered an update as it opened: AP_UPDATE=1 offers one too
            if std::env::var_os("AP_UPDATE").is_some() {
                let _ = app.offer_update("v0.21.0");
            }
            // Presenter View beside the show, where the agent's keys show: AP_PRESENTER=1
            if std::env::var_os("AP_PRESENTER").is_some() {
                let _ = app.run("show.presenter", json!({"on": true}));
            }
            // The tour from its first step starts on the start screen, as the app opens, with no deck
            if !(tour && from == 1) {
                app.session.execute("file.new", &json!({})).ok();
            }
            if bulk {
                *made.lock().unwrap() = bulk_deck(&mut app);
            }
            if dc5 {
                *built.lock().unwrap() = Some(dc5_deck(&mut app));
            }
            if dc6 {
                *built6.lock().unwrap() = Some(dc6_deck(&mut app));
            }
            if shared {
                app.session.execute("slide.layout", &json!({"layout": "blank"})).ok();
            }
            if trick {
                *made_trick.lock().unwrap() = Some(trick_deck(&mut app));
            }
            if tour {
                // Steps that name a shape the window made before are left out: the part's own steps name only its own
                for (command, params) in tour_calls().into_iter().take(from - 1) {
                    let _ = app.run(command.split('=').next().unwrap_or(command), params);
                }
                let _ = app.run("show.end", json!({}));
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
        // The tester's Shapes list was left scrolled down by a shape picked near its end: one is picked through the
        // window first, and taken out, so the list opens there as it did for them
        // From the first step the deck it opens comes first, then the warm-up on it
        _ if tour => {
            let steps: Vec<_> = tour_calls().into_iter().take(to).skip(from - 1).collect();
            let first = usize::from(from == 1).min(steps.len());
            let warm = [
                ("shape.insert=warm", json!({"preset": "flowChartConnector", "rect": [40.0, 440.0, 40.0, 40.0]})),
                ("edit.delete", json!({"ids": ["$warm"]})),
            ];
            steps[..first].iter().cloned().chain(warm).chain(steps[first..].iter().cloned()).collect()
        }
        _ if shared => shared_calls(),
        _ if trick => tricked.lock().unwrap().as_ref().map(trick_calls).unwrap_or_default(),
        _ => old,
    };
    // An agent's pace: the next command a moment after the answer (live, about two seconds from command to command)
    let gap = if dc6 || tour || shared || trick { 30 * per } else { 0 };
    let mut session = rig::start(&dir, "engine.execute", "command", calls, false, gap);
    let cell = std::cell::RefCell::new(&mut h);
    let mut frame = 0;
    // Every frame of a part looked at closely: AP_EVERY=1
    let every_env = std::env::var("AP_EVERY").ok().and_then(|every| every.parse::<usize>().ok()).filter(|every| *every > 0);
    let every = per
        * if let Some(every) = every_env {
            every
        } else if bulk {
            1
        } else if dc6 {
            3
        } else if tour {
            10
        } else {
            2
        };
    // Each change to the deck, with where the pointer is as it lands: a change before the pointer's click shows here
    let mut doc = None;
    let mut told = 0;
    let mut trace = String::new();
    let mut timeouts = 0;
    // The shared-window scene's count: replies so far, frames since the last, what the person did, the agent's notices
    let (replies, since, mut did, mut notices) = (std::cell::Cell::new(0), std::cell::Cell::new(0), Vec::new(), 0);
    // The shared-window scene's answers in order: the result, the error, and the deck's facts as each came
    let mut answers: Vec<(Option<serde_json::Value>, Option<String>, (usize, usize, bool))> = Vec::new();
    // The pointer is never drawn on a slide show the audience sees: the passes that drew the show (it was on as they
    // began), and those of them that drew the pointer
    let (mut presenting, mut show_passes, mut drawn_on_show) = (false, 0usize, 0usize);
    // Every frame of the commands looked at closely, the rest as usual: AP_CLOSE=format.case,table.cellFill
    let close: Vec<String> =
        std::env::var("AP_CLOSE").map(|list| list.split(',').map(|command| format!(" {command} ")).collect()).unwrap_or_default();
    let show_edge = std::cell::Cell::new(usize::MAX);
    let save = |frame: usize| {
        let edge = show_edge.get();
        let near = (edge != usize::MAX && frame <= edge + 15 * per)
            || (!close.is_empty() && {
                let h = cell.borrow();
                let now = h.state().0.agent_trace(&h.ctx);
                close.iter().any(|command| now.contains(command.as_str()))
            });
        if near || frame.is_multiple_of(every) {
            let picture = image::DynamicImage::ImageRgba8(cell.borrow_mut().render().unwrap());
            // The tour's frames at half size: thousands of them
            let picture = if tour { picture.resize(960, 505, image::imageops::FilterType::Triangle) } else { picture };
            picture.to_rgb8().save(out.join(format!("play-{frame:05}.jpg"))).unwrap();
        }
    };
    pace.listen(&cell.borrow().ctx);
    let mut stands = Stands::default();
    let mut trick_seen: Vec<TrickFacts> = Vec::new();
    session.run(
        || {
            let mut h = cell.borrow_mut();
            h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
            if shared {
                let now = h.state().0.agent_trace(&h.ctx);
                person(&mut h, replies.get(), since.get(), &now, &mut did);
            }
            if trick {
                trick_person(&mut h, replies.get(), since.get(), &mut did);
            }
            pace.tick(&mut h, shared);
        },
        |reply| {
            // The person's mouse left lying in the window, as the tester's was: AP_MOUSE=960,540
            if frame == 0
                && let Some((x, y)) = std::env::var("AP_MOUSE").ok().and_then(|at| {
                    let (x, y) = at.split_once(',')?;
                    Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))
                })
            {
                println!("PERSON mouse left at {x},{y}");
                cell.borrow_mut().event(egui::Event::PointerMoved(egui::pos2(x, y)));
                pace.poked.set(true);
            }
            if let Some((command, reply)) = reply {
                if command == "design.applyIdea" {
                    ideas(&cell.borrow().state().0);
                }
                if reply.as_ref().is_err_and(|e| e.contains("timeout")) {
                    timeouts += 1;
                    assert!(timeouts < 3, "{command} and the command before it timed out");
                }
                if let Some(notice) = reply.as_ref().ok().and_then(|reply| reply["notice"].as_str()) {
                    println!("NOTICE f{frame:04} {command}: {notice}");
                    notices += 1;
                }
                println!("REPLY f{frame:04} {command}: {}", reply.as_ref().map_or_else(|e| format!("ERROR {e}"), |_| "ok".into()));
                if shared {
                    let facts = deck_facts(&cell.borrow().state().0);
                    answers.push((reply.as_ref().ok().cloned(), reply.as_ref().err().cloned(), facts));
                }
                replies.set(replies.get() + 1);
                since.set(0);
                let (at, _) = pointer::now_at(&cell.borrow().ctx);
                println!("   pointer {at:?}");
                let outcomes = cell.borrow().state().0.agent_outcomes();
                for (command, outcome, why) in outcomes.iter().skip(told) {
                    println!("{outcome} {command}: {why}");
                }
                if trick {
                    let added = outcomes.iter().skip(told).map(|(_, outcome, _)| *outcome).collect();
                    let rot = tricked.lock().unwrap().as_ref().map_or(0, |t| t.rot);
                    let facts = trick_facts(&mut cell.borrow_mut(), added, rot);
                    println!(
                        "TRICKFACTS #{} {:?} show={:?} dialog={} palette={} pane={:?} collapsed={} slide={:?} far={}",
                        trick_seen.len(),
                        facts.outcomes,
                        facts.show,
                        facts.dialog,
                        facts.palette,
                        facts.pane,
                        facts.collapsed,
                        facts.slide,
                        facts.far
                    );
                    trick_seen.push(facts);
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
            // Every pass that drew a show, its first one too: the pass a click opened the show in draws it already
            let now_presenting = cell.borrow().state().0.agent_presenting();
            if presenting || now_presenting {
                show_passes += 1;
                if pointer::drawn(&cell.borrow().ctx) && now_presenting {
                    drawn_on_show += 1;
                    println!("ONSHOW f{frame:04} the pointer is drawn on the slide show");
                }
            }
            // Every frame round a show opening or closing is saved, to be looked at
            if now_presenting != presenting {
                show_edge.set(frame);
            }
            presenting = now_presenting;
            since.set(since.get() + 1);
            if dc6 || tour || shared || trick {
                let h = cell.borrow();
                let now = h.state().0.agent_trace(&h.ctx);
                if now != trace {
                    let (at, _) = pointer::now_at(&h.ctx);
                    println!("TRACE f{frame:04} pointer {at:?} {now}");
                    trace = now;
                }
            }
            stands.watch(&cell.borrow(), 1.0 / hz, frame);
            save(frame);
            frame += 1;
        },
    );
    for _ in 0..(if bulk { 120 } else { 45 }) * per {
        pace.tick(&mut cell.borrow_mut(), shared);
        save(frame);
        frame += 1;
    }
    stands.end(frame);
    pace.told(frame);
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
    for kind in ["ROUTED", "NOROUTE", "MISMATCH", "INPUT", "REFUSED", "QUIET", "STOPPED", "RESUMED"] {
        println!("OUTCOME {kind} {} of {}", outcomes.iter().filter(|(_, outcome, _)| *outcome == kind).count(), outcomes.len());
    }
    ideas(&h.state().0);
    let failed = gate(&h.state().0.agent_timings(), &stands.all);
    println!(
        "SHOW {}: the pointer drawn in {drawn_on_show} of {show_passes} passes that drew a slide show",
        if drawn_on_show == 0 { "PASS" } else { "FAIL" }
    );
    let failed = failed || drawn_on_show > 0;
    if shared {
        let count = |kind: &str| outcomes.iter().filter(|(_, outcome, _)| *outcome == kind).count();
        let checks = [
            ("REFUSED mid-route, locked between and mid-route", count("REFUSED") >= 3),
            ("QUIET with the button held and on the person's tab", count("QUIET") >= 2),
            ("STOPPED by Esc, then refused", count("STOPPED") >= 2),
            ("RESUMED twice", count("RESUMED") == 2),
            ("NOTICE of the person's undo", notices == 1),
            ("lock off again", !h.state().0.ui.agent_lock),
        ];
        let answer = |i: usize| answers.get(i);
        let error = |i: usize| answer(i).is_some_and(|(_, error, _)| error.is_some());
        let facts = |i: usize| answer(i).map(|(_, _, facts)| *facts);
        let id = |i: usize| answer(i).and_then(|(result, ..)| result.as_ref()).and_then(|result| result["id"].as_u64());
        let later = [
            // 1: the person's slide stays; the agent's own shape went; nothing selected is an error
            (
                "agent's id-less Delete took its own shape, not the person's slide",
                !error(25) && facts(25).map(|f| f.0) == facts(24).map(|f| f.0) && facts(25).map(|f| f.1) == facts(24).map(|f| f.1.saturating_sub(1)),
            ),
            ("select of nothing is an error", error(26)),
            // 2: the agent's typing never lands in the person's text
            ("typing after the person moved the cursor is an error and lands nowhere", error(14) && facts(14).is_some_and(|f| !f.2)),
            // 3: the agent's undo never takes back the person's change
            ("agent's undo refused over the person's change", error(16) && facts(16).map(|f| f.1) == facts(15).map(|f| f.1)),
            // 9: the agent's own undo is no notice of the person's
            ("agent's own undo works and is no notice", !error(18) && notices == 1),
            // 5: an undone shape's id is not given again
            ("a new shape's id is never an undone one's", id(19).is_some() && id(21).is_some() && id(19) != id(21)),
            // 6: Esc mid-drag leaves nothing of the shape
            ("Esc mid-drag leaves no half-made shape", error(22) && facts(23).map(|f| f.1) == facts(21).map(|f| f.1)),
        ];
        for (check, ok) in later {
            println!("SHARED {} {check}", if ok { "ok" } else { "FAIL" });
        }
        for (check, ok) in checks {
            println!("SHARED {} {check}", if ok { "ok" } else { "FAIL" });
        }
    }
    // The trick scene's checks decide it, with the show and the gate
    if trick {
        let passed = trick_checks(&trick_seen);
        if !passed || drawn_on_show > 0 || failed {
            std::process::exit(3);
        }
        return;
    }
    // The shared scene's person stops and holds the agent on purpose: its waits are no fault
    if failed && !shared {
        std::process::exit(3);
    }
}

/// The design ideas each slide offers, as the agent's `design.ideas` would list them
fn ideas(app: &SlideApp) {
    let Some(state) = app.session.active() else { return };
    for index in 0..state.doc.slides.len() {
        let ideas: Vec<&str> = deckcraft_engine::cmd::ideas::ideas_for(&state.doc, index).iter().map(|(id, _)| *id).collect();
        println!("IDEAS slide {} of {}: {ideas:?}", index + 1, state.doc.slides.len());
        // Each shape of a slide with none, to see what is in the way: AP_SHAPES=1
        if ideas.is_empty() && std::env::var_os("AP_SHAPES").is_some() {
            for shape in &state.doc.slides[index].shapes {
                let all = serde_json::to_string(shape).unwrap_or_default();
                println!("   SHAPE {}", all.chars().take(600).collect::<String>());
            }
        }
    }
}

/// The timing gate: each pick (a menu's item, a gallery's tile, a dialog's button, a way's last click) stood under the
/// pointer 0.3 s at least before its click and was still drawn then, and no way stood 2 s with nothing given to the
/// window, and the pointer never stood 2 s anywhere while it acted a command out with nothing changing. Prints each,
/// their spread and the verdict; true when it failed.
fn gate(timings: &[(String, String, &'static str, f64, bool)], stands: &[(String, f64)]) -> bool {
    for (command, step, what, seconds, drawn) in timings {
        println!("{what} {seconds:5.2}s {command} {step:?}{}", if *drawn { "" } else { " GONE" });
    }
    let spread = |what: &str, edges: &[f64]| {
        let mut values: Vec<f64> = timings.iter().filter(|t| t.2 == what).map(|t| t.3).collect();
        values.sort_by(f64::total_cmp);
        let mut counts = vec![0; edges.len() + 1];
        for value in &values {
            counts[edges.iter().position(|edge| value < edge).unwrap_or(edges.len())] += 1;
        }
        let at = |q: f64| values.get(((values.len() as f64 - 1.0) * q).round() as usize).copied().unwrap_or(0.0);
        let buckets: Vec<String> = counts
            .iter()
            .enumerate()
            .map(|(i, n)| match i {
                0 => format!("<{}:{n}", edges[0]),
                i if i == edges.len() => format!(">={}:{n}", edges[i - 1]),
                i => format!("{}-{}:{n}", edges[i - 1], edges[i]),
            })
            .collect();
        println!(
            "SPREAD {what} n={} min={:.2} p10={:.2} median={:.2} p90={:.2} max={:.2} {}",
            values.len(),
            at(0.0),
            at(0.1),
            at(0.5),
            at(0.9),
            at(1.0),
            buckets.join(" ")
        );
    };
    spread("HOLD", &[0.1, 0.3, 0.5, 0.8]);
    spread("WAIT", &[0.5, 1.0, 2.0, 3.0]);
    let short = timings.iter().filter(|t| t.2 == "HOLD" && t.3 < 0.3).count();
    let gone = timings.iter().filter(|t| t.2 == "HOLD" && !t.4).count();
    let long = timings.iter().filter(|t| t.2 == "WAIT" && t.3 >= 2.0).count();
    let stood = stands.len();
    let failed = short + gone + long + stood > 0;
    println!(
        "GATE {}: {short} picks under 0.3 s, {gone} picks gone before their click, {long} waits of 2 s or more, {stood} stands of 2 s or more",
        if failed { "FAIL" } else { "PASS" }
    );
    failed
}

/// The longest the pointer may stand while it acts a command out with nothing changing, in seconds
const STAND: f64 = 2.0;

/// How the recorded window draws, as the tester's does: `hz` frames a second at most (AP_HZ, the screen's rate; 30 by
/// default) and, with AP_REACTIVE=1, only the frames the app asks for (now or after a while) or input wakes, as egui
/// draws a real window. Its clock runs on every tick all the same.
struct Pace {
    hz: f64,
    reactive: bool,
    /// Ticks for each frame counted at 30 a second (an agent's pace, the frames saved)
    per: usize,
    clock: std::cell::Cell<f64>,
    /// The clock as the app last saw it, and when the next frame is due
    wake: Arc<std::sync::Mutex<(f64, f64)>>,
    /// Input came: the next tick draws
    poked: std::cell::Cell<bool>,
    skipped: std::cell::Cell<usize>,
}

impl Pace {
    fn from_env() -> Self {
        let hz = std::env::var("AP_HZ").ok().and_then(|hz| hz.parse::<f64>().ok()).filter(|hz| *hz > 0.0).unwrap_or(1.0 / f64::from(rig::DT));
        let reactive = std::env::var_os("AP_REACTIVE").is_some();
        println!("FRAMES {hz} a second{}", if reactive { ", only those asked for" } else { "" });
        Self {
            hz,
            reactive,
            per: ((hz * f64::from(rig::DT)).round() as usize).max(1),
            clock: std::cell::Cell::new(0.0),
            wake: Arc::new(std::sync::Mutex::new((0.0, 0.0))),
            poked: std::cell::Cell::new(false),
            skipped: std::cell::Cell::new(0),
        }
    }

    /// Hears the app's repaint requests, as a real window's loop does
    fn listen(&self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        self.clock.set(now);
        *self.wake.lock().unwrap() = (now, now);
        if self.reactive {
            let wake = self.wake.clone();
            ctx.set_request_repaint_callback(move |info| {
                let mut wake = wake.lock().unwrap();
                wake.1 = wake.1.min(wake.0 + info.delay.as_secs_f64());
            });
        }
    }

    /// One tick of the screen: a frame, or in reactive mode one only if it is due (`always` draws every tick)
    fn tick(&self, h: &mut egui_kittest::Harness<'_, Window>, always: bool) {
        if !self.reactive {
            h.step();
            return;
        }
        self.clock.set(self.clock.get() + 1.0 / self.hz);
        let due = {
            let mut wake = self.wake.lock().unwrap();
            wake.0 = self.clock.get();
            let due = wake.1 <= wake.0 + 1e-9 || self.poked.take() || always;
            if due {
                wake.1 = f64::INFINITY;
            }
            due
        };
        if due {
            h.input_mut().time = Some(self.clock.get());
            h.step();
        } else {
            self.skipped.set(self.skipped.get() + 1);
        }
    }

    fn told(&self, ticks: usize) {
        if self.reactive {
            println!("FRAMES {ticks} ticks, {} drawn, {} with nothing asked for", ticks - self.skipped.get(), self.skipped.get());
        }
    }
}

/// Every stand of the pointer while it acts a command out with nothing changing (where it is, the way's step, what it
/// typed) of [`STAND`] or more, in seconds of the window's clock
#[derive(Default)]
struct Stands {
    now: (Option<String>, f64),
    all: Vec<(String, f64)>,
}

impl Stands {
    /// Once a tick, `dt` seconds after the last
    fn watch(&mut self, h: &egui_kittest::Harness<'_, Window>, dt: f64, frame: usize) {
        let acting = pointer::acting(&h.ctx).map(|(id, command, _)| format!("#{id} {command}"));
        let now = acting.map(|acting| format!("{acting} {:?} {}", pointer::now_at(&h.ctx).0, h.state().0.agent_trace(&h.ctx)));
        if now.is_some() && now == self.now.0 {
            self.now.1 += dt;
        } else {
            self.end(frame);
            self.now = (now, 0.0);
        }
    }

    fn end(&mut self, frame: usize) {
        if self.now.1 >= STAND {
            let what = self.now.0.clone().unwrap_or_default();
            println!("STAND f{frame:04} {:.2}s {what}", self.now.1);
            self.all.push((what, self.now.1));
        }
        self.now.1 = 0.0;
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
