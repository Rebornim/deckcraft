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
use deckcraft_engine::Selection;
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
    /// The agent's last change: its command and the document it left
    last: Option<(String, Arc<Presentation>)>,
    /// The agent's change the person's undo took back, told in the agent's next answer
    undone: Option<String>,
}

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
    // The person's undo took back the agent's change: the document it left is the next redo
    let undone = shared.last.as_ref().is_some_and(|(_, doc)| {
        app.session.active().is_some_and(|state| state.history.redo.last().is_some_and(|entry| Arc::ptr_eq(&entry.doc, doc)))
    });
    if undone {
        shared.undone = shared.last.take().map(|(command, _)| command);
    }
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
    if let (Some(expected), Some(state)) = (&live.expected, app.session.active_mut()) {
        *state = expected.before.clone();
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
    let Some(why) = pointer::refused(&request) else { return Some(request) };
    let command = agent_command(&request).map_or_else(|| request.method.clone(), |(command, _)| command);
    note(app, &command, "STOPPED", "refused: the person stopped the agent");
    settle(app, ctx, channel, request, Reply::from_result(Err(why)));
    None
}

/// Answers the command the person stopped once its show was over
pub(crate) fn answer_stopped(app: &mut SlideApp, ctx: &Context, channel: &mut ControlChannel) {
    if let Some(request) = app.agent_shared.stopped.take() {
        settle(app, ctx, channel, request, Reply::from_result(Err(pointer::STOPPED.to_owned())));
    }
}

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

/// A command done without its show: the person's selection is kept across it
pub(super) fn keep_selection(app: &mut SlideApp) {
    app.agent_shared.kept = app.session.active().map(|state| state.selection.clone());
}

/// The document as the agent's command finds it, to tell its change from none
pub(crate) fn document(app: &SlideApp) -> Option<Arc<Presentation>> {
    app.session.active().map(|state| state.doc.clone())
}

/// The agent's command was answered: the person's selection comes back after a command done without its show, the
/// change is kept for the person's undo, and the answer tells the agent when the person's undo took back its last
/// change
pub(crate) fn handled(app: &mut SlideApp, request: &ControlRequest, before: Option<Arc<Presentation>>, reply: Reply) -> Reply {
    let Some((command, _)) = agent_command(request) else { return reply };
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
    told(app, &command, before, reply)
}

/// The answer, with what the agent must hear: its last change was taken back by the person
pub(crate) fn told(app: &mut SlideApp, command: &str, before: Option<Arc<Presentation>>, reply: Reply) -> Reply {
    let reply = match (app.agent_shared.undone.take(), reply) {
        (Some(undone), Reply::Done(answer)) => Reply::Done(with_notice(answer, &undone)),
        (undone, reply) => {
            app.agent_shared.undone = undone;
            reply
        }
    };
    let after = document(app);
    let changed = after.as_ref().is_some_and(|after| before.as_ref().is_none_or(|before| !Arc::ptr_eq(before, after)));
    if changed && let Some(after) = after {
        app.agent_shared.last = Some((command.to_owned(), after));
    }
    reply
}

/// The answer with the notice that the person's undo took back `undone`
fn with_notice(mut answer: Value, undone: &str) -> Value {
    let notice =
        format!("The person pressed Ctrl+Z in the window and took back your last change ({undone}). Look at the document again before you go on.");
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
