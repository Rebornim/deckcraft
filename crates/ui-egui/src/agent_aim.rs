//! Where an agent's command works in this window, for the suite's agent pointer ([`craft::automation::pointer`]).
//!
//! The pointer does what a person would: the ribbon tab, the button, then the work on the slide. Shapes are moved,
//! sized and turned by their own handles, text is typed at its caret, and a cell is typed in where it is drawn.
//! A command that names many shapes or slides boxes them first, and they are selected as the box takes them in; then
//! the button is clicked once.

use craft::automation::pointer::{Keys, Stop, Work, aim, boxing, note, noted};
use craft::behavior::kurbo;
use craft::ui::runtime::windows::WindowHost;
use deckcraft_engine::TextSel;
use deckcraft_geom::Xfrm;
use deckcraft_model::{ShapeId, ShapeKind};
use egui::{Context, Id, Pos2, Rect, Vec2, ViewportId, vec2};
use serde_json::{Value, json};

use crate::SlideApp;

/// Command groups that work on the selected shapes when they name none
const ON_SELECTION: [&str; 9] = ["shape", "format", "text", "arrange", "align", "font", "paragraph", "animation", "table"];

/// Commands a person does on the slide itself, with no button: the pointer goes straight to the work
const DIRECT: &[&str] = &[
    "arrange.nudge",
    "chart.options",
    "comment.add",
    "edit.delete",
    "edit.deselect",
    "edit.select",
    "shape.move",
    "shape.resize",
    "shape.rotate",
    "shape.setBounds",
    "slide.duplicate",
    "slide.selectSlides",
    "slide.go",
    "slide.move",
    "slide.notes",
    "text.edit",
    "text.exit",
    "text.insert",
    "text.select",
    "text.selectAll",
    "text.set",
];

/// Commands that only select: nothing changes when they run
const SELECTING: [&str; 5] = ["edit.select", "edit.deselect", "edit.selectAll", "slide.selectSlides", "slide.go"];

/// How far the rotate knob sits off the middle of a shape's top side on the screen: the selection box draws it
/// three handles out (`STEM_IN_HANDLES` × `size.handle.md` in craft-draw's transform box; 8 px in every theme).
const ROTATE_STEM: f32 = 24.0;

/// What the window does for the pointer this frame: the ribbon tab to open, and a selection to make.
#[derive(Default)]
pub(crate) struct Aimed {
    /// The tab that holds the command's button, when another shows.
    pub(crate) tab: Option<&'static str>,
    /// The command that selects what the pointer's box has taken in so far.
    pub(crate) select: Option<(&'static str, Value)>,
}

/// Tells the agent pointer where the command it shows works now.
pub(crate) fn point(app: &SlideApp, ctx: &Context) -> Aimed {
    let mut open = None;
    let mut select = None;
    aim(ctx, |command, params, ran| {
        let accent = crate::theme::Tokens::get(ctx).accent;
        let mut work = Work {
            accent: Some(accent),
            canvas: app.canvas_rect(),
            label: caption(command, params),
            keys: keys(command).map(Keys::new),
            ..Work::default()
        };
        let opened = Id::unique("agent pointer opened tab");
        if ran {
            ctx.data_mut(|data| data.remove::<(String, String)>(opened));
            let shapes = changed_shapes(app, command, params);
            work.outlines = shapes.iter().filter_map(|id| outline(app, *id)).collect();
            work.changed = changed(app, ctx, command, params, &shapes);
            // A new thing, even one made of many shapes, is one thing: the pointer goes to it
            if command == "shape.insert" || command.starts_with("insert.") {
                let whole = work.changed.iter().fold(Rect::NOTHING, |all, rect| all.union(*rect));
                work.changed = whole.is_positive().then_some(whole).into_iter().collect();
            }
            // The pointer ends where the hand would be: on the caret, the cell, the handle it dragged, the pane
            if let Some(at) = ends_at(app, ctx, command, params) {
                work.changed = vec![Rect::from_center_size(at, Vec2::splat(2.0))];
            } else if matches!(command, "text.exit" | "show.end" | "show.cancel") {
                work.changed.clear();
            }
            return Some(work);
        }
        // The tab that holds its button, the button, then where the work lands: the box of a new shape is dragged out.
        // The tab opens at once, so its stop is kept for the whole show: the stops must not change on the way.
        let button = button(app, command, params);
        let kept = ctx.data(|data| data.get_temp::<(String, String)>(opened)).filter(|(of, _)| of == command).map(|(_, tab)| tab);
        let tab = kept.or_else(|| {
            let tab = button.as_ref().and_then(|_| tab_of(app, command, params))?;
            if app.ui.tab == tab || app.show.is_some() {
                return None;
            }
            open = Some(tab);
            ctx.data_mut(|data| data.insert_temp(opened, (command.to_owned(), tab.to_owned())));
            Some(tab.to_owned())
        });
        let mut stops = Vec::new();
        // Grouping picks each of its shapes in turn, then presses Group
        if command == "arrange.group" {
            stops.extend(aimed(app, command, params).iter().take(8).filter_map(|id| shape(app, *id)).map(|rect| Stop::Click(rect.center())));
        }
        // Many things at once: a box round them, which selects them as it goes, then the button once
        let many = many(app, command, params);
        if let Some(many) = &many
            && let Some((stop, whole)) = round(app, ctx, many)
        {
            select = boxed(app, ctx, many, whole, boxing(ctx));
            stops.push(stop);
        }
        if command == "view.tab" {
            // The tab is the command's own button, even when it already shows
            stops.extend(params.get("tab").and_then(Value::as_str).map(|tab| Stop::Control(tab.to_owned())));
        }
        stops.extend(tab.map(Stop::Control));
        stops.extend(button.map(Stop::Control));
        if many.is_none() {
            stops.extend(target(app, ctx, command, params));
        }
        // No stops: the pointer finds the command's own button by its name
        work.stops = stops;
        // A shape dragged by its middle: its outline, for the pointer to carry along
        if matches!(command, "shape.move" | "arrange.nudge") {
            work.outlines = aimed(app, command, params).first().and_then(|id| outline(app, *id)).into_iter().collect();
        }
        Some(work)
    });
    Aimed { tab: open, select }
}

/// The things a command names many of: the pointer boxes them before it clicks the command's button once
enum Many {
    Shapes(Vec<ShapeId>),
    Slides(Vec<usize>),
}

fn many(app: &SlideApp, command: &str, params: &Value) -> Option<Many> {
    if app.show.is_some() {
        return None;
    }
    if command == "slide.selectSlides" {
        let indices = slides_named(app, params);
        return (indices.len() > 1).then_some(Many::Slides(indices));
    }
    // Moving, sizing and turning are done on a shape's own handles, text at its caret
    let by_hand = ["shape.move", "shape.resize", "shape.rotate", "shape.setBounds", "shape.sizePosition", "arrange.nudge", "arrange.group"];
    if by_hand.contains(&command) || command.starts_with("text.") {
        return None;
    }
    let ids = named(params);
    (ids.len() > 1).then_some(Many::Shapes(ids))
}

/// The slides `slide.selectSlides` names, by place
fn slides_named(app: &SlideApp, params: &Value) -> Vec<usize> {
    let Some(state) = app.session.active() else { return Vec::new() };
    let list = |key: &str| params.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
    let by_id = list("ids").filter_map(|id| u32::try_from(id).ok()).filter_map(|id| state.doc.slides.iter().position(|slide| slide.id.0 == id));
    let mut indices: Vec<usize> = list("indices").map(|index| index as usize).chain(by_id).filter(|index| *index < state.doc.slides.len()).collect();
    indices.dedup();
    indices
}

/// Where each of the things is on screen, those that are shown
fn rects_of(app: &SlideApp, ctx: &Context, many: &Many) -> Vec<Rect> {
    match many {
        Many::Shapes(ids) => ids.iter().filter_map(|id| shape(app, *id)).collect(),
        Many::Slides(indices) => indices.iter().filter_map(|index| thumb(app, ctx, Some(*index))).collect(),
    }
}

/// The box round the things, on what they sit on (the slide, or the window for thumbnails), and the box itself
fn round(app: &SlideApp, ctx: &Context, many: &Many) -> Option<(Stop, Rect)> {
    let all = rects_of(app, ctx, many).into_iter().fold(Rect::NOTHING, Rect::union);
    if !(all.is_finite() && all.is_positive()) {
        return None;
    }
    let (grow, surface) = match many {
        Many::Shapes(_) => (18.0, app.slide_rect().filter(|slide| slide.contains_rect(all)).or_else(|| app.canvas_rect())),
        Many::Slides(_) => (8.0, None),
    };
    let surface = surface.unwrap_or_else(|| ctx.content_rect()).shrink(3.0);
    let whole = all.expand(grow).intersect(surface);
    whole.is_positive().then_some((Stop::Box(whole.left_top(), whole.right_bottom()), whole))
}

/// The selection the box has made so far: a thing is taken in once the box's corner passes its far corner (or the
/// box's end, for one the box cannot reach)
fn boxed(app: &SlideApp, ctx: &Context, many: &Many, whole: Rect, drawn: Option<Rect>) -> Option<(&'static str, Value)> {
    let drawn = drawn?;
    let state = app.session.active()?;
    let reached = |rect: Rect| drawn.right() >= rect.right().min(whole.right()) - 0.5 && drawn.bottom() >= rect.bottom().min(whole.bottom()) - 0.5;
    match many {
        Many::Shapes(ids) => {
            let mut caught: Vec<ShapeId> = ids.iter().copied().filter(|id| shape(app, *id).is_some_and(reached)).collect();
            let mut now = state.selection.shapes.clone();
            caught.sort_by_key(|id| id.0);
            now.sort_by_key(|id| id.0);
            if caught == now {
                return None;
            }
            if caught.is_empty() {
                return Some(("edit.deselect", json!({})));
            }
            Some(("edit.select", json!({"ids": caught.iter().map(|id| id.0).collect::<Vec<_>>()})))
        }
        Many::Slides(indices) => {
            let caught: Vec<usize> = indices.iter().copied().filter(|index| thumb(app, ctx, Some(*index)).is_some_and(reached)).collect();
            let mut now: Vec<usize> = state.selection.slides.iter().filter_map(|id| state.doc.slide_index(*id)).collect();
            now.sort_unstable();
            let mut sorted = caught.clone();
            sorted.sort_unstable();
            // A slide stays selected until the box takes one in
            (!caught.is_empty() && sorted != now).then(|| ("slide.selectSlides", json!({"indices": caught})))
        }
    }
}

/// The name of the control a person clicks for a command, as the window names it; none for work done on the slide
fn button(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    if DIRECT.contains(&command) || command == "view.tab" || app.show.is_some() {
        return None;
    }
    // Position, size and rotation given as values are dragged on the slide; with none the command opens its dialog
    if command == "shape.sizePosition" && ["x", "y", "w", "h", "rot"].iter().any(|key| params.get(*key).is_some()) {
        return None;
    }
    let formatting = tab_open(app, "Shape Format");
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let named = match command {
        "file.new" => "File",
        "slide.new" => "New Slide",
        "shape.insert" => "Shapes",
        "insert.textBox" => "Text Box",
        "insert.table" => "Table",
        "insert.chart" => "Chart",
        "insert.icon" => "Icons",
        "insert.smartArt" => "Diagram",
        "format.size" => "Font size",
        "shape.line" => "Shape Outline",
        "shape.effects" => "Shape Effects",
        "format.color" => "Font Color",
        "view.fit" => "Fit slide to current window",
        "show.start" | "show.fromStart" => "Play from Start",
        "show.fromCurrent" => "Play from Current Slide",
        "view.pane" => match text("pane") {
            Some("selection") => "Selection Pane",
            _ => return None,
        },
        "format.align" => match text("align") {
            Some("left") => "Align Left",
            Some("center") => "Center",
            Some("right") => "Align Right",
            Some("justify") => "Justify",
            _ => return Some(String::new()),
        },
        "arrange.align"
        | "arrange.bringForward"
        | "arrange.bringToFront"
        | "arrange.sendBackward"
        | "arrange.sendToBack"
        | "arrange.group"
        | "arrange.ungroup"
        | "arrange.rotateRight"
        | "arrange.rotateLeft"
        | "arrange.flipHorizontal"
        | "arrange.flipVertical"
            if !formatting =>
        {
            "Arrange"
        }
        "arrange.align" => "Align",
        "arrange.bringForward" => "Bring Forward",
        // The other orders are in the menu of the split button beside them
        "arrange.bringToFront" => "Bring Forward options",
        "arrange.sendBackward" => "Send Backward",
        "arrange.sendToBack" => "Send Backward options",
        "arrange.group" => "Group",
        "arrange.ungroup" => "Group options",
        "arrange.rotateRight" => "Rotate",
        "arrange.rotateLeft" | "arrange.flipHorizontal" | "arrange.flipVertical" => "Rotate options",
        "transition.set" => return text("kind").and_then(transition).map(str::to_owned),
        "animation.set" | "animation.add" => return text("effect").and_then(animation).map(str::to_owned),
        "design.theme" => return text("name").map(str::to_owned),
        "design.variant" => return params.get("index").and_then(Value::as_u64).and_then(|index| variant(app, index)),
        "table.style" => return text("style").and_then(table_style),
        // The ribbon names its other buttons as the commands are named: the pointer finds the button by the command's
        // name, which the caption starts with
        _ => return Some(String::new()),
    };
    Some(named.to_owned())
}

/// A command's own name, as the app's command list gives it
fn label(command: &str) -> Option<&'static str> {
    deckcraft_engine::find_command(command)
        .map(|spec| spec.label)
        .or_else(|| crate::app::catalog::UI_COMMANDS.iter().find(|row| row.id == command).map(|row| row.label))
}

/// The ribbon tab that holds a command's button: a tab that comes and goes with the selection only while it shows
fn tab_of(app: &SlideApp, command: &str, params: &Value) -> Option<&'static str> {
    let contextual = match command {
        "table.style" => Some("Table Design"),
        "view.pane" if params.get("pane").and_then(Value::as_str) == Some("selection") => Some("Shape Format"),
        _ if command.starts_with("arrange.") => Some("Shape Format"),
        _ => None,
    };
    if let Some(tab) = contextual {
        // Without its tab the button is the Home tab's Arrange menu
        return if tab_open(app, tab) { Some(tab) } else { (tab == "Shape Format").then_some("Home") };
    }
    TAB_OF.binary_search_by(|(id, _)| id.cmp(&command)).ok().map(|at| TAB_OF[at].1)
}

/// Whether the ribbon shows the tab `tab` that comes with the selection: as `ribbon::contextual` decides
fn tab_open(app: &SlideApp, tab: &str) -> bool {
    let Some(state) = app.session.active() else { return false };
    let shapes = state.selected_shapes();
    match tab {
        "Shape Format" => {
            state.selection.text.is_some()
                || shapes.iter().any(|shape| matches!(shape.kind, ShapeKind::Shape | ShapeKind::Group { .. } | ShapeKind::Connector { .. }))
        }
        "Table Design" => {
            shapes.iter().any(|shape| matches!(shape.kind, ShapeKind::Table(_)))
                || state.selection.text.as_ref().is_some_and(|text| text.cell.is_some())
        }
        _ => false,
    }
}

fn transition(kind: &str) -> Option<&'static str> {
    deckcraft_model::anim::TRANSITIONS.iter().find(|row| row.0 == kind).map(|row| row.1)
}

fn animation(effect: &str) -> Option<&'static str> {
    deckcraft_model::anim::ANIMATIONS.iter().find(|row| row.0 == effect).map(|row| row.1)
}

fn table_style(style: &str) -> Option<String> {
    deckcraft_model::table::table_styles().into_iter().find(|(id, _)| id == style).map(|(_, label)| label)
}

/// The name of the current theme's colour variant `index`, as the Design tab's gallery shows it
fn variant(app: &SlideApp, index: u64) -> Option<String> {
    let state = app.session.active()?;
    let theme = &state.doc.masters.first()?.theme;
    let index = usize::try_from(index).ok()?;
    deckcraft_model::theme::theme_variants(theme).into_iter().nth(index).map(|colors| colors.name)
}

/// What the pointer's tag says the command does, with its values: `Font size 32`, `Rotate 15°`, `Transition: Push`
fn caption(command: &str, params: &Value) -> Option<String> {
    let group = command.split('.').next().unwrap_or(command);
    let said = match group {
        "shape" | "format" | "arrange" => shape_caption(command, params),
        "view" | "show" | "edit" | "text" | "file" => view_caption(command, params),
        _ => insert_caption(command, params),
    };
    said.or_else(|| label(command).map(sentence))
}

fn number(params: &Value, key: &str) -> Option<f64> {
    params.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn shape_caption(command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    Some(match command {
        "shape.insert" => format!("Insert {}", text("preset").and_then(preset).map_or_else(|| "shape".to_owned(), str::to_lowercase)),
        "shape.rotate" => match (number(params, "deg"), number(params, "by")) {
            (Some(deg), _) => format!("Rotate to {}°", amount(deg)),
            (None, Some(by)) => format!("Rotate {}°", amount(by)),
            _ => return None,
        },
        "shape.resize" => match (number(params, "w"), number(params, "h")) {
            (Some(w), Some(h)) => format!("Size {} × {} pt", amount(w), amount(h)),
            (Some(w), None) => format!("Width {} pt", amount(w)),
            (None, Some(h)) => format!("Height {} pt", amount(h)),
            _ => return None,
        },
        "shape.line" => format!("Outline {} pt", amount(number(params, "width")?)),
        "shape.effects" => effect(params),
        "format.size" => format!("Font size {}", amount(number(params, "size")?)),
        "arrange.align" => format!("Align {}", text("edge")?),
        "format.align" => format!("Align {}", text("align")?),
        _ => return None,
    })
}

fn view_caption(command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    Some(match command {
        "file.new" => "New presentation".to_owned(),
        "view.tab" => format!("{} tab", text("tab")?),
        "view.zoom" => format!("Zoom {}%", amount(number(params, "percent")?)),
        "view.gridlines" | "view.ruler" | "view.guides" => {
            let on = params.get("on").and_then(Value::as_bool).map_or("", |on| if on { " on" } else { " off" });
            format!("{}{on}", sentence(label(command)?))
        }
        "view.pane" => text("pane").map_or_else(|| "Close pane".to_owned(), |pane| format!("{} pane", sentence(&words(pane)))),
        "text.insert" | "text.set" => format!("Type “{}”", clip(text("text")?)),
        // The keys a person would press show beside the pointer
        "edit.delete" => "Delete".to_owned(),
        "text.exit" => "Stop editing".to_owned(),
        "show.end" | "show.cancel" => "End show".to_owned(),
        "show.next" => "Next slide".to_owned(),
        "show.previous" => "Previous slide".to_owned(),
        _ => return None,
    })
}

/// The key a person presses for a command, shown beside the pointer
fn keys(command: &str) -> Option<&'static str> {
    Some(match command {
        "edit.delete" => "Del",
        "text.exit" | "show.end" | "show.cancel" => "Esc",
        _ => return None,
    })
}

/// A click where the work is, or the pointer stays put when it is not on screen: never another place instead
fn found(at: Option<Pos2>, what: &str) -> Vec<Stop> {
    vec![at.map_or_else(|| Stop::Missing(what.to_owned()), Stop::Click)]
}

fn insert_caption(command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    let kind = |key: &str, plain: &str, with: &str| text(key).map_or_else(|| plain.to_owned(), |kind| format!("{with}: {}", words(kind)));
    Some(match command {
        "slide.new" => kind("layout", "New slide", "New slide"),
        "slide.go" => format!("Go to slide {}", index("index")? + 1),
        "transition.set" => format!("Transition: {}", text("kind").and_then(transition)?),
        "animation.set" | "animation.add" => format!("Animation: {}", text("effect").and_then(animation)?),
        "design.theme" => format!("Theme: {}", text("name")?),
        "design.variant" => format!("Variant {}", index("index")? + 1),
        "table.style" => format!("Table style: {}", text("style").and_then(table_style)?),
        "insert.table" => format!("Table {} × {}", index("rows")?, index("cols")?),
        "insert.chart" => kind("type", "Chart", "Chart"),
        "insert.smartArt" => kind("kind", "Diagram", "Diagram"),
        "insert.icon" => kind("name", "Icon", "Icon"),
        "chart.options" if params.get("title").is_some() => {
            text("title").map_or_else(|| "No chart title".to_owned(), |title| format!("Chart title “{}”", clip(title)))
        }
        _ => return None,
    })
}

fn effect(params: &Value) -> String {
    let named = |key: &str| params.get(key).is_some_and(|v| !v.is_null() && v.as_str() != Some("none"));
    if named("shadow") {
        "Shadow".to_owned()
    } else if named("glow") {
        "Glow".to_owned()
    } else if named("softEdges") {
        "Soft edges".to_owned()
    } else {
        "Shape effects".to_owned()
    }
}

/// The name of a preset shape, as the Shapes gallery shows it
fn preset(name: &str) -> Option<&'static str> {
    deckcraft_geom::preset::CATALOG.iter().find(|preset| preset.name == name).map(|preset| preset.label)
}

/// `titleAndContent` as `title and content`
fn words(id: &str) -> String {
    let mut out = String::new();
    for c in id.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out.replace(['-', '_'], " ")
}

/// `Bring to Front` as `Bring to front`
fn sentence(label: &str) -> String {
    let label = label.trim_end_matches(['…', '.']);
    let mut out = String::new();
    for (i, word) in label.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
            out.push_str(&word.to_lowercase());
        } else {
            let mut chars = word.chars();
            out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
            out.push_str(chars.as_str());
        }
    }
    out
}

fn amount(value: f64) -> String {
    if (value - value.round()).abs() < 0.05 { format!("{}", value.round()) } else { format!("{value:.1}") }
}

fn clip(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(28).collect();
    if out.chars().count() < text.chars().count() {
        out.push('…');
    }
    out
}

/// Where a command works, after its button
fn target(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Vec<Stop> {
    let group = command.split('.').next().unwrap_or(command);
    // A slide show fills the screen: a click on it moves the show on; a key is pressed where the pointer is
    if app.show.is_some() {
        let centre = ctx.content_rect().center();
        return vec![match command {
            "show.next" | "show.previous" => Stop::Click(centre),
            _ => Stop::Stay,
        }];
    }
    if command == "view.pane" && params.get("pane").is_some_and(Value::is_null) {
        return found(pane_close(ctx), "the pane's Close button");
    }
    if group == "show" || group == "view" || command == "file.new" {
        return Vec::new();
    }
    if let Some(stops) = on_slide(app, command, params) {
        return stops;
    }
    if group == "text" || (matches!(group, "format" | "font" | "paragraph") && editing(app)) {
        return text_target(app, ctx, command, params);
    }
    if let Some(stop) = new_shape(app, command, params) {
        return vec![stop];
    }
    elsewhere(app, ctx, command, params)
}

/// Where a command that is not done on a shape's handles or its text works: the slide, its thumbnail, the notes, a
/// place on the slide, or the shapes it works on
fn elsewhere(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Vec<Stop> {
    let group = command.split('.').next().unwrap_or(command);
    // A theme changes the whole slide: nothing on it to click
    if matches!(group, "design" | "theme") {
        return Vec::new();
    }
    if command == "slide.notes" {
        return found(notes(ctx).map(|rect| rect.center()), "the speaker notes");
    }
    if command == "slide.new" {
        // The new slide does not exist yet: it lights up once it does
        return Vec::new();
    }
    let index = params.get("index").and_then(Value::as_u64).map(|index| index as usize);
    if group == "transition" {
        // The selected slides take it: a slide is clicked only when the command names another one
        let current = app.session.active().map(|state| state.selection.slide);
        return index
            .filter(|index| Some(*index) != current)
            .and_then(|index| thumb(app, ctx, Some(index)))
            .map(|rect| Stop::Click(rect.center()))
            .into_iter()
            .collect();
    }
    if group == "slide" {
        return found(thumb(app, ctx, index).map(|rect| rect.center()), "the slide's thumbnail");
    }
    if let (Some(x), Some(y)) = (params.get("x").and_then(Value::as_f64), params.get("y").and_then(Value::as_f64)) {
        let at = on_screen(app, x, y, 0.0, 0.0).or_else(|| on_screen(app, x, y, 1.0, 1.0));
        return at.map(|rect| Stop::Click(rect.left_top())).into_iter().collect();
    }
    let shapes = aimed(app, command, params);
    // Grouping picked its shapes before its button
    if command == "arrange.group" {
        return Vec::new();
    }
    // Delete is pressed on the shape it removes, which goes only once the pointer is there
    match shapes.first() {
        Some(id) => found(shape(app, *id).map(|rect| rect.center()), "the shape"),
        None => Vec::new(),
    }
}

/// The shapes a command works on: the ones it names, or the selected ones
fn aimed(app: &SlideApp, command: &str, params: &Value) -> Vec<ShapeId> {
    let group = command.split('.').next().unwrap_or(command);
    let named = named(params);
    let on_selection = ON_SELECTION.contains(&group) || matches!(command, "edit.delete" | "edit.select" | "edit.cut" | "edit.copy" | "chart.options");
    if named.is_empty() && on_selection { selected(app) } else { named }
}

/// A shape moved, sized or turned on the slide: the drag a person makes on its handles. A chart's title is clicked
/// where it is drawn.
fn on_slide(app: &SlideApp, command: &str, params: &Value) -> Option<Vec<Stop>> {
    let id = *aimed(app, command, params).first()?;
    let before = xfrm(app, id)?;
    let number = |key: &str| params.get(key).and_then(Value::as_f64).filter(|v| v.is_finite());
    let stops = match command {
        "shape.move" => {
            let mut after = before;
            after.x = number("x").unwrap_or(before.x) + number("dx").unwrap_or(0.0);
            after.y = number("y").unwrap_or(before.y) + number("dy").unwrap_or(0.0);
            vec![Stop::Drag(vec![grip(app, &before, (0.5, 0.5))?, grip(app, &after, (0.5, 0.5))?])]
        }
        "arrange.nudge" => {
            let mut after = before;
            after.x += number("dx").unwrap_or(0.0);
            after.y += number("dy").unwrap_or(0.0);
            vec![Stop::Drag(vec![grip(app, &before, (0.5, 0.5))?, grip(app, &after, (0.5, 0.5))?])]
        }
        "shape.resize" => vec![resize(app, &before, &resized(before, params)?)?],
        "shape.rotate" => {
            let to = number("deg").or_else(|| number("by").map(|by| before.rot + by))?;
            vec![Stop::Drag(turn(app, &before, to - before.rot)?)]
        }
        "shape.setBounds" | "shape.sizePosition" => bounds(app, before, params)?,
        "chart.options" => vec![Stop::Click(grip(app, &before, (0.5, 0.07))?)],
        _ => return None,
    };
    Some(stops)
}

/// Position, size and rotation set at once: moved by its middle, sized by its corner, then turned by its knob
fn bounds(app: &SlideApp, before: Xfrm, params: &Value) -> Option<Vec<Stop>> {
    let number = |key: &str| params.get(key).and_then(Value::as_f64).filter(|v| v.is_finite());
    let mut moved = before;
    moved.x = number("x").unwrap_or(before.x);
    moved.y = number("y").unwrap_or(before.y);
    let mut sized = moved;
    sized.w = number("w").map_or(before.w, |w| w.max(1.0));
    sized.h = number("h").map_or(before.h, |h| h.max(1.0));
    let mut stops = Vec::new();
    if (moved.x - before.x).abs() > 0.01 || (moved.y - before.y).abs() > 0.01 {
        stops.push(Stop::Drag(vec![grip(app, &before, (0.5, 0.5))?, grip(app, &moved, (0.5, 0.5))?]));
    }
    if let Some(stop) = resize(app, &moved, &sized) {
        stops.push(stop);
    }
    if let Some(rot) = number("rot") {
        stops.extend(turn(app, &sized, rot - before.rot).map(Stop::Drag));
    }
    (!stops.is_empty()).then_some(stops)
}

/// `shape.resize` as the engine does it: the top-left corner stays, or the middle for a turned shape
fn resized(before: Xfrm, params: &Value) -> Option<Xfrm> {
    let w = params.get("w").and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| v.max(0.0));
    let h = params.get("h").and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| v.max(0.0));
    let lock = params.get("lockAspect").and_then(Value::as_bool).unwrap_or(false);
    let ratio = if before.h > 0.0 { before.w / before.h } else { 1.0 };
    let mut after = before;
    match (w, h, lock) {
        (Some(w), _, true) => {
            after.w = w;
            after.h = if ratio > 0.0 { w / ratio } else { before.h };
        }
        (None, Some(h), true) => {
            after.h = h;
            after.w = h * ratio;
        }
        (None, None, _) => return None,
        _ => {
            after.w = w.unwrap_or(before.w);
            after.h = h.unwrap_or(before.h);
        }
    }
    if before.rot.abs() > 0.0 {
        after.x = before.x + (before.w - after.w) / 2.0;
        after.y = before.y + (before.h - after.h) / 2.0;
    }
    Some(after)
}

/// The drag on the handle that takes the box `before` to `after`: the corner when both sides change, else the side
fn resize(app: &SlideApp, before: &Xfrm, after: &Xfrm) -> Option<Stop> {
    let wider = (after.w - before.w).abs() > 0.01;
    let taller = (after.h - before.h).abs() > 0.01;
    let handle = match (wider, taller) {
        (true, true) => (1.0, 1.0),
        (true, false) => (1.0, 0.5),
        (false, true) => (0.5, 1.0),
        (false, false) => return None,
    };
    Some(Stop::Drag(vec![grip(app, before, handle)?, grip(app, after, handle)?]))
}

/// The drag of a shape's rotate knob round its middle, by `by` degrees clockwise
fn turn(app: &SlideApp, x: &Xfrm, by: f64) -> Option<Vec<Pos2>> {
    if by.abs() < 0.01 {
        return None;
    }
    let centre = grip(app, x, (0.5, 0.5))?;
    let top = grip(app, x, (0.5, 0.0))?;
    // The knob stands off the top side's middle, away from the shape's middle, as the selection draws it
    let out = (top - centre).normalized();
    let knob = top + out * ROTATE_STEM;
    let arm = knob - centre;
    let steps = ((by.abs() / 10.0).ceil() as usize).clamp(3, 18);
    let path: Vec<Pos2> = (0..=steps)
        .map(|step| {
            let angle = (by * step as f64 / steps as f64).to_radians() as f32;
            let (sin, cos) = angle.sin_cos();
            centre + vec2(arm.x * cos - arm.y * sin, arm.x * sin + arm.y * cos)
        })
        .collect();
    path.iter().all(|p| p.is_finite()).then_some(path)
}

/// The point `(u, v)` of the box `x` on the screen, where (0, 0) is its top-left corner and (1, 1) the bottom-right,
/// turned and flipped as the shape is
fn grip(app: &SlideApp, x: &Xfrm, (u, v): (f64, f64)) -> Option<Pos2> {
    app.canvas_rect()?;
    let at = app.canvas_view.to_screen(x.affine() * kurbo::Point::new(x.w * u, x.h * v));
    at.is_finite().then_some(at)
}

fn xfrm(app: &SlideApp, id: ShapeId) -> Option<Xfrm> {
    let state = app.session.active()?;
    Some(deckcraft_engine::cmd::xfrm_of(&state.doc, &state.selection, state.shape(id)?))
}

/// A shape's outline on the screen, turned as it is drawn
fn outline(app: &SlideApp, id: ShapeId) -> Option<Vec<Pos2>> {
    let x = xfrm(app, id)?;
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|corner| grip(app, &x, corner));
    let corners: Vec<Pos2> = corners.into_iter().collect::<Option<_>>()?;
    // A line has no area: its box lights up instead
    let area = (corners[1] - corners[0]).length() * (corners[3] - corners[0]).length();
    (area > 4.0).then_some(corners)
}

/// Text work: typing at the caret, a sweep across the text it selects, a cell typed in where it is drawn
fn text_target(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Vec<Stop> {
    let Some(state) = app.session.active() else { return Vec::new() };
    if params.get("notes").and_then(Value::as_bool) == Some(true) {
        return found(notes(ctx).map(|rect| rect.center()), "the speaker notes");
    }
    let current = state.selection.text.as_ref().filter(|text| !text.notes).map(|text| (text.shape, text.cell, text.caret));
    let id = named(params).first().copied().or(current.map(|(id, ..)| id)).or_else(|| state.selection.shapes.first().copied());
    let Some(id) = id else { return vec![Stop::Missing("the text".to_owned())] };
    let cell = cell_param(params).or(current.and_then(|(_, cell, _)| cell));
    let stop = match command {
        "text.set" if cell.is_some() => cell.and_then(|(row, col)| cell_centre(app, id, row, col)).map(Stop::Click),
        "text.edit" => {
            let at = params.get("at").and_then(Value::as_array).and_then(|at| Some((at.first()?.as_u64()? as usize, at.get(1)?.as_u64()? as usize)));
            caret(app, id, cell, at).map(Stop::Click)
        }
        "text.selectAll" => match (caret(app, id, cell, Some((0, 0))), caret(app, id, cell, None)) {
            (Some(start), Some(end)) => Some(Stop::Drag(vec![start, end])),
            (start, end) => start.or(end).map(Stop::Click),
        },
        "text.exit" => shape(app, id).and_then(|rect| off_text(app, rect)).map(Stop::Click),
        // Typing and formatting happen at the caret the text has now
        _ => {
            let now = current.filter(|(on, ..)| *on == id).map(|(_, _, caret)| caret);
            caret(app, id, cell, now).map(if command == "text.insert" { Stop::Hop } else { Stop::Click })
        }
    };
    stop.or_else(|| shape(app, id).map(|rect| Stop::Click(rect.center()))).into_iter().collect()
}

fn editing(app: &SlideApp) -> bool {
    app.session.active().is_some_and(|state| state.selection.text.as_ref().is_some_and(|text| !text.notes))
}

fn cell_param(params: &Value) -> Option<(usize, usize)> {
    let cell = params.get("cell")?.as_array()?;
    Some((cell.first()?.as_u64()? as usize, cell.get(1)?.as_u64()? as usize))
}

/// The middle of the caret at `at` (the end of the text when none) in shape `id`'s text, or in its cell
fn caret(app: &SlideApp, id: ShapeId, cell: Option<(usize, usize)>, at: Option<(usize, usize)>) -> Option<Pos2> {
    let state = app.session.active()?;
    let probe = TextSel { shape: id, cell, ..TextSel::default() };
    let at = at.unwrap_or_else(|| {
        let body = deckcraft_engine::cmd::text::body_of(state, &probe);
        body.map_or((0, 0), |body| (body.paragraphs.len().saturating_sub(1), body.paragraphs.last().map_or(0, |paragraph| paragraph.char_len())))
    });
    let sel = TextSel { anchor: at, caret: at, ..probe };
    let (top, bottom) = deckcraft_engine::cmd::text::caret_line(state, &sel)?;
    let middle = kurbo::Point::new((top.x + bottom.x) / 2.0, (top.y + bottom.y) / 2.0);
    let at = app.canvas_view.to_screen(middle);
    at.is_finite().then_some(at)
}

/// The middle of a table cell as the table draws it
fn cell_centre(app: &SlideApp, id: ShapeId, row: usize, col: usize) -> Option<Pos2> {
    let state = app.session.active()?;
    let frame = deckcraft_engine::cmd::table::table_frame(state, state.shape(id)?)?;
    let cell = frame.cell_rect(row, col)?;
    let at = app.canvas_view.to_screen(frame.affine * cell.center());
    at.is_finite().then_some(at)
}

/// A click on the slide clear of the text box `rect`, below it where the slide has room, else above it
fn off_text(app: &SlideApp, rect: Rect) -> Option<Pos2> {
    let slide = app.slide_rect()?;
    let below = rect.center_bottom() + vec2(0.0, 48.0);
    let above = rect.center_top() - vec2(0.0, 48.0);
    [below, above].into_iter().find(|at| slide.shrink(4.0).contains(*at))
}

/// A new shape: its box dragged out where it lands, at the size the engine gives it when the command names none
fn new_shape(app: &SlideApp, command: &str, params: &Value) -> Option<Stop> {
    if !(command == "shape.insert" || command.starts_with("insert.")) {
        return None;
    }
    // An icon is picked from its sheet and lands where the command puts it: the pointer goes there, pressing nothing
    if command == "insert.icon" {
        return new_box(app, params).map(|rect| Stop::Hop(rect.center()));
    }
    if let Some(rect) = new_box(app, params) {
        return Some(Stop::Box(rect.left_top(), rect.right_bottom()));
    }
    let slide = app.slide_rect()?;
    let size = match command {
        "shape.insert" => Some(vec2(72.0, 72.0)),
        "insert.textBox" => Some(vec2(216.0, 36.0)),
        _ => None,
    };
    Some(match size.and_then(|size| on_screen(app, 0.0, 0.0, f64::from(size.x), f64::from(size.y))) {
        Some(scaled) => {
            let rect = Rect::from_center_size(slide.center(), scaled.size());
            Stop::Box(rect.left_top(), rect.right_bottom())
        }
        None => Stop::Click(slide.center()),
    })
}

/// Where the pointer ends once a command ran, when that is a point and not the middle of what changed: the caret after
/// typing, the cell typed in, the handle a resize dragged, the pane that opened, the show that started
fn ends_at(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Option<Pos2> {
    match command {
        "show.start" | "show.fromStart" | "show.fromCurrent" => app.show.as_ref().map(|_| ctx.content_rect().center()),
        "view.pane" if params.get("pane").is_some_and(Value::is_string) => pane_body(ctx).map(|body| body.center()),
        "shape.resize" | "shape.setBounds" | "shape.sizePosition" => {
            let has = |key: &str| params.get(key).and_then(Value::as_f64).is_some();
            // A size kept in proportion changes both sides: its corner is dragged
            let locked = params.get("lockAspect").and_then(Value::as_bool).unwrap_or(false) && (has("w") || has("h"));
            let handle = match (has("w") || locked, has("h") || locked) {
                (true, true) => (1.0, 1.0),
                (true, false) => (1.0, 0.5),
                (false, true) => (0.5, 1.0),
                (false, false) => return None,
            };
            let id = *aimed(app, command, params).first()?;
            grip(app, &xfrm(app, id)?, handle)
        }
        _ if command.starts_with("text.") && command != "text.exit" => {
            let state = app.session.active()?;
            let text = state.selection.text.as_ref().filter(|text| !text.notes);
            if let Some((row, col)) = cell_param(params) {
                let id = named(params).first().copied().or(text.map(|text| text.shape)).or_else(|| state.selection.shapes.first().copied())?;
                return cell_centre(app, id, row, col);
            }
            let text = text?;
            caret(app, text.shape, text.cell, Some(text.caret))
        }
        _ => None,
    }
}

/// The shapes a command changed, once it ran: the ones it names, or the selected ones
fn changed_shapes(app: &SlideApp, command: &str, params: &Value) -> Vec<ShapeId> {
    let group = command.split('.').next().unwrap_or(command);
    // Selecting changes nothing
    if SELECTING.contains(&command) {
        return Vec::new();
    }
    if app.show.is_some() || matches!(group, "show" | "view" | "slide" | "transition" | "design" | "theme" | "file") || command == "edit.delete" {
        return Vec::new();
    }
    if params.get("x").is_some() && params.get("y").is_some() && command == "comment.add" {
        return Vec::new();
    }
    let named = named(params);
    if named.is_empty() { selected(app) } else { named }
}

/// What a command changed, once it ran: a new or changed slide's thumbnail, the notes, a comment's place, or its shapes
fn changed(app: &SlideApp, ctx: &Context, command: &str, params: &Value, shapes: &[ShapeId]) -> Vec<Rect> {
    let group = command.split('.').next().unwrap_or(command);
    if app.show.is_some() || matches!(group, "show" | "view" | "file") || command == "edit.delete" || SELECTING.contains(&command) {
        return Vec::new();
    }
    if command == "slide.notes" {
        return notes(ctx).into_iter().collect();
    }
    if group == "transition" && params.get("index").is_none() {
        // Every selected slide takes it
        let Some(state) = app.session.active() else { return Vec::new() };
        let mut indices: Vec<usize> = state.selection.slides.iter().filter_map(|id| state.doc.slide_index(*id)).collect();
        if indices.is_empty() {
            indices.push(state.selection.slide);
        }
        return indices.into_iter().filter_map(|index| thumb(app, ctx, Some(index))).collect();
    }
    if matches!(group, "slide" | "transition") {
        let index = params.get("index").and_then(Value::as_u64).map(|index| index as usize);
        return thumb(app, ctx, index).into_iter().collect();
    }
    if matches!(group, "design" | "theme") {
        return app.slide_rect().into_iter().collect();
    }
    if let (Some(x), Some(y)) = (params.get("x").and_then(Value::as_f64), params.get("y").and_then(Value::as_f64))
        && command == "comment.add"
    {
        return on_screen(app, x, y, 1.0, 1.0).map(|rect| rect.expand(10.0)).into_iter().collect();
    }
    shapes.iter().filter_map(|id| shape(app, *id)).collect()
}

/// Notes where the slide thumbnails are drawn, by slide id: one not drawn now is not there for the pointer
pub(crate) fn drawn_thumbs(ctx: &Context, shown: impl Iterator<Item = (u64, Rect)>) {
    for (id, rect) in shown.filter(|(_, rect)| rect.is_positive()) {
        note(ctx, ("thumb", id), rect);
    }
}

/// Notes where the speaker notes box is drawn
pub(crate) fn drawn_notes(ctx: &Context, rect: Rect) {
    note(ctx, "notes", rect);
}

/// Notes where the task pane's body is drawn this frame
pub(crate) fn drawn_pane(ctx: &Context, rect: Rect) {
    note(ctx, "pane", rect);
}

/// The speaker notes box, while it is drawn
fn notes(ctx: &Context) -> Option<Rect> {
    noted(ctx, "notes").filter(|rect| rect.is_positive())
}

/// The task pane's body, while it is open
fn pane_body(ctx: &Context) -> Option<Rect> {
    // The pane's body runs on past the window's bottom: the part on screen
    let body = noted(ctx, "pane")?.intersect(ctx.content_rect());
    body.is_positive().then_some(body)
}

/// The task pane's Close button: the control named Close in the pane's title row, above its body
fn pane_close(ctx: &Context) -> Option<Pos2> {
    let body = pane_body(ctx)?;
    let title = Rect::from_min_max(body.left_top() - Vec2::new(0.0, 48.0), body.right_top() + Vec2::new(0.0, 8.0));
    let host = WindowHost::of(ctx);
    let tree = host.access_tree_view(ViewportId::ROOT)?;
    tree.keys()
        .into_iter()
        .filter(|key| tree.declares_key(*key, craft::ui::runtime::egui::access::Declared::Click))
        .filter_map(|key| Some((tree.name_of(key)?.trim() == "Close", tree.bounds_of(key)?)))
        .find(|(close, rect)| *close && rect.is_finite() && title.contains(rect.center()))
        .map(|(_, rect)| rect.center())
}

/// The thumbnail of slide `index`, or of the current slide
fn thumb(app: &SlideApp, ctx: &Context, index: Option<usize>) -> Option<Rect> {
    let state = app.session.active()?;
    let slide = state.doc.slides.get(index.unwrap_or(state.selection.slide))?;
    noted(ctx, ("thumb", u64::from(slide.id.0)))
}

/// Where the slide shows the box `[x, y, w, h]` in points
fn on_screen(app: &SlideApp, x: f64, y: f64, w: f64, h: f64) -> Option<Rect> {
    app.canvas_rect()?;
    let rect = Rect::from_points(&app.canvas_view.quad(kurbo::Rect::new(x, y, x + w, y + h)));
    (rect.is_finite() && rect.is_positive()).then_some(rect)
}

/// The box a command draws a new shape in
fn new_box(app: &SlideApp, params: &Value) -> Option<Rect> {
    let box_ = params.get("rect")?.as_array()?;
    let at = |i: usize| box_.get(i).and_then(Value::as_f64).filter(|v| v.is_finite());
    on_screen(app, at(0)?, at(1)?, at(2)?.abs(), at(3)?.abs())
}

/// A shape's bounds on the screen
fn shape(app: &SlideApp, id: ShapeId) -> Option<Rect> {
    let x = xfrm(app, id)?;
    on_screen(app, x.x, x.y, x.w, x.h)
}

/// The shapes a command names by `id` or `ids`
fn named(params: &Value) -> Vec<ShapeId> {
    let one = params.get("id").and_then(Value::as_u64).into_iter();
    let many = params.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
    one.chain(many).filter_map(|id| u32::try_from(id).ok()).map(ShapeId).collect()
}

fn selected(app: &SlideApp) -> Vec<ShapeId> {
    app.session.active().map(|state| state.selection.shapes.clone()).unwrap_or_default()
}

/// The ribbon tab that holds each command's button, from the ribbon's own files (`ribbon/*.rs`): the first tab when
/// several hold it. Status bar buttons (fit, the views, zoom in and out) need no tab. Sorted by command.
const TAB_OF: &[(&str, &str)] = &[
    ("animation.add", "Animations"),
    ("animation.options", "Animations"),
    ("animation.painter", "Animations"),
    ("animation.preview", "Animations"),
    ("animation.set", "Animations"),
    ("animation.timing", "Animations"),
    ("comment.delete", "Review"),
    ("comment.next", "Review"),
    ("comment.prev", "Review"),
    ("design.background", "Design"),
    ("design.colors", "Design"),
    ("design.effects", "Design"),
    ("design.fonts", "Design"),
    ("design.slideSize", "Design"),
    ("design.theme", "Design"),
    ("design.variant", "Design"),
    ("draw.inkToShape", "Draw"),
    ("edit.copy", "Home"),
    ("edit.cut", "Home"),
    ("edit.paste", "Home"),
    ("edit.pasteText", "Home"),
    ("font.replace", "Home"),
    ("font.rescan", "Home"),
    ("format.align", "Home"),
    ("format.alignCenter", "Home"),
    ("format.alignLeft", "Home"),
    ("format.alignRight", "Home"),
    ("format.anchor", "Home"),
    ("format.bold", "Home"),
    ("format.bullets", "Home"),
    ("format.case", "Home"),
    ("format.clear", "Home"),
    ("format.color", "Home"),
    ("format.columns", "Home"),
    ("format.direction", "Home"),
    ("format.font", "Home"),
    ("format.fontDialog", "Home"),
    ("format.grow", "Home"),
    ("format.highlight", "Home"),
    ("format.indent", "Home"),
    ("format.italic", "Home"),
    ("format.justify", "Home"),
    ("format.lineSpacing", "Home"),
    ("format.numbering", "Home"),
    ("format.outdent", "Home"),
    ("format.painter", "Home"),
    ("format.painterApply", "Home"),
    ("format.paragraphDialog", "Home"),
    ("format.shrink", "Home"),
    ("format.size", "Home"),
    ("format.spacing", "Home"),
    ("format.strikethrough", "Home"),
    ("format.subscript", "Home"),
    ("format.superscript", "Home"),
    ("format.textOutline", "Shape Format"),
    ("format.textShadow", "Shape Format"),
    ("format.textWarp", "Shape Format"),
    ("format.underline", "Home"),
    ("home.clipboard", "Home"),
    ("home.designer", "Home"),
    ("home.drawing", "Home"),
    ("home.editing", "Home"),
    ("home.font", "Home"),
    ("home.paragraph", "Home"),
    ("home.picture", "Home"),
    ("home.slides", "Home"),
    ("insert.actionButton", "Insert"),
    ("insert.chart", "Insert"),
    ("insert.dateTime", "Insert"),
    ("insert.icon", "Insert"),
    ("insert.photoAlbum", "Insert"),
    ("insert.photoAlbumEdit", "Insert"),
    ("insert.slideNumber", "Insert"),
    ("insert.smartArt", "Insert"),
    ("insert.table", "Insert"),
    ("insert.textBox", "Home"),
    ("insert.wordArt", "Insert"),
    ("insert.zoom", "Insert"),
    ("record.help", "Slide Show"),
    ("record.start", "Slide Show"),
    ("review.accept", "Review"),
    ("review.accessibility", "Review"),
    ("review.comments", "Review"),
    ("review.compare", "Review"),
    ("review.endCompare", "Review"),
    ("review.language", "Review"),
    ("review.proofing", "Review"),
    ("review.thesaurusPane", "Review"),
    ("ribbon.home.fontColor", "Home"),
    ("ribbon.home.highlight", "Home"),
    ("ribbon.home.shapeFill", "Home"),
    ("ribbon.home.shapeOutline", "Home"),
    ("ribbon.shapeFormat.shapeFill", "Shape Format"),
    ("ribbon.shapeFormat.shapeOutline", "Shape Format"),
    ("ribbon.shapeFormat.textFill", "Shape Format"),
    ("ribbon.shapeFormat.textOutline", "Shape Format"),
    ("section.add", "Home"),
    ("section.removeAll", "Home"),
    ("shape.change", "Shape Format"),
    ("shape.editPoints", "Shape Format"),
    ("shape.effects", "Home"),
    ("shape.fill", "Home"),
    ("shape.insert", "Home"),
    ("shape.line", "Home"),
    ("shape.merge", "Shape Format"),
    ("shape.smoothCorners", "Shape Format"),
    ("show.fromCurrent", "Slide Show"),
    ("show.fromStart", "Slide Show"),
    ("show.presenter", "Slide Show"),
    ("show.setup", "Slide Show"),
    ("show.start", "Slide Show"),
    ("slide.hide", "Slide Show"),
    ("slide.layout", "Home"),
    ("slide.new", "Home"),
    ("slide.reset", "Home"),
    ("tool.set", "Home"),
    ("transition.applyAll", "Transitions"),
    ("transition.options", "Transitions"),
    ("transition.set", "Transitions"),
    ("transition.sound", "Transitions"),
    ("transition.timing", "Transitions"),
    ("view.dark", "View"),
    ("view.grayscale", "View"),
    ("view.gridOptions", "View"),
    ("view.gridlines", "View"),
    ("view.guides", "View"),
    ("view.handoutMaster", "View"),
    ("view.newWindow", "View"),
    ("view.notesMaster", "View"),
    ("view.notesPage", "View"),
    ("view.outline", "View"),
    ("view.reading", "View"),
    ("view.ruler", "View"),
    ("view.slideMaster", "View"),
    ("view.zoom", "View"),
    ("view.zoomDialog", "View"),
];
