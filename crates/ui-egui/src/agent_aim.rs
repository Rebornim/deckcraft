//! Where an agent's command works in this window, for the suite's agent pointer ([`craft::automation::pointer`]).
//!
//! The pointer does the command as a person would, through the window itself ([`live`]): the ribbon tab, the button,
//! the menu and its item, a field typed in, a box dragged on the slide. The window's own handlers make the change, on
//! the click. A command with no way through the window here runs as it is, and the pointer stays where it is.

mod live;

pub(crate) use live::{
    Live, Outcome, Shared, Timing, answer_stopped, claim, document, drive, enter, finish, gate, handled, refuse, resume, show_key, trace,
};

use craft::automation::pointer::{Stop, Work, aim, note, noted, now_at, set_hidden};
use craft::behavior::kurbo;
use craft::ui::runtime::windows::WindowHost;
use deckcraft_engine::TextSel;
use deckcraft_geom::Xfrm;
use deckcraft_model::{ShapeId, ShapeKind};
use egui::{Context, Pos2, Rect, ViewportId};
use serde_json::Value;

use crate::SlideApp;

/// Commands a person does on the slide itself, with no button: the pointer goes straight to the work
const DIRECT: &[&str] = &[
    "arrange.nudge",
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

/// Tells the agent pointer where the command it shows works now: the steps of its way through the window. A command
/// with none leaves the pointer where it is.
pub(crate) fn point(app: &SlideApp, ctx: &Context) {
    // A slide show presents to an audience: the pointer goes on acting there, but is never drawn on it
    set_hidden(ctx, presenting(app));
    aim(ctx, |_, _, ran| {
        let accent = crate::theme::Tokens::get(ctx).accent;
        let mut clear = beside_pointer(ctx);
        // A drag on the canvas shows its values (a size, a guide's distance) beside the pointer, below and to the right
        if app.agent_live.as_ref().is_some_and(|live| live.dragging())
            && let Some(at) = now_at(ctx).0
        {
            clear.push(Rect::from_min_size(at + egui::vec2(4.0, 4.0), egui::vec2(150.0, 48.0)));
        }
        // The field being typed in and the value the step sets stay readable: the name and keys go clear of them
        clear.extend(live::working(app));
        // Every stop is a real step through the window, also once it ran: no ring of a run shows round the pointer at rest
        let mut work = Work { accent: Some(accent), canvas: app.canvas_rect(), clear, whole: true, ..Work::default() };
        // A command with no way through the window: the pointer, which clicked nothing, stays where it is, never going
        // onto a thing as if it worked on it
        if ran {
            // Off the menu pick its last click left over the slide or its thumbnails, onto what it worked on
            if let Some(at) = app.agent_after {
                work.changed = vec![egui::Rect::from_center_size(at, egui::vec2(2.0, 2.0))];
            }
            return Some(work);
        }
        // Each click rings as the window is given it, never as the pointer arrives
        work.rings = true;
        work.stops = live::stops(app, ctx);
        if work.stops.is_empty() {
            work.stops = vec![Stop::Stay];
        }
        work.keys = live::keys(app);
        work.waits_at = live::waits_at(app, ctx);
        Some(work)
    });
}

/// Whether the window presents a slide show to an audience (not reading view, nor a tab's preview of a slide)
/// Hides the pointer once a show the frame opened is drawn: a show started by a click this frame is on before the
/// pointer is drawn at the frame's end, never shown for a frame over the slide the audience sees
pub(crate) fn hide_on_show(app: &SlideApp, ctx: &Context) {
    if presenting(app) {
        set_hidden(ctx, true);
    }
}

pub(crate) fn presenting(app: &SlideApp) -> bool {
    app.show.as_ref().is_some_and(|show| !show.reading && !show.preview_only)
}

/// The controls and text the window shows beside the pointer, and a field or row it stands on: its name is put clear of
/// them, so a value being set stays readable
fn beside_pointer(ctx: &Context) -> Vec<Rect> {
    let Some(at) = now_at(ctx).0 else { return Vec::new() };
    let host = WindowHost::of(ctx);
    let Some(tree) = host.access_tree_view(ViewportId::ROOT) else { return Vec::new() };
    let near = Rect::from_center_size(at, egui::vec2(320.0, 200.0));
    tree.keys()
        .into_iter()
        .filter(|key| tree.name_of(*key).is_some_and(|name| !name.trim().is_empty()))
        .filter_map(|key| tree.bounds_of(key))
        .filter(|rect| rect.is_finite() && rect.is_positive() && rect.width() <= 360.0 && rect.height() <= 64.0)
        .filter(|rect| rect.intersects(near) && (!rect.contains(at) || rect.height() <= 32.0))
        .collect()
}

/// A command's way through the ribbon: the ribbon tab (the one that comes with the selection once the shape it works
/// on is clicked), and the button or the opener of a menu, pane or dialog with the item it shows.
#[derive(Clone, Default)]
struct Route {
    /// The tab's id in the window's state and its name on screen
    tab: Option<(&'static str, &'static str)>,
    /// The button, or the opener of what shows the item
    opener: Option<String>,
    find: Find,
    item: Option<String>,
    /// The opener opens a dialog
    dialog: bool,
}

/// How a control is told from others of the same name
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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
    /// The highest one, never a tab: the ribbon's, not a pane's of the same name
    Highest,
    /// A list's section heading: its name, past the fold caret at its start
    Header,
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
    match way {
        Some(way) => Route { tab, opener: way.opener, find: way.find, item: way.item, dialog: way.dialog },
        // The cell's Center sits under the paragraph's Center
        None => Route { tab, opener: button, find: if command == "table.cellAlign" { Find::Lowest } else { Find::First }, item: None, dialog: false },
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

/// Whether the pointer stands on `at` now
fn landed(ctx: &Context, at: Pos2) -> bool {
    now_at(ctx).0.is_some_and(|now| now.distance(at) < 1.5)
}

/// `Insert\nAbove (Ctrl+I)` as `insert above`
fn squash(name: &str) -> String {
    let name = name.split(" (").next().unwrap_or(name);
    // `…` and `...` are the same; a button and its `…` dialog launcher are not
    name.replace("...", "…").split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ':']).trim().to_lowercase()
}

/// Where the window drew the control named `name`, as the access tree has it
fn find(ctx: &Context, name: &str, how: Find) -> Option<Rect> {
    find_in(ctx, name, how, true)
}

/// Where the ribbon control named `name` is laid out, shown or not: under the row's end chevron or past it, even past
/// the window's edge
fn find_laid(ctx: &Context, name: &str, how: Find) -> Option<Rect> {
    find_in(ctx, name, how, false)
}

/// The ribbon row's end chevron to click so the control named `name`, which a narrow window's row hid under or past
/// it, comes whole into the row: one group a click
fn squeezed(ctx: &Context, name: &str, how: Find) -> Option<Rect> {
    let target = find_laid(ctx, name, how)?;
    ["Scroll ribbon right", "Scroll ribbon left"].into_iter().find_map(|chevron| {
        let at = chevron_rect(ctx, chevron)?;
        let band = target.center().y >= at.top() - 8.0 && target.center().y <= at.bottom() + 8.0;
        let under = if chevron.ends_with("right") { target.right() > at.left() + 0.5 } else { target.left() < at.right() - 0.5 };
        (band && under).then_some(at)
    })
}

/// [`find`], or with `shown` false also a ribbon control the row's end chevrons hide
fn find_in(ctx: &Context, name: &str, how: Find, shown: bool) -> Option<Rect> {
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
        .filter(|(rect, ..)| {
            let inside = if shown { screen.contains(rect.center()) } else { screen.y_range().contains(rect.center().y) };
            rect.is_finite() && rect.is_positive() && inside
        })
        .collect();
    if how == Find::Tab {
        return found.iter().find(|(_, tab, _)| *tab).map(|(rect, ..)| *rect);
    }
    found.retain(|(_, tab, _)| !tab);
    // A ribbon control the row scrolled under its end chevrons, even in part, is not shown: the chevron brings it
    if shown && !want.starts_with("scroll ribbon") {
        for (chevron, right) in [("Scroll ribbon right", true), ("Scroll ribbon left", false)] {
            if let Some(at) = chevron_rect(ctx, chevron) {
                found.retain(|(rect, ..)| {
                    let band = rect.center().y >= at.top() - 8.0 && rect.center().y <= at.bottom() + 8.0;
                    !band || if right { rect.right() <= at.left() + 0.5 } else { rect.left() >= at.right() - 0.5 }
                });
            }
        }
    }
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
    if how == Find::Highest {
        found.sort_by(|a, b| a.0.top().total_cmp(&b.0.top()));
    }
    if how == Find::Header {
        let row = found.iter().filter(|(rect, ..)| rect.height() < 40.0).max_by(|a, b| a.0.width().total_cmp(&b.0.width()))?.0;
        let start = row.left() + FOLD_CARET.min(row.width() / 2.0);
        return Some(Rect::from_x_y_ranges(start..=(start + NAME_SPAN).min(row.right()), row.y_range()));
    }
    if matches!(how, Find::First | Find::Near(_)) {
        // The item itself, not a row or a panel that carries its name too; in what an opener opened, the one nearest
        // it, not a pane's button of the same name further off
        let near = |rect: &Rect| match how {
            Find::Near(Some(opener)) => (rect.center().distance(opener.center_bottom()) / 160.0).floor(),
            _ => 0.0,
        };
        found.sort_by(|a, b| b.2.cmp(&a.2).then(near(&a.0).total_cmp(&near(&b.0))).then(a.0.area().total_cmp(&b.0.area())));
    }
    found.iter().find(|(.., click)| *click).or(found.first()).map(|(rect, ..)| *rect)
}

/// Where the ribbon row's end chevron of this name shows, when the row is scrolled past on that side
pub(crate) fn chevron_rect(ctx: &Context, name: &str) -> Option<Rect> {
    let host = WindowHost::of(ctx);
    let tree = host.access_tree_view(ViewportId::ROOT)?;
    let screen = ctx.content_rect();
    tree.keys()
        .into_iter()
        .filter(|key| tree.name_of(*key).is_some_and(|named| named == name))
        .filter_map(|key| tree.bounds_of(key))
        .find(|rect| rect.is_finite() && rect.is_positive() && screen.contains(rect.center()))
}

/// The width of a section heading's fold caret, before its name
const FOLD_CARET: f32 = 24.0;
/// How much of a section heading's name the pointer aims at, from its start
const NAME_SPAN: f32 = 80.0;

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
    const SAME: [&str; 18] = [
        "Slide Master",
        "Handout Master",
        "Notes Master",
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

fn number(params: &Value, key: &str) -> Option<f64> {
    params.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// The name of a preset shape, as the Shapes gallery shows it
fn preset(name: &str) -> Option<&'static str> {
    deckcraft_geom::preset::CATALOG.iter().find(|preset| preset.name == name).map(|preset| preset.label)
}

fn xfrm(app: &SlideApp, id: ShapeId) -> Option<Xfrm> {
    let state = app.session.active()?;
    Some(deckcraft_engine::cmd::xfrm_of(&state.doc, &state.selection, state.shape(id)?))
}

fn editing(app: &SlideApp) -> bool {
    app.session.active().is_some_and(|state| state.selection.text.as_ref().is_some_and(|text| !text.notes))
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

/// Notes where the slide thumbnails are drawn, by slide id: one not drawn now is not there for the pointer
pub(crate) fn drawn_thumbs(ctx: &Context, shown: impl Iterator<Item = (u64, Rect)>) {
    // The part of the list they fill, where a wheel scrolls it to a thumbnail it does not show
    let mut list = Rect::NOTHING;
    for (id, rect) in shown.filter(|(_, rect)| rect.is_positive()) {
        note(ctx, ("thumb", id), rect);
        list = list.union(rect);
    }
    if list.is_positive() {
        note(ctx, "thumbs", list);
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

/// The selected shapes, or the shape whose text has the caret: clicking it again would take the caret out
fn selected(app: &SlideApp) -> Vec<ShapeId> {
    let Some(state) = app.session.active() else { return Vec::new() };
    match &state.selection.text {
        Some(text) if !text.notes && (state.selection.shapes.is_empty() || state.selection.shapes == [text.shape]) => vec![text.shape],
        _ => state.selection.shapes.clone(),
    }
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
