//! Where an agent's command works in this window, for the suite's agent pointer ([`craft::automation::pointer`]).
//!
//! The pointer does what a person would: the ribbon tab, the button, then the work on the slide. Shapes are moved,
//! sized and turned by their own handles, text is typed at its caret, and a cell is typed in where it is drawn.
//! A command that names many shapes or slides boxes them first, and they are selected as the box takes them in; then
//! the button is clicked once.

use craft::automation::pointer::{Keys, Stop, Work, aim, boxing, note, noted, now_at, run_count};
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
    "shape.addPoint",
    "shape.connect",
    "shape.deletePoint",
    "shape.move",
    "shape.movePoint",
    "shape.pointType",
    "shape.resize",
    "shape.rotate",
    "shape.setBounds",
    "slide.duplicate",
    "slide.selectRange",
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
        let mut work = Work { accent: Some(accent), canvas: app.canvas_rect(), label: None, keys: keys(command).map(Keys::new), ..Work::default() };
        if ran {
            close_last(ctx, None);
            // The caption keeps the words it had before the command ran: a toggle's state has turned since
            let of = (command.to_owned(), params.to_string());
            let last = ctx.data(|data| data.get_temp::<Route>(Id::unique("deckcraft agent route ran"))).filter(|route| route.of == of);
            work.label = last.map_or_else(|| caption(app, command, params), |route| route.label);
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
        // The way is decided as the show starts and kept to its end: the stops must not change on the way
        let key = Id::unique(("deckcraft agent route", command, params.to_string(), run_count(ctx)));
        close_last(ctx, Some(key));
        // A route seen a moment ago is this show's (a click it queued holds the window's requests for a few passes);
        // one not seen for longer belongs to an earlier show of the same command
        let now = ctx.input(|input| input.time);
        let mut route = ctx
            .data(|data| data.get_temp::<Route>(key))
            .filter(|route| now - route.seen < 0.4)
            .unwrap_or_else(|| plan_route(app, ctx, command, params));
        route.seen = now;
        route.key = Some(key);
        work.label = route.label.clone();
        let mut stops = Vec::new();
        // The shape the command works on, when another is selected, is clicked first: it is selected as the pointer lands
        for id in route.pick.clone() {
            match pick_at(app, command, params, id) {
                Some(at) => {
                    stops.push(Stop::Click(at));
                    if !route.picked && landed(ctx, at) {
                        select = Some(if AT_CELL.contains(&command) {
                            let (_, row, col) = table_at(app, params);
                            ("table.selectCells", json!({"id": id.0, "from": [row, col], "to": [row, col]}))
                        } else {
                            ("edit.select", json!({"ids": [id.0]}))
                        });
                        route.picked = true;
                    }
                }
                None => stops.push(Stop::Missing("the shape".to_owned())),
            }
        }
        // The cells or shapes a command works on, gone over before its button: cells to merge are selected as the box ends
        let lead = lead(app, command, params);
        if command == "table.merge"
            && !route.picked
            && let Some(Stop::Box(_, to)) = lead.last()
            && landed(ctx, *to)
        {
            let (id, ..) = table_at(app, params);
            if let Some(id) = id {
                select = Some(("table.selectCells", json!({"id": id.0, "from": params.get("from"), "to": params.get("to")})));
            }
            route.picked = true;
        }
        stops.extend(lead);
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
        // The tab that holds the button opens as the pointer lands on it
        if let Some((id, label)) = route.tab {
            let rect = find(ctx, label, Find::Tab);
            stops.push(rect.map_or_else(|| Stop::Later(label.to_owned()), Stop::Press));
            if let Some(rect) = rect
                && route.picked
                && !route.tabbed
                && landed_on(ctx, rect)
            {
                open = Some(id);
                route.tabbed = true;
            }
        }
        let ready = route.picked && (route.tab.is_none() || route.tabbed);
        // The button, or the opener of a menu, gallery, pane or dialog, then the item it shows
        let opens = route.item.is_some() || route.dialog;
        // A plain button is found by its name as the pointer goes; an opener, or a button that shares its name, by its place
        let placed = opens || route.find != Find::First;
        let opener = route.opener.as_deref().filter(|_| placed).and_then(|name| find(ctx, name, route.find));
        if let Some(name) = &route.opener {
            stops.push(match opener {
                Some(rect) => Stop::Press(rect),
                None if placed => Stop::Later(name.clone()),
                _ => Stop::Control(name.clone()),
            });
            if let Some(rect) = opener
                && opens
                && ready
                && !route.opened
                && landed_on(ctx, rect)
            {
                press(ctx, rect.center());
                route.opened = true;
            }
        }
        // The dialog shows the values the command sets before its OK is clicked
        if route.dialog && route.opened && !route.filled && crate::dialogs::top_dialog(ctx).is_some() {
            crate::dialogs::fill_top(ctx, params);
            route.filled = true;
        }
        if let Some(item) = &route.item {
            let shown = route.opened || route.opener.is_none();
            let rect = shown.then(|| find(ctx, item, Find::Near(opener))).flatten();
            stops.push(rect.map_or_else(|| Stop::Later(item.clone()), Stop::Press));
        }
        if many.is_none() {
            // A control the pointer clicked did the work: no click on the shape after it
            let clicked = route.opener.as_deref().is_some_and(|name| !name.is_empty()) || route.item.is_some() || !route.pick.is_empty();
            stops.extend(target(app, ctx, command, params, clicked));
        }
        ctx.data_mut(|data| {
            data.insert_temp(Id::unique("deckcraft agent route ran"), route.clone());
            data.insert_temp(key, route);
        });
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

/// A command's way through the window, decided as its show starts: the shape it works on clicked first when another is
/// selected, the ribbon tab, and the button or the opener of a menu, pane or dialog with the item it shows. Each is
/// done as the pointer lands on it: the shape is selected, the tab opens, the menu opens.
#[derive(Clone, Default)]
struct Route {
    pick: Vec<ShapeId>,
    /// The tab's id in the window's state and its name on screen
    tab: Option<(&'static str, &'static str)>,
    /// The button, or the opener of what shows the item
    opener: Option<String>,
    find: Find,
    item: Option<String>,
    /// The opener opens a dialog, closed once the command ran
    dialog: bool,
    picked: bool,
    tabbed: bool,
    opened: bool,
    filled: bool,
    closed: bool,
    /// The input time it was last seen at, and the show it belongs to
    seen: f64,
    key: Option<Id>,
    /// The command and its values it is the way of, and the caption it had as its show began
    of: (String, String),
    label: Option<String>,
}

/// Closes the menu or dialog the pointer opened for the last command, once it ran or another command's show began
fn close_last(ctx: &Context, now: Option<Id>) {
    let last = Id::unique("deckcraft agent route ran");
    let Some(mut route) = ctx.data(|data| data.get_temp::<Route>(last)) else { return };
    if !route.opened || route.closed || (now.is_some() && route.key == now) {
        return;
    }
    craft::ui::runtime::overlay::close_popups(ctx);
    if route.dialog {
        crate::dialogs::close_top(ctx);
    }
    route.closed = true;
    ctx.data_mut(|data| data.insert_temp(last, route));
}

/// How a control is told from others of the same name
#[derive(Clone, Copy, Default, PartialEq)]
enum Find {
    /// The first one, never a tab
    #[default]
    First,
    /// A ribbon tab
    Tab,
    /// The leftmost one, never a tab
    Leftmost,
    /// One in what the control (a menu's opener) opened: below it when one is, never the control itself
    Near(Option<Rect>),
    /// The lowest one, never a tab
    Lowest,
}

/// A menu, gallery, pane or dialog the pointer opens for a command, and the item it clicks in it
struct Way {
    opener: Option<String>,
    find: Find,
    item: Option<String>,
    dialog: bool,
}

impl Way {
    fn menu(opener: &str, item: impl Into<String>) -> Option<Self> {
        Some(Way { opener: Some(opener.to_owned()), find: Find::First, item: Some(item.into()), dialog: false })
    }

    fn dialog(opener: &str) -> Option<Self> {
        Some(Way { opener: Some(opener.to_owned()), find: Find::First, item: Some("OK".to_owned()), dialog: true })
    }
}

fn plan_route(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Route {
    let pick = picks(app, command, params);
    let formatting = tab_open(app, "Shape Format")
        || pick.iter().any(|id| {
            app.session
                .active()
                .and_then(|state| state.shape(*id))
                .is_some_and(|shape| matches!(shape.kind, ShapeKind::Shape | ShapeKind::Group { .. } | ShapeKind::Connector { .. }))
        });
    let way = way(app, ctx, command, params, formatting);
    let button = if way.is_some() { None } else { button(app, command, params, formatting) };
    let pane = way.as_ref().is_some_and(|way| way.opener.is_none());
    // A pane that already shows needs no tab; a show has none
    let tab = (!pane && (way.is_some() || button.is_some()) && app.show.is_none())
        .then(|| tab_for(app, command, params, !pick.is_empty()))
        .flatten()
        .filter(|(id, _)| app.ui.tab != *id || !tab_shown(app, id));
    // Cells to merge are boxed first: the tab waits for them
    let picked = pick.is_empty() && command != "table.merge";
    let (of, label) = ((command.to_owned(), params.to_string()), caption(app, command, params));
    match way {
        Some(way) => {
            Route { pick, tab, opener: way.opener, find: way.find, item: way.item, dialog: way.dialog, picked, of, label, ..Route::default() }
        }
        // The cell's Center sits under the paragraph's Center
        None => Route {
            pick,
            tab,
            opener: button,
            find: if command == "table.cellAlign" { Find::Lowest } else { Find::First },
            picked,
            of,
            label,
            ..Route::default()
        },
    }
}

/// Whether the ribbon shows tab `id` now
fn tab_shown(app: &SlideApp, id: &str) -> bool {
    match id {
        "Shape Format" => tab_open(app, "Shape Format"),
        "Table Design" | "Layout" => tab_open(app, "Table Design"),
        "SmartArt Design" => app.session.active().is_some_and(|state| deckcraft_engine::cmd::smartart::selected(state).is_some()),
        "Chart Design" => {
            app.session.active().is_some_and(|state| state.selected_shapes().iter().any(|shape| matches!(shape.kind, ShapeKind::Chart(_))))
        }
        _ => true,
    }
}

/// The shapes a command that works through the ribbon names, when another is selected: it is clicked first
fn picks(app: &SlideApp, command: &str, params: &Value) -> Vec<ShapeId> {
    let group = command.split('.').next().unwrap_or(command);
    let by_hand = ["shape.move", "shape.resize", "shape.rotate", "shape.setBounds", "shape.sizePosition", "arrange.nudge", "arrange.group"];
    let ribbon = matches!(group, "shape" | "format" | "arrange" | "table" | "smartArt" | "chart" | "animation")
        || matches!(command, "insert.hyperlink" | "comment.add");
    let pane = matches!(command, "shape.lock" | "shape.visible" | "shape.rename" | "selection.select" | "arrange.reorder");
    if app.show.is_some() || !ribbon || pane || DIRECT.contains(&command) || by_hand.contains(&command) {
        return Vec::new();
    }
    // A table command that works at a row or column the selection is not in clicks that cell first
    if AT_CELL.contains(&command) {
        let (id, row, col) = table_at(app, params);
        let cell = app.session.active().and_then(|state| {
            state
                .selection
                .text
                .as_ref()
                .and_then(|text| text.cell.map(|cell| (text.shape, cell)))
                .or(state.selection.cells.map(|cells| (cells.0, cells.1)))
        });
        return id.filter(|id| cell != Some((*id, (row, col))) && shape(app, *id).is_some()).into_iter().collect();
    }
    if editing(app) || matches!(command, "table.merge" | "table.selectCells") {
        return Vec::new();
    }
    let named = named(params);
    let [id] = named.as_slice() else { return Vec::new() };
    if selected(app).contains(id) || shape(app, *id).is_none() {
        return Vec::new();
    }
    vec![*id]
}

/// Table commands that work at the row or column of a cell
const AT_CELL: [&str; 8] = [
    "table.insertRowAbove",
    "table.insertRowBelow",
    "table.insertColumnLeft",
    "table.insertColumnRight",
    "table.deleteRow",
    "table.deleteColumn",
    "table.split",
    "table.cellAlign",
];

/// Where the shape a command works on is clicked first: a table at the cell it works on
fn pick_at(app: &SlideApp, command: &str, params: &Value, id: ShapeId) -> Option<Pos2> {
    if AT_CELL.contains(&command) {
        let (_, row, col) = table_at(app, params);
        if let Some(at) = cell_centre(app, id, row, col) {
            return Some(at);
        }
    }
    shape(app, id).map(|rect| rect.center())
}

/// The table a table command works on, and the row and column it works at: those it names, else the edited or
/// selected cell's, else the first (as the engine reads them)
fn table_at(app: &SlideApp, params: &Value) -> (Option<ShapeId>, usize, usize) {
    let Some(state) = app.session.active() else { return (None, 0, 0) };
    let cell = state
        .selection
        .text
        .as_ref()
        .and_then(|text| text.cell.map(|cell| (text.shape, cell)))
        .or(state.selection.cells.map(|cells| (cells.0, cells.1)));
    let id = named(params).first().copied().or(cell.map(|(id, _)| id)).or_else(|| state.selection.shapes.first().copied());
    // Split names its cell as a pair
    let named_cell = params.get("cell").and_then(Value::as_array);
    let index = |key: &str, slot: usize, at: Option<usize>| {
        params.get(key).or_else(|| named_cell.and_then(|cell| cell.get(slot))).and_then(Value::as_u64).map(|value| value as usize).or(at).unwrap_or(0)
    };
    (id, index("row", 0, cell.map(|(_, cell)| cell.0)), index("col", 1, cell.map(|(_, cell)| cell.1)))
}

/// What a person goes over before the button: the cells a table merge or selection takes, the two shapes a
/// connector joins
fn lead(app: &SlideApp, command: &str, params: &Value) -> Vec<Stop> {
    let pair = |key: &str| {
        let cell = params.get(key)?.as_array()?;
        Some((cell.first()?.as_u64()? as usize, cell.get(1)?.as_u64()? as usize))
    };
    match command {
        "table.merge" | "table.selectCells" => {
            let (id, ..) = table_at(app, params);
            let cells = id
                .zip(pair("from"))
                .zip(pair("to"))
                .and_then(|((id, from), to)| Some((cell_centre(app, id, from.0, from.1)?, cell_centre(app, id, to.0, to.1)?)));
            vec![cells.map_or_else(|| Stop::Missing("the cells".to_owned()), |(from, to)| Stop::Box(from, to))]
        }
        "shape.connect" => {
            let end =
                |key: &str| params.get(key).and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok()).and_then(|id| shape(app, ShapeId(id)));
            match (end("from"), end("to")) {
                (Some(from), Some(to)) => vec![Stop::Click(from.center()), Stop::Click(to.center())],
                _ => vec![Stop::Missing("the shapes it joins".to_owned())],
            }
        }
        _ => Vec::new(),
    }
}

/// Whether the pointer stands on `at` now
fn landed(ctx: &Context, at: Pos2) -> bool {
    now_at(ctx).0.is_some_and(|now| now.distance(at) < 1.5)
}

/// Whether the pointer stands on `rect` now
fn landed_on(ctx: &Context, rect: Rect) -> bool {
    now_at(ctx).0.is_some_and(|now| rect.expand(1.0).contains(now))
}

/// A real click on a control that opens a menu, pane or dialog, as a person's; the person's own pointer goes back where
/// it was, so the agent's pointer does not fade beside it
fn press(ctx: &Context, at: Pos2) {
    let host = WindowHost::of(ctx);
    let back = ctx.pointer_hover_pos().unwrap_or_else(|| ctx.content_rect().right_bottom() + vec2(2000.0, 2000.0));
    host.inject_click(ViewportId::ROOT, at, craft::behavior::PointerButton::Primary, 1, craft::keymap::Mods::default(), false);
    host.inject_move(ViewportId::ROOT, back, craft::keymap::Mods::default(), 0.0);
}

/// `Insert\nAbove (Ctrl+I)` as `insert above`
fn squash(name: &str) -> String {
    let name = name.split(" (").next().unwrap_or(name);
    // `…` and `...` are the same; a button and its `…` dialog launcher are not
    name.replace("...", "…").split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ':']).trim().to_lowercase()
}

/// Where the window drew the control named `name`, as the access tree has it
fn find(ctx: &Context, name: &str, how: Find) -> Option<Rect> {
    let want = squash(name);
    if want.is_empty() {
        return None;
    }
    let host = WindowHost::of(ctx);
    let tree = host.access_tree_view(ViewportId::ROOT)?;
    let screen = ctx.content_rect();
    let mut found: Vec<(Rect, bool, bool)> = tree
        .keys()
        .into_iter()
        .filter(|key| tree.name_of(*key).is_some_and(|named| squash(named) == want))
        .filter_map(|key| {
            let rect = tree.bounds_of(key)?;
            let click = tree.declares_key(key, craft::ui::runtime::egui::access::Declared::Click);
            Some((rect, tree.role_of(key) == Some(craft::ui::contract::Role::TAB), click))
        })
        .filter(|(rect, ..)| rect.is_finite() && rect.is_positive() && screen.contains(rect.center()))
        .collect();
    if how == Find::Tab {
        return found.iter().find(|(_, tab, _)| *tab).map(|(rect, ..)| *rect);
    }
    found.retain(|(_, tab, _)| !tab);
    if let Find::Near(Some(opener)) = how {
        found.retain(|(rect, ..)| rect.center().distance(opener.center()) > 2.0);
        let below: Vec<_> = found.iter().copied().filter(|(rect, ..)| rect.top() >= opener.center().y).collect();
        if !below.is_empty() {
            found = below;
        }
    }
    if how == Find::Leftmost {
        found.sort_by(|a, b| a.0.left().total_cmp(&b.0.left()));
    }
    if how == Find::Lowest {
        found.sort_by(|a, b| b.0.top().total_cmp(&a.0.top()));
    }
    if matches!(how, Find::First | Find::Near(_)) {
        // The item itself, not a row or a panel that carries its name too
        found.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.area().total_cmp(&b.0.area())));
    }
    found.iter().find(|(.., click)| *click).or(found.first()).map(|(rect, ..)| *rect)
}

/// The label of the table style option a `table.options` sets
fn table_option(params: &Value) -> Option<&'static str> {
    [
        ("headerRow", "Header Row"),
        ("firstColumn", "First Column"),
        ("totalRow", "Total Row"),
        ("lastColumn", "Last Column"),
        ("bandedRows", "Banded Rows"),
        ("bandedColumns", "Banded Columns"),
    ]
    .into_iter()
    .find(|(key, _)| params.get(*key).is_some())
    .map(|(_, label)| label)
}

/// The name of the layout a `slide.new` or `slide.layout` names, as its gallery shows it
fn layout_name(app: &SlideApp, key: &Value) -> Option<String> {
    let state = app.session.active()?;
    let id = deckcraft_engine::cmd::slide::find_layout(&state.doc, key, 0)?;
    state.doc.layout(id).map(|(_, layout)| layout.name.clone())
}

/// The name a shape has in the Selection pane
fn shape_name(app: &SlideApp, params: &Value) -> Option<String> {
    let state = app.session.active()?;
    let id = named(params).first().copied().or_else(|| state.selection.shapes.first().copied())?;
    state.shape(id).map(|shape| shape.name.clone())
}

/// The menu, gallery, pane or dialog a command's choice is made in, as a person opens it: its opener and the item
fn way(app: &SlideApp, ctx: &Context, command: &str, params: &Value, formatting: bool) -> Option<Way> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let row = |rows: &[(&str, &str)], key: &str| rows.iter().find(|(id, _)| Some(*id) == text(key)).map(|(_, label)| (*label).to_owned());
    match command {
        "slide.new" if params.get("layout").is_some() => Way::menu("New Slide options", layout_name(app, params.get("layout")?)?),
        "slide.layout" => Way::menu("Layout", layout_name(app, params.get("layout")?)?),
        "slide.fromOutline" => Way::menu("New Slide options", "Slides from Outline…"),
        "chart.type" => {
            use deckcraft_model::chart::ChartType;
            let kind = ChartType::MAIN.iter().chain(ChartType::OFFICE_2016.iter()).find(|kind| Some(format!("{kind:?}").as_str()) == text("type"))?;
            Way::menu("Change Chart Type", kind.label())
        }
        "section.add" => Way::menu("Section", "Add Section"),
        "section.removeAll" => Way::menu("Section", "Remove All Sections"),
        "arrange.bringToFront" if formatting => Way::menu("Bring Forward options", "Bring to Front"),
        "arrange.sendToBack" if formatting => Way::menu("Send Backward options", "Send to Back"),
        "arrange.ungroup" if formatting => Way::menu("Group options", "Ungroup"),
        "arrange.rotateLeft" if formatting => Way::menu("Rotate options", "Rotate Left 90°"),
        "arrange.flipHorizontal" if formatting => Way::menu("Rotate options", "Flip Horizontal"),
        "arrange.flipVertical" if formatting => Way::menu("Rotate options", "Flip Vertical"),
        "shape.flip" => Way::menu("Rotate options", if text("axis") == Some("vertical") { "Flip Vertical" } else { "Flip Horizontal" }),
        "arrange.align" if formatting => {
            let rows = [
                ("left", "Align Left"),
                ("center", "Align Center"),
                ("right", "Align Right"),
                ("top", "Align Top"),
                ("middle", "Align Middle"),
                ("bottom", "Align Bottom"),
            ];
            Way::menu("Align", row(&rows, "edge")?)
        }
        "arrange.distribute" if formatting => {
            Way::menu("Align", if text("dir") == Some("vertical") { "Distribute Vertically" } else { "Distribute Horizontally" })
        }
        "arrange.bringToFront" | "arrange.sendToBack" | "arrange.bringForward" | "arrange.sendBackward" | "arrange.group" | "arrange.ungroup" => {
            Way::menu("Arrange", label(command)?)
        }
        "shape.merge" => Way::menu("Merge Shapes", deckcraft_engine::cmd::merge::OPS.iter().find(|(op, _)| Some(*op) == text("op"))?.1),
        "shape.change" => Way::menu("Edit Shape", preset(text("preset")?)?),
        "shape.editPoints" if flag("on") != Some(false) => Way::menu("Edit Shape", "Edit Points"),
        "format.textShadow" => Way::menu("Text Effects", "Shadow"),
        "format.textWarp" => {
            let name = text("preset")?;
            let item = if name == "none" { "No Transform" } else { deckcraft_geom::warp::CATALOG.iter().find(|warp| warp.id == name)?.label };
            Way::menu("Text Effects", item)
        }
        "format.case" => Way::menu(
            "Change Case",
            row(
                &[
                    ("sentence", "Sentence case."),
                    ("lower", "lowercase"),
                    ("upper", "UPPERCASE"),
                    ("title", "Capitalize Each Word"),
                    ("toggle", "tOGGLE cASE"),
                ],
                "mode",
            )?,
        ),
        "format.spacing" => {
            let pt = number(params, "pt")?;
            let rows = [(-3.0, "Very Tight"), (-1.5, "Tight"), (0.0, "Normal"), (3.0, "Loose"), (6.0, "Very Loose")];
            Way::menu("Character Spacing", rows.iter().find(|(at, _)| (at - pt).abs() < 0.01)?.1)
        }
        "format.lineSpacing" => Way::menu("Line Spacing", format!("{:.1}", number(params, "lines")?)),
        "format.columns" => Way::menu(
            "Columns",
            match params.get("count").and_then(Value::as_u64)? {
                1 => "1 Column".to_owned(),
                count => format!("{count} Columns"),
            },
        ),
        "format.direction" => Way::menu(
            "Text Direction",
            row(
                &[("horizontal", "Horizontal"), ("rotate90", "Rotate all text 90°"), ("rotate270", "Rotate all text 270°"), ("stacked", "Stacked")],
                "dir",
            )?,
        ),
        "format.anchor" => Way::menu("Align Text", row(&[("top", "Top"), ("middle", "Middle"), ("bottom", "Bottom")], "anchor")?),
        "format.tabs" => Way::menu("Line Spacing", "Tabs…"),
        "format.fontDialog" | "format.caps" => Way::dialog("Font…"),
        "format.paragraphDialog" => Way::dialog("Paragraph…"),
        "view.gridOptions" => Way::dialog("Grid Options"),
        "design.headerFooter" => Way::dialog("Header & Footer"),
        "edit.pasteSpecial" => Way::menu("Paste options", "Paste Special…"),
        _ => way_more(app, ctx, command, params),
    }
}

/// The menus, galleries and panes of tables, diagrams, the Design and Transitions tabs and the Selection pane
fn way_more(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Option<Way> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let state = app.session.active()?;
    let row = |rows: &[(&str, &str)], key: &str| rows.iter().find(|(id, _)| Some(*id) == text(key)).map(|(_, label)| (*label).to_owned());
    // The Selection pane's rows and buttons: its button opens it first
    let pane = |item: String| {
        let open = app.ui.pane.as_deref() == Some("selection");
        Some(Way { opener: (!open).then(|| "Selection Pane".to_owned()), find: Find::First, item: Some(item), dialog: false })
    };
    match command {
        "table.deleteRow" => Way::menu("Delete", "Delete Rows"),
        "table.deleteColumn" => Way::menu("Delete", "Delete Columns"),
        "table.cellMargins" => {
            Way::menu("Cell Margins", row(&[("normal", "Normal"), ("none", "None"), ("narrow", "Narrow"), ("wide", "Wide")], "preset")?)
        }
        "table.borders" => {
            let rows = [
                ("none", "No Border"),
                ("all", "All Borders"),
                ("outside", "Outside Borders"),
                ("inside", "Inside Borders"),
                ("top", "Top Border"),
                ("bottom", "Bottom Border"),
                ("left", "Left Border"),
                ("right", "Right Border"),
                ("insideH", "Inside Horizontal Border"),
                ("insideV", "Inside Vertical Border"),
                ("diagDown", "Diagonal Down Border"),
                ("diagUp", "Diagonal Up Border"),
            ];
            Way::menu("Borders", row(&rows, "which")?)
        }
        "smartArt.addNode" => {
            let rows = [
                ("after", "Add Shape After"),
                ("before", "Add Shape Before"),
                ("above", "Add Shape Above"),
                ("below", "Add Shape Below"),
                ("assistant", "Add Assistant"),
            ];
            Way::menu("Add Shape", row(&rows, "position").unwrap_or_else(|| "Add Shape After".to_owned()))
        }
        "smartArt.layout" => Way::menu("Layouts", row(&deckcraft_engine::cmd::smartart::LAYOUTS, "kind")?),
        "smartArt.toText" => Way::menu("Convert", "Convert to Text"),
        "smartArt.toShapes" => Way::menu("Convert", "Convert to Shapes"),
        "smartArt.colors" => Way::menu("Change Colors", row(&deckcraft_engine::cmd::smartart::COLORS, "colors")?),
        "smartArt.style" => Way::menu("Diagram Styles", row(&deckcraft_engine::cmd::smartart::STYLES, "style")?),
        "design.colors" => Way::menu("Colors", text("name")?),
        "design.fonts" => Way::menu("Fonts", text("name")?),
        "design.effects" => Way::menu("Effects", text("name")?),
        "design.background" if params.get("style").is_some() => {
            Way::menu("Background Styles", format!("Style {}", params.get("style").and_then(Value::as_u64)?))
        }
        "design.background" if params.get("reset").is_some() => Way::menu("Background Styles", "Reset Slide Background"),
        "design.hideBackgroundGraphics" => {
            let open = app.ui.pane.as_deref() == Some("background");
            Some(Way {
                opener: (!open).then(|| "Format Background".to_owned()),
                find: Find::First,
                item: Some("Hide background graphics".to_owned()),
                dialog: false,
            })
        }
        "design.slideSize" => Way::menu("Slide Size", row(&[("standard", "Standard (4:3)"), ("widescreen", "Widescreen (16:9)")], "preset")?),
        // A theme the gallery does not show is in the gallery's More grid
        "design.theme" if find(ctx, text("name")?, Find::First).is_none() => {
            Some(Way { opener: Some("More".to_owned()), find: Find::Leftmost, item: Some(text("name")?.to_owned()), dialog: false })
        }
        "transition.options" => {
            let index = params.get("index").and_then(Value::as_u64).map_or(state.selection.slide, |index| index as usize);
            let kind = state.doc.slides.get(index)?.transition.as_ref()?.kind.clone();
            Way::menu("Effect Options", deckcraft_model::anim::transition_option_label(&kind, text("option")?))
        }
        "shape.lock" => {
            let state_now = state.shape(*named(params).first().or(state.selection.shapes.first())?)?.locked;
            let lock = flag("locked").unwrap_or(!state_now);
            pane(format!("{} {}", if lock { "Lock" } else { "Unlock" }, shape_name(app, params)?))
        }
        "shape.visible" => {
            let hidden = state.shape(*named(params).first().or(state.selection.shapes.first())?)?.hidden;
            let show = flag("visible").unwrap_or(hidden);
            pane(format!("{} {}", if show { "Show" } else { "Hide" }, shape_name(app, params)?))
        }
        "shape.rename" | "selection.select" | "arrange.reorder" => pane(shape_name(app, params)?),
        "selection.showAll" => pane("Show All".to_owned()),
        "selection.hideAll" => pane("Hide All".to_owned()),
        _ => None,
    }
}

/// The ribbon tab that holds a command's button: its id and its name on screen. A tab that comes with the selection
/// is the one it will have once `picking` selected the command's shape.
fn tab_for(app: &SlideApp, command: &str, params: &Value, picking: bool) -> Option<(&'static str, &'static str)> {
    let contextual = match command {
        "view.pane" if params.get("pane").and_then(Value::as_str) == Some("selection") => Some("Shape Format"),
        "shape.lock" | "shape.visible" | "shape.rename" | "selection.select" | "selection.showAll" | "selection.hideAll" | "arrange.reorder" => {
            Some("Shape Format")
        }
        _ if command.starts_with("arrange.") => Some("Shape Format"),
        _ => None,
    };
    if let Some(tab) = contextual {
        // Without its tab the button is the Home tab's Arrange menu
        return if picking || tab_open(app, tab) { tab_named(tab) } else { tab_named("Home") };
    }
    if let Ok(at) = TAB_OF.binary_search_by(|(id, _)| id.cmp(&command)) {
        return tab_named(TAB_OF[at].1);
    }
    // The Insert tab's New Slide shows only the layouts
    if command == "slide.fromOutline" {
        return tab_named("Home");
    }
    if command == "tool.set" {
        return tab_named(if params.get("kind").and_then(Value::as_str) == Some("ink") { "Draw" } else { "Home" });
    }
    deckcraft_engine::find_command(command).and_then(|spec| spec.menu.first()).and_then(|tab| tab_named(tab))
}

/// A ribbon tab by the name the app's command list gives it: its id in the window's state and its name on screen
fn tab_named(name: &str) -> Option<(&'static str, &'static str)> {
    const SAME: [&str; 15] = [
        "Home",
        "Insert",
        "Draw",
        "Design",
        "Transitions",
        "Animations",
        "Slide Show",
        "Record",
        "Review",
        "View",
        "Shape Format",
        "Picture Format",
        "Table Design",
        "Chart Design",
        "Playback",
    ];
    match name {
        "Table Layout" | "Layout" => Some(("Layout", "Layout")),
        "Diagram Design" | "SmartArt Design" => Some(("SmartArt Design", "Diagram Design")),
        _ => SAME.iter().find(|tab| **tab == name).map(|tab| (*tab, *tab)),
    }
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
fn button(app: &SlideApp, command: &str, params: &Value, formatting: bool) -> Option<String> {
    let leaves_points = command == "shape.editPoints" && params.get("on").and_then(Value::as_bool) == Some(false);
    if DIRECT.contains(&command) || matches!(command, "view.tab" | "view.collapseRibbon") || leaves_points || app.show.is_some() {
        return None;
    }
    // Position, size and rotation given as values are dragged on the slide; with none the command opens its dialog
    if command == "shape.sizePosition" && ["x", "y", "w", "h", "rot"].iter().any(|key| params.get(*key).is_some()) {
        return None;
    }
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
        "table.insertRowAbove" => "Insert Above",
        "table.insertRowBelow" => "Insert Below",
        "table.insertColumnLeft" => "Insert Left",
        "table.insertColumnRight" => "Insert Right",
        "table.merge" => "Merge Cells",
        "table.split" => "Split Cells",
        "table.distributeRows" => "Distribute Rows",
        "table.distributeColumns" => "Distribute Columns",
        "table.drawLine" => "Draw Table",
        "table.eraseLine" => "Table Eraser",
        "table.cellFill" => "Shading",
        "table.cellAlign" => match text("anchor") {
            Some("middle") => "Center",
            Some("bottom") => "Bottom",
            _ => "Top",
        },
        "table.options" => return table_option(params).map(str::to_owned),
        "smartArt.promote" => "Promote",
        "smartArt.demote" => "Demote",
        "smartArt.nodes" | "smartArt.setNodes" => "Text Pane",
        "shape.altText" => "Alt Text",
        "shape.quickStyle" => "Quick Styles",
        "insert.hyperlink" => "Link",
        "insert.dateTime" => "Date & Time",
        "insert.slideNumber" => "Slide Number",
        "insert.wordArt" => "Decorative Text",
        "insert.actionButton" => "Shapes",
        "slide.hide" => "Hide Slide",
        "slide.reset" => "Reset",
        "text.replace" => "Replace",
        "format.painter" => "Format",
        "format.textTransparency" => "Text Fill",
        "design.background" => "Format Background",
        "tool.set" => match (text("kind"), text("mode")) {
            (Some("ink"), Some("eraser")) => "Eraser",
            (Some("ink"), Some("highlighter")) => "Highlighter",
            (Some("ink"), _) => "Black Pen",
            (Some("select") | None, _) => "Select",
            _ => return None,
        },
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
fn caption(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    said(app, command, params).map(|said| plain_text(&said))
}

/// A caption in plain letters: the tag's own typography stays out of the words
fn plain_text(said: &str) -> String {
    said.replace('°', " deg")
        .replace('×', "x")
        .replace('…', "...")
        .replace(['“', '”'], "\"")
        .replace(['‘', '’'], "'")
        .replace('›', ">")
        .replace('–', "-")
}

fn said(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let group = command.split('.').next().unwrap_or(command);
    if let Some(said) = valued(app, command, params) {
        return Some(said);
    }
    let said = match group {
        "shape" | "format" | "arrange" => shape_caption(command, params),
        "view" | "show" | "edit" | "text" | "file" => view_caption(command, params),
        _ => insert_caption(command, params),
    };
    said.or_else(|| label(command).map(sentence))
}

/// A colour as a person names it, with its value: `blue #1971C2`, `accent 2`
fn colour(value: &Value) -> Option<String> {
    let text = value.as_str().or_else(|| value.get("color").and_then(Value::as_str))?;
    let Some(rgb) = deckcraft_color::Rgba::from_hex(text) else { return Some(words(text)) };
    let (r, g, b) = (f32::from(rgb.r) / 255.0, f32::from(rgb.g) / 255.0, f32::from(rgb.b) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let name = if max - min < 0.12 {
        match max {
            v if v < 0.2 => "black",
            v if v > 0.9 => "white",
            _ => "grey",
        }
    } else {
        let d = max - min;
        let hue = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } * 60.0;
        match hue {
            h if h < 15.0 || h >= 340.0 => "red",
            h if h < 45.0 => "orange",
            h if h < 70.0 => "yellow",
            h if h < 160.0 => "green",
            h if h < 190.0 => "teal",
            h if h < 250.0 => "blue",
            h if h < 290.0 => "purple",
            _ => "pink",
        }
    };
    Some(format!("{name} #{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b))
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// Captions that carry the command's values, and those whose words depend on the window's state
fn valued(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    match command.split('.').next().unwrap_or(command) {
        "shape" | "arrange" | "guide" | "tool" => valued_shape(app, command, params),
        "format" | "text" | "chart" => valued_text(app, command, params),
        "view" | "slide" | "section" | "comment" | "insert" | "edit" => valued_view(app, command, params),
        "transition" | "animation" | "design" => valued_design(app, command, params),
        "table" | "smartArt" => valued_table(app, command, params),
        _ => None,
    }
}

fn valued_shape(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    let state = app.session.active();
    let shape_now = || state.and_then(|state| state.shape(*named(params).first().or(state.selection.shapes.first())?));
    let typed = |text: &str| format!("\"{}\"", clip(text));
    Some(match command {
        "shape.fill" if params.get("color").is_some() => format!("Fill: {}", colour(&params["color"])?),
        "shape.fill" if flag("none") == Some(true) => "Fill: none".to_owned(),
        "shape.fill" if params.get("gradient").is_some() => "Fill: gradient".to_owned(),
        "shape.line" => {
            let mut said = vec![];
            said.extend(number(params, "width").map(|width| format!("{} pt", amount(width))));
            said.extend(params.get("color").and_then(colour));
            said.extend(text("dash").map(words));
            if flag("none") == Some(true) {
                said.push("none".to_owned());
            }
            format!("Outline: {}", said.join(", "))
        }
        "shape.lock" => {
            let lock = flag("locked").unwrap_or_else(|| !shape_now().is_some_and(|shape| shape.locked));
            (if lock { "Lock" } else { "Unlock" }).to_owned()
        }
        "shape.visible" => {
            let show = flag("visible").unwrap_or_else(|| shape_now().is_some_and(|shape| shape.hidden));
            (if show { "Show" } else { "Hide" }).to_owned()
        }
        "shape.rename" => format!("Rename: {}", typed(text("name")?)),
        "shape.altText" => text("text").map_or_else(|| "Alt text: decorative".to_owned(), |alt| format!("Alt text: {}", typed(alt))),
        "shape.quickStyle" => format!("Quick style {}", index("index")? + 1),
        "shape.change" => format!("Change shape: {}", preset(text("preset")?)?.to_lowercase()),
        "shape.merge" => format!("Merge shapes: {}", deckcraft_engine::cmd::merge::OPS.iter().find(|(op, _)| Some(*op) == text("op"))?.1),
        "shape.flip" => format!("Flip {}", text("axis")?),
        "shape.smoothCorners" => format!("Smooth corners {}%", amount(number(params, "smoothing")?)),
        "shape.pointType" => format!("Point {}: {}", index("index")? + 1, text("type")?),
        "shape.deletePoint" => format!("Delete point {}", index("index")? + 1),
        "shape.movePoint" => format!("Move point {}", index("index")? + 1),
        "shape.addPoint" => format!("Add point on segment {}", index("segment")? + 1),
        "shape.editPoints" => (if flag("on") == Some(false) { "Stop editing points: Esc" } else { "Edit points" }).to_owned(),
        "shape.connect" => "Connect shapes".to_owned(),
        "shape.freeform" => (if flag("smooth") == Some(true) { "Draw a curve" } else { "Draw a freeform" }).to_owned(),
        "shape.effects" if params.get("reflection").is_some() => format!("Reflection: {}", text("reflection")?),
        "shape.effects" if params.get("glow").is_some() => {
            params.get("glow").and_then(|glow| glow.get("color")).and_then(colour).map_or_else(|| "Glow".to_owned(), |color| format!("Glow: {color}"))
        }
        "arrange.distribute" => format!("Distribute {}", text("dir")?),
        "arrange.align" => format!("Align {}", text("edge")?),
        "arrange.reorder" => format!("Order: position {}", index("index")? + 1),
        "tool.set" => match (text("kind"), text("mode")) {
            (Some("ink"), Some(mode)) => format!("Tool: {mode}"),
            (Some("ink"), None) => "Tool: pen".to_owned(),
            (Some("shape"), _) => format!("Tool: {}", text("preset").and_then(preset).unwrap_or("shape")),
            (Some(kind), _) => format!("Tool: {}", words(kind)),
            (None, _) => "Tool: select".to_owned(),
        },
        "shape.action" => "Action settings".to_owned(),
        "guide.add" => format!("Add {} guide", if flag("vertical") == Some(true) { "vertical" } else { "horizontal" }),
        "guide.move" => format!("Move guide to {} pt", amount(number(params, "pos")?)),
        "guide.delete" => "Delete guide".to_owned(),
        _ => return None,
    })
}

fn valued_text(_app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    Some(match command {
        "format.color" => format!("Font color: {}", colour(params.get("color")?)?),
        "format.highlight" => {
            params.get("color").and_then(colour).map_or_else(|| "Highlight: none".to_owned(), |color| format!("Highlight: {color}"))
        }
        "format.font" => format!("Font: {}", text("family")?),
        "format.fontDialog" => {
            let mut said = vec![];
            said.extend(text("family").map(str::to_owned));
            said.extend(number(params, "size").map(|size| format!("{} pt", amount(size))));
            for key in ["bold", "italic"] {
                if flag(key) == Some(true) {
                    said.push(key.to_owned());
                }
            }
            format!("Font: {}", said.join(", "))
        }
        "format.caps" => format!("Caps: {}", words(text("caps")?)),
        "format.case" => format!("Change case: {}", words(text("mode").unwrap_or("cycle"))),
        "format.spacing" => format!("Character spacing {} pt", amount(number(params, "pt")?)),
        "format.textTransparency" => format!("Text transparency {}%", amount(number(params, "value")? * 100.0)),
        "format.lineSpacing" => match (number(params, "lines"), number(params, "pt")) {
            (Some(lines), _) => format!("Line spacing {lines:.1}"),
            (None, Some(pt)) => format!("Line spacing {} pt", amount(pt)),
            _ => return None,
        },
        "format.paragraphDialog" => {
            let mut said = vec![];
            said.extend(number(params, "spaceBefore").map(|pt| format!("before {} pt", amount(pt))));
            said.extend(number(params, "spaceAfter").map(|pt| format!("after {} pt", amount(pt))));
            said.extend(
                text("special")
                    .filter(|special| *special != "none")
                    .map(|special| number(params, "specialBy").map_or_else(|| special.to_owned(), |by| format!("{special} {} pt", amount(by)))),
            );
            said.extend(text("align").map(str::to_owned));
            format!("Paragraph: {}", said.join(", "))
        }
        "format.tabs" => {
            params.get("add").and_then(|add| number(add, "pos")).map_or_else(|| "Tabs".to_owned(), |pos| format!("Tab stop at {} pt", amount(pos)))
        }
        "format.columns" => format!("Columns: {}", index("count")?),
        "format.autofit" => format!("Autofit: {}", words(text("mode")?)),
        "format.margins" => {
            let said: Vec<String> = ["left", "top", "right", "bottom"]
                .iter()
                .filter_map(|key| number(params, key).map(|pt| format!("{key} {} pt", amount(pt))))
                .collect();
            format!("Margins: {}", said.join(", "))
        }
        "format.direction" => format!("Text direction: {}", words(text("dir")?)),
        "format.anchor" => format!("Align text: {}", text("anchor")?),
        "format.textWarp" => format!("Text transform: {}", words(text("preset")?)),
        "chart.type" => {
            let kind = deckcraft_model::chart::ChartType::MAIN
                .iter()
                .chain(deckcraft_model::chart::ChartType::OFFICE_2016.iter())
                .find(|kind| Some(format!("{kind:?}").as_str()) == text("type"))
                .map(|kind| kind.label().to_owned());
            format!("Chart type: {}", kind.unwrap_or_else(|| words(text("type").unwrap_or_default())))
        }
        "text.replace" => format!("Replace \"{}\" with \"{}\"", clip(text("text")?), clip(text("with")?)),
        "text.move" => format!("{} {}", if flag("extend") == Some(true) { "Select to" } else { "Caret to" }, words(text("to")?)),
        "text.selectWord" => "Select word".to_owned(),
        "text.selectParagraph" => "Select paragraph".to_owned(),
        _ => return None,
    })
}

fn valued_view(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    let state = app.session.active();
    let typed = |text: &str| format!("\"{}\"", clip(text));
    Some(match command {
        "view.ruler" | "view.gridlines" | "view.guides" | "view.notes" | "view.dark" | "view.grayscale" => {
            let name = match command {
                "view.ruler" => "Ruler",
                "view.gridlines" => "Gridlines",
                "view.guides" => "Guides",
                "view.notes" => "Notes",
                "view.dark" => "Dark mode",
                _ => "Grayscale",
            };
            let now = match command {
                "view.ruler" => app.ui.ruler,
                "view.gridlines" => app.ui.gridlines,
                "view.guides" => app.ui.guides,
                "view.notes" => app.ui.notes,
                "view.dark" => app.ui.brightness == crate::Brightness::Dark,
                _ => app.ui.grayscale,
            };
            format!("{name}: {}", on_off(flag("on").unwrap_or(!now)))
        }
        "view.collapseRibbon" => {
            (if app.ui.ribbon_collapsed { "Expand the ribbon: double-click the tab" } else { "Collapse the ribbon: double-click the tab" }).to_owned()
        }
        "view.zoom" => format!("Zoom {}%", amount(number(params, "percent")?)),
        "view.gridOptions" => {
            let mut said = vec![];
            said.extend(number(params, "spacing").map(|pt| format!("spacing {} pt", amount(pt))));
            said.extend(flag("snap").map(|snap| format!("snap {}", on_off(snap))));
            format!("Grid: {}", said.join(", "))
        }
        "slide.layout" => {
            let name = layout_name(app, params.get("layout")?).unwrap_or_else(|| words(text("layout").unwrap_or_default()));
            index("index").map_or_else(|| format!("Layout: {name}"), |at| format!("Layout of slide {}: {name}", at + 1))
        }
        "slide.new" => {
            let layout = params
                .get("layout")
                .and_then(|layout| layout_name(app, layout))
                .map_or_else(|| "New slide".to_owned(), |name| format!("New slide: {name}"));
            match text("title") {
                Some(title) => format!("{layout}, type {}", typed(title)),
                None => layout,
            }
        }
        "slide.rename" => format!("Rename slide: {}", typed(text("name")?)),
        "slide.hide" => {
            let at = index("index").map(|at| at as usize).or(state.map(|state| state.selection.slide))?;
            let hidden = flag("hidden").unwrap_or_else(|| !state.and_then(|state| state.doc.slides.get(at)).is_some_and(|slide| slide.hidden));
            format!("{} slide {}", if hidden { "Hide" } else { "Unhide" }, at + 1)
        }
        "slide.selectRange" => format!(
            "Select slides {} to {}",
            index("from").map_or_else(|| state.map_or(1, |state| state.selection.slide + 1), |from| from as usize + 1),
            index("to")? + 1
        ),
        "slide.fromOutline" => format!("Slides from outline: {}", typed(text("text")?.trim())),
        "section.add" => text("name").map_or_else(|| "Add section".to_owned(), |name| format!("Add section: {}", typed(name))),
        "section.rename" => format!("Rename section: {}", typed(text("name")?)),
        "section.remove" => format!("Remove section {}", index("index")? + 1),
        "section.move" => format!("Move section {} to {}", index("index")? + 1, index("to")? + 1),
        "comment.add" => format!("Comment: {}", typed(text("text")?)),
        "insert.textBox" if text("text").is_some() => format!("Text box: type {}", typed(text("text")?)),
        "insert.wordArt" => text("text").map_or_else(|| "Decorative text".to_owned(), |said| format!("Decorative text: {}", typed(said))),
        "insert.hyperlink" => match (text("url"), index("slide")) {
            (Some(url), _) => format!("Link: {}", clip(url)),
            (None, Some(slide)) => format!("Link to slide {}", slide + 1),
            _ => "Link".to_owned(),
        },
        "insert.dateTime" => "Date & time".to_owned(),
        "insert.actionButton" => format!("Action button: {}", text("kind")?),
        "edit.pasteSpecial" => format!("Paste special: {}", words(text("as")?)),
        _ => return None,
    })
}

fn valued_design(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    let state = app.session.active();
    let typed = |text: &str| format!("\"{}\"", clip(text));
    Some(match command {
        "design.hideBackgroundGraphics" => {
            (if flag("hide").unwrap_or(true) { "Hide background graphics" } else { "Show background graphics" }).to_owned()
        }
        "transition.timing" => {
            let mut said = vec![];
            said.extend(number(params, "duration").map(|ms| format!("duration {} s", amount(ms / 1000.0))));
            said.extend(number(params, "after").map(|ms| format!("after {} s", amount(ms / 1000.0))));
            said.extend(flag("onClick").map(|click| format!("on click {}", on_off(click))));
            format!("Timing: {}", said.join(", "))
        }
        "transition.options" => {
            let kind =
                state.and_then(|state| state.doc.slides.get(state.selection.slide)?.transition.as_ref().map(|t| t.kind.clone())).unwrap_or_default();
            format!("Effect options: {}", deckcraft_model::anim::transition_option_label(&kind, text("option")?))
        }
        "animation.timing" => {
            let mut said = vec![];
            said.extend(number(params, "duration").map(|ms| format!("duration {} s", amount(ms / 1000.0))));
            said.extend(number(params, "delay").map(|ms| format!("delay {} s", amount(ms / 1000.0))));
            said.extend(text("start").map(words));
            format!("Animation timing: {}", said.join(", "))
        }
        "design.theme" => format!("Theme: {}", text("name")?),
        "design.variant" => {
            let at = index("index")?;
            variant(app, at).map_or_else(|| format!("Variant {}", at + 1), |name| format!("Variant: {name}"))
        }
        "design.colors" => format!("Colors: {}", text("name")?),
        "design.fonts" => format!("Fonts: {}", text("name")?),
        "design.effects" => format!("Effects: {}", text("name")?),
        "design.background" if params.get("style").is_some() => format!("Background style {}", index("style")?),
        "design.background" if params.get("color").is_some() => format!("Background: {}", colour(&params["color"])?),
        "design.slideSize" => format!("Slide size: {}", text("preset")?),
        "design.headerFooter" => {
            let mut said = vec![];
            said.extend(flag("date").map(|on| format!("date {}", on_off(on))));
            said.extend(flag("slideNumber").map(|on| format!("slide number {}", on_off(on))));
            said.extend(text("footerText").map(|footer| format!("footer {}", typed(footer))));
            format!("Header & footer: {}", said.join(", "))
        }
        "design.applyIdea" => format!("Design idea {}", text("id").map_or_else(|| index("id").unwrap_or(0).to_string(), str::to_owned)),
        _ => return None,
    })
}

fn valued_table(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let flag = |key: &str| params.get(key).and_then(Value::as_bool);
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    let typed = |text: &str| format!("\"{}\"", clip(text));
    Some(match command {
        "table.cellFill" => params.get("color").and_then(colour).map_or_else(|| "Shading: none".to_owned(), |color| format!("Shading: {color}")),
        "table.columnWidth" => format!("Column {} width {} pt", index("col")? + 1, amount(number(params, "width")?)),
        "table.rowHeight" => format!("Row {} height {} pt", index("row")? + 1, amount(number(params, "height")?)),
        "table.options" => {
            let key = ["headerRow", "firstColumn", "totalRow", "lastColumn", "bandedRows", "bandedColumns"]
                .into_iter()
                .find(|key| params.get(*key).is_some())?;
            format!("{}: {}", table_option(params)?, on_off(flag(key)?))
        }
        "table.borders" => format!("Borders: {}", words(text("which")?)),
        "table.cellMargins" => format!("Cell margins: {}", text("preset")?),
        "table.cellAlign" => format!("Cell align: {}", text("anchor").or(text("align"))?),
        "table.insertRowAbove" | "table.insertRowBelow" | "table.deleteRow" => {
            let (_, row, _) = table_at(app, params);
            let verb = match command {
                "table.insertRowAbove" => "Insert a row above",
                "table.insertRowBelow" => "Insert a row below",
                _ => "Delete",
            };
            format!("{verb} row {}", row + 1)
        }
        "table.insertColumnLeft" | "table.insertColumnRight" | "table.deleteColumn" => {
            let (_, _, col) = table_at(app, params);
            let verb = match command {
                "table.insertColumnLeft" => "Insert a column left of",
                "table.insertColumnRight" => "Insert a column right of",
                _ => "Delete",
            };
            format!("{verb} column {}", col + 1)
        }
        "smartArt.layout" => format!("Diagram layout: {}", words(text("kind")?)),
        "smartArt.style" => format!("Diagram style: {}", words(text("style")?)),
        "smartArt.colors" => format!("Diagram colors: {}", words(text("colors")?)),
        "smartArt.addNode" => {
            text("text").map_or_else(|| format!("Add shape {}", text("position").unwrap_or("after")), |said| format!("Add shape: {}", typed(said)))
        }
        "smartArt.removeNode" => format!("Remove shape {}", index("index")? + 1),
        "smartArt.promote" => format!("Promote shape {}", index("index")? + 1),
        "smartArt.demote" => format!("Demote shape {}", index("index")? + 1),
        "smartArt.setNodes" if text("text").is_some() => format!("Diagram text: {}", typed(text("text")?)),
        _ => return None,
    })
}

fn number(params: &Value, key: &str) -> Option<f64> {
    params.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn shape_caption(command: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    Some(match command {
        "shape.insert" => format!("Insert {}", text("preset").and_then(preset).map_or_else(|| "shape".to_owned(), str::to_lowercase)),
        "shape.rotate" => match (number(params, "deg"), number(params, "by")) {
            (Some(deg), _) => format!("Rotate to {} deg", amount(deg)),
            (None, Some(by)) => format!("Rotate {} deg", amount(by)),
            _ => return None,
        },
        "shape.resize" => match (number(params, "w"), number(params, "h")) {
            (Some(w), Some(h)) => format!("Size {} x {} pt", amount(w), amount(h)),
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
        "text.insert" | "text.set" => format!("Type \"{}\"", clip(text("text")?)),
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
        "insert.table" => format!("Table {} x {}", index("rows")?, index("cols")?),
        "insert.chart" => kind("type", "Chart", "Chart"),
        "insert.smartArt" => kind("kind", "Diagram", "Diagram"),
        "insert.icon" => kind("name", "Icon", "Icon"),
        "chart.options" if params.get("title").is_some() => {
            text("title").map_or_else(|| "No chart title".to_owned(), |title| format!("Chart title \"{}\"", clip(title)))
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
        out.push_str("...");
    }
    out
}

/// Where a command works, after its button
fn target(app: &SlideApp, ctx: &Context, command: &str, params: &Value, clicked: bool) -> Vec<Stop> {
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
    // Editing points ends with Esc, pressed where the pointer is
    if command == "shape.editPoints" && params.get("on").and_then(Value::as_bool) == Some(false) {
        return vec![Stop::Stay];
    }
    // The ribbon collapses and comes back by a double click on the tab that shows
    if command == "view.collapseRibbon" {
        let label = tab_named(&app.ui.tab).map_or(app.ui.tab.as_str(), |(_, label)| label);
        return found(find(ctx, label, Find::Tab).map(|rect| rect.center()), "the ribbon's tab");
    }
    if group == "show" || group == "view" || command == "file.new" {
        return Vec::new();
    }
    if let Some(stops) = on_slide(app, command, params) {
        return stops;
    }
    if let Some(stops) = particular(app, ctx, command, params) {
        return stops;
    }
    if group == "text" || (matches!(group, "format" | "font" | "paragraph") && editing(app)) {
        return text_target(app, ctx, command, params);
    }
    if let Some(stop) = new_shape(app, command, params) {
        return vec![stop];
    }
    elsewhere(app, ctx, command, params, clicked)
}

/// Where a command that is not done on a shape's handles or its text works: the slide, its thumbnail, the notes, a
/// place on the slide, or the shapes it works on
fn elsewhere(app: &SlideApp, ctx: &Context, command: &str, params: &Value, clicked: bool) -> Vec<Stop> {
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
        // The current slide's command needs no click on its thumbnail once its control was clicked
        if clicked && index.is_none() {
            return Vec::new();
        }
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
        Some(id) if !clicked => found(shape(app, *id).map(|rect| rect.center()), "the shape"),
        _ => Vec::new(),
    }
}

/// Where the commands that work at one place of their own work: a table's line, a shape's point, the slide a
/// replace finds its text on. `None`: the usual place.
fn particular(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Option<Vec<Stop>> {
    let state = app.session.active()?;
    let at = |key: &str| {
        let pair = params.get(key)?.as_array()?;
        on_screen(app, pair.first()?.as_f64()?, pair.get(1)?.as_f64()?, 0.0, 0.0)
            .or_else(|| on_screen(app, pair.first()?.as_f64()?, pair.get(1)?.as_f64()?, 1.0, 1.0))
            .map(|rect| rect.left_top())
    };
    let group = command.split('.').next().unwrap_or(command);
    Some(match command {
        // The pencil and the eraser go over the table where the line is drawn or rubbed out
        "table.drawLine" => match (at("from"), at("to")) {
            (Some(from), Some(to)) => vec![Stop::Trace(vec![from, to])],
            _ => vec![Stop::Missing("the line".to_owned())],
        },
        "table.eraseLine" => found(at("at"), "the line"),
        // The cell was clicked first; the button does the rest
        _ if group == "table" => Vec::new(),
        // The two shapes were clicked first
        "shape.connect" => Vec::new(),
        "shape.deletePoint" | "shape.pointType" | "shape.movePoint" => {
            let id = *named(params).first().or(state.selection.shapes.first())?;
            let path = params.get("path").and_then(Value::as_u64).unwrap_or(0) as usize;
            let index = params.get("index").and_then(Value::as_u64)? as usize;
            let point = deckcraft_engine::cmd::points::slide_vertices(&state.doc, &state.selection, state.shape(id)?).get(path)?.get(index).copied();
            let vertex = point
                .and_then(|point| on_screen(app, point.x, point.y, 0.0, 0.0).or_else(|| on_screen(app, point.x, point.y, 1.0, 1.0)))
                .map(|rect| rect.left_top());
            let to = (params.get("x").and_then(Value::as_f64).zip(params.get("y").and_then(Value::as_f64)))
                .and_then(|(x, y)| on_screen(app, x, y, 1.0, 1.0))
                .map(|rect| rect.left_top());
            match (command, vertex, to) {
                ("shape.movePoint", Some(from), Some(to)) => vec![Stop::Drag(vec![from, to])],
                (_, Some(vertex), _) => vec![Stop::Click(vertex)],
                _ => vec![Stop::Missing("the point".to_owned())],
            }
        }
        // Replace works on every slide: the pointer goes to the first slide it finds the text on, when another shows
        "text.replace" => {
            let wanted = params.get("text").and_then(Value::as_str)?.to_lowercase();
            let first =
                state.doc.slides.iter().position(|slide| slide.shapes.iter().any(|shape| shape_text(shape).to_lowercase().contains(&wanted)))?;
            if first == state.selection.slide {
                return Some(Vec::new());
            }
            found(thumb(app, ctx, Some(first)).map(|rect| rect.center()), "the slide's thumbnail")
        }
        // The new slides come after the current one; they light up once they are there
        "slide.fromOutline" => Vec::new(),
        // The range runs from the current slide to the one clicked with Shift
        "slide.selectRange" => {
            let to = params.get("to").and_then(Value::as_u64)? as usize;
            let mut stops = Vec::new();
            if let Some(from) = params.get("from").and_then(Value::as_u64).filter(|from| *from as usize != state.selection.slide) {
                stops.extend(found(thumb(app, ctx, Some(from as usize)).map(|rect| rect.center()), "the first slide's thumbnail"));
            }
            stops.extend(found(thumb(app, ctx, Some(to)).map(|rect| rect.center()), "the last slide's thumbnail"));
            stops
        }
        _ => return None,
    })
}

/// All the text a shape holds, its group's and table's included, as one string
fn shape_text(shape: &deckcraft_model::Shape) -> String {
    let mut text = shape.text.as_ref().map(deckcraft_model::text::TextBody::text).unwrap_or_default();
    match &shape.kind {
        ShapeKind::Group { children, .. } => children.iter().for_each(|child| text.extend(['\n'].into_iter().chain(shape_text(child).chars()))),
        ShapeKind::Table(table) => {
            table.rows.iter().flat_map(|row| &row.cells).for_each(|cell| text.extend(['\n'].into_iter().chain(cell.text.text().chars())))
        }
        _ => {}
    }
    text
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
