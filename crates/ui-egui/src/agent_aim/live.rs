//! An agent's command done through the window itself, as a person does it: the pointer goes to each control and the
//! window gets a real click, drag or key there, so the window's own handlers make the change, on the click.
//!
//! Before the first step the command is run once on the document and taken back: that is the result the agent asked
//! for. Once the last step is done the window's document must equal it. When a command has no way through the window
//! here ([`ROUTES`]), or the way went wrong, the command runs as it is, the pointer stays where it is, and the outcome
//! log says so (`NOROUTE`, `MISMATCH`): the agent always gets the result it asked for.

use std::sync::Arc;

use craft::automation::control::{ControlChannel, ControlRequest, Reply};
use craft::automation::pointer::{self, Keys, Stop, now_at};
use craft::automation::screenshot::settle_ms;
use craft::behavior::PointerButton;
use craft::keymap::{Key, Mods};
use craft::ui::runtime::windows::{Released, WindowHost};
use deckcraft_engine::{DocState, UiRequest};
use deckcraft_model::ShapeId;
use egui::{Context, Pos2, Rect, Vec2, ViewportId};
use serde_json::{Value, json};

use super::{AT_CELL, Find, cell_centre, find, label, landed, named, new_box, plan_route, preset, selected, tab_named, table_at, thumb};
use crate::SlideApp;

/// How a command is done through the window
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// The command's tab, its button, or the opener of its menu or gallery and the item in it
    Ribbon,
    /// A colour menu (its opener's name): a swatch, or the colour typed in its hex box
    Colour(&'static str),
    /// The Home tab's font size box, typed in
    FontSize,
    /// The Font dialog: its fields set one by one, then OK
    FontDialog,
    /// The Shapes gallery's shape, then its box dragged on the slide, then its text typed
    Shape,
    /// Typed at the caret
    Type,
    /// The ribbon tab
    Tab,
    /// The slide's thumbnail
    Thumb,
    /// The shapes clicked, the others with Shift
    Select,
    /// The shape's text double-clicked, then the caret sent to its end
    Edit,
    /// Esc
    Leave,
    /// A way of [`more`]: menus, panes, dialogs, keys, drags and context menus
    More,
}

mod more;
mod shared;

pub(crate) use shared::{Shared, answer_stopped, document, enter, gate, handled, refuse, resume};

/// The commands done through the window, and how; every other command runs as it is. Sorted by command.
const ROUTES: &[(&str, Kind)] = &[
    ("arrange.align", Kind::Ribbon),
    ("arrange.bringForward", Kind::Ribbon),
    ("arrange.bringToFront", Kind::Ribbon),
    ("arrange.distribute", Kind::Ribbon),
    ("arrange.flipHorizontal", Kind::Ribbon),
    ("arrange.flipVertical", Kind::Ribbon),
    ("arrange.group", Kind::Ribbon),
    ("arrange.rotateLeft", Kind::Ribbon),
    ("arrange.rotateRight", Kind::Ribbon),
    ("arrange.sendBackward", Kind::Ribbon),
    ("arrange.sendToBack", Kind::Ribbon),
    ("arrange.ungroup", Kind::Ribbon),
    ("design.colors", Kind::Ribbon),
    ("design.effects", Kind::Ribbon),
    ("design.fonts", Kind::Ribbon),
    ("design.slideSize", Kind::Ribbon),
    ("design.theme", Kind::Ribbon),
    ("design.variant", Kind::Ribbon),
    ("edit.select", Kind::Select),
    ("format.align", Kind::Ribbon),
    ("format.alignLeft", Kind::Ribbon),
    ("format.alignRight", Kind::Ribbon),
    ("format.anchor", Kind::Ribbon),
    ("format.bold", Kind::Ribbon),
    ("format.caps", Kind::FontDialog),
    ("format.case", Kind::Ribbon),
    ("format.clear", Kind::Ribbon),
    ("format.columns", Kind::Ribbon),
    ("format.direction", Kind::Ribbon),
    ("format.fontDialog", Kind::FontDialog),
    ("format.grow", Kind::Ribbon),
    ("format.italic", Kind::Ribbon),
    ("format.justify", Kind::Ribbon),
    ("format.lineSpacing", Kind::Ribbon),
    ("format.shrink", Kind::Ribbon),
    ("format.size", Kind::FontSize),
    ("format.spacing", Kind::Ribbon),
    ("format.strikethrough", Kind::Ribbon),
    ("format.subscript", Kind::Ribbon),
    ("format.superscript", Kind::Ribbon),
    ("format.textShadow", Kind::Ribbon),
    ("format.textWarp", Kind::Ribbon),
    ("format.underline", Kind::Ribbon),
    ("shape.change", Kind::Ribbon),
    ("shape.fill", Kind::Colour("Shape Fill options")),
    ("shape.flip", Kind::Ribbon),
    ("shape.insert", Kind::Shape),
    ("shape.line", Kind::Colour("Shape Outline options")),
    ("slide.go", Kind::Thumb),
    ("slide.layout", Kind::Ribbon),
    ("slide.new", Kind::Ribbon),
    ("table.borders", Kind::Ribbon),
    ("table.cellMargins", Kind::Ribbon),
    ("table.deleteColumn", Kind::Ribbon),
    ("table.deleteRow", Kind::Ribbon),
    ("table.distributeColumns", Kind::Ribbon),
    ("table.distributeRows", Kind::Ribbon),
    ("table.insertColumnLeft", Kind::Ribbon),
    ("table.insertColumnRight", Kind::Ribbon),
    ("table.insertRowAbove", Kind::Ribbon),
    ("table.insertRowBelow", Kind::Ribbon),
    ("table.style", Kind::Ribbon),
    ("text.edit", Kind::Edit),
    ("text.exit", Kind::Leave),
    ("text.insert", Kind::Type),
    ("transition.set", Kind::Ribbon),
    ("view.tab", Kind::Tab),
];

/// Where a step works
#[derive(Clone, Debug)]
enum At {
    /// A ribbon tab, by its name on screen
    Tab(&'static str),
    /// A control by its name
    Named(String, Find),
    /// An item of what the step before opened, by its name
    Item(String),
    /// A text box by its name
    Field(String, Find),
    /// A choice box by its name, not its label
    Choice(String),
    Shape(ShapeId),
    Cell(ShapeId, usize, usize),
    Thumb(usize),
    /// The box the command's `rect` names on the slide, dragged out corner to corner
    NewBox,
    /// The caret of the text being edited
    Caret,
    /// Where the pointer already is
    Here,
    /// A point on the slide, in slide points
    SlidePoint(f64, f64),
    /// A shape's resize handle: 0 top left, then clockwise (1 top, 2 top right, 3 right, 4 bottom right, 5 bottom,
    /// 6 bottom left, 7 left)
    Handle(ShapeId, u8),
    /// A shape's rotation knob above its top side
    Knob(ShapeId),
    /// A vertex of a freeform in Edit Points
    Vertex(ShapeId, usize),
    /// A drawing guide
    Guide(usize),
    /// The current slide's title placeholder (true) or its body placeholder
    Placeholder(bool),
    /// A place the window notes as it draws it (the notes box, the pane)
    Noted(&'static str),
    /// A shape's box moved by a drag: its centre once it is at `[x, y]` (slide points, top left)
    MovedTo(ShapeId, f64, f64),
    /// Where the rotation knob is once the shape is turned to these degrees
    KnobTurned(ShapeId, f64),
    /// The middle of a freeform's straight segment that ends at this vertex
    Segment(ShapeId, usize),
    /// Where a drawing guide is once it is at this place (slide points)
    GuideMoved(usize, f64),
    /// The upper (false) or lower half of a slide's thumbnail
    ThumbHalf(usize, bool),
    /// A place on the selected shape
    Sel(more::Spot),
    /// A cell of the chart's data sheet: its row and column
    Sheet(usize, usize),
    /// A place on the shape the command makes, once it is the one selected: the selected shape whose id is above the
    /// one given (the deck's highest id before), never another shape where it lands
    Made(ShapeId, more::Spot),
    /// The nth control of this name in the pane that shows, top to bottom
    InPane(String, usize),
    /// The nth control of this name, top to bottom
    Nth(String, usize),
    /// The text box of the dialog that shows
    DialogField,
    /// A check box by its name
    Check(String),
    /// The edited text's place `[paragraph, character]`
    InText(usize, usize),
    /// A place in a shape's text, edited or not: `[paragraph, character]`
    Word(ShapeId, usize, usize),
    /// The table size picker's square for `(rows, columns)`
    Grid(usize, usize),
    /// The ribbon row's end chevron, while the ribbon control of this name lies under or past it
    Chevron(String, Find),
    /// A point this far along a control of this name, from its left end (0) to its right (1): a slider's value
    Along(String, f32),
}

/// What a step does there
#[derive(Clone, Debug)]
enum Do {
    Click(Mods),
    Double,
    Drag,
    Type(String),
    /// A key, with the keys it shows beside the pointer
    Key(Key, Mods, &'static str),
    /// A right click, for the place's own menu
    Context,
    /// Three clicks
    Triple,
    /// Pressed here, dragged to the other place, let go
    DragTo(Box<At>),
    /// The pointer goes to the place and rests on it without a click: what the control shows is already so
    Look,
    /// Esc, pressed again while a menu the way opened still shows, each press showing, until none does
    Shut,
    /// The field typed in gives up the keyboard, as a click elsewhere would make it, and keeps its text: no click shows
    Blur,
}

#[derive(Clone, Debug)]
struct Step {
    at: At,
    act: Do,
    done: bool,
    /// Where it was last found on screen, kept once it is done
    rect: Option<Rect>,
    /// Where a drag ends, kept once it is done
    to: Option<Rect>,
    /// Passed with nothing given: a chevron the row did not need
    skipped: bool,
}

impl Step {
    fn new(at: At, act: Do) -> Self {
        Self { at, act, done: false, rect: None, to: None, skipped: false }
    }

    fn click(at: At) -> Self {
        Self::new(at, Do::Click(Mods::default()))
    }

    fn key(key: Key, mods: Mods, shown: &'static str) -> Self {
        Self::new(At::Here, Do::Key(key, mods, shown))
    }

    fn drag(from: At, to: At) -> Self {
        Self::new(from, Do::DragTo(Box::new(to)))
    }

    fn context(at: At) -> Self {
        Self::new(at, Do::Context)
    }
}

/// What the command does to the document, run once and taken back before the window does it
struct Expected {
    before: DocState,
    doc: Arc<deckcraft_model::Presentation>,
    slide: usize,
    /// The shapes selected after it: what a selecting command is checked by
    shapes: Vec<ShapeId>,
    reply: Value,
}

/// The command being done through the window
pub(crate) struct Live {
    id: usize,
    command: String,
    params: Value,
    steps: Vec<Step>,
    expected: Option<Expected>,
    /// The tab `view.tab` opens, checked in place of the document
    tab: Option<&'static str>,
    /// A selecting command: the selection is checked with the document
    selects: bool,
    /// Why it runs as it is, when it has no way through the window
    noroute: Option<String>,
    /// Why it runs at once, without its show: its clicks would break what the person is doing
    hushed: Option<String>,
    /// What the window's result is checked by
    check: more::Check,
    /// A command that names a slide may leave the window on it: a person goes to the slide to work on it
    lenient: bool,
    /// Once the window did its part, the command runs as it is too (a slide show's keys move the show, the command
    /// the document's slide)
    after: bool,
    /// The way ends with a click back on the slide it started from: a plain click, not the way's pick
    back: bool,
    /// Frames the pointer rests on a drag's start once pressed
    dwell: u8,
    /// The step ready to be given with the pointer on its place, and since when (input time): it shows a moment first
    ready: Option<(usize, f64)>,
    /// The drag whose press was timed
    timed: Option<usize>,
    /// Until when the pointer rests on a menu item, lit, before it clicks it (input time, seconds)
    hover_until: f64,
    /// The step the pointer rests on
    resting: Option<usize>,
    /// Until when a value just typed stays in its field before the next step (input time, seconds)
    shown_until: f64,
    /// The Shapes list's item step whose list was put back at its top
    topped: Option<usize>,
    /// Where and when the last click was given: a press there right after it would count as its second click
    clicked_at: Option<(Pos2, f64)>,
    /// The step whose place the pointer is on
    on_step: Option<usize>,
    /// Frames an item has been looked for in its list
    searching: u16,
    /// The step the pointer's show is held for until the window takes it, and since when (input time, seconds)
    held_on: Option<(usize, f64)>,
    /// The key step whose ribbon button was made to give the keyboard back to the text being edited
    freed: Option<usize>,
    /// The window's state before a command that changes only the window, put back when its way goes wrong
    ui_before: Option<crate::UiState>,
    /// How much of a step's text is typed
    typed: usize,
    pressed: bool,
    /// Frames left before the next step
    quiet: u8,
    /// Where the window's pointer was last moved to in a drag
    moved_to: Option<Pos2>,
    /// The pointer waits while the window takes the input of this frame
    hold: bool,
    /// The request, once the pointer has done its part, and since when every step is done
    request: Option<ControlRequest>,
    finished_at: Option<f64>,
    failed: Option<String>,
    /// The step whose click ring was drawn before its click
    rung: Option<usize>,
    /// The look whose rest began with the drawn pointer on it
    checked: Option<usize>,
    /// The look the pointer is coming onto, and since when: its rest begins [`LANDING`] after at most
    landing: Option<(usize, f64)>,
    /// How many times Esc was pressed to close what the way left open
    shut: u8,
    /// The item whose submenu row was clicked again, once, because the item never showed
    reopened: Option<usize>,
    /// When the next character may be typed (input time, seconds)
    next_char: f64,
    /// The step just clicked, where and when, while its ring shows: the ring goes once what it clicked is gone. And
    /// whether it was in a menu or dialog
    ringing: Option<(usize, Pos2, f64, bool)>,
    /// The window's pointer was moved aside once the way was done
    parked: bool,
    /// The key step whose key shows beside the pointer before it is pressed, and since when
    key_shown: Option<(usize, f64)>,
    /// The drag held at its end a moment before it is let go, and until when (input time)
    held_end: Option<usize>,
    end_until: f64,
    /// The step being looked for, and since when (input time): a slow frame does not cut the search short
    sought: Option<(usize, f64)>,
    /// Where the pointer stands, and since when (input time): it stands still on a place once it has stood there a while
    last_at: Option<(Pos2, f64)>,
    /// The step whose place the pointer came onto, and when (input time): how long a pick shows before its click
    arrived: Option<(usize, f64)>,
    /// Whether the step being worked shows in the window this frame
    drawn: bool,
    /// The step the pointer stands on with nothing given to the window, and since when (input time)
    stall: Option<(usize, Option<Pos2>, f64)>,
    /// The longest the pointer stood so in this way: the step and seconds
    stalled: Option<(usize, f64)>,
    /// What the way measured, handed to the window's list each frame
    timings: Vec<Timing>,
    /// When the way started (input time)
    began: f64,
    /// The way started on a slide show the audience sees: nothing of it is drawn there
    in_show: bool,
    /// The new line in a typed text whose Enter shows beside the pointer: the step, the character and since when
    newline: Option<(usize, usize, f64)>,
    /// The step the pointer came onto, lit, before the window is pointed at it, and since when (input time)
    outlined: Option<(usize, f64)>,
    /// A dialog the agent did not open was up as the way started: why the way is not tried under it
    foreign: Option<String>,
    /// Frames the canvas was scrolled towards the way's places
    panned: u16,
    /// Frames a window field was made to give the keyboard back to the slide's text before typing there
    unfocused: u8,
    /// The chevron step, where its ribbon control lay in the row, and since when (input time): the row's scroll glides
    row_seen: Option<(usize, Option<Rect>, f64)>,
}

impl Live {
    /// The pointer has done its part and the window's result is being checked: the next request waits.
    pub(crate) fn answering(&self) -> bool {
        self.request.is_some()
    }

    /// The pointer holds the window's button down in a drag: the canvas shows its values beside it
    pub(crate) fn dragging(&self) -> bool {
        self.pressed
    }
}

/// Where the command being done through the window is, for a recording's log
pub(crate) fn trace(app: &SlideApp, ctx: &Context) -> String {
    let idle = WindowHost::of(ctx).injected_idle();
    let Some(live) = app.agent_live.as_ref() else { return format!("idle={idle} no command") };
    let next = live.steps.iter().position(|step| !step.done);
    let step = next.and_then(|i| live.steps.get(i));
    format!(
        "idle={idle} {} step {next:?} of {} {:?} {:?} at {:?} pressed={} typed={} answering={} noroute={:?} failed={:?} stop={:?} stops={} {:?}",
        live.command,
        live.steps.len(),
        step.map(|step| &step.at),
        step.map(|step| &step.act),
        step.and_then(|step| step.rect),
        live.pressed,
        live.typed,
        live.request.is_some(),
        live.noroute,
        live.failed,
        pointer::stop_now(ctx),
        stops(app, ctx).len(),
        stops(app, ctx).iter().take(6).collect::<Vec<_>>(),
    )
}

/// One command's outcome, for the recording's count
#[derive(Clone, Debug)]
pub struct Outcome {
    pub command: String,
    /// `ROUTED`, `NOROUTE`, `MISMATCH` or `INPUT` (the show's keys)
    pub outcome: &'static str,
    pub why: String,
}

/// A pick's time under the pointer before its click (`HOLD`), or the longest the pointer stood in a way with nothing
/// given to the window (`WAIT`), in seconds of input time
pub struct Timing {
    pub command: String,
    pub step: String,
    pub what: &'static str,
    pub seconds: f64,
    /// The pick was still drawn when it was clicked
    pub drawn: bool,
}

/// Starts, steps and ends the command being done through the window: once a frame, before the pointer is told where
/// to go
pub(crate) fn drive(app: &mut SlideApp, ctx: &Context) {
    // Find shows in its own box here, a word looked up in the Thesaurus pane, the Find box opened: the agent's are
    // acted out, though they only read
    pointer::act_out_reads(ctx, &["text.find", "review.thesaurus", "app.find"]);
    shared::show_return(app);
    if let Some(mut live) = app.agent_live.take() {
        fade_ring(app, ctx, &mut live);
        watch(app, ctx, &mut live);
        app.agent_timings.append(&mut live.timings);
        app.agent_live = Some(live);
    }
    // The agent's own drags land on its values: no smart guide or grid moves them, as no key held for that shows
    app.session.tool.exact = app.agent_live.as_ref().is_some_and(|live| live.noroute.is_none() && live.hushed.is_none());
    if let Some(live) = app.agent_live.as_ref()
        && live.request.is_some()
    {
        return;
    }
    let acting = pointer::acting(ctx);
    let fresh = acting.as_ref().is_some_and(|(id, ..)| app.agent_live.as_ref().is_none_or(|live| live.id != *id));
    if fresh && let Some((id, command, params)) = acting {
        // A command refused for the agent (its undo over the person's change, its Delete of nothing of its own) has no
        // show: it is answered with why
        app.agent_after = None;
        let refused = shared::refusal(app, &command, &params);
        let mut live = start(app, ctx, id, command, params);
        if let Some(why) = refused {
            live.noroute = Some(why);
        }
        keys_on_shape(app, &mut live);
        // Before each show: a command whose clicks would break what the person is doing runs at once, quietly
        if live.noroute.is_none()
            && let Some(why) = shared::clash(app, ctx, &live).or_else(|| covered(app, ctx, &live))
        {
            live.hushed = Some(why);
            pointer::quiet(ctx);
        } else if live.noroute.is_none() {
            // A menu the agent's last route left open closes before this one starts (one the person opened is a clash)
            craft::ui::runtime::overlay::close_popups(ctx);
        }
        file_picked(ctx, &mut live);
        app.agent_live = Some(Box::new(live));
    }
    let Some(mut live) = app.agent_live.take() else { return };
    if std::mem::take(&mut live.hold) {
        pointer::pause(ctx);
    }
    let panning = live.noroute.is_none() && live.hushed.is_none() && pan_to_step(app, ctx, &mut live);
    if panning {
        pointer::pause(ctx);
    } else if live.noroute.is_none() && live.hushed.is_none() && step(app, ctx, &mut live) {
        live.stall = None;
        app.hold_agent_scope();
    }
    // Every frame while the way goes on: a window that draws only when asked never leaves a step waiting for a frame
    ctx.request_repaint();
    // The last pick given, in a menu that closed over the slide list or the slide: the pointer goes on to what it works
    // on at once, not left standing on the thumbnail that shows where the pick was until the answer
    if app.agent_after.is_none() && live.noroute.is_none() && live.hushed.is_none() && live.steps.iter().all(|step| step.done) {
        app.agent_after = after_pick(app, ctx, &live);
    }
    app.agent_live = Some(live);
}

/// The commands whose picture the window takes only from the system's own file dialog
const FROM_FILE: [&str; 10] = [
    "insert.picture",
    "picture.change",
    "insert.audio",
    "insert.video",
    "insert.photoAlbum",
    "slide.reuse",
    "review.compare",
    "file.save",
    "file.saveAs",
    "file.export",
];

/// A file read or written: the window's way opens the system's file dialog, which the agent never drives (a picture,
/// a clip, the album's pictures, the deck reused or compared, a save or an export). The command runs at once, quietly,
/// with no show
fn file_picked(ctx: &Context, live: &mut Live) {
    if FROM_FILE.contains(&live.command.as_str()) && live.hushed.is_none() && live.noroute.as_deref() == Some(NO_WAY) {
        live.noroute = None;
        live.hushed = Some("its picture comes from a file the system's file dialog picks, which the agent never drives".to_owned());
        pointer::quiet(ctx);
    }
}

/// Why a command with no way through the window runs as it is
const NO_WAY: &str = "no way through the window for these values";

/// The next step's place on the slide is outside the canvas shown (a zoomed-in view): the canvas scrolls to bring it to
/// the middle, as a scroll bar dragged there would. Whether it scrolled this frame
fn pan_to_step(app: &mut SlideApp, ctx: &Context, live: &mut Live) -> bool {
    // A place the canvas cannot scroll to (past its margin) is left after a second of trying
    if live.pressed || app.show.is_some() || live.panned >= PAN_FRAMES {
        return false;
    }
    let Some(i) = live.steps.iter().position(|step| !step.done) else { return false };
    let step = &live.steps[i];
    if !matches!(step.at, At::Shape(_) | At::Cell(..) | At::Sel(_) | At::Made(..) | At::Caret) {
        return false;
    }
    let before = i.checked_sub(1).and_then(|b| live.steps[b].rect);
    let (Some(canvas), Some(at)) = (app.canvas_rect(), place(app, ctx, &step.at, before, &live.params).map(|rect| rect.center())) else {
        return false;
    };
    if !at.is_finite() || canvas.shrink(24.0).contains(at) {
        return false;
    }
    let view = app.canvas_view;
    let by = view.to_doc(at) - view.to_doc(canvas.center());
    // At once, before the pointer sets out: a stop off the window is one it never goes to
    app.canvas_view.center += by;
    live.panned += 1;
    ctx.request_repaint();
    true
}

/// The most frames a way scrolls the canvas towards its places
const PAN_FRAMES: u16 = 60;

/// What covers the editor a way would click in, when the way did not open it: a running slide show (no input of the
/// agent's ever reaches the show, only its own keys), a modal dialog, the command palette, the File screen or Reading
/// view. The command is done at once, without its show, and what covers the editor stays as it is. Checked per
/// command: once it is gone the next command is shown again
fn covered(app: &SlideApp, ctx: &Context, live: &Live) -> Option<String> {
    let clicks = live.steps.iter().any(|step| !matches!(step.act, Do::Key(..) | Do::Shut));
    let command = live.command.as_str();
    if live.in_show && clicks {
        return Some("a slide show is running: the editor command gets no input, the show stays as it is".to_owned());
    }
    if live.foreign.is_some() && crate::dialogs::modal_open(ctx) {
        return live.foreign.clone();
    }
    if app.palette_open && command != "app.palette" {
        return Some("the command palette covers the window".to_owned());
    }
    if app.backstage_open() && !command.starts_with("file.") && command != "app.backstage" {
        return Some("the File screen covers the window".to_owned());
    }
    let reading = app.show.as_ref().is_some_and(|show| show.reading);
    let for_view = command.starts_with("view.") || command.starts_with("show.") || matches!(command, "slide.next" | "slide.previous");
    (reading && clicks && !for_view).then(|| "Reading view covers the editor".to_owned())
}

/// A click's ring shows only while what it clicked does: once that is gone (a menu closed, the ribbon changed, a view
/// ended) the ring goes, and the window's pointer leaves the control that came under it, whose tooltip would open
fn fade_ring(app: &SlideApp, ctx: &Context, live: &mut Live) {
    let Some((i, at, when, popup)) = live.ringing else { return };
    let shown = ctx.input(|input| input.time) - when;
    let gone = !clicked_shows(app, ctx, live, i, at);
    // The last click's control is gone: the window's pointer leaves what came under it at once, before the answer.
    // Mid-way it stays, as the next step moves it
    if gone {
        park_aside(app, ctx, live);
    }
    if shown > RING_SHOWN || live.pressed {
        live.ringing = None;
        return;
    }
    // A click that changes its own control (a lock, an eye) has its ring seen a moment all the same; one in a menu or
    // dialog goes with it at once, never left over what shows under the menu once it closed
    if !gone || (shown < RING_LEAST && !popup && !in_popup(ctx, at)) {
        return;
    }
    live.ringing = None;
    pointer::unring(ctx);
}

/// Whether the control step `i` clicked at `at` still shows there
fn clicked_shows(app: &SlideApp, ctx: &Context, live: &Live, i: usize, at: Pos2) -> bool {
    let Some(step) = live.steps.get(i) else { return false };
    let before = i.checked_sub(1).and_then(|b| live.steps[b].rect);
    place(app, ctx, &step.at, before, &live.params).is_some_and(|rect| rect.expand(12.0).contains(at))
}

/// Once every step is done, the window's pointer goes to the canvas's corner, once: the control its last click left
/// it over (a menu's pick, a ribbon that changed) would open its tooltip under it
fn park_aside(app: &SlideApp, ctx: &Context, live: &mut Live) {
    if live.parked || !live.steps.iter().all(|step| step.done) {
        return;
    }
    if let Some(aside) = app.canvas_rect().map(|canvas| canvas.left_top() + Vec2::splat(6.0)) {
        WindowHost::of(ctx).inject_move(ViewportId::ROOT, aside, Mods::default(), 0.0);
        live.parked = true;
    }
}

/// How long after a click its ring may still show
const RING_SHOWN: f64 = 0.7;
/// How long a click's ring shows at least, once its control is gone, but in a menu or dialog that closed
const RING_LEAST: f64 = 0.35;

/// Keys that act on the selected shape (Esc out of its text, Delete, select all, copy, cut, duplicate) are pressed with
/// the pointer on that shape, where their keys show: only the keys a way starts with, before a click changes what is
/// selected
fn keys_on_shape(app: &SlideApp, live: &mut Live) {
    let Some(state) = app.session.active().filter(|_| app.show.is_none()) else { return };
    let editing = state.selection.text.as_ref().filter(|text| !text.notes).map(|text| text.shape);
    let target = editing.or_else(|| state.selection.shapes.first().copied());
    let size = state.doc.slide_size;
    for step in live.steps.iter_mut().take_while(|step| matches!(step.act, Do::Key(..))) {
        if !matches!(step.at, At::Here) {
            continue;
        }
        let Do::Key(key, ..) = step.act else { continue };
        // The arrows nudge a shape, but move the caret in its text
        let arrow = matches!(key, Key::Left | Key::Right | Key::Up | Key::Down);
        let on_shape = matches!(key, Key::Escape | Key::Delete | Key::A | Key::C | Key::X | Key::D) || (arrow && state.selection.text.is_none());
        // Keys that work in the text being edited are pressed with the pointer at its caret
        let in_text = editing.is_some() && (arrow || matches!(key, Key::Backspace | Key::Delete | Key::Home | Key::End));
        step.at = match target {
            Some(_) if in_text => At::Caret,
            Some(id) if on_shape => At::Shape(id),
            // Nothing selected: a key for the whole slide (select all, delete) is pressed with the pointer on it
            None if matches!(key, Key::A | Key::Delete) && app.ui.view == crate::ViewMode::Normal => {
                At::SlidePoint(size.width / 2.0, size.height / 2.0)
            }
            _ => continue,
        };
    }
}

/// The way through the window for a command, and what it should come to
fn start(app: &mut SlideApp, ctx: &Context, id: usize, command: String, params: Value) -> Live {
    // The box the agent's last way opened and left for the person (Find, Zoom) shuts before this way, as its menu would
    if let Some(key) = app.agent_dialog.take()
        && crate::dialogs::top_key(ctx).as_deref() == Some(key)
    {
        crate::dialogs::close_top(ctx);
    }
    let mut live = Live {
        id,
        command,
        params,
        steps: Vec::new(),
        expected: None,
        tab: None,
        selects: false,
        noroute: None,
        hushed: None,
        check: more::Check::Doc,
        lenient: false,
        after: false,
        back: false,
        dwell: 0,
        ready: None,
        timed: None,
        hover_until: 0.0,
        resting: None,
        shown_until: 0.0,
        clicked_at: None,
        topped: None,
        on_step: None,
        searching: 0,
        held_on: None,
        freed: None,
        ui_before: None,
        typed: 0,
        pressed: false,
        quiet: 0,
        moved_to: None,
        hold: false,
        request: None,
        finished_at: None,
        failed: None,
        rung: None,
        checked: None,
        landing: None,
        shut: 0,
        reopened: None,
        next_char: 0.0,
        ringing: None,
        parked: false,
        key_shown: None,
        held_end: None,
        end_until: 0.0,
        sought: None,
        last_at: None,
        arrived: None,
        drawn: false,
        stall: None,
        stalled: None,
        timings: Vec::new(),
        began: ctx.input(|input| input.time),
        in_show: super::presenting(app),
        newline: None,
        outlined: None,
        foreign: crate::dialogs::top_dialog(ctx)
            .filter(|_| !crate::dialogs::update_prompt_open(ctx))
            .map(|id| format!("a dialog the agent did not open covers the window ({id:?})")),
        panned: 0,
        unfocused: 0,
        row_seen: None,
    };
    let kind = if more::first(&live.command, &live.params) {
        Kind::More
    } else {
        ROUTES.binary_search_by(|(name, _)| name.cmp(&live.command.as_str())).ok().map_or(Kind::More, |at| ROUTES[at].1)
    };
    live.selects = kind == Kind::Select;
    if kind == Kind::More {
        more::start(app, ctx, &mut live);
        back_after_delete(&mut live);
        if live.steps.is_empty() && live.noroute.is_none() {
            live.noroute = Some(NO_WAY.to_owned());
        }
        unfold_ribbon(app, &mut live);
        squeeze(ctx, &mut live);
        pin_made(&mut live);
        return live;
    }
    if kind == Kind::Tab {
        let tab = live.params.get("tab").and_then(Value::as_str).and_then(tab_named);
        live.tab = tab.map(|(id, _)| id);
        live.steps = tab.map(|(_, name)| Step::click(At::Tab(name))).into_iter().collect();
    } else {
        let opened = (kind == Kind::FontDialog).then(|| font_opened(app)).flatten();
        // The dialog's OK sends every field it shows
        let chain = match &opened {
            Some(opened) => vec![("format.fontDialog".to_owned(), merged(opened, &live.params))],
            None => vec![(live.command.clone(), live.params.clone())],
        };
        match dry_run(app, &chain) {
            Ok(expected) => live.expected = Some(expected),
            Err(error) => live.noroute = Some(format!("the command fails: {error}")),
        }
        if live.noroute.is_some() {
            return live;
        }
        live.steps = steps(app, ctx, kind, &live.command, &live.params, opened.as_ref()).unwrap_or_default();
    }
    if live.steps.is_empty() {
        live.noroute = Some(NO_WAY.to_owned());
    }
    unfold_ribbon(app, &mut live);
    squeeze(ctx, &mut live);
    pin_made(&mut live);
    live
}

/// The most chevron clicks a way keeps for each ribbon control: one group a click
const CHEVRONS: usize = 6;
/// A window narrower than this may squeeze a tab's row under its end chevrons, in points
const NARROW: f32 = 1400.0;

/// A narrow window's ribbon row shows only part of its groups, the rest under or past its end chevrons: before each
/// ribbon control the way clicks, a few chevron steps, each clicked only while the control is still hidden and passed
/// at once, with nothing given, when it shows. The way's stops are fixed once planned, so they are planned with it
fn squeeze(ctx: &Context, live: &mut Live) {
    let chevron = ["Scroll ribbon right", "Scroll ribbon left"].into_iter().any(|name| super::chevron_rect(ctx, name).is_some());
    if live.noroute.is_some() || (ctx.content_rect().width() >= NARROW && !chevron) {
        return;
    }
    let mut i = 0;
    while i < live.steps.len() {
        // Past the ribbon: a menu's items, a dialog's fields
        if matches!(live.steps[i].at, At::Item(_) | At::Field(..) | At::Choice(_) | At::Check(_) | At::DialogField) {
            return;
        }
        if let At::Named(name, how) = &live.steps[i].at
            && !name.starts_with("Scroll ribbon")
        {
            let slot = Step::click(At::Chevron(name.clone(), *how));
            for _ in 0..CHEVRONS {
                live.steps.insert(i, slot.clone());
            }
            i += CHEVRONS;
        }
        i += 1;
    }
}

/// A chevron step's stop: a press only while it is the one being worked, with its control hidden; a stay, taking no
/// time, once passed or while its control shows whole; else a place to come
fn chevron_stop(ctx: &Context, step: &Step, current: bool) -> Option<Stop> {
    let At::Chevron(name, how) = &step.at else { return None };
    let stop = if step.skipped {
        Stop::Stay
    } else if step.done {
        step.rect.map_or(Stop::Stay, Stop::Press)
    } else if let Some(rect) = super::squeezed(ctx, name, *how).filter(|_| current) {
        Stop::Press(rect)
    } else if super::find_laid(ctx, name, *how).is_some() && super::squeezed(ctx, name, *how).is_none() {
        Stop::Stay
    } else {
        Stop::Later(name_of(&step.at))
    };
    Some(stop)
}

/// How long the row stands still after a chevron's click before the control is looked at again, in seconds
const ROW_STILL: f64 = 0.15;
/// How long a chevron step waits for its control to be laid out at all before it is passed, in seconds
const ROW_ABSENT: f64 = 0.5;

/// A chevron step: clicked while its ribbon control still lies under or past the row's end chevron, once the row stands
/// still after the chevron clicked before it; passed at once, with the chevron steps after it, with nothing given, once
/// the control shows whole. True while it waits or once it is passed, false when the chevron is to be clicked as any
/// step (and for any other step)
fn chevron_step(ctx: &Context, live: &mut Live, i: usize) -> bool {
    let At::Chevron(name, how) = &live.steps[i].at else { return false };
    let (name, how) = (name.clone(), *how);
    let now = ctx.input(|input| input.time);
    let laid = super::find_laid(ctx, &name, how);
    if live.row_seen.is_none_or(|(step, rect, _)| step != i || rect != laid) {
        live.row_seen = Some((i, laid, now));
    }
    let since = live.row_seen.map_or(now, |(.., since)| since);
    let scrolled = i.checked_sub(1).is_some_and(|b| matches!(live.steps[b].at, At::Chevron(..)) && !live.steps[b].skipped);
    let wait = match laid {
        None => ROW_ABSENT,
        Some(_) if scrolled => ROW_STILL,
        Some(_) => 0.0,
    };
    if now - since < wait {
        return true;
    }
    if laid.is_some() && super::squeezed(ctx, &name, how).is_some() {
        return false;
    }
    for step in live.steps[i..].iter_mut().take_while(|step| matches!(step.at, At::Chevron(..))) {
        step.done = true;
        step.skipped = true;
        step.rect = None;
    }
    true
}

/// The person collapsed the ribbon, which then shows only its tabs: a way through its controls double-clicks a tab to
/// open it first, and double-clicks it again at the end, so the person's ribbon is collapsed as they left it
fn unfold_ribbon(app: &SlideApp, live: &mut Live) {
    if !app.ui.ribbon_collapsed || live.noroute.is_some() || matches!(live.command.as_str(), "view.collapseRibbon" | "view.tab") {
        return;
    }
    let ribbon = |step: &Step| matches!(step.at, At::Tab(_) | At::Named(..));
    let Some(first) = live.steps.iter().position(ribbon) else { return };
    let tab = match live.steps[first].at {
        At::Tab(name) => Some(name),
        _ => tab_named(&app.ui.tab).map(|(_, name)| name),
    };
    let Some(tab) = tab else { return };
    live.steps.insert(first, Step::new(At::Tab(tab), Do::Double));
    if matches!(live.steps.get(first + 1).map(|step| &step.at), Some(At::Tab(name)) if *name == tab) {
        live.steps.remove(first + 1);
    }
    let last = live.steps.iter().rev().find_map(|step| if let At::Tab(name) = step.at { Some(name) } else { None }).unwrap_or(tab);
    live.steps.push(Step::new(At::Tab(last), Do::Double));
}

/// Slides deleted on the way to them from another slide, the person's: the pointer clicks that slide's thumbnail last,
/// so the editor goes back to where the person was, as shown, and the command leaves it there
fn back_after_delete(live: &mut Live) {
    if live.command != "slide.delete" || live.noroute.is_some() {
        return;
    }
    let Some(expected) = live.expected.as_mut() else { return };
    let was = expected.before.selection.slide;
    let before = &expected.before.doc.slides;
    let (Some(was_id), Some(now)) = (before.get(was).map(|slide| slide.id), Some(&expected.doc.slides)) else { return };
    let Some(back) = now.iter().position(|slide| slide.id == was_id) else { return };
    if back == expected.slide || !live.steps.iter().any(|step| matches!(step.at, At::Thumb(at) if at != was)) {
        return;
    }
    expected.slide = back;
    expected.shapes.clear();
    live.steps.push(Step::click(At::Thumb(back)));
}

/// Find's dialog shows its first match: on another slide than the command's own, the window goes there on the way
fn finds_elsewhere(live: &Live, slide: usize) -> bool {
    let first = live.expected.as_ref().and_then(|expected| expected.reply.as_array()?.first()?.get("slide")?.as_u64());
    live.command == "text.find" && first.is_some_and(|first| usize::try_from(first).is_ok_and(|first| first != slide))
}

/// Steps on the selected shape work on the one shape the command makes, when it makes one: where it lands there may be
/// an older shape, which the pointer must not take for it
fn pin_made(live: &mut Live) {
    back_to_slide(live);
    let Some(expected) = live.expected.as_ref() else { return };
    let [made] = expected.shapes[..] else { return };
    if expected.before.doc.slides.iter().any(|slide| slide.shapes.iter().any(|shape| shape.id == made)) {
        return;
    }
    // The window gives the shape an id of its own, above every id the deck had before: the trial run's id is not it
    let made = ShapeId(expected.before.doc.next_id);
    for step in &mut live.steps {
        if let At::Sel(spot) = step.at {
            step.at = At::Made(made, spot);
        }
        if let Do::DragTo(to) = &mut step.act
            && let At::Sel(spot) = **to
        {
            **to = At::Made(made, spot);
        }
    }
}

/// A way that clicks another slide's thumbnail (to reach a shape there, or for its menu) for a command that leaves the
/// slide as it was: the pointer clicks the slide's own thumbnail last, so the editor goes back to it as shown, not by
/// itself at the answer
fn back_to_slide(live: &mut Live) {
    let Some(expected) = live.expected.as_ref() else { return };
    let slide = expected.slide;
    if expected.before.selection.slide != slide {
        return;
    }
    let away = live.steps.iter().any(|step| matches!(step.at, At::Thumb(at) if at != slide) && matches!(step.act, Do::Click(_) | Do::Context));
    let drags = live.steps.iter().any(|step| matches!(step.act, Do::DragTo(_)) && matches!(step.at, At::Thumb(_)));
    // A pane opened on the way (Design Ideas) narrows the list: the slide's thumbnail may be cut off at its edge by then
    let pane = live.steps.iter().any(|step| matches!(step.at, At::InPane(..)));
    if (away || finds_elsewhere(live, slide)) && !drags && !pane {
        live.steps.push(Step::click(At::Thumb(slide)));
        live.back = true;
    }
}

/// Runs the commands on the document and takes them back: the result the window must come to, and the first one's
/// answer
fn dry_run(app: &mut SlideApp, chain: &[(String, Value)]) -> Result<Expected, String> {
    let before = app.session.active().ok_or("no presentation is open")?.clone();
    let (requests, journal) = (app.session.ui_requests.len(), app.session.journal.len());
    // The Format Painter's pick is the session's, not the presentation's: the trial run must not arm it, or the
    // window's own click would turn it off again
    let painter = app.session.painter.clone();
    // The Animation Painter's pick too: the trial apply must not use it up before the window's click
    let anim_painter = app.session.anim_painter.clone();
    // Each paste of the same copy goes a step further off it: the trial run's paste must not count, or the window's
    // would go two steps
    let pastes = app.session.clipboard.pastes;
    let mut reply = Err("nothing to run".to_owned());
    for (i, (command, params)) in chain.iter().enumerate() {
        let done = app.session.execute(command, params).map_err(|e| e.to_string());
        if i == 0 {
            reply = done;
        } else if let Err(error) = done {
            reply = Err(error);
        }
        if reply.is_err() {
            break;
        }
    }
    let after = app.session.active().map(|state| (state.doc.clone(), state.selection.slide, sorted(&state.selection.shapes)));
    if let Some(state) = app.session.active_mut() {
        *state = before.clone();
    }
    app.session.ui_requests.truncate(requests);
    app.session.journal.truncate(journal);
    app.session.painter = painter;
    app.session.anim_painter = anim_painter;
    app.session.clipboard.pastes = pastes;
    let (doc, slide, shapes) = after.ok_or("no presentation is open")?;
    Ok(Expected { before, doc, slide, shapes, reply: reply? })
}

fn sorted(ids: &[ShapeId]) -> Vec<ShapeId> {
    let mut ids = ids.to_vec();
    ids.sort_by_key(|id| id.0);
    ids
}

/// The values the Font dialog opens with for the selection, as its fields hold them
fn font_opened(app: &mut SlideApp) -> Option<Value> {
    let (requests, journal) = (app.session.ui_requests.len(), app.session.journal.len());
    let _ = app.session.execute("format.fontDialog", &json!({}));
    let shown = app.session.ui_requests.get(requests..).into_iter().flatten().find_map(|request| match request {
        UiRequest::Dialog { id, params } if id == "font" => Some(params.clone()),
        _ => None,
    });
    app.session.ui_requests.truncate(requests);
    app.session.journal.truncate(journal);
    let shown = shown?;
    let text = |key: &str| shown[key].as_str().unwrap_or("none").to_owned();
    Some(json!({
        "family": shown["family"].as_str().unwrap_or("").trim(),
        "size": shown["size"].as_f64().unwrap_or(18.0),
        "bold": shown["bold"].as_bool().unwrap_or(false),
        "italic": shown["italic"].as_bool().unwrap_or(false),
        "underline": text("underline"),
        "strike": text("strike"),
        "baseline": text("baseline"),
        "caps": text("caps"),
        "spacing": shown["spacing"].as_f64().unwrap_or(0.0),
    }))
}

/// What the Font dialog's OK sends once the command's values are set in it: every field
fn merged(opened: &Value, params: &Value) -> Value {
    let mut all = opened.clone();
    if let (Some(all), Some(given)) = (all.as_object_mut(), params.as_object()) {
        for (key, value) in given {
            if let Some(slot) = all.get_mut(key.as_str()) {
                *slot = value.clone();
            }
        }
    }
    all
}

/// The steps of a command, or none when this way cannot do its values
fn steps(app: &SlideApp, ctx: &Context, kind: Kind, command: &str, params: &Value, opened: Option<&Value>) -> Option<Vec<Step>> {
    match kind {
        Kind::Ribbon => ribbon(app, ctx, command, params),
        Kind::Colour(opener) => colour(app, command, params, opener),
        Kind::FontSize => font_size(app, params),
        Kind::FontDialog => font_dialog(app, params, opened?),
        Kind::Shape => new_shape(app, params),
        Kind::Type => typing(app, params),
        Kind::Thumb => {
            let index = params.get("index").and_then(Value::as_u64)? as usize;
            // A thumbnail the list does not show is scrolled to on the way
            (index < app.session.active()?.doc.slides.len()).then_some(())?;
            Some(vec![Step::click(At::Thumb(index))])
        }
        Kind::Select => only(params, &[]).then(|| selecting_now(app, command, params, true)).filter(|steps| !steps.is_empty()),
        Kind::Edit => editing_text(app, params),
        Kind::Leave => {
            let editing = app.session.active().is_some_and(|state| state.selection.text.is_some());
            (editing && only(params, &[])).then(|| vec![Step::key(Key::Escape, Mods::default(), "Esc")])
        }
        Kind::Tab | Kind::More => None,
    }
}

/// A double click in the shape's text, then Ctrl+End when the caret goes to the end
fn editing_text(app: &SlideApp, params: &Value) -> Option<Vec<Step>> {
    if !only(params, &["end"]) {
        return None;
    }
    let named = named(params);
    let ids = if named.is_empty() { app.session.active()?.selection.shapes.clone() } else { named };
    let [id] = ids.as_slice() else { return None };
    Some(text_steps(*id, params))
}

fn text_steps(id: ShapeId, params: &Value) -> Vec<Step> {
    let mut out = vec![Step::new(At::Shape(id), Do::Double)];
    if params.get("end").and_then(Value::as_bool) == Some(true) {
        out.push(Step::key(Key::End, Mods { cmd: true, ..Mods::default() }, "Ctrl+End"));
    }
    out
}

/// Only these keys of the command's values: the way cannot set any other
fn only(params: &Value, keys: &[&str]) -> bool {
    params.as_object().is_none_or(|given| given.keys().all(|key| ["id", "ids"].contains(&key.as_str()) || keys.contains(&key.as_str())))
}

/// The shapes a command names clicked first when the selection is not them: the first, then the others with Shift
fn selecting(app: &SlideApp, command: &str, params: &Value) -> Vec<Step> {
    selecting_now(app, command, params, false)
}

/// The shapes a command names clicked first (`always`: even when they are the selection already), on their slide
fn selecting_now(app: &SlideApp, command: &str, params: &Value, always: bool) -> Vec<Step> {
    if AT_CELL.contains(&command) {
        let (id, row, col) = table_at(app, params);
        let editing = app.session.active().and_then(|state| state.selection.text.as_ref().and_then(|text| text.cell.map(|cell| (text.shape, cell))));
        return id.filter(|id| editing != Some((*id, (row, col)))).map(|id| Step::click(At::Cell(id, row, col))).into_iter().collect();
    }
    let mut ids = named(params);
    let mut now = selected(app);
    ids.sort_by_key(|id| id.0);
    now.sort_by_key(|id| id.0);
    if ids.is_empty() || (ids == now && !always) {
        return Vec::new();
    }
    let shift = Mods { shift: true, ..Mods::default() };
    let mut out: Vec<Step> = more::slide_of(app, ids[0])
        .filter(|slide| app.session.active().is_some_and(|state| state.selection.slide != *slide))
        .map(|slide| Step::click(At::Thumb(slide)))
        .into_iter()
        .collect();
    let here = out.is_empty();
    let ctrl = Mods { cmd: true, ..Mods::default() };
    let mut in_pane = false;
    for (i, id) in ids.iter().enumerate() {
        // A shape no click on the slide takes (hidden behind another, inside a group): its row in the Selection pane,
        // the pane opened first when it is shut
        let shape = app.session.active().and_then(|state| state.shape(*id));
        let name = shape.map(|shape| shape.name.clone());
        // A group one of whose shapes is selected: a click on it would go on working in the group, on that shape
        let inside = shape.is_some_and(|shape| shape.children().iter().any(|child| now.contains(&child.id)));
        if here
            && (inside || more::shape_point(app, *id).is_none())
            && let Some(name) = name
        {
            if in_pane {
                out.push(Step::new(At::InPane(name, 0), Do::Click(ctrl)));
                continue;
            }
            if more::pane_row(app, &mut out, name, if i == 0 { Mods::default() } else { ctrl }).is_some() {
                in_pane = true;
                continue;
            }
        }
        out.push(Step::new(At::Shape(*id), Do::Click(if i == 0 { Mods::default() } else { shift })));
    }
    out
}

/// The Home tab, unless the tab that shows now holds the control too
fn home_unless(app: &SlideApp, also: &[&str]) -> Option<Step> {
    let tab = app.ui.tab.as_str();
    (tab != "Home" && !also.contains(&tab)).then(|| Step::click(At::Tab("Home")))
}

/// A tab, a button, or an opener and its item, as the window names them for the command
fn ribbon(app: &SlideApp, ctx: &Context, command: &str, params: &Value) -> Option<Vec<Step>> {
    if let Some(item) = ARRANGE.iter().find(|(id, _)| *id == command).map(|(_, item)| *item) {
        return Some(arrange(app, command, params, item));
    }
    let route = plan_route(app, ctx, command, params);
    // Rotate and flip on what the Shape Format tab does not come with (a picture): Home, Arrange, its Rotate submenu,
    // the item
    let kinds = if named(params).is_empty() { selected(app) } else { named(params) };
    let shaped = kinds.iter().any(|id| {
        app.session.active().and_then(|state| state.shape(*id)).is_some_and(|shape| {
            matches!(
                shape.kind,
                deckcraft_model::ShapeKind::Shape | deckcraft_model::ShapeKind::Group { .. } | deckcraft_model::ShapeKind::Connector { .. }
            )
        })
    });
    if let Some(entry) = ROTATE.iter().find(|(id, _)| *id == command).map(|(_, entry)| *entry)
        && (route.opener.as_deref() == Some("Arrange") || !shaped)
    {
        let mut out = selecting(app, command, params);
        out.extend(home_unless(app, &[]));
        out.push(Step::click(At::Named("Arrange".to_owned(), Find::First)));
        out.push(Step::new(At::Item("Rotate".to_owned()), Do::Look));
        out.push(Step::click(At::Item(entry.to_owned())));
        return Some(out);
    }
    if route.dialog || (route.opener.is_none() && route.item.is_none()) {
        return None;
    }
    let mut out = selecting(app, command, params);
    out.extend(route.tab.map(|(_, name)| Step::click(At::Tab(name))));
    if let Some(opener) = route.opener {
        let name = if opener.is_empty() { label(command)?.to_owned() } else { opener };
        out.push(Step::click(At::Named(name, route.find)));
    }
    out.extend(route.item.map(|item| Step::click(At::Item(item))));
    Some(out)
}

/// The order and group commands, by their item in the Home tab's Arrange menu
const ARRANGE: [(&str, &str); 6] = [
    ("arrange.bringForward", "Bring Forward"),
    ("arrange.bringToFront", "Bring to Front"),
    ("arrange.group", "Group"),
    ("arrange.sendBackward", "Send Backward"),
    ("arrange.sendToBack", "Send to Back"),
    ("arrange.ungroup", "Ungroup"),
];

/// The rotate and flip commands, by their item in the Arrange menu's Rotate submenu
const ROTATE: [(&str, &str); 4] = [
    ("arrange.flipHorizontal", "Flip Horizontal"),
    ("arrange.flipVertical", "Flip Vertical"),
    ("arrange.rotateLeft", "Rotate Left 90°"),
    ("arrange.rotateRight", "Rotate Right 90°"),
];

/// Home, Arrange, the item: the same menu at every window width, where the Shape Format tab's Arrange group folds
fn arrange(app: &SlideApp, command: &str, params: &Value, item: &str) -> Vec<Step> {
    let mut out = selecting(app, command, params);
    out.extend(home_unless(app, &[]));
    out.push(Step::click(At::Named("Arrange".to_owned(), Find::First)));
    out.push(Step::click(At::Item(item.to_owned())));
    out
}

/// A colour given as `#RRGGBB` (or without the `#`), in capitals without the `#`
fn hex(params: &Value) -> Option<String> {
    let color = params.get("color")?.as_str()?.trim_start_matches('#');
    (color.len() == 6 && color.chars().all(|c| c.is_ascii_hexdigit())).then(|| color.to_ascii_uppercase())
}

/// The colour menu: the standard swatch of that colour, else the colour typed in the menu's hex box
fn colour(app: &SlideApp, command: &str, params: &Value, opener: &str) -> Option<Vec<Step>> {
    if !only(params, &["color"]) {
        return None;
    }
    let color = hex(params)?;
    let mut out = selecting(app, command, params);
    out.extend(home_unless(app, &["Shape Format"]));
    out.push(Step::click(At::Named(opener.to_owned(), Find::First)));
    let standard = craft::drawingml::color::STANDARD_COLORS.iter().find(|(rgba, _)| format!("{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b) == color);
    match standard {
        Some((_, name)) => out.push(Step::click(At::Item((*name).to_owned()))),
        None => hex_field(&mut out, &color),
    }
    Some(out)
}

/// A text box clicked, its text selected and typed over, then Enter when it takes the value on Enter
fn typed_field(out: &mut Vec<Step>, at: At, text: &str, enter: bool) {
    let cmd = Mods { cmd: true, ..Mods::default() };
    out.push(Step::click(at));
    out.push(Step::key(Key::A, cmd, "Ctrl+A"));
    out.push(Step::new(At::Here, Do::Type(text.to_owned())));
    if enter {
        out.push(Step::key(Key::Enter, Mods::default(), "Enter"));
    }
}

/// A colour's hex box, in a colour menu: three clicks take its old text (Ctrl+A there would reach the window and
/// close the menu), then the hex typed and Enter
fn hex_field(out: &mut Vec<Step>, hex: &str) {
    out.push(Step::new(At::Field("More Colors…".to_owned(), Find::First), Do::Triple));
    out.push(Step::new(At::Here, Do::Type(hex.to_owned())));
    out.push(Step::key(Key::Enter, Mods::default(), "Enter"));
}

/// A number as a person types it: `32`, `10.5`
fn number(value: f64) -> String {
    if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value}") }
}

fn font_size(app: &SlideApp, params: &Value) -> Option<Vec<Step>> {
    if !only(params, &["size"]) {
        return None;
    }
    let size = params.get("size")?.as_f64()?;
    let mut out = selecting(app, "format.size", params);
    out.extend(home_unless(app, &[]));
    // A size the list offers is picked from it, as the box opens its list on a click; another is typed
    if deckcraft_engine::cmd::format::SIZES.iter().any(|offered| (offered - size).abs() < 1e-6) {
        out.push(Step::click(At::Field("Font size".to_owned(), Find::First)));
        out.push(Step::click(At::Item(size.to_string())));
    } else {
        typed_field(&mut out, At::Field("Font size".to_owned(), Find::First), &number(size), true);
    }
    Some(out)
}

/// The Font dialog's choice boxes: the field, its name in the dialog, and its options by value
const FONT_CHOICES: [(&str, &str, &[(&str, &str)]); 4] = [
    (
        "underline",
        "Underline",
        &[("none", "None"), ("sng", "Single"), ("dbl", "Double"), ("heavy", "Heavy"), ("dotted", "Dotted"), ("dash", "Dash"), ("wavy", "Wavy")],
    ),
    ("strike", "Strikethrough", &[("none", "None"), ("sng", "Single"), ("dbl", "Double")]),
    ("baseline", "Baseline", &[("none", "None"), ("super", "Superscript"), ("sub", "Subscript")]),
    ("caps", "Caps", &[("none", "None"), ("small", "Small caps"), ("all", "All caps")]),
];

/// Font…, then each field the command sets that the dialog does not already show, then OK
fn font_dialog(app: &SlideApp, params: &Value, opened: &Value) -> Option<Vec<Step>> {
    if !only(params, &["size", "bold", "italic", "underline", "strike", "baseline", "caps"]) {
        return None;
    }
    let mut out = selecting(app, "format.fontDialog", params);
    out.extend(home_unless(app, &[]));
    out.push(Step::click(At::Named("Font…".to_owned(), Find::First)));
    if let Some(size) = params.get("size").and_then(Value::as_f64).filter(|size| Some(*size) != opened["size"].as_f64()) {
        typed_field(&mut out, At::Field("Size".to_owned(), Find::Lowest), &number(size), false);
    }
    for (key, name) in [("bold", "Bold"), ("italic", "Italic")] {
        // A box that already shows the value is left as it is
        if params.get(key).and_then(Value::as_bool).is_some_and(|want| Some(want) != opened[key].as_bool()) {
            out.push(Step::click(At::Named(name.to_owned(), Find::Lowest)));
        }
    }
    for (key, name, options) in FONT_CHOICES {
        let Some(want) = params.get(key).and_then(Value::as_str).filter(|want| Some(*want) != opened[key].as_str()) else { continue };
        let option = options.iter().find(|(value, _)| *value == want)?.1;
        out.push(Step::click(At::Choice(name.to_owned())));
        out.push(Step::click(At::Item(option.to_owned())));
    }
    out.push(Step::click(At::Named("OK".to_owned(), Find::Lowest)));
    Some(out)
}

/// A shape: its gallery item, its box dragged out, its text typed, Esc
fn new_shape(app: &SlideApp, params: &Value) -> Option<Vec<Step>> {
    if !only(params, &["preset", "rect", "text"]) {
        return None;
    }
    new_box(app, params)?;
    let mut out = Vec::new();
    if app.ui.tab != "Insert" {
        out.push(Step::click(At::Tab("Insert")));
    }
    let item = preset(params.get("preset")?.as_str()?)?;
    out.push(Step::click(At::Named("Shapes".to_owned(), Find::First)));
    out.push(Step::click(At::Item(item.to_owned())));
    out.push(Step::new(At::NewBox, Do::Drag));
    if let Some(text) = params.get("text").and_then(Value::as_str).filter(|text| !text.is_empty()) {
        // A drawn shape takes its text once it is double-clicked
        out.push(Step::new(At::Sel(more::Spot::Centre), Do::Double));
        out.push(Step::new(At::Here, Do::Type(text.to_owned())));
        // A shape's text is centred, as the command puts it: all of it selected, then Center
        let ctrl = Mods { cmd: true, ..Mods::default() };
        out.push(Step::key(Key::A, ctrl, "Ctrl+A"));
        out.push(Step::key(Key::E, ctrl, "Ctrl+E"));
        out.push(Step::key(Key::Escape, Mods::default(), "Esc"));
    }
    Some(out)
}

fn typing(app: &SlideApp, params: &Value) -> Option<Vec<Step>> {
    if !only(params, &["text"]) {
        return None;
    }
    let editing = app.session.active().is_some_and(|state| state.selection.text.as_ref().is_some_and(|text| !text.notes));
    let text = params.get("text")?.as_str()?;
    (editing && !text.is_empty()).then(|| vec![Step::new(At::Caret, Do::Type(text.to_owned()))])
}

/// Where step `at` is on screen now: a control's box, or a point. `before` is where the step before it was.
fn place(app: &SlideApp, ctx: &Context, at: &At, before: Option<Rect>, params: &Value) -> Option<Rect> {
    let point = |at: Pos2| Rect::from_center_size(at, egui::Vec2::ZERO);
    match at {
        At::Tab(name) => find(ctx, name, Find::Tab),
        At::Named(name, how) => find(ctx, name, *how),
        At::Item(name) => find(ctx, name, Find::Near(before)),
        At::Field(name, how) => field(ctx, name, *how, craft::ui::contract::Role::TEXT_INPUT),
        At::Choice(name) => field(ctx, name, Find::Lowest, craft::ui::contract::Role::COMBO_BOX),
        At::Shape(id) => more::shape_point(app, *id),
        At::Cell(id, row, col) => cell_centre(app, *id, *row, *col).map(point),
        At::Thumb(index) => thumb(app, ctx, Some(*index)).map(|rect| point(rect.center())),
        At::NewBox => new_box(app, params),
        At::Caret => caret_now(app).map(point),
        At::Here => None,
        At::SlidePoint(..)
        | At::Handle(..)
        | At::Knob(_)
        | At::Vertex(..)
        | At::Guide(_)
        | At::Placeholder(_)
        | At::Noted(_)
        | At::MovedTo(..)
        | At::KnobTurned(..)
        | At::Segment(..)
        | At::GuideMoved(..)
        | At::ThumbHalf(..)
        | At::Sel(_)
        | At::Made(..)
        | At::Sheet(..)
        | At::InPane(..)
        | At::Nth(..)
        | At::DialogField
        | At::InText(..)
        | At::Word(..)
        | At::Grid(..)
        | At::Along(..) => more::place(app, ctx, at),
        At::Check(name) => field(ctx, name, Find::First, craft::ui::contract::Role::CHECK_BOX),
        At::Chevron(name, how) => super::squeezed(ctx, name, *how),
    }
}

/// The text box named `name`: a text field before a label of the same name
fn field(ctx: &Context, name: &str, how: Find, role: craft::ui::contract::Role) -> Option<Rect> {
    let host = WindowHost::of(ctx);
    let tree = host.access_tree_view(ViewportId::ROOT)?;
    let want = super::squash(name);
    let screen = ctx.content_rect();
    let mut found: Vec<Rect> = tree
        .keys()
        .into_iter()
        .filter(|key| tree.role_of(*key) == Some(role))
        .filter(|key| tree.name_of(*key).is_some_and(|named| super::squash(named) == want))
        .filter_map(|key| tree.bounds_of(key))
        .filter(|rect| rect.is_finite() && rect.is_positive() && screen.contains(rect.center()))
        .collect();
    if how == Find::Lowest {
        found.sort_by(|a, b| b.top().total_cmp(&a.top()));
    }
    if how == Find::Highest {
        found.sort_by(|a, b| a.top().total_cmp(&b.top()));
    }
    // A number box is a spin button, not a text box
    if found.is_empty() && role == craft::ui::contract::Role::TEXT_INPUT {
        return field(ctx, name, how, craft::ui::contract::Role::SPIN_BUTTON);
    }
    found.first().copied().or_else(|| find(ctx, name, how))
}

/// The caret of the text being edited, on screen
fn caret_now(app: &SlideApp) -> Option<Pos2> {
    let text = app.session.active()?.selection.text.clone()?;
    super::caret(app, text.shape, text.cell, Some(text.caret))
}

/// The pointer's stops for the steps that have a place: a control it clicks, a point, a box it drags
pub(crate) fn stops(app: &SlideApp, ctx: &Context) -> Vec<Stop> {
    let Some(live) = app.agent_live.as_ref().filter(|live| live.noroute.is_none() && live.hushed.is_none() && live.request.is_none()) else {
        return Vec::new();
    };
    let mut before = None;
    let mut out = Vec::new();
    let count = live.steps.len();
    let current = live.steps.iter().position(|step| !step.done);
    for (at, step) in live.steps.iter().enumerate() {
        if let Some(stop) = chevron_stop(ctx, step, current == Some(at)) {
            out.push(stop);
            continue;
        }
        // A step done stays where it was done: what its click closed or moved is not followed
        let found = if step.done || live.pressed { step.rect } else { place(app, ctx, &step.at, before.or(step.rect), &live.params) };
        let named = matches!(
            step.at,
            At::Tab(_) | At::Named(..) | At::Item(_) | At::Field(..) | At::Choice(_) | At::Check(_) | At::InPane(..) | At::Nth(..) | At::DialogField
        );
        let stop = match (&step.act, found) {
            (_, None) if matches!(step.at, At::Here) => None,
            (Do::Drag, Some(rect)) => Some(Stop::Box(rect.left_top(), rect.right_bottom())),
            (Do::DragTo(to), Some(rect)) => {
                let end = if step.done || live.pressed { step.to } else { place(app, ctx, to, Some(rect), &live.params) };
                // A drag that would end where it starts (a size the thing has already) is not made: its stop stays in
                // the order, taking no time, so the stops after it keep their places
                if end.is_some_and(|end| end.center().distance(rect.center()) < 1.0) {
                    Some(Stop::Stay)
                } else {
                    Some(end.map_or_else(|| Stop::Missing(name_of(to)), |end| Stop::Drag(vec![rect.center(), end.center()])))
                }
            }
            (Do::Type(_) | Do::Look | Do::Key(..), Some(rect)) => Some(Stop::Hop(rect.center())),
            (Do::Key(..), None) => None,
            (_, Some(rect)) if named => Some(Stop::Press(rect)),
            (_, Some(rect)) => Some(Stop::Click(rect.center())),
            // Not on screen yet: a step before brings it, and the pointer goes to it once it shows
            (_, None) => Some(Stop::Later(name_of(&step.at))),
        };
        before = found.or(step.rect).or(before);
        // A double or triple click is one stop: its rings are the app's, one for each click, as it gives them
        out.extend(stop);
        // Already as asked, last of all: the pointer shows the place, with no click, and moves on off it, so it is not
        // left standing on a control as if to press it
        if matches!(step.act, Do::Look)
            && at + 1 == count
            && let Some(rect) = found.or(step.rect)
        {
            out.push(Stop::Hop(off(ctx, rect)));
        }
        // A last click on a Selection pane icon whose look is the result (a lock, an eye) moves off it too, so the icon
        // shows. Its stop is there from the start, found or not, so the show's stops keep their count
        let icon = matches!(&step.at, At::InPane(name, _) if ICONS.iter().any(|icon| name.starts_with(icon)) && !name.ends_with(" All"));
        if matches!(step.act, Do::Click(_)) && icon && at + 1 == count {
            out.push(found.or(step.rect).map_or_else(|| Stop::Later(name_of(&step.at)), |rect| Stop::Hop(on_row(ctx, rect))));
        }
    }
    // A way that ends on a pick over the slide or its thumbnails: once the pick is given, the pointer goes on at once to
    // what the command worked on ([`after_pick`], as what it changed), never left standing on what shows under the
    // closed menu, while the command runs and answers. Its stop is there from the start, so the show's stops keep their
    // count, and takes no time
    if picks_last(live) {
        out.push(if live.steps.iter().all(|step| step.done) { Stop::Stay } else { Stop::Later("what the pick worked on".to_owned()) });
    }
    out
}

/// The place of the step being worked and of the field the step before typed in: what the pointer's name and keys keep
/// clear of, so a value being set stays readable
pub(crate) fn working(app: &SlideApp) -> Vec<Rect> {
    let Some(live) = app.agent_live.as_ref() else { return Vec::new() };
    let Some(i) = live.steps.iter().position(|step| !step.done) else { return Vec::new() };
    let field = |step: &Step| matches!(step.at, At::Field(..) | At::DialogField | At::Choice(_)) || matches!(step.act, Do::Type(_));
    let mut out: Vec<Rect> = live.steps[i].rect.filter(|_| field(&live.steps[i]) || matches!(live.steps[i].act, Do::Key(..))).into_iter().collect();
    out.extend(i.checked_sub(1).map(|b| &live.steps[b]).filter(|step| field(step)).and_then(|step| step.rect));
    out
}

/// A point on the row of the Selection pane icon at `rect`, left of it over the row's name: the pointer rests on the row
/// it worked, clear of the icon whose look is the result, never on the next row's icon
fn on_row(ctx: &Context, rect: Rect) -> Pos2 {
    ctx.content_rect().shrink(24.0).clamp(rect.center() - egui::vec2(rect.width() / 2.0 + 56.0, 0.0))
}

/// Whether the way ends on a pick in a menu or a dialog's OK, with no thumbnail on the way: what shows under the pick
/// once it closes is not what the command worked on
fn picks_last(live: &Live) -> bool {
    let Some(last) = live.steps.last() else { return false };
    let pick = matches!(last.at, At::Item(_) | At::Nth(..) | At::Grid(..)) || matches!(&last.at, At::Named(name, _) if name == "OK");
    matches!(last.act, Do::Click(_)) && pick && !live.steps.iter().any(|step| matches!(step.at, At::Thumb(_) | At::ThumbHalf(..)))
}

/// How long after a way starts a menu still open counts as open, in seconds: one the start closed is gone by then
const OPEN_AFTER: f64 = 0.2;
/// The Selection pane's row icons, by the start of their names, that the pointer moves off once it clicked one last
const ICONS: [&str; 4] = ["Lock ", "Unlock ", "Hide ", "Show "];

/// A point beside `rect`, clear of it, where the pointer rests once it has shown it: below and to the right, or above
/// where the window ends below it
fn off(ctx: &Context, rect: Rect) -> Pos2 {
    let gap = egui::vec2(rect.width() / 2.0 + 36.0, rect.height() / 2.0 + 28.0);
    let screen = ctx.content_rect().shrink(24.0);
    let below = rect.center() + gap;
    let at = if screen.contains(below) { below } else { rect.center() + egui::vec2(gap.x, -gap.y) };
    screen.clamp(at)
}

fn name_of(at: &At) -> String {
    match at {
        At::Tab(name) => (*name).to_owned(),
        At::Chevron(..) => "Scroll ribbon".to_owned(),
        At::Named(name, _)
        | At::Item(name)
        | At::Field(name, _)
        | At::Choice(name)
        | At::Check(name)
        | At::InPane(name, _)
        | At::Nth(name, _)
        | At::Along(name, _) => {
            name.clone()
        }
        other => format!("{other:?}"),
    }
}

/// The keys the step being worked shows beside the pointer
pub(crate) fn keys(app: &SlideApp) -> Option<Keys> {
    let live = app.agent_live.as_ref()?;
    // A show's keys are pressed on the show the audience sees: none shows there, only in Presenter View ([`show_key`]).
    // The key that ended the show shows in the editor a moment once the show is gone
    if live.in_show {
        if app.show.is_some() || live.steps.iter().any(|step| !step.done) {
            return None;
        }
        let shown = match live.steps.last()?.act {
            Do::Key(_, _, shown) => shown,
            Do::Shut => "Esc",
            _ => return None,
        };
        return Some(Keys { text: shown.to_owned(), hold: ENDED_KEY });
    }
    // A route that is only keys, pressed before the pointer asked, still shows them once it is done; a key of a
    // longer route shows only while it is the step being worked, never again on the clicks after it
    let only_keys = live.steps.iter().all(|step| matches!(step.act, Do::Key(..) | Do::Shut));
    let i = live.steps.iter().position(|step| !step.done);
    let step = match i {
        Some(i) => &live.steps[i],
        None if only_keys => live.steps.last()?,
        None => return None,
    };
    match &step.act {
        Do::Key(_, _, shown) => Some(Keys::brief(*shown)),
        Do::Shut => Some(Keys::brief("Esc")),
        // A new line typed is the Enter key: it shows as it is pressed
        Do::Type(_) if live.newline.is_some_and(|(step, at, _)| Some(step) == i && live.typed <= at + 1) => Some(Keys::brief("Enter")),
        // A held key shows once the pointer is on the place it clicks with it, not while the click before still shows
        Do::Click(mods) if i.is_some() && (live.resting == i || live.on_step == i) => {
            if mods.shift {
                Some(Keys::brief("Shift"))
            } else if mods.cmd || mods.ctrl {
                Some(Keys::brief("Ctrl"))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// How long the key that ended a show stays in the editor once the show is gone, in seconds
const ENDED_KEY: f64 = 0.5;

/// The key the agent presses on a slide show the audience sees, for Presenter View to show where the audience does not
pub(crate) fn show_key(app: &SlideApp) -> Option<&'static str> {
    let live = app.agent_live.as_ref().filter(|live| live.in_show && live.noroute.is_none() && live.hushed.is_none())?;
    let step = match live.steps.iter().position(|step| !step.done) {
        Some(i) => &live.steps[i],
        None => live.steps.last()?,
    };
    match step.act {
        Do::Key(_, _, shown) => Some(shown),
        Do::Shut => Some("Esc"),
        _ => None,
    }
}

/// Frames the window gets after a click or a key before the next step
const QUIET: u8 = 3;

/// How long the slide a way worked on stays in view before the answer takes the editor back to the command's own, in
/// seconds
const WORK_SHOWN: f64 = 0.8;

/// How long a pick shows outlined under the pointer before the window is pointed at it, in seconds of real time
const OUTLINE: f64 = 0.15;
/// How long the pointer rests on a menu item, pointed at, before it clicks it, in seconds of real time: with its outline
/// half a second
const HOVER: f64 = 0.3;
/// How long after a click a press at the same spot would still count as its second click, in seconds
const DOUBLE_CLICK: f64 = 0.45;
/// How long the pointer rests on another pick (a dialog's button, a way's last click), pointed at, before it clicks it
const PICK: f64 = 0.3;
/// How long the pointer rests on a control already as asked, its check showing, before it goes on
const LOOK: f64 = 0.55;
/// The least time a click's, a press's or a key's place stands under the pointer before it is given, in seconds of real
/// time: a quick click is still seen on what it clicks, before what it clicks is gone or moved
const ON_AT_LEAST: f64 = 0.3;
/// The height of the window's bottom bar, whose buttons are icons with no name beside them
const STATUS_BAR: f32 = 40.0;
/// How long the pointer rests on a bottom bar icon before it clicks it: past the window's tooltip delay
const TOOLTIP: f64 = 0.9;
/// How long a way's first key shows beside the pointer before it is pressed
const KEY_LEAD: f64 = 0.2;
/// How long before a resting click its ring starts, so the ring shows on the control before the click closes it
const RING_LEAD: f64 = 0.25;
/// How long a key pressed again waits after each press, so each shows
const REPEAT: f64 = 0.25;
/// Ribbon buttons that open a dialog of their own, and toggle nothing when clicked again
const DIALOG_OPENERS: [&str; 3] = ["Diagram", "Chart", "Table"];
/// The least time a step is looked for before the way is given up, in seconds
const SEEK: f64 = 3.0;
/// The least time between two typed characters, in seconds
const TYPE_PACE: f64 = 0.03;
/// How long a short value just typed is held in its field before the next step, in seconds of real time
const SHOWN: f64 = 0.5;
/// The longest a frame counts towards a rest or a hold, in seconds: a slower one counts only this much
const SLOW_FRAME: f64 = 0.05;
/// Frames the pointer rests on a drag's start once pressed
const PRESS: u8 = 6;
/// How long a guide's drag stands at its end, its distance showing, before it is let go, in seconds of real time
const TIP_SHOWN: f64 = 0.5;

/// How many of the pointer's stops the steps up to step `i` make, as [`stops`] gives them: the stop after step `i`'s
/// last
fn stop_after(live: &Live, i: usize) -> usize {
    live.steps
        .iter()
        .take(i + 1)
        .map(|step| {
            let none = step.rect.is_none() && (matches!(step.at, At::Here) || matches!(step.act, Do::Key(..) | Do::Shut));
            usize::from(!none)
        })
        .sum()
}

/// Holds the pointer's show while the window has not taken step `i`
fn hold_for(ctx: &Context, live: &mut Live, i: usize, still: bool) {
    // The pointer stays on a click's place until the window was given the click: it never goes on ahead of the window.
    // A drag is the window's own as the pointer goes along it. A step the window never takes holds it a few seconds
    // at most.
    let clicks = matches!(live.steps[i].act, Do::Click(_) | Do::Double | Do::Triple | Do::Context | Do::Look);
    let stop = pointer::stop_now(ctx);
    // Held once the pointer is on the place itself, not as it comes over the place's edge on its way there: held there it
    // would stop short of where the step gives its input, and wait the hold out
    let own =
        clicks && stop.is_some_and(|now| now + 1 == stop_after(live, i)) && live.steps[i].rect.is_some_and(|rect| on_it(ctx, rect, still).is_some());
    let ahead = stop.is_some_and(|now| now >= stop_after(live, i));
    // Come to the middle of the step's place at its own stop, as its glide ends: held there, so a show whose legs are
    // short does not go on past a place the window has not been given its click on
    let arrived = clicks
        && stop.is_some_and(|now| now + 1 == stop_after(live, i))
        && live.steps[i].rect.is_some_and(|rect| now_at(ctx).0.is_some_and(|at| near_middle(rect, at)));
    // A drag of a thing is pressed where it starts: held there until the window was given the press, so what it drags
    // goes along under the pointer, never left behind to jump at the end
    let drag_start = matches!(live.steps[i].act, Do::DragTo(_))
        && !live.pressed
        && stop.is_some_and(|now| now + 1 == stop_after(live, i))
        && live.steps[i].rect.is_some_and(|rect| now_at(ctx).0.is_some_and(|at| near_middle(rect, at)));
    // The press shows where the drag starts a moment before it moves, every frame of that moment
    if own || ahead || arrived || drag_start || (live.pressed && live.dwell > 0) {
        let now = ctx.input(|input| input.time);
        let since = match live.held_on {
            Some((step, since)) if step == i => since,
            _ => {
                live.held_on = Some((i, now));
                now
            }
        };
        if now - since < HELD_AT_MOST {
            pointer::pause(ctx);
        }
    }
}

/// A ribbon button the last click focused gives the keyboard back to the text being edited, once, before step `i`'s Esc;
/// true when it did, and the Esc waits for the text to take the keyboard
fn frees_text(ctx: &Context, live: &mut Live, i: usize) -> bool {
    if live.freed == Some(i) || craft::ui::runtime::focus::focused_rec(ctx).is_none_or(|record| record.stop.text) {
        return false;
    }
    let Some(focused) = ctx.memory(|memory| memory.focused()) else { return false };
    ctx.memory_mut(|memory| memory.surrender_focus(focused));
    live.freed = Some(i);
    live.quiet = QUIET;
    true
}

/// Does the next step when the pointer is on it; true when it gave the window input
/// A frame the window took long to draw showed nothing new for that while: a pick's rest and a typed value's hold count
/// only a frame's worth of it, so what they show is seen as long on a slow window as on a quick one
fn slow_frame(ctx: &Context, live: &mut Live) {
    let (now, slow) = ctx.input(|input| (input.time, (f64::from(input.unstable_dt) - SLOW_FRAME).max(0.0)));
    if slow <= 0.0 {
        return;
    }
    if now < live.hover_until {
        live.hover_until += slow;
    }
    if now < live.shown_until {
        live.shown_until += slow;
    }
    // So do a click's least time on its place: a quick click is still seen on what it clicks on a slow window
    for (_, since) in [live.outlined.as_mut(), live.arrived.as_mut(), live.ready.as_mut()].into_iter().flatten() {
        *since += slow;
    }
}

fn step(app: &SlideApp, ctx: &Context, live: &mut Live) -> bool {
    // Where each step is now, so an item is found below the opener the pointer clicked
    let mut before = None;
    // A drag under way keeps its two ends: what it drags moves under it
    let pressed = live.pressed;
    for step in &mut live.steps {
        if !step.done && !pressed {
            let found = place(app, ctx, &step.at, before.or(step.rect), &live.params);
            // A thumbnail the list scrolled away is not clicked where it was: the list is scrolled back to it
            if found.is_some() || matches!(step.at, At::Thumb(_) | At::Chevron(..)) {
                step.rect = found;
            }
            if let Do::DragTo(to) = &step.act
                && let Some(end) = place(app, ctx, to, step.rect, &live.params)
            {
                step.to = Some(end);
            }
        }
        before = step.rect.or(before);
    }
    let Some(i) = live.steps.iter().position(|step| !step.done) else { return false };
    // A dialog the agent did not open covers what the way clicks: never waited out, the command runs as it is at once
    if live.failed.is_none()
        && crate::dialogs::modal_open(ctx)
        && let Some(why) = live.foreign.clone()
    {
        give_up(live, why);
        return false;
    }
    slow_frame(ctx, live);
    let still = steady(ctx, live);
    hold_for(ctx, live, i, still);
    // The window takes a click or a key in the frames after it: what it opens shows, a text box takes the caret
    if live.quiet > 0 {
        live.quiet -= 1;
        return false;
    }
    // A tab just clicked: the next control is looked for once its ribbon shows, not on the one before, which may have
    // a button of the same name
    if row_pending(app, ctx, live, i) {
        pointer::pause(ctx);
        ctx.request_repaint();
        return false;
    }
    // A value just typed stays readable in its field before the next step takes it (Enter, OK)
    if ctx.input(|input| input.time) < live.shown_until {
        pointer::pause(ctx);
        ctx.request_repaint();
        return false;
    }
    let host = WindowHost::of(ctx);
    let (act, rect) = (live.steps[i].act.clone(), live.steps[i].rect);
    // A menu still open a moment after the way started (one a route before left open, which closing popups at the
    // start did not close) shows the item: its button is not clicked, which would close it, and the pointer goes on
    // to the item
    if matches!(act, Do::Click(_))
        && ctx.input(|input| input.time) - live.began >= OPEN_AFTER
        && matches!(live.steps[i].at, At::Named(..))
        && live.resting != Some(i)
        && live.steps.get(i + 1).is_some_and(|next| matches!(next.at, At::Item(_)) && next.rect.is_some_and(|rect| in_popup(ctx, rect.center())))
        && craft::ui::runtime::overlay::any_open(ctx, craft::ui::runtime::overlay::OpenFilter::Keys)
    {
        live.steps[i].done = true;
        return false;
    }
    live.on_step = rect.filter(|rect| landed(ctx, rect.center())).map(|_| i);
    if let Some(waits) = search(app, ctx, &host, live, i) {
        return waits;
    }
    // A place that never came is not looked for again
    if rect.is_some() {
        live.searching = 0;
    }
    let rests = rests(app, ctx, live, i);
    if rests && let Some(at) = rect.and_then(|rect| on_it(ctx, rect, still)) {
        if live.resting != Some(i) {
            // A menu's or gallery's pick rests the longest; a dialog's button or a way's last click a moment; a control
            // already as asked as long as its check shows
            let (rest, already) = rest_time(app, ctx, live, i, at);
            // The pick shows outlined under the pointer a moment first, then the window's own highlight as it is pointed
            // at; a picture whose name only the window's tooltip gives is pointed at at once
            let now = ctx.input(|i| i.time);
            let since = match live.outlined {
                Some((step, since)) if step == i => since,
                _ => {
                    live.outlined = Some((i, now));
                    now
                }
            };
            if rest < TOOLTIP && now - since < OUTLINE {
                pointer::pause(ctx);
                ctx.request_repaint();
                return false;
            }
            host.inject_move(ViewportId::ROOT, at, Mods::default(), 0.0);
            if already && stands_on(ctx, at) {
                pointer::already(ctx);
                live.checked = Some(i);
            }
            live.resting = Some(i);
            live.hover_until = now + rest;
            pointer::pause(ctx);
            return true;
        }
        let now = ctx.input(|i| i.time);
        look_lands(app, ctx, live, i, at);
        if now < live.hover_until {
            // The ring starts while what the click closes (a menu, a dialog, a tab's ribbon) still shows under it
            // A click that closes nothing (a toggle, a ribbon button) rings as it is given: one ring, with its change
            if matches!(act, Do::Click(_)) && live.rung != Some(i) && now >= live.hover_until - RING_LEAD && closes(app, ctx, &live.steps[i].at, at) {
                pointer::clicked(ctx, at);
                live.rung = Some(i);
            }
            pointer::pause(ctx);
            ctx.request_repaint();
            return false;
        }
    }
    // Keys go only into the field the way clicked, while it has the keyboard: anywhere else they would act on the window
    if let Some(why) = lost_field(ctx, live, i) {
        give_up(live, why);
        return false;
    }
    // A click right where the last one was would add to its count: a double or triple click waits the double click out
    if matches!(act, Do::Click(_) | Do::Double | Do::Triple | Do::DragTo(_))
        && let (Some((spot, when)), Some(rect)) = (live.clicked_at, rect)
        && spot.distance(rect.center()) < 8.0
        && ctx.input(|i| i.time) < when + DOUBLE_CLICK
    {
        pointer::pause(ctx);
        ctx.request_repaint();
        return false;
    }
    if shows_first(ctx, live, i, rests, still) {
        return false;
    }
    let given = match act {
        Do::Click(mods) => rect.and_then(|rect| on_it(ctx, rect, still)).map(|at| {
            host.inject_click(ViewportId::ROOT, at, PointerButton::Primary, 1, mods, false);
            if live.rung != Some(i) {
                pointer::clicked(ctx, at);
            }
            if rests {
                picked(ctx, live, i);
            }
            live.ringing = Some((i, at, ctx.input(|i| i.time), in_popup(ctx, at)));
            live.clicked_at = Some((at, ctx.input(|i| i.time)));
            hold_before_esc(ctx, live, i);
            live.steps[i].done = true;
            live.hold = true;
            live.quiet = QUIET;
        }),
        Do::Context => rect.and_then(|rect| on_it(ctx, rect, still)).map(|at| {
            host.inject_click(ViewportId::ROOT, at, PointerButton::Secondary, 1, Mods::default(), false);
            pointer::right_clicked(ctx, at);
            live.steps[i].done = true;
            live.hold = true;
            live.quiet = QUIET;
        }),
        Do::Triple => rect.and_then(|rect| on_it(ctx, rect, still)).map(|at| {
            host.inject_click(ViewportId::ROOT, at, PointerButton::Primary, 3, Mods::default(), false);
            pointer::clicked_times(ctx, at, 3);
            live.clicked_at = Some((at, ctx.input(|i| i.time)));
            live.steps[i].done = true;
            live.hold = true;
            live.quiet = QUIET;
        }),
        Do::DragTo(_) => match (rect, live.steps[i].to) {
            (Some(from), Some(to)) => drag(&host, ctx, live, i, from.center(), to.center(), false),
            _ => None,
        },
        Do::Double => rect.and_then(|rect| on_it(ctx, rect, still)).map(|at| {
            if rests {
                picked(ctx, live, i);
            }
            host.inject_click(ViewportId::ROOT, at, PointerButton::Primary, 2, Mods::default(), false);
            pointer::clicked_times(ctx, at, 2);
            live.clicked_at = Some((at, ctx.input(|i| i.time)));
            live.steps[i].done = true;
            live.hold = true;
            live.quiet = QUIET;
        }),
        Do::Drag => rect.and_then(|rect| drag(&host, ctx, live, i, rect.left_top(), rect.right_bottom(), false)),
        // Typing at the caret starts once the pointer is on it; typing in a field it clicked, at once
        Do::Type(text) => (live.typed > 0 || rect.is_none_or(|rect| stands_on(ctx, rect.center()))).then(|| {
            type_next(ctx, &host, live, i, &text);
            pointer::pause(ctx);
        }),
        // A key on a shape is pressed once the pointer is on it
        Do::Key(..) if rect.is_some_and(|rect| !stands_on(ctx, rect.center())) => None,
        // A way that starts with a key shows it beside the pointer a moment first
        Do::Key(..) if i == 0 && key_lead(ctx, live, i) => None,
        Do::Key(key, mods, _) => {
            // Esc and the arrows on the slide are the slide's: a ribbon button the last click left focused does not take
            // them
            // Text being edited keeps the keyboard: its Esc leaves the text
            let editing = app.session.active().is_some_and(|state| state.selection.text.is_some());
            if editing && key == Key::Escape && frees_text(ctx, live, i) {
                return false;
            }
            if matches!(key, Key::Escape | Key::Left | Key::Right | Key::Up | Key::Down)
                && matches!(live.steps[i].at, At::Shape(_))
                && !editing
                && let Some(focused) = ctx.memory(|memory| memory.focused())
            {
                ctx.memory_mut(|memory| memory.surrender_focus(focused));
            }
            host.inject_key(ViewportId::ROOT, key, mods, false);
            live.steps[i].done = true;
            live.hold = true;
            live.quiet = QUIET;
            // The same key again (an arrow pressed a few times): each press shows on its own
            if live.steps.get(i + 1).is_some_and(|next| matches!(next.act, Do::Key(again, ..) if again == key)) {
                live.shown_until = ctx.input(|input| input.time) + REPEAT;
            }
            Some(())
        }
        Do::Look => rect.and_then(|rect| on_it(ctx, rect, still)).map(|_| {
            picked(ctx, live, i);
            live.steps[i].done = true;
        }),
        Do::Shut => shut(ctx, &host, live, i).then_some(()),
        Do::Blur => {
            blur(ctx, live, i);
            Some(())
        }
    };
    given.is_some()
}

/// The drag of a new thing's box: pressed where the pointer lands on its corner, moved with the pointer, let go at the
/// other corner (or where the pointer is, once its show is over)
fn drag(host: &WindowHost, ctx: &Context, live: &mut Live, i: usize, from: Pos2, to: Pos2, ending: bool) -> Option<()> {
    let at = now_at(ctx).0;
    if !live.pressed && from.distance(to) < 1.0 {
        live.steps[i].done = true;
        return Some(());
    }
    if !live.pressed {
        // A press where a click was just given would make the two one double click: it waits out the double click
        if let Some((spot, when)) = live.clicked_at
            && spot.distance(from) < 8.0
            && ctx.input(|i| i.time) < when + DOUBLE_CLICK
        {
            pointer::pause(ctx);
            ctx.request_repaint();
            return None;
        }
        // The pointer may be a hair past the corner by the frame it gets there, or held a hair short of a point-sized
        // place's middle
        let on_the_way = at.is_some_and(|at| landed(ctx, from) || along(from, to, at) || near_middle(Rect::from_center_size(from, Vec2::ZERO), at));
        on_the_way.then(|| {
            host.inject_click(ViewportId::ROOT, from, PointerButton::Primary, 1, Mods::default(), true);
            pointer::clicked(ctx, from);
            live.pressed = true;
            live.moved_to = Some(from);
            // The press shows where the drag starts before it moves
            live.dwell = PRESS;
            pointer::pause(ctx);
        })?;
        return Some(());
    }
    // The press shows where the drag starts a few frames and a moment at least before it moves, timed as a pick is
    if !ending && (live.dwell > 0 || too_soon(ctx, live, i)) {
        live.dwell = live.dwell.saturating_sub(1);
        pointer::pause(ctx);
        return None;
    }
    if live.timed != Some(i) && !ending {
        live.timed = Some(i);
        picked(ctx, live, i);
    }
    // A move only when the pointer moved: input queued every frame would keep the window from ever being idle, and
    // the pointer steps only then
    let at = at.unwrap_or(to);
    // The pointer went on past its drag's end, which was a hair off where the window puts it (a size the window
    // rounds): it is let go at its end, not dragged along to the pointer's next place
    let past = pointer::stop_now(ctx).is_some_and(|now| now >= stop_after(live, i));
    let moved = !past && live.moved_to.is_none_or(|last| last.distance(at) > 0.5);
    if moved {
        host.inject_move(ViewportId::ROOT, at, Mods::default(), 0.0);
        live.moved_to = Some(at);
    }
    // A guide's drag shows where it lands (its distance) a moment before it is let go
    let guide = matches!(&live.steps[i].act, Do::DragTo(end) if matches!(**end, At::GuideMoved(..)));
    if guide && landed(ctx, to) && !ending {
        let now = ctx.input(|input| input.time);
        if live.held_end != Some(i) {
            live.held_end = Some(i);
            live.end_until = now + TIP_SHOWN;
        }
        if now < live.end_until {
            pointer::pause(ctx);
            ctx.request_repaint();
            return None;
        }
    }
    if landed(ctx, to) || ending || past {
        host.inject_release(ViewportId::ROOT, Some(to), Released::Button(PointerButton::Primary));
        host.inject_click(ViewportId::ROOT, to, PointerButton::Primary, 0, Mods::default(), false);
        live.pressed = false;
        live.steps[i].done = true;
        live.hold = true;
        live.quiet = QUIET;
        return Some(());
    }
    moved.then_some(())
}

/// Whether `at` is on the line from `from` to `to`, past `from`
fn along(from: Pos2, to: Pos2, at: Pos2) -> bool {
    let line = to - from;
    let length = line.length();
    if length < 1.0 {
        return false;
    }
    let ahead = (at - from).dot(line) / length;
    let off = ((at - from) - line * (ahead / length)).length();
    ahead > 0.0 && ahead <= length && off < 6.0
}

/// Where the pointer clicks `rect`: its centre once the pointer landed there, or where the pointer stands on it when the
/// control moved a little under it (a dialog that grew by a row)
fn on_it(ctx: &Context, rect: Rect, steady: bool) -> Option<Pos2> {
    if landed(ctx, rect.center()) {
        return Some(rect.center());
    }
    // At its middle, where the app held the pointer as it came: on it at once, its click given at the middle, not a
    // pixel or two off it
    let now = now_at(ctx).0?;
    if near_middle(rect, now) {
        return Some(rect.center());
    }
    (steady && rect.shrink(2.0).contains(now)).then_some(now)
}

/// Whether `at` is at the middle of `rect`, as near as the pointer counts as having come to a place
fn near_middle(rect: Rect, at: Pos2) -> bool {
    Rect::from_center_size(rect.center(), Vec2::splat(4.0)).contains(at)
}

/// Whether the pointer stands still, as at the end of its way to a place, not on its way across it: where it has been
/// for a while. Once a frame.
fn steady(ctx: &Context, live: &mut Live) -> bool {
    let now = ctx.input(|input| input.time);
    match (now_at(ctx).0, live.last_at) {
        (Some(at), Some((was, since))) if at == was => now - since >= STEADY,
        (at, _) => {
            live.last_at = at.map(|at| (at, now));
            false
        }
    }
}

/// Whether the window shows another slide than the command leaves current
fn elsewhere(app: &SlideApp, live: &Live) -> bool {
    live.expected.as_ref().is_some_and(|expected| app.session.active().is_some_and(|state| state.selection.slide != expected.slide))
}

/// Whether a click at `at` closes what shows under it (a menu, a dialog, a tab's ribbon, a slide show)
fn closes(app: &SlideApp, ctx: &Context, place: &At, at: Pos2) -> bool {
    in_popup(ctx, at) || crate::dialogs::top_dialog(ctx).is_some() || matches!(place, At::Tab(_)) || app.show.is_some()
}

/// The longest a look waits for the drawn pointer to stand on it before it rests all the same, in seconds
const LANDING: f64 = 0.5;

/// Whether the drawn pointer stands on `at`, as near as it counts as come to the middle of a place ([`near_middle`]):
/// held there, it comes no nearer
fn stands_on(ctx: &Context, at: Pos2) -> bool {
    now_at(ctx).0.is_some_and(|now| now.distance(at) < 3.0)
}

/// How long the pointer stands still on a control before it counts as on it, though not on its centre (a control that
/// moved under it), in seconds
const STEADY: f64 = 0.15;

/// Measures the way as it goes, once a frame: when the pointer came onto the step's place (a pick's time under the
/// pointer counts from there), whether the place still shows, and how long the pointer stands with nothing given
fn watch(app: &SlideApp, ctx: &Context, live: &mut Live) {
    if live.noroute.is_some() || live.hushed.is_some() {
        return;
    }
    let Some(i) = live.steps.iter().position(|step| !step.done) else { return };
    let now = ctx.input(|input| input.time);
    let at = now_at(ctx).0;
    let before = live.steps[..i].iter().rev().find_map(|step| step.rect);
    let found = place(app, ctx, &live.steps[i].at, before.or(live.steps[i].rect), &live.params);
    live.drawn = found.is_some();
    let on = at.zip(found.or(live.steps[i].rect)).is_some_and(|(at, rect)| rect.expand(2.0).contains(at));
    match live.arrived {
        Some((step, _)) if step == i && on => {}
        _ => live.arrived = on.then_some((i, now)),
    }
    match live.stall {
        Some((step, was, since)) if step == i && was == at => {
            let waited = now - since;
            if live.stalled.is_none_or(|(_, most)| waited > most) {
                live.stalled = Some((i, waited));
            }
        }
        _ => live.stall = Some((i, at, now)),
    }
}

/// Since when step `i`'s place stands under the pointer: since the pointer came onto it, or since the step was ready to be
/// given there, whichever was first
fn on_since(live: &Live, i: usize) -> Option<f64> {
    let arrived = live.arrived.filter(|(step, _)| *step == i).map(|(_, since)| since);
    let ready = live.ready.filter(|(step, _)| *step == i).map(|(_, since)| since);
    match (arrived, ready) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Whether step `i`'s place has not stood under the pointer [`ON_AT_LEAST`] yet: the pointer waits on it, held, so a
/// quick click, press or key is seen on what it works before it is given
fn too_soon(ctx: &Context, live: &mut Live, i: usize) -> bool {
    let now = ctx.input(|input| input.time);
    if live.ready.is_none_or(|(step, _)| step != i) {
        live.ready = Some((i, now));
    }
    if on_since(live, i).is_some_and(|since| now - since < ON_AT_LEAST) {
        pointer::pause(ctx);
        ctx.request_repaint();
        return true;
    }
    false
}

/// A pick clicked: how long it stood under the pointer, and whether it still showed
fn picked(ctx: &Context, live: &mut Live, i: usize) {
    let now = ctx.input(|input| input.time);
    let seconds = on_since(live, i).map_or(0.0, |since| now - since);
    let step = name_of(&live.steps[i].at);
    live.timings.push(Timing { command: live.command.clone(), step, what: "HOLD", seconds, drawn: live.drawn });
}

/// Whether step `i` waits for the ribbon's row: its tab just clicked, or the row still scrolling under a chevron step
fn row_pending(app: &SlideApp, ctx: &Context, live: &mut Live, i: usize) -> bool {
    tab_pending(app, live, i) || chevron_step(ctx, live, i)
}

/// Whether the tab step `i` follows was clicked and its ribbon is not shown yet; a few frames at most
fn tab_pending(app: &SlideApp, live: &mut Live, i: usize) -> bool {
    let Some(At::Tab(name)) = i.checked_sub(1).map(|b| &live.steps[b].at) else { return false };
    let Some((id, _)) = tab_named(name) else { return false };
    if app.ui.tab == id || live.searching >= TAB_WAIT {
        return false;
    }
    live.searching += 1;
    true
}

/// Frames a tab's ribbon is waited for
const TAB_WAIT: u16 = 30;

/// Whether step `i`'s click rests on its place, lit, before it clicks
fn rests(app: &SlideApp, ctx: &Context, live: &Live, i: usize) -> bool {
    // The pick: a menu's or gallery's item, a dialog's button, the last click: the pointer rests on it, lit, before it
    // clicks it, so the choice shows while its menu is still drawn
    let open = craft::ui::runtime::overlay::any_open(ctx, craft::ui::runtime::overlay::OpenFilter::Keys) || crate::dialogs::top_dialog(ctx).is_some();
    // The click back on the way's own slide is a plain click after the way's work, not its pick
    let back = live.back && i + 1 == live.steps.len();
    if back {
        return false;
    }
    let last = live.steps.iter().enumerate().skip(i + 1).all(|(at, step)| step.done || (live.back && at + 1 == live.steps.len()));
    // A click that only opens the way on (a field typed in next, a list whose item is picked next) does not rest:
    // the pick after it does
    // Esc after it only closes what the click left: the click is a pick
    let leads_on = live.steps.get(i + 1).is_some_and(|next| {
        matches!(next.act, Do::Type(_)) || matches!(next.act, Do::Key(key, ..) if key != Key::Escape) || matches!(next.at, At::Item(_))
    });
    // A click with a key held rests too, so the key shows on the place before the click
    let held = matches!(live.steps[i].act, Do::Click(mods) if mods.shift || mods.cmd || mods.ctrl);
    // A click in a slide show or reading view ends or changes what fills the window: it rests too, so the control shows
    // lit before it goes
    // A double click that ends the way (the ribbon folded by its tab) rests on its place too, so its rings come with
    // what it changes, not before the pointer is seen there
    matches!(live.steps[i].act, Do::Look)
        || (matches!(live.steps[i].act, Do::Double | Do::Triple) && last)
        || held
        || matches!(live.steps[i].act, Do::Click(_))
            && (matches!(live.steps[i].at, At::Item(_) | At::Grid(..)) || last || (open && !leads_on) || app.show.is_some())
}

/// A click, a right click or a key on a shape that does not rest shows on its place a moment before it is given, every
/// one timed as a pick is: true while it still waits
fn shows_first(ctx: &Context, live: &mut Live, i: usize, rests: bool, still: bool) -> bool {
    let rect = live.steps[i].rect;
    // A click on a field typed in next: the pointer stays on it while it types
    // A button whose click makes the field typed in next (+ Add), or a shape a key works on next, shows first
    let field = !matches!(live.steps[i].at, At::Named(..) | At::Nth(..) | At::Item(_) | At::Tab(_) | At::Thumb(_) | At::Shape(_));
    let stays = field && live.steps.get(i + 1).is_some_and(|next| matches!(next.at, At::Here) && matches!(next.act, Do::Type(_) | Do::Key(..)));
    let quick = !stays
        && match live.steps[i].act {
            Do::Click(_) | Do::Double | Do::Triple | Do::Context => !rests && rect.and_then(|rect| on_it(ctx, rect, still)).is_some(),
            Do::Key(..) => matches!(live.steps[i].at, At::Shape(_)) && rect.is_some_and(|rect| landed(ctx, rect.center())),
            _ => false,
        };
    if !quick {
        return false;
    }
    if too_soon(ctx, live, i) {
        return true;
    }
    picked(ctx, live, i);
    false
}

/// A look rests once the drawn pointer stands on it, its check beside it from then, or [`LANDING`] after it came at
/// the latest: the pointer is held where it is as it rests, so it may never come nearer. Other steps rest as they come
fn look_lands(app: &SlideApp, ctx: &Context, live: &mut Live, i: usize, at: Pos2) {
    if live.checked == Some(i) || !matches!(live.steps[i].act, Do::Look) {
        return;
    }
    let now = ctx.input(|input| input.time);
    let since = match live.landing {
        Some((step, since)) if step == i => since,
        _ => {
            live.landing = Some((i, now));
            now
        }
    };
    if !stands_on(ctx, at) && now - since < LANDING {
        live.hover_until = live.hover_until.max(now + 0.05);
        ctx.request_repaint();
        return;
    }
    let (rest, already) = rest_time(app, ctx, live, i, at);
    if already {
        pointer::already(ctx);
    }
    live.checked = Some(i);
    live.hover_until = now + rest;
}

/// How long the pointer rests on step `i`'s place, at `at`, before it clicks, and whether the place is already as asked:
/// a small check beside the pointer says so as it rests there, with no click. A row only pointed at on the way (one
/// opening the submenu whose item comes next) has none
fn rest_time(app: &SlideApp, ctx: &Context, live: &Live, i: usize, at: Pos2) -> (f64, bool) {
    let step = &live.steps[i];
    let already = matches!(step.act, Do::Look) && !live.steps.get(i + 1).is_some_and(|next| matches!(next.at, At::Item(_)));
    let rest = if already {
        LOOK
    } else if matches!(step.at, At::Item(_) | At::Grid(..)) {
        HOVER
    } else if at.y > ctx.content_rect().bottom() - STATUS_BAR || (matches!(step.at, At::InPane(..)) && app.ui.pane.as_deref() == Some("designer")) {
        // The status bar's buttons and the design ideas' cards are pictures alone: the pointer rests until the window's
        // own tooltip names it
        TOOLTIP
    } else {
        PICK
    };
    (rest, already)
}

/// Whether a way's first key still shows beside the pointer before it is pressed: pressed at once, what it closes (a
/// show) would be gone before its key showed
fn key_lead(ctx: &Context, live: &mut Live, i: usize) -> bool {
    let now = ctx.input(|input| input.time);
    if live.key_shown.is_none_or(|(step, _)| step != i) {
        live.key_shown = Some((i, now));
    }
    let waiting = live.key_shown.is_some_and(|(_, since)| now - since < KEY_LEAD);
    if waiting {
        pointer::pause(ctx);
        ctx.request_repaint();
    }
    waiting
}

/// A dialog's button whose dialog Esc closes next: what it did shows in the dialog a moment first
fn hold_before_esc(ctx: &Context, live: &mut Live, i: usize) {
    if crate::dialogs::top_dialog(ctx).is_some() && live.steps.get(i + 1).is_some_and(|next| matches!(next.act, Do::Key(Key::Escape, ..))) {
        live.shown_until = ctx.input(|input| input.time) + SHOWN;
    }
}

/// Esc while a menu still shows, a few presses at most, each held a moment so it shows; done once none shows
fn shut(ctx: &Context, host: &WindowHost, live: &mut Live, i: usize) -> bool {
    // The Esc pressed last is looked at only once the window took it, and a frame later: one too many would go to the
    // slide and let go of the shape
    // Counted down here too: once the show is over its frames are not counted elsewhere
    if live.quiet > 0 {
        live.quiet -= 1;
        ctx.request_repaint();
        return false;
    }
    if !host.injected_idle() {
        ctx.request_repaint();
        return false;
    }
    let open = craft::ui::runtime::overlay::any_open(ctx, craft::ui::runtime::overlay::OpenFilter::Keys);
    if !open || live.shut >= 4 {
        live.shut = 0;
        live.steps[i].done = true;
        return false;
    }
    host.inject_key(ViewportId::ROOT, Key::Escape, Mods::default(), false);
    live.shut += 1;
    live.hold = true;
    live.quiet = QUIET * 2;
    live.shown_until = ctx.input(|input| input.time) + REPEAT;
    true
}

/// The focused field lets go of the keyboard, which keeps what was typed in it
fn blur(ctx: &Context, live: &mut Live, i: usize) {
    if let Some(focused) = ctx.memory(|memory| memory.focused()) {
        ctx.memory_mut(|memory| memory.surrender_focus(focused));
    }
    live.steps[i].done = true;
    live.quiet = QUIET;
}

/// Types the next character of a step's text: a new line is Enter
fn type_next(ctx: &Context, host: &WindowHost, live: &mut Live, i: usize, text: &str) {
    // At a person's pace however fast the window draws: a word shows going in, not whole in one frame
    let now = ctx.input(|input| input.time);
    if now < live.next_char {
        ctx.request_repaint();
        return;
    }
    live.next_char = now + TYPE_PACE;
    // Text typed at the slide's caret goes only there: a window field that kept the keyboard (the zoom box a way typed
    // in before) gives it up first, and the typing starts the frame after
    if matches!(live.steps[i].at, At::Caret) && live.typed == 0 && live.unfocused < 30 && field_has_keys(ctx) {
        live.unfocused += 1;
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        ctx.request_repaint();
        return;
    }
    // In an open menu (a colour's hex box) one letter typed alone is taken as the menu's mnemonic: two characters go
    // at a time there, which no mnemonic takes
    let in_menu = craft::ui::runtime::overlay::any_open(ctx, craft::ui::runtime::overlay::OpenFilter::Keys);
    let rest: String = text.chars().skip(live.typed).take(2).collect();
    match text.chars().nth(live.typed) {
        Some('\n') => {
            // A new line shows its key beside the pointer a moment before it is pressed
            let since = match live.newline {
                Some((step, at, since)) if step == i && at == live.typed => since,
                _ => {
                    live.newline = Some((i, live.typed, now));
                    now
                }
            };
            if now - since < KEY_LEAD {
                live.next_char = now;
                pointer::pause(ctx);
                ctx.request_repaint();
                return;
            }
            host.inject_key(ViewportId::ROOT, Key::Enter, Mods::default(), false);
        }
        Some('\t') => host.inject_key(ViewportId::ROOT, Key::Tab, Mods::default(), false),
        Some(_) if in_menu && rest.chars().count() == 2 && rest.chars().all(|c| c.is_ascii_alphanumeric()) => {
            host.inject_text(ViewportId::ROOT, &rest);
            live.typed += 1;
        }
        Some(c) => host.inject_text(ViewportId::ROOT, &c.to_string()),
        None => {}
    }
    live.typed += 1;
    if live.typed >= text.chars().count() {
        live.typed = 0;
        live.steps[i].done = true;
        // A short value (a colour, a width, a name) is held where it was typed; text that goes on at the caret is not
        if text.chars().count() <= 24 && !text.contains('\n') && live.steps.get(i + 1).is_some() {
            live.shown_until = ctx.input(|input| input.time) + SHOWN;
        }
    }
}

/// Whether a text field of the window's own (a box in a bar), not the slide's text, has the keyboard: the slide's text
/// is not hosted while it does, and typing would go nowhere
fn field_has_keys(ctx: &Context) -> bool {
    craft::ui::runtime::focus::focused_rec(ctx).is_some_and(|record| record.stop.text && !record.stop.keys.is_document_editor())
}

/// Takes a request the pointer has done its part of: a command done through the window is answered once the window's
/// document is checked ([`finish`]); any other request comes back to be run as it is.
pub(crate) fn claim(app: &mut SlideApp, request: ControlRequest) -> Option<ControlRequest> {
    let Some((command, params)) = agent_command(&request) else { return Some(request) };
    if command.ends_with(".inspect") || command == pointer::RESUME {
        return Some(request);
    }
    let ours = app.agent_live.as_ref().is_some_and(|live| live.request.is_none() && live.command == command && live.params == params);
    if !ours {
        let outcome = if matches!(command.as_str(), "show.next" | "show.previous") { "INPUT" } else { "NOROUTE" };
        note(app, &command, outcome, &format!("not acted out ({params})"));
        return Some(request);
    }
    let Some(mut live) = app.agent_live.take() else { return Some(request) };
    // Done at once, without its show: the person keeps their selection
    if let Some(why) = live.hushed.take() {
        note(app, &command, "QUIET", &why);
        shared::keep_selection(app);
        return Some(request);
    }
    if let Some(why) = live.noroute.take() {
        let outcome = if matches!(command.as_str(), "show.next" | "show.previous") { "INPUT" } else { "NOROUTE" };
        // The values go in the log: a way missing for them is told apart from one missing for the command
        note(app, &command, outcome, &format!("{why} ({params})"));
        return Some(request);
    }
    live.request = Some(request);
    app.agent_live = Some(live);
    None
}

/// The command and its values of an agent's request that runs one
fn agent_command(request: &ControlRequest) -> Option<(String, Value)> {
    if !matches!(request.method.as_str(), "engine.execute" | "command" | "ui.menu.invoke") {
        return None;
    }
    let p = &request.params;
    let command = p.get("command").or_else(|| p.get("id")).and_then(Value::as_str)?;
    Some((command.to_owned(), p.get("params").cloned().unwrap_or(Value::Null)))
}

fn note(app: &mut SlideApp, command: &str, outcome: &'static str, why: &str) {
    log::info!("agent pointer {outcome} {command}: {why}");
    app.agent_outcomes.push(Outcome { command: command.to_owned(), outcome, why: why.to_owned() });
}

/// Where the pointer goes once the way is answered: a way whose last click was a pick in a menu, list or gallery that
/// lay over the thumbnails or the notes leaves the pointer there, as if on what shows there once the menu closed; it
/// goes to what the command worked on, or the slide's middle. Over the slide it stays where it picked, on the slide that
/// shows the change: no visit back onto the shape. A way on a thumbnail (its own menu) stays.
fn after_pick(app: &SlideApp, ctx: &Context, live: &Live) -> Option<Pos2> {
    if !picks_last(live) {
        return None;
    }
    let at = live.steps.last()?.rect?.center();
    let over = |key: &str| pointer::noted(ctx, key).is_some_and(|rect| rect.contains(at));
    if !(over("thumbs") || over("notes")) {
        return None;
    }
    let on = place(app, ctx, &At::Sel(more::Spot::Centre), None, &live.params).map(|rect| rect.center());
    on.or_else(|| app.slide_rect().map(|rect| rect.center()))
}

/// Where the pointer waits while the step after a pick does not show yet (a new table, a dialog's field): on what the
/// command works on, else on the slide, never on whatever came under the pick's menu once it closed
pub(crate) fn waits_at(app: &SlideApp, ctx: &Context) -> Option<Pos2> {
    let live = app.agent_live.as_ref().filter(|live| live.noroute.is_none() && live.hushed.is_none())?;
    // Every step given, the way ending on a pick: on what the pick worked on, while the command runs
    let Some(i) = live.steps.iter().position(|step| !step.done) else { return after_pick(app, ctx, live) };
    let last = &live.steps[i.checked_sub(1)?];
    let picked =
        matches!(last.at, At::Item(_) | At::Nth(..) | At::Grid(..)) || live.ringing.is_some_and(|(step, _, _, popup)| step + 1 == i && popup);
    let at = last.rect?.center();
    // Only for a step on the slide: one in the window's controls (a pane's field, a dialog's box) comes where it comes
    let ui = matches!(
        live.steps[i].at,
        At::Tab(_)
            | At::Named(..)
            | At::Item(_)
            | At::Field(..)
            | At::Choice(_)
            | At::Check(_)
            | At::InPane(..)
            | At::Nth(..)
            | At::DialogField
            | At::Here
    );
    if ui || !matches!(last.act, Do::Click(_)) || !picked || in_popup(ctx, at) {
        return None;
    }
    let on = place(app, ctx, &At::Sel(more::Spot::Centre), None, &live.params).map(|rect| rect.center());
    on.or_else(|| app.slide_rect().map(|rect| rect.center()))
}

/// How long the pointer's show waits on a step the window has not taken yet, in seconds
const HELD_AT_MOST: f64 = 3.0;

/// How long the window may take to come to the result once every step is done, in seconds
const SETTLE: f64 = 0.8;

/// Finishes a command whose request the pointer handed over: the steps that need no more pointer (typing, a key, a
/// drag let go), then the check, then the answer
pub(crate) fn finish(app: &mut SlideApp, ctx: &Context, channel: &mut ControlChannel) {
    let Some(mut live) = app.agent_live.take_if(|live| live.request.is_some()) else { return };
    let host = WindowHost::of(ctx);
    if !host.injected_idle() {
        app.agent_live = Some(live);
        return;
    }
    if let Some(i) = live.steps.iter().position(|step| !step.done) {
        let gave = rest(ctx, &host, &mut live, i);
        if gave {
            live.stall = None;
            app.hold_agent_scope();
        }
        app.agent_timings.append(&mut live.timings);
        app.agent_live = Some(live);
        return;
    }
    // The last click's control is gone by the answer: the window's pointer leaves what came under it first
    let last = live.steps.iter().rposition(|step| matches!(step.act, Do::Click(_) | Do::Double | Do::Context));
    if !live.parked
        && live.failed.is_none()
        && let Some(i) = last
        && let Some(at) = live.steps[i].rect.map(|rect| rect.center())
        && !clicked_shows(app, ctx, &live, i, at)
    {
        park_aside(app, ctx, &mut live);
        app.agent_live = Some(live);
        return;
    }
    let now = ctx.input(|input| input.time);
    let since = *live.finished_at.get_or_insert(now);
    let came = live.failed.is_none() && comes_to(app, ctx, &live);
    if !came && live.failed.is_none() && now - since < SETTLE {
        ctx.request_repaint();
        app.agent_live = Some(live);
        return;
    }
    // The window shows another slide than the command leaves current (a pane's pick applied there): it stays in view a
    // moment before the answer takes the editor back
    if came && now - since < WORK_SHOWN && elsewhere(app, &live) {
        ctx.request_repaint();
        app.agent_live = Some(live);
        return;
    }
    if let Some((i, seconds)) = live.stalled.take() {
        let step = name_of(&live.steps[i].at);
        app.agent_timings.push(Timing { command: live.command.clone(), step, what: "WAIT", seconds, drawn: true });
    }
    app.agent_timings.append(&mut live.timings);
    if came {
        app.agent_after = after_pick(app, ctx, &live);
    }
    let reply = if came { routed(app, &live) } else { fall_back(app, ctx, &live) };
    let before = live.expected.as_ref().map(|expected| expected.before.doc.clone());
    let own = app.session.active().map(|state| state.selection.clone());
    let reply = shared::told(app, &live.command, before, reply, own);
    if let Some(request) = live.request.take() {
        let document = crate::control::document_id(app);
        channel.settle(request, reply, document, settle_ms(ctx.global_style().animation_time));
    }
}

/// A place the step before brings on screen and that does not show yet: the show waits for it a moment, and an item a
/// long list does not show is scrolled to, below what the step before opened. `None` once it shows.
fn search(app: &SlideApp, ctx: &Context, host: &WindowHost, live: &mut Live, i: usize) -> Option<bool> {
    // The Shapes list opens where it was last left, its item maybe half hidden under a section's heading: it is put
    // back at its top first, and the item looked for from there
    let shapes_list = i > 0
        && live.steps[i - 1].done
        && matches!(live.steps[i].at, At::Item(_))
        && matches!(&live.steps[i - 1].at, At::Named(name, _) if name == "Shapes" || name == "Edit Shape");
    if shapes_list
        && live.topped != Some(i)
        && let Some(opener) = live.steps[i - 1].rect
    {
        live.topped = Some(i);
        let at = live.steps[i].rect.map_or(Pos2::new(opener.center().x, opener.bottom() + 160.0), |rect| rect.center());
        if in_popup(ctx, at) {
            host.inject_wheel(ViewportId::ROOT, at, Vec2::new(0.0, 100_000.0), egui::MouseWheelUnit::Point, Mods::default());
        }
        live.steps[i].rect = None;
        live.searching = 1;
        // The list is looked at again once it has scrolled
        live.quiet = QUIET + 2;
        pointer::pause(ctx);
        return Some(true);
    }
    let step = &live.steps[i];
    let typed = matches!(step.act, Do::Type(_) | Do::Key(..)) || matches!(step.at, At::Here);
    // A slide's thumbnail the list does not show: the list is scrolled towards it, a step at a time
    if let At::Thumb(index) = step.at
        && step.rect.is_none()
        && live.searching < 90
        && let Some(list) = pointer::noted(ctx, "thumbs")
    {
        live.searching += 1;
        if live.searching.is_multiple_of(6) {
            let count = app.session.active().map_or(0, |state| state.doc.slides.len());
            let shown: Vec<(usize, Rect)> = (0..count).filter_map(|at| thumb(app, ctx, Some(at)).map(|rect| (at, rect))).collect();
            let up = shown.first().is_some_and(|(first, _)| index < *first);
            // The list scrolls by as many tiles as lie between, a screenful at most a step, so a far slide comes in a
            // few steps, each seen
            let tile = match shown.as_slice() {
                [(a, ra), .., (b, rb)] if b > a => (rb.center().y - ra.center().y) / (*b - *a) as f32,
                _ => 120.0,
            };
            let away =
                shown.first().zip(shown.last()).map_or(1, |((first, _), (last, _))| if up { first - index } else { index.saturating_sub(*last) });
            let by = (tile * away.max(1) as f32).min(list.height() * 0.8).max(120.0);
            host.inject_wheel(
                ViewportId::ROOT,
                list.center(),
                Vec2::new(0.0, if up { by } else { -by }),
                egui::MouseWheelUnit::Point,
                Mods::default(),
            );
        }
        pointer::pause(ctx);
        return Some(true);
    }
    let item = matches!(step.at, At::Item(_));
    let now = ctx.input(|input| input.time);
    if live.sought.is_none_or(|(step, _)| step != i) {
        live.sought = Some((i, now));
    }
    // A window that drew slowly (a stalled frame, a dialog laying out) is given a few seconds however few frames came
    let waited = live.sought.is_some_and(|(_, since)| now - since >= SEEK);
    // The first step waits too: right after the window starts, its ribbon may not be laid out yet
    if typed || step.rect.is_some() || (i > 0 && !live.steps[i - 1].done) || (waited && live.searching >= if item { 8 * 30 } else { 90 }) {
        return None;
    }
    live.searching += 1;
    // A button that opens a dialog, clicked while the window was busy, opened none: it is clicked once more
    if !item
        && i > 0
        && live.searching == 45
        && live.reopened.is_none()
        && matches!(live.steps[i - 1].act, Do::Click(_))
        && matches!(&live.steps[i - 1].at, At::Named(name, _) if DIALOG_OPENERS.contains(&name.as_str()))
        && crate::dialogs::top_dialog(ctx).is_none()
        && !craft::ui::runtime::overlay::any_open(ctx, craft::ui::runtime::overlay::OpenFilter::Keys)
        && live.steps[i - 1].rect.is_some_and(|rect| landed(ctx, rect.center()))
    {
        live.reopened = Some(i);
        live.steps[i - 1].done = false;
        live.resting = None;
        pointer::pause(ctx);
        return Some(true);
    }
    // A submenu's row clicked once more opens its submenu again, should the click have closed it; a row only pointed
    // at whose submenu never opened is clicked
    if item
        && i > 0
        && live.searching == 45
        && live.reopened.is_none()
        && matches!(live.steps[i - 1].at, At::Item(_))
        && live.steps[i - 1].rect.is_some_and(|rect| landed(ctx, rect.center()))
    {
        live.reopened = Some(i);
        if matches!(live.steps[i - 1].act, Do::Look) {
            live.steps[i - 1].act = Do::Click(Mods::NONE);
        }
        live.steps[i - 1].done = false;
        live.resting = None;
        pointer::pause(ctx);
        return Some(true);
    }
    if item
        && i > 0
        && live.searching.is_multiple_of(8)
        && live.searching <= 8 * 30
        && let Some(opener) = live.steps[i - 1].rect
    {
        let at = Pos2::new(opener.center().x, opener.bottom() + 160.0);
        // A list may open scrolled to where it was last left: it goes back to its top first, then down a step at a
        // time, so an item above the shown part is found as well as one below
        let down = if live.searching == 8 { 100_000.0 } else { -80.0 };
        // Only a list that shows there scrolls: the wheel on the slide or its thumbnails would go to another slide
        if in_popup(ctx, at) {
            host.inject_wheel(ViewportId::ROOT, at, Vec2::new(0.0, down), egui::MouseWheelUnit::Point, Mods::default());
        }
    }
    // The show waits while the place comes: it is a stop still to come
    pointer::pause(ctx);
    Some(true)
}

/// Whether a menu, list or dialog opened over the window shows at `at`, not the window's own panels
fn in_popup(ctx: &Context, at: Pos2) -> bool {
    ctx.layer_id_at(at).is_some_and(|layer| layer.order != egui::Order::Background)
}

/// The way is given up: no step is done any more, and the command runs as it is once its request comes
fn give_up(live: &mut Live, why: String) {
    live.failed = Some(why);
    live.typed = 0;
    live.steps.iter_mut().for_each(|step| step.done = true);
}

/// Why step `i`, a key or text for the field a step before it clicked, must not be given: that field does not have the
/// keyboard (a menu closed under it, a click went elsewhere). `None` for keys that go to no field.
fn lost_field(ctx: &Context, live: &Live, i: usize) -> Option<String> {
    let typing = |step: &Step| matches!(step.act, Do::Type(_)) || matches!(step.act, Do::Key(Key::A, mods, _) if mods.cmd);
    let step = live.steps.get(i)?;
    let ends = matches!(step.act, Do::Key(Key::Enter | Key::Tab, ..));
    if !(typing(step) || ends) || !matches!(step.at, At::Here) {
        return None;
    }
    // The field: the click before the keys typed into it so far
    let field = live.steps[..i].iter().rev().find(|before| !typing(before))?;
    let into_field = matches!(field.at, At::Field(..) | At::DialogField | At::Choice(_) | At::InPane(..))
        && matches!(field.act, Do::Click(_) | Do::Double | Do::Triple);
    if !into_field {
        return None;
    }
    let rect = field.rect?;
    // Text being edited on the slide, or the window's shortcuts, would take the keys: some field must have them
    if !ctx.egui_wants_keyboard_input() {
        return Some(format!("{} does not have the keyboard", name_of(&field.at)));
    }
    // A pane's row or a choice box may hand the keyboard to a box of its own beside it: any field will do there
    if !matches!(field.at, At::Field(..) | At::DialogField) {
        return None;
    }
    let focused = ctx.memory(|memory| memory.focused());
    let at = focused.and_then(|id| {
        let host = WindowHost::of(ctx);
        let tree = host.access_tree_view(ViewportId::ROOT);
        tree.and_then(|tree| tree.bounds_of(craft::ui::runtime::egui::access::NodeKey::of(id)))
            .or_else(|| ctx.read_response(id).map(|response| response.rect))
    });
    match at {
        // The focused widget is the field itself, not something large under where the field was (the slide, a pane)
        Some(at) if rect.expand(6.0).contains(at.center()) && at.width() <= rect.width() * 3.0 && at.height() <= rect.height() * 3.0 => None,
        Some(_) => Some(format!("the keyboard is not in {}", name_of(&field.at))),
        None => Some(format!("{} does not have the keyboard", name_of(&field.at))),
    }
}

/// A step left once the pointer's show is over: typed, pressed or let go where the pointer stands; a click the
/// pointer never landed on fails the way
fn rest(ctx: &Context, host: &WindowHost, live: &mut Live, i: usize) -> bool {
    if let Some(why) = lost_field(ctx, live, i) {
        give_up(live, why);
        return false;
    }
    match live.steps[i].act.clone() {
        Do::Type(text) => type_next(ctx, host, live, i, &text),
        Do::Key(key, mods, _) => {
            host.inject_key(ViewportId::ROOT, key, mods, false);
            live.steps[i].done = true;
        }
        Do::Drag if live.pressed => {
            let rect = live.steps[i].rect.unwrap_or(Rect::NOTHING);
            let _ = drag(host, ctx, live, i, rect.left_top(), rect.right_bottom(), true);
        }
        Do::DragTo(_) if live.pressed => {
            let (from, to) = (live.steps[i].rect.unwrap_or(Rect::NOTHING), live.steps[i].to.unwrap_or(Rect::NOTHING));
            let _ = drag(host, ctx, live, i, from.center(), to.center(), true);
        }
        Do::Context | Do::Triple => match live.steps[i].rect.map(|rect| rect.center()).filter(|at| landed(ctx, *at)) {
            Some(at) => {
                let (button, count) =
                    if matches!(live.steps[i].act, Do::Context) { (PointerButton::Secondary, 1) } else { (PointerButton::Primary, 3) };
                host.inject_click(ViewportId::ROOT, at, button, count, Mods::default(), false);
                if count == 1 {
                    pointer::right_clicked(ctx, at);
                } else {
                    pointer::clicked_times(ctx, at, 3);
                }
                live.steps[i].done = true;
            }
            None => live.failed = Some(format!("the pointer never got to {}", name_of(&live.steps[i].at))),
        },
        // A control that settled a hair off where the pointer went (a dialog still laying out) is clicked where the pointer
        // stands on it
        Do::Click(mods) => match live.steps[i].rect.and_then(|rect| on_it(ctx, rect, true)) {
            Some(at) => {
                let last = live.steps.iter().skip(i + 1).all(|step| step.done);
                if last || matches!(live.steps[i].at, At::Item(_) | At::Grid(..)) {
                    picked(ctx, live, i);
                }
                host.inject_click(ViewportId::ROOT, at, PointerButton::Primary, 1, mods, false);
                pointer::clicked(ctx, at);
                live.steps[i].done = true;
            }
            None => live.failed = Some(format!("the pointer never got to {}", name_of(&live.steps[i].at))),
        },
        // The show went by the drag's start before a frame saw it there: the drag is made in one go, start to end
        Do::Drag | Do::DragTo(_) => {
            let rect = live.steps[i].rect.unwrap_or(Rect::NOTHING);
            let (from, to) = match live.steps[i].act {
                Do::Drag => (rect.left_top(), rect.right_bottom()),
                _ => (rect.center(), live.steps[i].to.unwrap_or(Rect::NOTHING).center()),
            };
            let known = live.steps[i].rect.is_some() && (matches!(live.steps[i].act, Do::Drag) || live.steps[i].to.is_some());
            if known && from.is_finite() && to.is_finite() {
                host.inject_click(ViewportId::ROOT, from, PointerButton::Primary, 1, Mods::default(), true);
                host.inject_move(ViewportId::ROOT, from.lerp(to, 0.5), Mods::default(), 0.0);
                host.inject_move(ViewportId::ROOT, to, Mods::default(), 0.0);
                host.inject_release(ViewportId::ROOT, Some(to), Released::Button(PointerButton::Primary));
                live.steps[i].done = true;
                live.hold = true;
                live.quiet = QUIET;
            } else {
                live.failed = Some("the drag was never made".to_owned());
            }
        }
        Do::Double => live.failed = Some(format!("the pointer never got to {}", name_of(&live.steps[i].at))),
        Do::Look => live.steps[i].done = true,
        Do::Shut => {
            shut(ctx, host, live, i);
        }
        Do::Blur => blur(ctx, live, i),
    }
    if live.failed.is_some() {
        live.steps.iter_mut().for_each(|step| step.done = true);
    }
    live.failed.is_none()
}

/// Whether the window's document (or tab) is now what the command should make it
fn comes_to(app: &SlideApp, ctx: &Context, live: &Live) -> bool {
    if let Some(tab) = live.tab {
        return app.ui.tab == tab;
    }
    if !matches!(live.check, more::Check::Doc) {
        return more::done(app, ctx, &live.check);
    }
    let (Some(expected), Some(state)) = (&live.expected, app.session.active()) else { return false };
    if state.selection.slide != expected.slide && !live.lenient {
        return false;
    }
    // Leaving the text changes no document: the text must be left
    if live.command == "text.exit" && state.selection.text.is_some() {
        return false;
    }
    if live.selects && sorted(&state.selection.shapes) != expected.shapes {
        return false;
    }
    if state.doc == expected.doc {
        return true;
    }
    match (serde_json::to_value(&*anchored(&live.command, &state.doc, &expected.doc)), serde_json::to_value(&*expected.doc)) {
        (Ok(now), Ok(want)) => near(&now, &want),
        _ => false,
    }
}

/// A comment made at a point through the slide's own menu hangs on the shape the right click there selected: its place
/// is the command's, the shape it hangs on is not part of what the agent asked
fn anchored(command: &str, now: &Arc<deckcraft_model::Presentation>, want: &deckcraft_model::Presentation) -> Arc<deckcraft_model::Presentation> {
    if command != "comment.add" {
        return now.clone();
    }
    let mut doc = (**now).clone();
    for (slide, wanted) in doc.slides.iter_mut().zip(&want.slides) {
        if slide.comments.len() == wanted.comments.len() && slide.comments.iter().zip(&wanted.comments).any(|(a, b)| a.shape != b.shape) {
            let slide = Arc::make_mut(slide);
            for (comment, wanted) in slide.comments.iter_mut().zip(&wanted.comments) {
                comment.shape = wanted.shape;
            }
        }
    }
    Arc::new(doc)
}

/// The same values, but for positions and sizes a drag puts a hair off the command's (within 2 pt)
fn near(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.is_f64() || y.is_f64() => x.as_f64().zip(y.as_f64()).is_some_and(|(x, y)| (x - y).abs() <= 2.0),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| near(x, y)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(key, x)| STAMPS.contains(&key.as_str()) || y.get(key).is_some_and(|y| near(x, y)))
        }
        // Properties that set nothing are none
        (Value::Null, other) | (other, Value::Null) => unset(other),
        _ => a == b,
    }
}

/// A value that sets nothing: none, or properties that are all unset
fn unset(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(all) => all.values().all(unset),
        _ => false,
    }
}

/// Values the clock or the id counter sets, which a window a second later gives differently, and a paragraph's end
/// mark's properties, which only text typed there later would take: what typing leaves there is not the command's
const STAMPS: [&str; 3] = ["date", "nextId", "endProps"];

/// Where the window's document first differs from the command's, for the log
fn difference(app: &SlideApp, live: &Live) -> String {
    if !matches!(live.check, more::Check::Doc) {
        return format!("{:?} not reached", live.check);
    }
    let (Some(expected), Some(state)) = (&live.expected, app.session.active()) else { return "no document".to_owned() };
    if state.selection.slide != expected.slide && !live.lenient {
        return format!("slide {} for {}", state.selection.slide, expected.slide);
    }
    match (serde_json::to_value(&*state.doc), serde_json::to_value(&*expected.doc)) {
        (Ok(now), Ok(want)) => first_difference(&now, &want, String::new()),
        _ => "unreadable".to_owned(),
    }
}

fn first_difference(a: &Value, b: &Value, path: String) -> String {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys = x.keys().chain(y.keys().filter(|key| !x.contains_key(*key)));
            for key in keys {
                let (p, q) = (x.get(key).unwrap_or(&Value::Null), y.get(key).unwrap_or(&Value::Null));
                if !STAMPS.contains(&key.as_str()) && !near(p, q) {
                    return first_difference(p, q, format!("{path}.{key}"));
                }
            }
            path
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find(|(_, (p, q))| !near(p, q))
            .map_or(path.clone(), |(i, (p, q))| first_difference(p, q, format!("{path}[{i}]"))),
        _ => {
            let short = |value: &Value| value.to_string().chars().take(80).collect::<String>();
            format!("{path}: {} for {}", short(a), short(b))
        }
    }
}

/// The window did it: the command's own values replace a drag's hair-off ones, and the agent gets the command's answer
fn routed(app: &mut SlideApp, live: &Live) -> Reply {
    note(app, &live.command, "ROUTED", "done through the window");
    // The show's Esc leaves the editor on the slide the show got to; the editor gives back the one the show started from
    if live.command == "show.end" {
        shared::show_return(app);
    }
    if live.tab.is_some() || live.after {
        return Reply::from_result(app.run(&live.command, live.params.clone()));
    }
    if let more::Check::Dialog(key) = live.check {
        app.agent_dialog = Some(key);
    }
    if !matches!(live.check, more::Check::Doc) {
        return Reply::from_result(Ok(more::answer(app, &live.check)));
    }
    let Some(expected) = &live.expected else { return Reply::from_result(Ok(Value::Null)) };
    if let Some(state) = app.session.active_mut() {
        if state.doc != expected.doc {
            state.doc = expected.doc.clone();
        }
        // The window's way may leave another slide current (a thumbnail it clicked on the way) than the command does:
        // the command's own slide and selection stay, so a new slide after it goes where the command puts it
        if state.selection.slide != expected.slide && expected.slide < state.doc.slides.len() {
            state.selection = deckcraft_engine::Selection { slide: expected.slide, shapes: expected.shapes.clone(), ..Default::default() };
        }
    }
    Reply::from_result(Ok(expected.reply.clone()))
}

/// The way went wrong: what it did is taken back, what it opened is closed, and the command runs as it is
fn fall_back(app: &mut SlideApp, ctx: &Context, live: &Live) -> Reply {
    let why = live.failed.clone().unwrap_or_else(|| format!("the window came to another result: {}", difference(app, live)));
    note(app, &live.command, "MISMATCH", &format!("{why} ({})", live.params));
    craft::ui::runtime::overlay::close_popups(ctx);
    // A dialog the agent did not open stays for the person
    if live.foreign.is_none() && crate::dialogs::top_dialog(ctx).is_some() {
        crate::dialogs::close_top(ctx);
    }
    if live.pressed {
        WindowHost::of(ctx).inject_release(ViewportId::ROOT, None, Released::All);
    }
    if let (Some(expected), Some(state)) = (&live.expected, app.session.active_mut()) {
        *state = expected.before.clone();
    }
    if let Some(ui) = &live.ui_before {
        app.ui = ui.clone();
    }
    let roots = app.control_roots.clone();
    let (command, params) = (live.command.clone(), live.params.clone());
    Reply::from_result(deckcraft_engine::file_access::confine(roots.as_ref(), || app.run(&command, params)))
}
