use std::sync::Arc;

use craft::automation::screenshot::settle_ms;
use craft::ui::runtime::{frame, windows::WindowHost};
use deckcraft_engine::file_access::{self, AutomationRoots};

use super::SlideApp;
use crate::control;

/// The agent folders an agent's request leaves in force while the input it queued is handled.
pub(crate) struct AgentInput {
    roots: Arc<AutomationRoots>,
    /// The frame the window host was first seen with no queued input left, once it was.
    idle_since: Option<u64>,
}

impl SlideApp {
    /// Drains requests between injected gestures, once a frame before its input: a request is input, which enters a
    /// frame's first pass only, and the command states the frame's passes show are taken after it ran.
    /// The agents link's requests run with the agent folders in force ([`crate::agents`]).
    pub(crate) fn drain_control(&mut self, ctx: &egui::Context) {
        // The agent's command is done through the window: each step's input goes in as the pointer lands on it
        #[cfg(not(target_arch = "wasm32"))]
        {
            crate::agent_aim::drive(self, ctx);
            crate::agent_aim::point(self, ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        crate::agents::sync(self, ctx);
        let Some(mut channel) = self.control.take() else { return };
        let host = WindowHost::of(ctx);
        if host.injected_idle() {
            channel.poll_access_trees(ctx);
        }
        let roots = self.control_roots.clone();
        #[cfg(not(target_arch = "wasm32"))]
        crate::agent_aim::answer_stopped(self, ctx, &mut channel);
        while host.injected_idle() {
            // One command done through the window at a time: the next waits for its answer
            #[cfg(not(target_arch = "wasm32"))]
            if self.agent_live.as_ref().is_some_and(|live| live.answering()) {
                break;
            }
            let Some(request) = channel.next_request() else { break };
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.agent_seen = Some(ctx.input(|input| input.time));
            }
            // Stopped by the person: the agent's commands are refused until it resumes
            #[cfg(not(target_arch = "wasm32"))]
            let Some(request) = crate::agent_aim::refuse(self, ctx, &mut channel, request) else { continue };
            #[cfg(not(target_arch = "wasm32"))]
            let Some(request) = crate::agent_aim::claim(self, request) else { continue };
            #[cfg(not(target_arch = "wasm32"))]
            let before = crate::agent_aim::document(self);
            // The agent's own selection is put in, and a command that would touch what is not the agent's is refused
            #[cfg(not(target_arch = "wasm32"))]
            let entered = crate::agent_aim::enter(self, &request);
            #[cfg(target_arch = "wasm32")]
            let entered: Result<(), String> = Ok(());
            let reply = match entered {
                Ok(()) => file_access::confine(roots.as_ref(), || control::handle(self, ctx, &request)),
                Err(why) => craft::automation::control::Reply::from_result(Err(why)),
            };
            #[cfg(not(target_arch = "wasm32"))]
            let reply = crate::agent_aim::handled(self, &request, before, reply);
            // The keys and clicks it queued fire their commands in later passes: they stay held to the folders.
            if let Some(roots) = &roots
                && !host.injected_idle()
            {
                self.agent_input = Some(AgentInput { roots: roots.clone(), idle_since: None });
            }
            channel.settle(request, reply, control::document_id(self), settle_ms(ctx.global_style().animation_time));
        }
        #[cfg(not(target_arch = "wasm32"))]
        crate::agent_aim::finish(self, ctx, &mut channel);
        let document = control::document_id(self);
        channel.captures.note_windows(&host, document);
        let finished = channel.captures.drain(craft::ui::runtime::motion::now(), document);
        control::finish_captures(self, &mut channel, finished);
        self.control = Some(channel);
    }

    /// Keeps the agent folders in force while the input the agent pointer just gave the window is handled.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn hold_agent_scope(&mut self) {
        if let Some(roots) = &self.control_roots {
            self.agent_input = Some(AgentInput { roots: roots.clone(), idle_since: None });
        }
    }

    /// Whether the window presents a slide show to an audience, where the agent pointer is never drawn
    #[cfg(not(target_arch = "wasm32"))]
    pub fn agent_presenting(&self) -> bool {
        crate::agent_aim::presenting(self)
    }

    /// The slide a slide show presents now, for a recording's check that no agent command but the show's keys moves it
    #[cfg(not(target_arch = "wasm32"))]
    pub fn agent_show_slide(&self) -> Option<usize> {
        self.show.as_ref().filter(|show| !show.reading).map(|show| show.state.slide)
    }

    /// What a person may have left open over the editor (a dialog, the command palette, the File screen) and the side
    /// pane that shows, for a recording's checks; `close` puts the dialog and the palette away first
    #[cfg(not(target_arch = "wasm32"))]
    pub fn agent_overlays(&mut self, ctx: &egui::Context, close: bool) -> (bool, bool, bool, Option<String>) {
        if close {
            if crate::dialogs::top_dialog(ctx).is_some() {
                crate::dialogs::close_top(ctx);
            }
            self.palette_open = false;
        }
        (crate::dialogs::top_dialog(ctx).is_some(), self.palette_open, self.backstage_open(), self.ui.pane.clone())
    }

    /// What became of each agent command: done through the window (`ROUTED`), run as it is with no way through the
    /// window yet (`NOROUTE`), run as it is after the way came to another result (`MISMATCH`), or the show's keys.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn agent_outcomes(&self) -> Vec<(String, &'static str, String)> {
        self.agent_outcomes.iter().map(|o| (o.command.clone(), o.outcome, o.why.clone())).collect()
    }

    /// How long each pick (a menu's item, a gallery's tile, a dialog's button, a way's last click) stood under the pointer
    /// before its click and whether it was still drawn then (`HOLD`), and the longest the pointer stood with nothing given
    /// to the window in each way (`WAIT`): the command, the step, what, seconds, drawn
    #[cfg(not(target_arch = "wasm32"))]
    pub fn agent_timings(&self) -> Vec<(String, String, &'static str, f64, bool)> {
        self.agent_timings.iter().map(|t| (t.command.clone(), t.step.clone(), t.what, t.seconds, t.drawn)).collect()
    }

    /// Where the agent's command being done through the window is: its step, and whether the window took its input.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn agent_trace(&self, ctx: &egui::Context) -> String {
        crate::agent_aim::trace(self, ctx)
    }

    /// The folders in force for this pass: the agent folders while input an agent queued is still
    /// to be handled, otherwise none (the person's own input).
    pub(crate) fn agent_scope(&self) -> Option<Arc<AutomationRoots>> {
        self.agent_input.as_ref().map(|input| input.roots.clone())
    }

    /// After a UI pass: once the window host has handled all the queued input, and one more frame
    /// has passed (a shortcut fires its command in the next frame's input), the agent folders are
    /// no longer in force.
    pub(crate) fn settle_agent_input(&mut self, ctx: &egui::Context) {
        let Some(input) = self.agent_input.as_mut() else { return };
        if !WindowHost::of(ctx).injected_idle() {
            input.idle_since = None;
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        match input.idle_since {
            None => {
                input.idle_since = Some(frame);
                ctx.request_repaint();
            }
            Some(since) if frame > since => self.agent_input = None,
            Some(_) => {}
        }
    }

    /// Lets agents into this window while the ArtCraft Launcher's switch names DeckCraft
    /// ([`crate::agents`]): their requests, the input they queue and the files the window opens and
    /// saves for them stay inside the agent folders.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_agents(&mut self, agents: crate::agents::Agents) {
        self.agents = Some(Box::new(agents));
    }

    /// Polls input after each pass and issues captures only after the accepted layout.
    /// A rerun contributes no capture settling pass or issue.
    pub(crate) fn issue_captures(&mut self, ui: &mut egui::Ui) {
        let Some(mut channel) = self.control.take() else { return };
        let host = WindowHost::of(ui.ctx());
        // PLAN: plan error: input polling belongs at UI pass end, not in the logic phase specified by writer note 1
        channel.poll_input(&host);
        if frame::will_rerun(ui.ctx()) {
            self.control = Some(channel);
            return;
        }
        let document = control::document_id(self);
        channel.captures.note_windows(&host, document);
        channel.captures.note_pass();
        let finished = channel.captures.issue(&host, craft::ui::runtime::motion::now(), document);
        control::finish_captures(self, &mut channel, finished);
        // A capture settles over passes and waits out its delay, and the renderer reads an issued one back as it submits
        // a later frame; an idle window would draw no more of them.
        if channel.captures.any_unissued() || channel.captures.any_pending() {
            ui.ctx().request_repaint();
        }
        self.control = Some(channel);
    }
}
