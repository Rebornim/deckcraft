//! Where an agent's command works in this window, for the suite's agent pointer ([`craft::automation::pointer`]).

use craft::automation::pointer::{Stop, Work, aim};
use craft::behavior::kurbo;
use deckcraft_model::ShapeId;
use egui::{Context, Id, Rect};
use serde_json::Value;

use crate::SlideApp;

/// Command groups that work on the selected shapes when they name none
const ON_SELECTION: [&str; 9] = ["shape", "format", "text", "arrange", "align", "font", "paragraph", "animation", "table"];

/// Tells the agent pointer where the command it shows works now. Returns the ribbon tab to open: the one that holds the
/// command's button, when another shows.
pub(crate) fn point(app: &SlideApp, ctx: &Context) -> Option<&'static str> {
    let mut open = None;
    aim(ctx, |command, params, ran| {
        let mut work = Work { accent: Some(crate::theme::Tokens::get(ctx).accent), canvas: app.canvas_rect(), ..Work::default() };
        let opened = Id::new("agent pointer opened tab");
        if ran {
            ctx.data_mut(|data| data.remove::<(String, String)>(opened));
            work.changed = changed(app, ctx, command, params);
            return Some(work);
        }
        // The tab that holds its button, the button, then where the work lands: the box of a new shape is dragged out.
        // The tab opens at once, so its stop is kept for the whole show: the stops must not change on the way.
        let kept = ctx.data(|data| data.get_temp::<(String, String)>(opened)).filter(|(of, _)| of == command).map(|(_, tab)| tab);
        let tab = kept.or_else(|| {
            let tab = if command == "view.tab" { params.get("tab").and_then(Value::as_str).map(str::to_owned) } else { tab_of(command).map(str::to_owned) };
            let tab = tab.filter(|tab| app.ui.tab != *tab && app.show.is_none())?;
            open = tab_of(command);
            ctx.data_mut(|data| data.insert_temp(opened, (command.to_owned(), tab.clone())));
            Some(tab)
        });
        let mut stops: Vec<Stop> = tab.map(Stop::Control).into_iter().collect();
        if command != "view.tab" {
            stops.push(Stop::Control(button(command).unwrap_or_default().to_owned()));
        }
        stops.extend(target(app, ctx, command, params));
        if stops.len() > 1 {
            work.stops = stops;
        }
        Some(work)
    });
    open
}

/// A button whose name is not the command's own, as the status bar names them
fn button(command: &str) -> Option<&'static str> {
    Some(match command {
        "view.fit" => "Fit slide to current window",
        "view.normal" => "Normal",
        "view.sorter" => "Slide Sorter",
        "view.pane" => "Selection Pane…",
        "show.start" | "show.fromStart" => "From Beginning",
        _ => return None,
    })
}

/// The ribbon tab that holds a command's button
fn tab_of(command: &str) -> Option<&'static str> {
    TAB_OF.binary_search_by(|(id, _)| id.cmp(&command)).ok().map(|at| TAB_OF[at].1)
}

/// Where a command works, after its button
fn target(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Option<Stop> {
    let group = command.split('.').next().unwrap_or(command);
    // A slide show fills the screen: its work is the slide on show
    if app.show.is_some() {
        return Some(Stop::Click(ctx.content_rect().center()));
    }
    if group == "show" || group == "view" {
        return None;
    }
    if let Some(rect) = new_box(app, params) {
        return Some(Stop::Box(rect.left_top(), rect.right_bottom()));
    }
    // A new shape with no box lands in the middle of the slide, at the size the engine gives it
    if (command == "shape.insert" || command.starts_with("insert.")) && let Some(slide) = app.slide_rect() {
        let size = match command {
            "shape.insert" => Some(egui::vec2(72.0, 72.0)),
            "insert.textBox" => Some(egui::vec2(216.0, 36.0)),
            _ => None,
        };
        return Some(match size.and_then(|size| on_screen(app, 0.0, 0.0, f64::from(size.x), f64::from(size.y))) {
            Some(scaled) => {
                let rect = Rect::from_center_size(slide.center(), scaled.size());
                Stop::Box(rect.left_top(), rect.right_bottom())
            }
            None => Stop::Click(slide.center()),
        });
    }
    if matches!(group, "design" | "theme") {
        return app.slide_rect().map(|rect| Stop::Click(rect.center()));
    }
    if command == "slide.notes" {
        return notes(ctx).map(|rect| Stop::Click(rect.center()));
    }
    if matches!(group, "slide" | "transition") {
        let index = params.get("index").and_then(Value::as_u64).map(|index| index as usize);
        return thumb(app, ctx, index).map(|rect| Stop::Click(rect.center()));
    }
    if let (Some(x), Some(y)) = (params.get("x").and_then(Value::as_f64), params.get("y").and_then(Value::as_f64)) {
        return on_screen(app, x, y, 0.0, 0.0).or_else(|| on_screen(app, x, y, 1.0, 1.0)).map(|rect| Stop::Click(rect.left_top()));
    }
    let named = named(app, params);
    let on_selection = ON_SELECTION.contains(&group) || matches!(command, "edit.delete" | "edit.select" | "edit.cut" | "edit.copy");
    let shapes = if named.is_empty() && on_selection { selected(app) } else { named };
    shapes.first().map(|rect| Stop::Click(rect.center()))
}

/// What a command changed, once it ran: a new or changed slide's thumbnail, the notes, the shapes it names, or the
/// selected shapes
fn changed(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Vec<Rect> {
    let group = command.split('.').next().unwrap_or(command);
    if app.show.is_some() || matches!(group, "show" | "view") || command == "edit.delete" {
        return Vec::new();
    }
    if let (Some(x), Some(y)) = (params.get("x").and_then(Value::as_f64), params.get("y").and_then(Value::as_f64)) {
        return on_screen(app, x, y, 1.0, 1.0).map(|rect| rect.expand(10.0)).into_iter().collect();
    }
    let named = named(app, params);
    if !named.is_empty() {
        return named;
    }
    if command == "slide.notes" {
        return notes(ctx).into_iter().collect();
    }
    if matches!(group, "slide" | "transition") {
        return thumb(app, ctx, None).into_iter().collect();
    }
    if matches!(group, "design" | "theme") {
        return app.slide_rect().into_iter().collect();
    }
    selected(app)
}

/// Notes where the slide thumbnails are drawn, by slide id
pub(crate) fn drawn_thumbs(ctx: &Context, shown: impl Iterator<Item = (u64, Rect)>) {
    let shown: Vec<(u64, Rect)> = shown.filter(|(_, rect)| rect.is_positive()).collect();
    ctx.data_mut(|data| data.insert_temp(Id::new("agent pointer thumbs"), shown));
}

/// Notes where the speaker notes box is drawn
pub(crate) fn drawn_notes(ctx: &Context, rect: Rect) {
    ctx.data_mut(|data| data.insert_temp(Id::new("agent pointer notes"), rect));
}

fn notes(ctx: &Context) -> Option<Rect> {
    ctx.data(|data| data.get_temp::<Rect>(Id::new("agent pointer notes"))).filter(|rect| rect.is_positive())
}

/// The thumbnail of slide `index`, or of the current slide
fn thumb(app: &SlideApp, ctx: &Context, index: Option<usize>) -> Option<Rect> {
    let state = app.session.active()?;
    let slide = state.doc.slides.get(index.unwrap_or(state.selection.slide))?;
    let id = u64::from(slide.id.0);
    let shown = ctx.data(|data| data.get_temp::<Vec<(u64, Rect)>>(Id::new("agent pointer thumbs")))?;
    shown.into_iter().find(|(key, _)| *key == id).map(|(_, rect)| rect)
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

fn shape(app: &SlideApp, id: ShapeId) -> Option<Rect> {
    let state = app.session.active()?;
    let x = deckcraft_engine::cmd::xfrm_of(&state.doc, &state.selection, state.shape(id)?);
    on_screen(app, x.x, x.y, x.w, x.h)
}

/// The shapes a command names by `id` or `ids`
fn named(app: &SlideApp, params: &Value) -> Vec<Rect> {
    let one = params.get("id").and_then(Value::as_u64).into_iter();
    let many = params.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
    one.chain(many).filter_map(|id| u32::try_from(id).ok()).filter_map(|id| shape(app, ShapeId(id))).collect()
}

fn selected(app: &SlideApp) -> Vec<Rect> {
    let Some(state) = app.session.active() else { return Vec::new() };
    state.selection.shapes.iter().filter_map(|id| shape(app, *id)).collect()
}

/// The ribbon tab that holds each command's button, from the ribbon's own files (`ribbon/*.rs`): the first tab when
/// several hold it
const TAB_OF: &[(&str, &str)] = &[
    ("animation.add", "Animations"),
    ("animation.options", "Animations"),
    ("animation.painter", "Animations"),
    ("animation.preview", "Animations"),
    ("animation.set", "Animations"),
    ("animation.timing", "Animations"),
    ("arrange.align", "Home"),
    ("arrange.bringForward", "Home"),
    ("arrange.bringToFront", "Home"),
    ("arrange.distribute", "Home"),
    ("arrange.flipHorizontal", "Home"),
    ("arrange.flipVertical", "Home"),
    ("arrange.group", "Home"),
    ("arrange.regroup", "Home"),
    ("arrange.rotateLeft", "Home"),
    ("arrange.rotateRight", "Home"),
    ("arrange.sendBackward", "Home"),
    ("arrange.sendToBack", "Home"),
    ("arrange.ungroup", "Home"),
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
    ("shape.fill", "Home"),
    ("shape.insert", "Home"),
    ("shape.line", "Home"),
    ("shape.merge", "Shape Format"),
    ("shape.resize", "Home"),
    ("shape.sizePosition", "Home"),
    ("shape.smoothCorners", "Shape Format"),
    ("show.fromCurrent", "Slide Show"),
    ("show.presenter", "Slide Show"),
    ("show.setup", "Slide Show"),
    ("show.start", "Slide Show"),
    ("slide.duplicate", "Home"),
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
    ("view.fit", "View"),
    ("view.grayscale", "View"),
    ("view.gridOptions", "View"),
    ("view.gridlines", "View"),
    ("view.guides", "View"),
    ("view.handoutMaster", "View"),
    ("view.newWindow", "View"),
    ("view.normal", "View"),
    ("view.notes", "View"),
    ("view.notesMaster", "View"),
    ("view.notesPage", "View"),
    ("view.outline", "View"),
    ("view.pane", "Home"),
    ("view.reading", "View"),
    ("view.ruler", "View"),
    ("view.slideMaster", "View"),
    ("view.sorter", "View"),
    ("view.zoom", "View"),
    ("view.zoomDialog", "View"),
];
