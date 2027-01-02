//! The window the person shares with the agent. The person's own input is sorted before the window takes it
//! ([`pointer::gate`]): refused while the agent clicks, Esc always taken. A command whose clicks would break what the
//! person is doing runs at once, without its show, and the person keeps their selection. Esc stops the agent: the
//! command it was doing is taken back and every further one refused until it resumes. When the person's undo takes
//! back the agent's change, the agent's next answer says so.

use std::sync::Arc;

use craft::automation::control::{ControlChannel, ControlRequest, Reply};
use craft::automation::pointer::{self, Gate};
use craft::automation::screenshot::settle_ms;
use craft::ui::runtime::overlay::{self, OpenFilter};
use craft::ui::runtime::windows::{Released, WindowHost};
use deckcraft_engine::{DocState, Selection};
use deckcraft_model::Presentation;
use egui::{Context, Event, ViewportId};
use serde_json::{Value, json};

use super::{At, Live, agent_command, note};
use crate::SlideApp;

/// How long after their last key the person counts as typing, and after their last click as working where they are
const TYPING: f64 = 4.0;
/// How soon after the person's press a new ribbon tab counts as the one they chose
const CHOSE: f64 = 0.6;

/// What the window knows of the person beside the agent
#[derive(Default)]
pub(crate) struct Shared {
    /// The person's input as the last frame's gate saw it
    person: Gate,
    /// When the person last pressed a button or a key the window took
    pressed: Option<f64>,
    /// The ribbon tab as last seen, and the one the person chose themselves: the agent does not take them from it
    tab: String,
    chosen: Option<String>,
    /// A menu or dialog is open, and the person opened it (one the agent's clicks or the app opened is not theirs)
    popup: Option<bool>,
    /// The person's selection, kept across a command done without its show
    kept: Option<Selection>,
    /// The request of a command the person stopped once its show was over, answered with the stop
    stopped: Option<ControlRequest>,
    /// The agent's own selection, as its last command left it: a command that names no ids works on it, never on what
    /// the person selected since
    agent: Option<Selection>,
    /// The person moved the text cursor away from where the agent's text.edit put it: the agent types nowhere until it
    /// opens the text again
    text_lost: bool,
    /// The agent's changes still in the window's history, oldest first: each command and the document it left
    mine: Vec<(String, Arc<Presentation>)>,
    /// The agent's changes its own undo took back, for its redo
    unmade: Vec<(String, Arc<Presentation>)>,
    /// The agent's changes the person's undo took back since its last answer, told in that answer
    undone: Vec<String>,
    /// The document a stop put back, and the frames left in which what the stopped input still does is taken back too
    restore: Option<(DocState, u8)>,
    /// The slide the editor showed as an agent's slide show opened, given back to the editor once the show ends
    show_return: Option<usize>,
    /// The editor's slide as last seen with no show
    editor_slide: Option<usize>,
}

/// The editor gives back the slide it showed as an agent's slide show opened, at once as the show ends: the show leaves
/// it on the slide it got to. Once a frame.
pub(super) fn show_return(app: &mut SlideApp) {
    let starting = app.agent_live.as_ref().is_some_and(|live| matches!(live.command.as_str(), "show.fromStart" | "show.fromCurrent" | "show.start"));
    if app.show.is_some() {
        if starting && app.agent_shared.show_return.is_none() {
            app.agent_shared.show_return = app.agent_shared.editor_slide;
        }
        return;
    }
    let Some(state) = app.session.active_mut() else { return };
    if let Some(slide) = app.agent_shared.show_return.take()
        && slide < state.doc.slides.len()
        && state.selection.slide != slide
    {
        state.selection = Selection { slide, ..Default::default() };
    }
    app.agent_shared.editor_slide = Some(state.selection.slide);
}

/// How many of the agent's changes are kept for its own undo
const MINE: usize = 100;

/// Frames after a stop in which a drag the window was still finishing is taken back
const SETTLE_STOP: u8 = 4;

/// Sorts the person's own input of the frame, before any injected input joins it: once a frame, from the raw input hook
pub(crate) fn gate(app: &mut SlideApp, ctx: &Context, raw: &mut egui::RawInput) {
    let now = ctx.input(|i| i.time);
    pointer::set_locked(ctx, app.ui.agent_lock);
    let routing = app.agent_live.as_ref().is_some_and(|live| live.noroute.is_none() && live.hushed.is_none());
    let gate = pointer::gate(ctx, raw, routing);
    if gate.refused > 0 {
        let command = app.agent_live.as_ref().map_or_else(|| "-".to_owned(), |live| live.command.clone());
        let why =
            if routing || pointer::acting(ctx).is_some() { "the agent was clicking" } else { "the person's input is locked while the agent works" };
        note(app, &command, "REFUSED", &format!("{} of the person's inputs: {why}", gate.refused));
    }
    let shared = &mut app.agent_shared;
    if raw.events.iter().any(|event| matches!(event, Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. })) {
        shared.pressed = Some(now);
    }
    // A tab the person clicked is theirs; one the agent's clicks or commands opened is not
    if app.ui.tab != shared.tab {
        let theirs = !routing && shared.pressed.is_some_and(|at| now - at < CHOSE);
        shared.chosen = theirs.then(|| app.ui.tab.clone());
        shared.tab.clone_from(&app.ui.tab);
    }
    // A menu or dialog the person's own click or key opened is theirs
    let open = overlay::any_open(ctx, OpenFilter::Keys) || crate::dialogs::top_dialog(ctx).is_some();
    shared.popup = match (open, shared.popup) {
        (false, _) => None,
        (true, Some(theirs)) => Some(theirs),
        (true, None) => Some(!routing && shared.pressed.is_some_and(|at| now - at < CHOSE)),
    };
    // The person's undo took back the agent's changes: each document one left is now a redo. The agent's own undo is
    // not the person's: it is counted as its answer comes
    let own_undo = app.agent_live.as_ref().is_some_and(|live| matches!(live.command.as_str(), "edit.undo" | "edit.redo"));
    if !own_undo && let Some(state) = app.session.active() {
        while let Some((command, doc)) = shared.mine.last() {
            let taken = !Arc::ptr_eq(&state.doc, doc) && state.history.redo.iter().any(|entry| Arc::ptr_eq(&entry.doc, doc));
            if !taken {
                break;
            }
            shared.undone.push(command.clone());
            shared.mine.pop();
        }
    }
    // A drag the window was still finishing as the person stopped the agent is taken back too
    if let Some((before, left)) = shared.restore.take() {
        if left > 0 {
            shared.restore = Some((before, left - 1));
        } else if let Some(state) = app.session.active_mut()
            && !Arc::ptr_eq(&state.doc, &before.doc)
            && state.uid == before.uid
        {
            *state = before;
        }
    }
    let shared = &mut app.agent_shared;
    shared.person = gate;
    if gate.stopped {
        stop(app, ctx);
    }
}

/// Why the command must run without its show, if it must: its clicks would break what the person is doing. Touching
/// the same thing is no reason.
pub(super) fn clash(app: &SlideApp, ctx: &Context, live: &Live) -> Option<String> {
    let shared = &app.agent_shared;
    if shared.person.held {
        return Some("the person's mouse button is held".to_owned());
    }
    // The person selected something else since the agent's last command: the agent works on its own selection, out of
    // sight, and the person keeps theirs
    if moved(app) {
        return Some("the person changed the selection".to_owned());
    }
    let in_text = ctx.egui_wants_keyboard_input() || app.session.active().is_some_and(|state| state.selection.text.is_some());
    if in_text && shared.person.typed.is_some_and(|since| since < TYPING) {
        return Some("the person is typing in a text field".to_owned());
    }
    if shared.popup == Some(true) {
        return Some("the person has a menu or dialog open".to_owned());
    }
    // The person chose the tab they are on and works there: the agent does not switch them to another
    let now = ctx.input(|i| i.time);
    let working = shared.pressed.is_some_and(|at| now - at < TYPING);
    let chosen = shared.chosen.as_ref().filter(|tab| **tab == app.ui.tab && working)?;
    let leaves = live.steps.iter().any(|step| matches!(step.at, At::Tab(name) if super::tab_named(name).is_none_or(|(id, _)| id != chosen.as_str())));
    leaves.then(|| format!("the step needs another tab than the person's {chosen}"))
}

/// The person pressed Esc: the command being done is taken back (what its clicks opened closes, what they changed goes
/// back) and nothing of it is applied
fn stop(app: &mut SlideApp, ctx: &Context) {
    let Some(mut live) = app.agent_live.take() else {
        note(app, "-", "STOPPED", "the person pressed Esc between commands");
        return;
    };
    let host = WindowHost::of(ctx);
    let begun = live.steps.iter().any(|step| step.done) || live.pressed;
    host.cancel_injected();
    if live.pressed {
        host.inject_release(ViewportId::ROOT, None, Released::All);
    }
    if begun {
        overlay::close_popups(ctx);
        if crate::dialogs::top_dialog(ctx).is_some() {
            crate::dialogs::close_top(ctx);
        }
    }
    // A drag still under way is dropped, not finished by the release
    app.session.cancel_drag();
    if let (Some(expected), Some(state)) = (&live.expected, app.session.active_mut()) {
        *state = expected.before.clone();
        app.agent_shared.restore = Some((expected.before.clone(), SETTLE_STOP));
    }
    if let Some(ui) = &live.ui_before {
        let lock = app.ui.agent_lock;
        app.ui = ui.clone();
        app.ui.agent_lock = lock;
    }
    note(app, &live.command, "STOPPED", "the person pressed Esc: the command was taken back");
    app.agent_shared.stopped = live.request.take();
}

/// A request the agent may not make now, as the person stopped it, is answered with the stop; any other comes back
pub(crate) fn refuse(app: &mut SlideApp, ctx: &Context, channel: &mut ControlChannel, request: ControlRequest) -> Option<ControlRequest> {
    // Resuming is never refused, sent as its own request or as a command
    if agent_command(&request).is_some_and(|(command, _)| command == pointer::RESUME) {
        return Some(request);
    }
    if pointer::refused(&request).is_none() {
        return Some(request);
    }
    let why = STOPPED.to_owned();
    let command = agent_command(&request).map_or_else(|| request.method.clone(), |(command, _)| command);
    note(app, &command, "STOPPED", "refused: the person stopped the agent");
    settle(app, ctx, channel, request, Reply::from_result(Err(why)));
    None
}

/// Answers the command the person stopped once its show was over
pub(crate) fn answer_stopped(app: &mut SlideApp, ctx: &Context, channel: &mut ControlChannel) {
    if let Some(request) = app.agent_shared.stopped.take() {
        settle(app, ctx, channel, request, Reply::from_result(Err(STOPPED.to_owned())));
    }
}

/// The error every command of the agent gets once the person stopped it, with how to go on
pub(crate) const STOPPED: &str = "The person pressed Esc and stopped the agent. Ask them in the chat whether to go on. Only once they say so, \
     resume before any other command: send the request method \"agent.resume\", or engine.execute with command \"agent.resume\".";

/// `agent.resume`: the person said in the chat the agent may go on
pub(crate) fn resume(app: &mut SlideApp, ctx: &Context) -> Reply {
    let was = pointer::resume(ctx);
    note(app, pointer::RESUME, "RESUMED", if was { "the agent goes on" } else { "it was not stopped" });
    Reply::from_result(Ok(json!({ "resumed": was })))
}

fn settle(app: &SlideApp, ctx: &Context, channel: &mut ControlChannel, request: ControlRequest, reply: Reply) {
    let document = crate::control::document_id(app);
    channel.settle(request, reply, document, settle_ms(ctx.global_style().animation_time));
}

/// A command done without its show: the person's selection is kept across it. A selection that is still the agent's
/// own (the person selected nothing since its last command) is not the person's: the command's own selection stays,
/// as the agent's, or the next command would count the old one coming back as the person's change
pub(super) fn keep_selection(app: &mut SlideApp) {
    let now = app.session.active().map(|state| state.selection.clone());
    let shared = &mut app.agent_shared;
    shared.kept = if now.is_some() && now == shared.agent { None } else { now };
}

/// The document as the agent's command finds it, to tell its change from none
pub(crate) fn document(app: &SlideApp) -> Option<Arc<Presentation>> {
    app.session.active().map(|state| state.doc.clone())
}

/// The window's selection is not the agent's own: the person selected something else since the agent's last command,
/// or got theirs back after a command done without its show
fn moved(app: &SlideApp) -> bool {
    let shared = &app.agent_shared;
    shared.agent.as_ref().is_some_and(|own| app.session.active().is_some_and(|state| state.selection != *own))
}

/// Before the agent's command runs as it is (not through the window): once the person selected something else since
/// its last command, the agent's own selection is put in for it (the person's comes back once it is answered), and
/// the command is refused if it would work on what is not the agent's
pub(crate) fn enter(app: &mut SlideApp, request: &ControlRequest) -> Result<(), String> {
    let Some((command, params)) = agent_command(request) else { return Ok(()) };
    if command == pointer::RESUME {
        return Ok(());
    }
    if moved(app)
        && let Some(state) = app.session.active_mut()
    {
        let shared = &mut app.agent_shared;
        if shared.kept.is_none() {
            shared.kept = Some(state.selection.clone());
        }
        if let Some(mut own) = shared.agent.clone() {
            // What the agent selected that is gone is no longer selected; its text cursor is lost to the person
            let slide = state.doc.slides.get(own.slide).cloned();
            own.shapes.retain(|id| slide.as_ref().is_some_and(|slide| deckcraft_model::find_shape(&slide.shapes, *id).is_some()));
            if slide.is_none() {
                own.slide = state.selection.slide;
            }
            if own.text.take().is_some() {
                shared.text_lost = true;
            }
            state.selection = own;
        }
    }
    let refused = refusal(app, &command, &params);
    if refused.is_some() {
        put_back(app);
    }
    refused.map_or(Ok(()), Err)
}

/// Why the agent's command is refused, if it is: it would type where the agent has no text cursor, delete what the
/// agent did not select, or undo a change that is not the agent's
pub(crate) fn refusal(app: &SlideApp, command: &str, params: &Value) -> Option<String> {
    let shared = &app.agent_shared;
    let state = app.session.active()?;
    let named = params.get("ids").is_some_and(|ids| !ids.is_null()) || params.get("id").is_some_and(|id| !id.is_null());
    let reads = command.ends_with(".inspect") || matches!(command, "text.edit" | "text.exit");
    if shared.text_lost && command.starts_with("text.") && !reads && !named {
        return Some(
            "The person moved the text cursor since your text.edit, so nothing was typed. Open the text again (text.edit with the \
             shape's id) and go on."
                .to_owned(),
        );
    }
    match command {
        "edit.delete" if !named && params.get("scope").and_then(Value::as_str) != Some("slides") => {
            let nothing = state.selection.shapes.is_empty() && state.selection.text.is_none() && state.selection.cells.is_none();
            nothing.then(|| {
                "edit.delete refused: nothing of yours is selected, and Delete never falls back to slides for you. Give `ids`, or \
                 `scope: \"slides\"` to delete the selected slides."
                    .to_owned()
            })
        }
        "edit.undo" => {
            let yours = shared.mine.last().is_some_and(|(_, doc)| Arc::ptr_eq(doc, &state.doc));
            (!yours).then(|| {
                "edit.undo refused: the latest change in the window's history is not yours (the person changed the deck after \
                 your last change, or you have no change left to take back). Nothing was undone."
                    .to_owned()
            })
        }
        "edit.redo" => {
            let yours = shared.unmade.last().is_some_and(|(_, doc)| state.history.redo.last().is_some_and(|entry| Arc::ptr_eq(&entry.doc, doc)));
            (!yours).then(|| "edit.redo refused: the next redo in the window's history is not a change of yours. Nothing was redone.".to_owned())
        }
        _ => None,
    }
}

/// The person's selection back after a command the agent did on its own, if it still fits the deck
fn put_back(app: &mut SlideApp) {
    if let Some(kept) = app.agent_shared.kept.take()
        && let Some(state) = app.session.active_mut()
        && state
            .doc
            .slides
            .get(kept.slide)
            .is_some_and(|slide| kept.shapes.iter().all(|id| deckcraft_model::find_shape(&slide.shapes, *id).is_some()))
    {
        state.selection = kept;
    }
}

/// The agent's command was answered: the agent's selection is kept as its own, the person's comes back after a
/// command done without its show, the change is kept for the agent's own undo, and the answer tells the agent what
/// the person's undo took back
pub(crate) fn handled(app: &mut SlideApp, request: &ControlRequest, before: Option<Arc<Presentation>>, reply: Reply) -> Reply {
    let Some((command, _)) = agent_command(request) else { return reply };
    let reply = checked(app, &command, reply);
    let own = app.session.active().map(|state| state.selection.clone());
    put_back(app);
    told(app, &command, before, reply, own)
}

/// A select that ends with nothing selected is an error: the agent would go on as if it had something
fn checked(app: &SlideApp, command: &str, reply: Reply) -> Reply {
    let empty = app.session.active().is_some_and(|state| state.selection.shapes.is_empty() && state.selection.text.is_none());
    match reply {
        Reply::Done(answer) if command == "edit.select" && empty && answer.get("error").is_none() => Reply::from_result(Err(
            "edit.select selected nothing: none of the ids is a shape on the current slide. Nothing is selected for you.".to_owned(),
        )),
        reply => reply,
    }
}

/// The answer, with what the agent must hear: its changes the person's undo took back. `own` is the agent's selection
/// as the command left it, before the person's came back.
pub(crate) fn told(app: &mut SlideApp, command: &str, before: Option<Arc<Presentation>>, reply: Reply, own: Option<Selection>) -> Reply {
    let undone = std::mem::take(&mut app.agent_shared.undone);
    let reply = match reply {
        Reply::Done(answer) if !undone.is_empty() => Reply::Done(with_notice(answer, &undone)),
        reply => {
            app.agent_shared.undone = undone;
            reply
        }
    };
    let failed = matches!(&reply, Reply::Done(answer) if answer.get("error").is_some());
    let after = document(app);
    let changed = after.as_ref().is_some_and(|after| before.as_ref().is_none_or(|before| !Arc::ptr_eq(before, after)));
    let shared = &mut app.agent_shared;
    if let Some(own) = own {
        if own.text.is_some() {
            shared.text_lost = false;
        }
        shared.agent = Some(own);
    }
    if changed
        && !failed
        && let Some(after) = after
    {
        match command {
            "edit.undo" => {
                if let Some(change) = shared.mine.pop() {
                    shared.unmade.push(change);
                }
            }
            "edit.redo" => {
                if let Some((command, _)) = shared.unmade.pop() {
                    shared.mine.push((command, after));
                }
            }
            _ => {
                shared.mine.push((command.to_owned(), after));
                shared.unmade.clear();
                if shared.mine.len() > MINE {
                    shared.mine.remove(0);
                }
            }
        }
    }
    reply
}

/// The answer with the notice of every change of the agent's the person's undo took back
fn with_notice(mut answer: Value, undone: &[String]) -> Value {
    let notice = match undone {
        [one] => {
            format!("The person pressed Ctrl+Z in the window and took back your last change ({one}). Look at the document again before you go on.")
        }
        all => format!(
            "The person pressed Ctrl+Z in the window and took back {} of your changes, latest first: {}. Look at the document again before you go on.",
            all.len(),
            all.join(", ")
        ),
    };
    if let Some(error) = answer.get("error").and_then(Value::as_str).map(str::to_owned) {
        answer["error"] = json!(format!("{notice} {error}"));
        return answer;
    }
    match answer.get_mut("result") {
        Some(Value::Object(result)) => {
            result.insert("notice".to_owned(), json!(notice));
        }
        Some(result) => {
            let inner = result.take();
            *result = json!({ "result": inner, "notice": notice });
        }
        None => answer["notice"] = json!(notice),
    }
    answer
}
