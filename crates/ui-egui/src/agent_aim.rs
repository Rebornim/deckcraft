//! Where an agent's command works in this window, for the suite's agent pointer ([`craft::automation::pointer`]).

use craft::automation::pointer::{Stop, Work, aim};
use craft::behavior::kurbo;
use deckcraft_model::ShapeId;
use egui::{Context, Rect};
use serde_json::Value;

use crate::SlideApp;

/// Command groups that work on the selected shapes when they name none
const ON_SELECTION: [&str; 7] = ["shape", "format", "text", "arrange", "align", "font", "paragraph"];

/// Tells the agent pointer where the command it shows works now
pub(crate) fn point(app: &SlideApp, ctx: &Context) {
    aim(ctx, |command, params, ran| {
        let mut work = Work { accent: Some(crate::theme::Tokens::get(ctx).accent), canvas: app.canvas_rect(), ..Work::default() };
        if ran {
            // A new slide or shape is the selected one: it lights up and the pointer goes to it
            work.changed = if command.starts_with("slide.") { app.slide_rect().into_iter().collect() } else { selected(app) };
            return Some(work);
        }
        // Its own button first, then where the work lands: the box of a new shape is dragged out
        let target = new_box(app, params).map(|rect| Stop::Box(rect.left_top(), rect.right_bottom())).or_else(|| {
            let named = named(app, params);
            let shapes = if named.is_empty() && ON_SELECTION.iter().any(|group| command.split('.').next() == Some(*group)) { selected(app) } else { named };
            shapes.first().map(|rect| Stop::Click(rect.center()))
        });
        if let Some(target) = target {
            work.stops = vec![Stop::Control(String::new()), target];
        }
        Some(work)
    });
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
