//! The ways through the window of the commands [`super::ROUTES`] has no kind for: the ribbon's menus and submenus,
//! panes, dialogs, the slide's own keys, drags on the slide and the thumbnails, and context menus. Each way is what a
//! person does for the command, step by step; the window's own handlers make the change.

use craft::keymap::{Key, Mods};
use deckcraft_model::ShapeId;
use egui::{Context, Pos2, Rect, Vec2, ViewportId};
use serde_json::{Value, json};

use super::super::{Find, find, layout_name, named, on_screen, preset, shape, squash, tab_named, thumb, xfrm};
use super::{At, Do, Live, NO_WAY, Step, dry_run, hex, hex_field, home_unless, number, only, selecting, typed_field};
use crate::{SlideApp, ViewMode};

/// What the window's result is checked by: the document, or the window's own state for a command that changes only
/// the window
#[derive(Clone, Debug)]
pub(super) enum Check {
    Doc,
    View(ViewMode),
    Reading,
    /// The zoom set (`None`: fit to the window)
    Zoom(Option<f32>),
    /// The zoom moved in (true) or out from this one
    ZoomFrom(f32, bool),
    Flag(&'static str, bool),
    Pane(Option<String>),
    /// A slide show is running (true) or not
    Show(bool),
    /// A slide show is on this slide
    ShowAt(usize),
    /// A slide show moved on from this slide and step: to the next step of the slide (an animation) or to another slide
    ShowFrom(usize, usize),
    /// An ink tool (true) or the select tool
    Ink(bool),
    /// More documents are open than this many, and the File view is closed
    Opened(usize),
    /// The grid's spacing and snapping, where given
    Grid(Option<f64>, Option<bool>),
    /// The Thesaurus pane looks up this word
    Thesaurus(String),
    /// The clip plays (true) or does not
    Media(ShapeId, bool),
    /// The clip stands at this time, in seconds, within the tolerance given (a playing clip a little past it)
    MediaAt(ShapeId, f64, f64),
    /// The animated GIF is paused (true) or plays
    Gif(ShapeId, bool),
    /// The window's dialog of this key is the one on top: Find and Replace, Zoom
    Dialog(&'static str),
    /// The Animation Painter holds a shape's animations (true) or none
    Painter(bool),
    /// The handout pages show this many slides each
    PerPage(u8),
    /// The Quick Access Toolbar has a button for this command
    Qat(String),
    /// The Quick Access Toolbar is back to its first buttons
    QatReset,
}

/// Where a step works on the selected shape
#[derive(Clone, Copy, Debug)]
pub(super) enum Spot {
    /// Its centre
    Centre,
    /// Its resize handle (as [`At::Handle`])
    Handle(u8),
    /// Its centre once its top left is at `[x, y]`
    MovedTo(f64, f64),
    /// Its bottom right corner once it is `w` wide, its height kept
    Wide(f64),
    /// Its bottom right corner once it is `w` by `h`
    Sized(f64, f64),
}

/// A command's way through the window and how its result is checked
struct Plan {
    steps: Vec<Step>,
    check: Check,
    /// The commands the window runs, when they are not the command itself (a dialog's OK sends every field)
    chain: Option<Vec<(String, Value)>>,
    lenient: bool,
    after: bool,
    selects: bool,
}

impl Plan {
    fn doc(steps: Vec<Step>) -> Option<Self> {
        (!steps.is_empty()).then_some(Self { steps, check: Check::Doc, chain: None, lenient: false, after: false, selects: false })
    }

    fn ui(steps: Vec<Step>, check: Check) -> Option<Self> {
        (!steps.is_empty()).then_some(Self { steps, check, chain: None, lenient: false, after: false, selects: false })
    }

    fn lenient(mut self) -> Self {
        self.lenient = true;
        self
    }

    fn selects(mut self) -> Self {
        self.selects = true;
        self
    }
}

/// Whether a command that [`super::ROUTES`] has a kind for is done here for these values
pub(super) fn first(command: &str, params: &Value) -> bool {
    let has = |key: &str| params.get(key).is_some();
    match command {
        "slide.new" => has("title") || has("body"),
        "slide.layout" => has("index"),
        "insert.textBox" => true,
        "text.edit" => has("cell") || has("notes"),
        "transition.set" => has("option") || has("duration"),
        "edit.select" | "shape.fill" | "shape.line" | "table.borders" => true,
        "arrange.align" | "arrange.distribute" => has("to"),
        "format.columns" => has("count"),
        "design.slideSize" => has("scale"),
        _ => false,
    }
}

/// Plans the command's way, and the result it must come to
pub(super) fn start(app: &mut SlideApp, ctx: &Context, live: &mut Live) {
    let params = toggled_off(app, &live.command, &live.params).unwrap_or_else(|| live.params.clone());
    let picked = if live.command == "picture.transparentColor" { clear_pick(app, &params) } else { None };
    let Some(plan) = picked.or_else(|| plan(app, ctx, &live.command, &params)) else {
        live.noroute = Some(NO_WAY.to_owned());
        return;
    };
    if matches!(plan.check, Check::Doc) {
        let chain = plan.chain.clone().unwrap_or_else(|| vec![(live.command.clone(), live.params.clone())]);
        // The run on the document is taken back, Edit Points too
        let points = app.session.tool.edit_points;
        let expected = dry_run(app, &chain);
        app.session.tool.edit_points = points;
        match expected {
            Ok(expected) => live.expected = Some(expected),
            Err(error) => {
                live.noroute = Some(format!("the command fails: {error}"));
                return;
            }
        }
    } else {
        live.ui_before = Some(app.ui.clone());
    }
    live.steps = plan.steps;
    live.check = plan.check;
    live.lenient = plan.lenient;
    live.after = plan.after;
    live.selects = plan.selects;
}

/// Bullets or numbering asked for with no `on` turn off where the paragraph has them already, whatever the mark asked:
/// the values that say so, so the way picks None, as the command does
fn toggled_off(app: &mut SlideApp, command: &str, p: &Value) -> Option<Value> {
    if !matches!(command, "format.bullets" | "format.numbering") || p.get("on").is_some() {
        return None;
    }
    let off = json!({"on": false});
    let asked = dry_run(app, &[(command.to_owned(), p.clone())]).ok()?;
    let none = dry_run(app, &[(command.to_owned(), off.clone())]).ok()?;
    (asked.doc == none.doc).then_some(off)
}

/// Whether the window came to the state the command asks for
pub(super) fn done(app: &SlideApp, ctx: &Context, check: &Check) -> bool {
    let zoom = |want: f32| app.ui.zoom.is_some_and(|zoom| (zoom - want).abs() < 0.005);
    match check {
        Check::Doc => true,
        Check::View(view) => app.ui.view == *view && app.show.is_none(),
        Check::Reading => app.show.as_ref().is_some_and(|show| show.reading),
        Check::Zoom(None) => app.ui.zoom.is_none(),
        Check::Zoom(Some(want)) => zoom(*want),
        Check::ZoomFrom(from, true) => app.ui.zoom.is_some_and(|zoom| zoom > from + 0.005),
        Check::ZoomFrom(from, false) => app.ui.zoom.is_some_and(|zoom| zoom < from - 0.005),
        Check::Flag(name, want) => flag_now(app, name) == *want,
        Check::Pane(pane) => app.ui.pane == *pane,
        Check::Show(on) => app.show.is_some() == *on,
        Check::ShowAt(slide) => app.show.as_ref().is_some_and(|show| show.state.slide == *slide),
        Check::ShowFrom(slide, step) => app.show.as_ref().is_some_and(|show| (show.state.slide, show.state.step) != (*slide, *step)),
        Check::Ink(ink) => matches!(app.session.tool.kind, deckcraft_engine::ToolKind::Ink { .. }) == *ink,
        Check::Opened(before) => app.session.documents().len() > *before && !app.backstage_open(),
        Check::Thesaurus(word) => app.ui.pane.as_deref() == Some("thesaurus") && app.thesaurus_query.trim() == word.trim(),
        Check::Grid(spacing, snap) => {
            let prefs = &app.session.prefs;
            spacing.is_none_or(|spacing| (prefs.grid_spacing - spacing).abs() < 0.01) && snap.is_none_or(|snap| prefs.snap_to_grid == snap)
        }
        Check::Media(id, playing) => app.media.is_playing(*id) == *playing,
        Check::MediaAt(id, at, near) => app.media.status(*id).is_some_and(|status| {
            let ahead = status.position - at;
            ahead.abs() <= *near || (app.media.is_playing(*id) && (0.0..=0.4).contains(&ahead))
        }),
        Check::Gif(id, paused) => app.session.gif_paused.contains(id) == *paused,
        Check::Dialog(key) => crate::dialogs::top_key(ctx).as_deref() == Some(*key),
        Check::Painter(on) => app.session.anim_painter.is_some() == *on,
        Check::PerPage(n) => app.ui.handout_per_page == *n,
        Check::Qat(id) => app.ui.qat.iter().any(|button| button.id == *id),
        Check::QatReset => app.ui.qat == crate::ribbon::qat::defaults(),
    }
}

/// The answer to a command done through the window whose result is the window's own: the clip it worked on
pub(super) fn answer(app: &SlideApp, check: &Check) -> Value {
    match check {
        Check::Media(id, _) | Check::MediaAt(id, ..) => json!({ "id": id }),
        Check::Gif(id, _) => json!({ "id": id, "playing": !app.session.gif_paused.contains(id) }),
        _ => json!({}),
    }
}

fn flag_now(app: &SlideApp, name: &str) -> bool {
    match name {
        "notes" => app.ui.notes,
        "ruler" => app.ui.ruler,
        "gridlines" => app.ui.gridlines,
        "guides" => app.ui.guides,
        "grayscale" => app.ui.grayscale,
        "dark" => app.ui.brightness == crate::Brightness::Dark,
        "collapsed" => app.ui.ribbon_collapsed,
        _ => false,
    }
}

/// The slide that holds shape `id`
pub(super) fn slide_of(app: &SlideApp, id: ShapeId) -> Option<usize> {
    app.session.active()?.doc.slides.iter().position(|slide| slide.shapes.iter().any(|shape| shape.id == id))
}

const CTRL: Mods = Mods { cmd: true, ..Mods::NONE };
const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };

fn click(name: &str) -> Step {
    Step::click(At::Named(name.to_owned(), Find::First))
}

fn lowest(name: &str) -> Step {
    Step::click(At::Named(name.to_owned(), Find::Lowest))
}

fn item(name: impl Into<String>) -> Step {
    Step::click(At::Item(name.into()))
}

fn key(key: Key, shown: &'static str) -> Step {
    Step::key(key, Mods::NONE, shown)
}

fn ctrl(key: Key, shown: &'static str) -> Step {
    Step::key(key, CTRL, shown)
}

fn typed(text: &str) -> Step {
    Step::new(At::Here, Do::Type(text.to_owned()))
}

/// The ribbon tab `name`, unless it shows already
fn tab(app: &SlideApp, name: &str) -> Option<Step> {
    let (id, shown) = tab_named(name)?;
    (app.ui.tab != id || app.ui.ribbon_collapsed).then(|| Step::click(At::Tab(shown)))
}

/// A field typed in: clicked, its text selected and typed over, then Tab so a number box takes it
fn number_field(out: &mut Vec<Step>, name: &str, text: &str) {
    out.push(Step::click(At::Field(name.to_owned(), Find::Lowest)));
    out.push(ctrl(Key::A, "Ctrl+A"));
    out.push(typed(text));
    out.push(key(Key::Tab, "Tab"));
}

/// A number box in an open menu: a click puts it in edit, three clicks take its text (Ctrl+A would reach the window and
/// close the menu), then the value and Enter, which the box takes and the menu closes with
fn menu_number(out: &mut Vec<Step>, at: At, text: &str) {
    out.push(Step::click(at.clone()));
    out.push(Step::new(at, Do::Triple));
    out.push(typed(text));
    out.push(key(Key::Enter, "Enter"));
    // The menu the box is in closes once its value is in
    out.push(key(Key::Escape, "Esc"));
}

/// A length typed in points: the box takes the unit with it
fn points(value: f64) -> String {
    format!("{} pt", number(value))
}

fn plan(app: &SlideApp, ctx: &Context, command: &str, p: &Value) -> Option<Plan> {
    if let Some(plan) = proofing(app, command, p) {
        return Some(plan);
    }
    let group = command.split('.').next().unwrap_or(command);
    match group {
        "edit" => edit(app, command, p),
        "text" => text(app, command, p),
        "slide" | "section" => slides(app, command, p),
        "view" | "review" | "tool" => view(app, command, p),
        "show" => show(app, command, p),
        "format" => format(app, command, p),
        "shape" | "arrange" | "selection" => shapes(app, command, p),
        "insert" => insert(app, command, p),
        "table" => table(app, command, p),
        "chart" | "animation" | "transition" => motion(app, command, p),
        "smartArt" => diagram(app, command, p),
        "design" => design(app, ctx, command, p),
        "comment" => comments(app, command, p),
        "guide" => guides(app, command, p),
        "file" => file(app, command, p),
        "picture" => pictures(app, command, p),
        "media" => media(app, command, p),
        "app" => dialogs(app, command, p),
        "master" | "handout" => masters(app, command, p),
        _ => None,
    }
}

/// Find and Replace, and Zoom, opened through their buttons: the box is the result, left open for the person
fn dialogs(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    // A ribbon button right-clicked, Add to Quick Access Toolbar; the toolbar's own menu's Reset to Defaults
    if command == "app.qat" {
        if only(p, &["reset"]) && p.get("reset").and_then(Value::as_bool) == Some(true) {
            let steps = vec![click("Customize Quick Access Toolbar"), item("Reset to Defaults")];
            return Plan::ui(steps, Check::QatReset);
        }
        let id = p.get("add").and_then(Value::as_str).filter(|_| only(p, &["add"]))?;
        if app.ui.qat.iter().any(|button| button.id == id) {
            return None;
        }
        let name = match id {
            "shape.fill" => "Shape Fill",
            _ => super::super::label(id)?,
        };
        let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
        out.extend([Step::context(At::Named(name.to_owned(), Find::First)), item("Add to Quick Access Toolbar")]);
        return Plan::ui(out, Check::Qat(id.to_owned()));
    }
    if !only(p, &[]) || app.session.active().is_none() {
        return None;
    }
    let (tab_name, button, key) = match command {
        "app.find" => ("Home", "Find", "find"),
        "app.replace" => ("Home", "Replace", "find"),
        "view.zoomDialog" => ("View", "Zoom", "zoom"),
        _ => return None,
    };
    let mut out: Vec<Step> = tab(app, tab_name).into_iter().collect();
    out.push(click(button));
    Plan::ui(out, Check::Dialog(key))
}

/// The Slide Master and Handout Master tabs' own controls: Insert Layout and Rename's box, Delete, Insert Placeholder's
/// item, a placeholder's check box, Slides Per Page's item
fn masters(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let target = state.selection.target;
    let in_master = matches!(target, deckcraft_engine::Target::Master { .. } | deckcraft_engine::Target::Layout { .. });
    let rename = |out: &mut Vec<Step>, name: &str| {
        out.push(click("Rename"));
        typed_field(out, At::Field("Name:".to_owned(), Find::Lowest), name, false);
        out.push(lowest("Rename"));
    };
    match command {
        // Insert Layout names it Custom Layout: Rename's box gives it the name asked for
        "master.insertLayout" if in_master && only(p, &["name"]) => {
            let mut out: Vec<Step> = tab(app, "Slide Master").into_iter().collect();
            out.push(click("Insert Layout"));
            let mut chain = vec![(command.to_owned(), json!({}))];
            if let Some(name) = text("name").filter(|name| !name.trim().is_empty()) {
                rename(&mut out, name);
                chain.push(("master.renameLayout".to_owned(), json!({ "name": name })));
            }
            let mut plan = Plan::doc(out)?;
            plan.chain = Some(chain);
            Some(plan)
        }
        "master.renameLayout" if matches!(target, deckcraft_engine::Target::Layout { .. }) && only(p, &["name"]) => {
            let mut out: Vec<Step> = tab(app, "Slide Master").into_iter().collect();
            rename(&mut out, text("name")?);
            Plan::doc(out)
        }
        "master.deleteLayout" if matches!(target, deckcraft_engine::Target::Layout { .. }) && only(p, &[]) => {
            let mut out: Vec<Step> = tab(app, "Slide Master").into_iter().collect();
            out.push(click("Delete"));
            Plan::doc(out)
        }
        // Its item puts the placeholder in the layout's middle: a box given as values has no way here
        "master.insertPlaceholder" if matches!(target, deckcraft_engine::Target::Layout { .. }) && only(p, &["kind"]) => {
            let entry =
                [("content", "Content"), ("text", "Text"), ("picture", "Picture"), ("chart", "Chart"), ("table", "Table"), ("media", "Media")]
                    .into_iter()
                    .find(|(kind, _)| Some(*kind) == text("kind"))?
                    .1;
            let mut out: Vec<Step> = tab(app, "Slide Master").into_iter().collect();
            out.extend([click("Insert Placeholder"), item(entry)]);
            Plan::doc(out)
        }
        "handout.placeholders" if target == deckcraft_engine::Target::Handout => {
            let keys = [
                ("header", "Header", deckcraft_model::PhType::Header),
                ("date", "Date", deckcraft_model::PhType::Date),
                ("footer", "Footer", deckcraft_model::PhType::Footer),
                ("pageNumber", "Page Number", deckcraft_model::PhType::SlideNum),
            ];
            let master = state.doc.handout_master.as_ref()?;
            let mut out: Vec<Step> = tab(app, "Handout Master").into_iter().collect();
            for (key, label, kind) in keys {
                let Some(want) = p.get(key).and_then(Value::as_bool) else { continue };
                let shown = master.shapes.iter().any(|shape| shape.ph_type() == Some(kind));
                out.push(Step::new(At::Check(label.to_owned()), if want == shown { Do::Look } else { Do::Click(Mods::NONE) }));
            }
            Plan::doc(out)
        }
        _ => None,
    }
}

/// The shape's Format pane, its Text Options, the Wrap text in shape box: pointed at when it is already as asked
fn wrap(app: &SlideApp, p: &Value) -> Option<Plan> {
    let id = one_shape(app, p)?;
    let now = app.session.active()?.shape(id)?.text.as_ref().and_then(|text| text.body.wrap).unwrap_or(true);
    let want = p.get("on").and_then(Value::as_bool).unwrap_or(!now);
    let mut out = selecting(app, "format.wrap", p);
    if app.ui.pane.as_deref() != Some("format") {
        open_pane(app, &mut out, "format")?;
    }
    if app.ui.format_tab != "text" {
        out.push(click("Text Options"));
    }
    out.push(Step::new(At::Check("Wrap text in shape".to_owned()), if want == now { Do::Look } else { Do::Click(Mods::NONE) }));
    Plan::doc(out)
}

/// Text and proofing through their own controls: the Symbol dialog's character, a misspelt word's own menu, the
/// Thesaurus pane and its synonym, Replace Fonts, the Language dialog
fn proofing(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    match command {
        // The shape's Format pane, its Text Options, the Wrap text in shape box
        "format.wrap" if only(p, &["on", "ids"]) => wrap(app, p),
        // Insert, Symbol, the character in its palette, Close: it goes in at the caret
        "insert.symbol" if editing(app) && only(p, &["text"]) => {
            let glyph = text("text")?;
            let mut chars = glyph.chars();
            let (Some(one), None) = (chars.next(), chars.next()) else { return None };
            if !crate::dialogs::symbol::SYMBOLS.iter().any(|(_, all)| all.contains(one)) {
                return None;
            }
            // A capital is found as its small letter: the palette has the capitals after the small letters
            let how = if one.is_uppercase() && one.to_lowercase().ne(std::iter::once(one)) { Find::Lowest } else { Find::First };
            let mut out: Vec<Step> = tab(app, "Insert").into_iter().collect();
            out.extend([click("Symbol"), Step::click(At::Named(glyph.to_owned(), how)), lowest("Close")]);
            Plan::doc(out)
        }
        // The misspelt word right-clicked in its shape, then the suggestion on its menu
        "review.spellingChange" if only(p, &["shape", "word", "to"]) => {
            let id = ShapeId(u32::try_from(p.get("shape")?.as_u64()?).ok()?);
            let (word, to) = (text("word")?, text("to")?);
            let shape = app.session.active()?.shape(id)?;
            let (para, start) = shape.text.as_ref()?.paragraphs.iter().enumerate().find_map(|(i, para)| {
                let all = para.text();
                all.find(word).map(|at| (i, all[..at].chars().count()))
            })?;
            let lang = deckcraft_engine::spell::dictionary("en-US")?;
            if !lang.suggest(word, 5).iter().any(|offered| offered == to) {
                return None;
            }
            let mut out: Vec<Step> =
                slide_of(app, id).filter(|slide| *slide != current(app)).map(|slide| Step::click(At::Thumb(slide))).into_iter().collect();
            out.push(Step::context(At::Word(id, para, start + word.chars().count() / 2)));
            out.push(item(to));
            Plan::doc(out)
        }
        // A word looked up: the Thesaurus pane opened, the word typed in its search box; the answer is the lookup's
        "review.thesaurus" if only(p, &["word"]) => {
            let word = text("word").filter(|word| !word.trim().is_empty())?;
            let mut out: Vec<Step> = Vec::new();
            if app.ui.pane.as_deref() != Some("thesaurus") {
                out.extend(tab(app, "Review"));
                out.push(click("Thesaurus"));
            }
            typed_field(&mut out, At::Field("Search for a word".to_owned(), Find::First), word, false);
            let mut plan = Plan::ui(out, Check::Thesaurus(word.to_owned()))?;
            plan.after = true;
            Some(plan)
        }
        // A synonym the Thesaurus pane lists for its word, clicked: it takes the place of the word at the caret
        "review.replaceWord" if editing(app) && only(p, &["with"]) && app.ui.pane.as_deref() == Some("thesaurus") => {
            let with = text("with")?;
            let listed = deckcraft_engine::thesaurus::lookup(&app.thesaurus_query).iter().any(|sense| sense.synonyms.iter().any(|word| word == with));
            listed.then(|| Plan::doc(vec![Step::click(At::InPane(with.to_owned(), 0))])).flatten()
        }
        // Home, Replace Fonts, the font to replace picked, the new one typed, Replace, then the box shut
        "font.replace" if only(p, &["from", "to"]) => {
            let (from, to) = (text("from")?, text("to")?.trim());
            if from.is_empty() || to.is_empty() {
                return None;
            }
            let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
            out.extend([click("Replace Fonts…"), Step::click(At::Choice("Replace".to_owned())), item(from)]);
            typed_field(&mut out, At::Field("With".to_owned(), Find::Lowest), to, false);
            out.extend([key(Key::Tab, "Tab"), lowest("Replace"), lowest("Cancel")]);
            let mut plan = Plan::doc(out)?;
            plan.chain = Some(vec![(command.to_owned(), json!({"from": from, "to": to}))]);
            Some(plan)
        }
        // Review, Language, Whole presentation, the language in its list, OK: the box sends its proofing mark too
        "format.languageAll" if only(p, &["lang"]) => {
            let lang = text("lang")?;
            let langs = crate::canvas::squiggles::LANGS;
            let at = langs.iter().position(|(_, tag)| tag.eq_ignore_ascii_case(lang))?;
            let name = langs[at].0;
            // Its row is found by its name before any bracket: the first language of that name, in the list's first rows
            let first = langs.iter().position(|(other, _)| squash(other) == squash(name)) == Some(at);
            let (current, no_proof) = crate::dialogs::language::selected_language(app);
            let own = !langs.iter().any(|(_, tag)| tag.eq_ignore_ascii_case(&current));
            if !first || at + usize::from(own) >= 10 {
                return None;
            }
            let mut out: Vec<Step> = tab(app, "Review").into_iter().collect();
            out.push(click("Language"));
            if deckcraft_engine::cmd::has_text_or_shapes(&app.session).is_ok() {
                out.push(lowest("Whole presentation"));
            }
            out.extend([Step::click(At::Named(name.to_owned(), Find::Highest)), lowest("OK")]);
            let mut plan = Plan::doc(out)?;
            plan.chain = Some(vec![(command.to_owned(), json!({"lang": langs[at].1, "noProof": no_proof}))]);
            Some(plan)
        }
        _ => None,
    }
}

/// The picture clicked, then the Picture Format tab's control: a menu's item, the styles' More grid, Compress's
/// resolution and its Compress button. Values no menu item gives have no way here
fn pictures(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out = selecting(app, command, p);
    out.extend(tab(app, "Picture Format"));
    match command {
        "picture.crop" if only(p, &["left", "top", "right", "bottom"]) => out.extend([click("Crop"), item(crop_entry(p)?)]),
        "picture.adjust" => {
            let (opener, entry) = adjust_entry(p)?;
            out.extend([click(opener), item(entry)]);
        }
        "picture.recolor" if only(p, &["preset"]) => {
            let shown = deckcraft_engine::cmd::recolor::presets().into_iter().find(|(id, _)| Some(id.as_str()) == text("preset"))?.1;
            out.extend([click("Color"), item(shown)]);
        }
        "picture.artisticEffect" if only(p, &["effect"]) => {
            let effect = text("effect")?;
            let shown = if effect == "none" { "None" } else { deckcraft_engine::cmd::artistic::EFFECTS.iter().find(|(id, _)| *id == effect)?.1 };
            out.extend([click("Artistic Effects"), item(shown)]);
        }
        "picture.style" if text("style") == Some("none") && only(p, &["style"]) => out.push(click("Reset Style")),
        "picture.style" if only(p, &["style"]) => {
            let shown = deckcraft_engine::cmd::picture_style::STYLES.iter().find(|(id, _)| Some(*id) == text("style"))?.1;
            // The styles' More grid shows them all, the ribbon's row only the first
            out.extend([Step::click(At::Named("More".to_owned(), Find::Leftmost)), item(shown)]);
        }
        "picture.reset" if only(p, &[]) => out.push(Step::click(At::Named("Reset Picture".to_owned(), Find::Highest))),
        "picture.removeBackground" if only(p, &["tolerance"]) => {
            let entry = [(20.0, "Remove Background"), (35.0, "Remove More (looser)"), (10.0, "Remove Less (tighter)")]
                .into_iter()
                .find(|(at, _)| (at - p.get("tolerance").and_then(Value::as_f64).unwrap_or(20.0)).abs() < 1e-6)?
                .1;
            out.extend([click("Remove Background"), item(entry)]);
        }
        // Compress's box as it opens (this picture only, cropped areas deleted): its resolution picked, then Compress
        "picture.compress" if only(p, &["ppi", "deleteCropped", "all"]) => {
            out.extend([click("Compress Pictures"), click(compress_entry(p)?), click("Compress")]);
        }
        _ => return None,
    }
    Plan::doc(out)
}

/// The media bar's play and pause button under a selected clip
const PLAY_PAUSE: &str = "Play or pause media";

/// The clip clicked, then its own control on the slide: the animated GIF's play or pause button in its corner, the
/// media bar's play and pause button, a point on its seek bar as far along as the time is. A stop is the bar's pause,
/// the clip then stopped by the command. A clip already as asked, a poster frame and a play from a set time have no
/// way here
fn media(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let id = *named(p).first()?;
    let state = app.session.active()?;
    let shape = state.doc.slides.iter().find_map(|slide| deckcraft_model::find_shape(&slide.shapes, id))?;
    let clip = match &shape.kind {
        deckcraft_model::ShapeKind::Media(clip) => Some(clip.clone()),
        _ => None,
    };
    let playing = app.media.is_playing(id);
    let mut out = selecting(app, command, p);
    let mut after = false;
    let check = match command {
        "media.gifPlay" if clip.is_none() && only(p, &["play"]) => {
            let paused = app.session.gif_paused.contains(&id);
            if p.get("play").and_then(Value::as_bool).is_some_and(|play| play != paused) {
                return None;
            }
            out.push(click(if paused { "Play animated GIF" } else { "Pause animated GIF" }));
            Check::Gif(id, !paused)
        }
        "media.play" if clip.is_some() && !playing && only(p, &[]) => {
            out.push(click(PLAY_PAUSE));
            Check::Media(id, true)
        }
        "media.pause" | "media.stop" if clip.is_some() && playing && only(p, &[]) => {
            out.push(click(PLAY_PAUSE));
            after = command == "media.stop";
            Check::Media(id, false)
        }
        "media.seek" if only(p, &["ms"]) => {
            let clip = clip?;
            let seconds = p.get("ms")?.as_f64()? / 1000.0;
            let duration = app.media.status(id).map(|status| status.duration).filter(|d| *d > 0.0).unwrap_or(f64::from(clip.duration_ms) / 1000.0);
            if duration <= 0.0 || !(0.0..=duration).contains(&seconds) {
                return None;
            }
            out.push(Step::click(At::Along("Seek".to_owned(), (seconds / duration) as f32)));
            Check::MediaAt(id, seconds, (duration * 0.08).max(0.05))
        }
        _ => return None,
    };
    let mut plan = Plan::ui(out, check)?;
    plan.after = after;
    Some(plan)
}

/// Set Transparent Color: the picture clicked, the Color menu's item that arms the picker, then a click on a pixel of
/// that colour in the picture. The pixel is looked for on a grid over the picture, each point tried on the document
/// and taken back; a colour the picture has nowhere on it has no way here
fn clear_pick(app: &mut SlideApp, p: &Value) -> Option<Plan> {
    const COMMAND: &str = "picture.transparentColor";
    if !only(p, &["color"]) {
        return None;
    }
    let id = *named(p).first()?;
    let slide = slide_of(app, id)?;
    let box_ = {
        let state = app.session.active()?;
        deckcraft_model::find_shape(&state.doc.slides.get(slide)?.shapes, id)?.xfrm?
    };
    let go = ("slide.go".to_owned(), json!({ "index": slide }));
    let want = dry_run(app, &[go.clone(), (COMMAND.to_owned(), p.clone())]).ok()?.doc;
    let steps = 9;
    let point = (1..=steps).flat_map(|row| (1..=steps).map(move |col| (row, col))).find_map(|(row, col)| {
        let x = box_.x + box_.w * f64::from(col) / f64::from(steps + 1);
        let y = box_.y + box_.h * f64::from(row) / f64::from(steps + 1);
        let tried = dry_run(app, &[go.clone(), (COMMAND.to_owned(), json!({ "at": [x, y], "ids": [id] }))]).ok()?;
        (tried.doc == want).then_some((x, y))
    })?;
    let mut out = selecting(app, COMMAND, p);
    out.extend(tab(app, "Picture Format"));
    out.extend([click("Color"), item("Set Transparent Color"), Step::click(At::SlidePoint(point.0, point.1))]);
    Plan::doc(out).map(Plan::lenient)
}

/// The Crop menu's item for the same crop on every side
fn crop_entry(p: &Value) -> Option<&'static str> {
    let sides: Vec<f64> = ["left", "top", "right", "bottom"].into_iter().map(|side| p.get(side).and_then(Value::as_f64)).collect::<Option<_>>()?;
    let first = *sides.first()?;
    if sides.iter().any(|side| (side - first).abs() > 1e-6) {
        return None;
    }
    [(0.1, "Crop 10% each side"), (0.2, "Crop 20% each side"), (0.0, "Reset Crop")].into_iter().find(|(at, _)| (at - first).abs() < 1e-6).map(|(_, entry)| entry)
}

/// The menu and its item for one picture adjustment its list has: Corrections, Color's saturation, Transparency
fn adjust_entry(p: &Value) -> Option<(&'static str, String)> {
    let keys: Vec<&String> = p.as_object()?.keys().filter(|key| !["id", "ids"].contains(&key.as_str())).collect();
    let [key] = keys.as_slice() else { return None };
    let at = p.get(key.as_str())?.as_f64()?;
    let listed = |list: &[f64]| list.iter().any(|shown| (shown - at).abs() < 1e-6);
    let percent = (at * 100.0).round() as i32;
    let corrections = [-0.4, -0.2, 0.0, 0.2, 0.4];
    match key.as_str() {
        "brightness" if listed(&corrections) => Some(("Corrections", format!("Brightness {percent:+}%"))),
        "contrast" if listed(&corrections) => Some(("Corrections", format!("Contrast {percent:+}%"))),
        "saturation" if listed(&[0.0, 0.33, 0.66, 1.0, 1.5, 2.0, 3.0]) => Some(("Color", format!("Saturation {percent}%"))),
        "transparency" if listed(&[0.0, 0.15, 0.3, 0.5, 0.65, 0.8, 0.95]) => Some(("Transparency", format!("{percent}%"))),
        _ => None,
    }
}

/// Compress's resolution, when the rest of the values are as its box opens
fn compress_entry(p: &Value) -> Option<&'static str> {
    let flag = |key: &str| p.get(key).and_then(Value::as_bool);
    if flag("deleteCropped") == Some(false) || flag("all") == Some(true) {
        return None;
    }
    let rows = [
        (330, "HD (330 ppi): good quality for high-definition displays"),
        (220, "Print (220 ppi): excellent quality on most printers and screens"),
        (150, "Web (150 ppi): good for web pages and projectors"),
        (96, "E-mail (96 ppi): minimise document size for sharing"),
    ];
    let ppi = p.get("ppi").and_then(Value::as_u64).unwrap_or(220);
    rows.into_iter().find(|(at, _)| *at == ppi).map(|(_, entry)| entry)
}

/// File, New, and the theme's tile (or the blank one)
fn file(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    // File, Info, its Title typed and Enter, Esc back to the slides
    if command == "file.properties" && only(p, &["title"]) && app.session.active().is_some() {
        let title = p.get("title")?.as_str()?;
        let mut out = vec![Step::click(At::Tab("File")), click("Info")];
        typed_field(&mut out, At::Field("Title".to_owned(), Find::First), title, true);
        out.push(key(Key::Escape, "Esc"));
        return Plan::doc(out);
    }
    if command != "file.new" || !only(p, &["theme"]) {
        return None;
    }
    let tile = p.get("theme").and_then(Value::as_str).filter(|theme| !theme.is_empty()).unwrap_or("Blank Presentation");
    // The start screen has no File tab: its own tiles show Blank and the first five themes, the rest under More themes
    let steps = if app.session.active().is_none() {
        let shown = tile == "Blank Presentation" || deckcraft_model::theme::builtin_themes().iter().take(5).any(|theme| theme.name == tile);
        let mut out = Vec::new();
        // A tile on the screen itself is found by its name anywhere; one under More themes in what that opens
        if shown {
            out.push(click(tile));
        } else {
            out.extend([click("More themes"), item(tile)]);
        }
        out
    } else {
        vec![Step::click(At::Tab("File")), Step::click(At::Nth("New".to_owned(), 0)), item(tile)]
    };
    Plan::ui(steps, Check::Opened(app.session.documents().len()))
}

fn sorted_ids(ids: &[ShapeId]) -> Vec<ShapeId> {
    let mut ids = ids.to_vec();
    ids.sort_by_key(|id| id.0);
    ids
}

fn editing(app: &SlideApp) -> bool {
    app.session.active().is_some_and(|state| state.selection.text.as_ref().is_some_and(|text| !text.notes))
}

fn current(app: &SlideApp) -> usize {
    app.session.active().map_or(0, |state| state.selection.slide)
}

/// Clipboard, undo and selection keys, on the shapes the command names, or on the slide when it names slides
fn edit(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let slides = p.get("scope").and_then(Value::as_str) == Some("slides");
    if command == "edit.select" {
        let ids = named(p);
        let (add, toggle) = (p.get("add").and_then(Value::as_bool) == Some(true), p.get("toggle").and_then(Value::as_bool) == Some(true));
        let first = *ids.first()?;
        let mut out: Vec<Step> =
            slide_of(app, first).filter(|slide| *slide != state.selection.slide).map(|slide| Step::click(At::Thumb(slide))).into_iter().collect();
        // Already the selection: the pointer shows each shape without a click, which would start editing its text
        let already = !add && !toggle && state.selection.text.is_none() && sorted_ids(&state.selection.shapes) == sorted_ids(&ids);
        for (i, id) in ids.iter().enumerate() {
            // On its top handle, where it shows selected, its check beside the pointer
            if already {
                out.push(Step::new(At::Handle(*id, 1), Do::Look));
                continue;
            }
            let mods = if toggle {
                CTRL
            } else if add || i > 0 {
                SHIFT
            } else {
                Mods::NONE
            };
            out.push(Step::new(At::Shape(*id), Do::Click(mods)));
        }
        return Plan::doc(out).map(Plan::selects);
    }
    if command == "edit.pasteSpecial" {
        let rows = [
            ("destinationTheme", "Use Destination Theme"),
            ("keepSource", "Keep Source Formatting"),
            ("picture", "Picture (PNG)"),
            ("text", "Keep Text Only"),
        ];
        let shown = rows.iter().find(|(id, _)| Some(*id) == p.get("as").and_then(Value::as_str))?.1;
        let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
        out.extend([click("Paste options"), item("Paste Special…"), Step::click(At::Choice("As".to_owned())), item(shown), lowest("OK")]);
        return Plan::doc(out);
    }
    if p.get("text").is_some() || p.get("html").is_some() {
        return None;
    }
    let mut out = selecting(app, command, p);
    if slides {
        out.push(Step::click(At::Thumb(state.selection.slide)));
    }
    let step = match command {
        "edit.copy" => ctrl(Key::C, "Ctrl+C"),
        "edit.cut" => ctrl(Key::X, "Ctrl+X"),
        "edit.paste" => ctrl(Key::V, "Ctrl+V"),
        "edit.duplicate" => ctrl(Key::D, "Ctrl+D"),
        "edit.undo" => ctrl(Key::Z, "Ctrl+Z"),
        "edit.redo" => ctrl(Key::Y, "Ctrl+Y"),
        "edit.selectAll" => {
            if editing(app) {
                out.push(key(Key::Escape, "Esc"));
            }
            ctrl(Key::A, "Ctrl+A")
        }
        "edit.delete" => {
            if editing(app) && named(p).is_empty() {
                out.push(key(Key::Escape, "Esc"));
            }
            if state.selection.shapes.is_empty() && named(p).is_empty() && !slides {
                out.push(Step::click(At::Thumb(state.selection.slide)));
            }
            key(Key::Delete, "Del")
        }
        "edit.deselect" => {
            if state.selection.shapes.is_empty() && state.selection.text.is_none() {
                return None;
            }
            if state.selection.text.is_some() {
                out.push(key(Key::Escape, "Esc"));
            }
            key(Key::Escape, "Esc")
        }
        _ => return None,
    };
    out.push(step);
    let plan = Plan::doc(out)?;
    Some(if matches!(command, "edit.selectAll" | "edit.deselect") { plan.selects() } else { plan.lenient() })
}

/// The keys that move the caret, and the same keys with Shift
const CARET: [(&str, Key, bool, &str, &str); 12] = [
    ("left", Key::Left, false, "←", "Shift+←"),
    ("right", Key::Right, false, "→", "Shift+→"),
    ("up", Key::Up, false, "↑", "Shift+↑"),
    ("down", Key::Down, false, "↓", "Shift+↓"),
    ("wordLeft", Key::Left, true, "Ctrl+←", "Ctrl+Shift+←"),
    ("wordRight", Key::Right, true, "Ctrl+→", "Ctrl+Shift+→"),
    ("lineStart", Key::Home, false, "Home", "Shift+Home"),
    ("lineEnd", Key::End, false, "End", "Shift+End"),
    ("start", Key::Home, true, "Ctrl+Home", "Ctrl+Shift+Home"),
    ("end", Key::End, true, "Ctrl+End", "Ctrl+Shift+End"),
    ("paraUp", Key::Up, true, "Ctrl+↑", "Ctrl+Shift+↑"),
    ("paraDown", Key::Down, true, "Ctrl+↓", "Ctrl+Shift+↓"),
];

fn text(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let at = || {
        let at = p.get("at")?.as_array()?;
        Some((at.first()?.as_u64()? as usize, at.get(1)?.as_u64()? as usize))
    };
    match command {
        "text.selectAll" if editing(app) => Plan::doc(vec![ctrl(Key::A, "Ctrl+A")]),
        "text.move" if editing(app) && only(p, &["to", "extend"]) => {
            let row = CARET.iter().find(|row| Some(row.0) == text("to"))?;
            let extend = p.get("extend").and_then(Value::as_bool) == Some(true);
            let mods = Mods { cmd: row.2, shift: extend, ..Mods::NONE };
            Plan::doc(vec![Step::key(row.1, mods, if extend { row.4 } else { row.3 })])
        }
        "text.delete" if editing(app) => {
            let step = match text("dir").unwrap_or("backward") {
                "backward" => key(Key::Backspace, "Backspace"),
                "forward" => key(Key::Delete, "Del"),
                "wordBackward" => ctrl(Key::Backspace, "Ctrl+Backspace"),
                "wordForward" => ctrl(Key::Delete, "Ctrl+Del"),
                _ => return None,
            };
            Plan::doc(vec![step])
        }
        "text.selectWord" | "text.selectParagraph" if editing(app) => {
            let place = at().map_or(At::Caret, |(para, at)| At::InText(para, at));
            Plan::doc(vec![Step::new(place, if command == "text.selectWord" { Do::Double } else { Do::Triple })])
        }
        "text.edit" => {
            let id = named(p).first().copied().or_else(|| app.session.active()?.selection.shapes.first().copied());
            if p.get("notes").and_then(Value::as_bool) == Some(true) {
                return Plan::doc(vec![Step::click(At::Noted("notes"))]);
            }
            let cell = p.get("cell")?.as_array()?;
            let (row, col) = (cell.first()?.as_u64()? as usize, cell.get(1)?.as_u64()? as usize);
            let id = id?;
            let state = app.session.active()?;
            let mut out = Vec::new();
            if !state.selection.shapes.contains(&id) && state.selection.text.as_ref().is_none_or(|text| text.shape != id) {
                out.push(Step::click(At::Shape(id)));
            }
            out.push(Step::click(At::Cell(id, row, col)));
            Plan::doc(out)
        }
        "text.set" => {
            let value = text("text")?;
            let id = named(p).first().copied().or_else(|| app.session.active()?.selection.shapes.first().copied())?;
            let mut out: Vec<Step> =
                slide_of(app, id).filter(|slide| *slide != current(app)).map(|slide| Step::click(At::Thumb(slide))).into_iter().collect();
            match p.get("cell").and_then(Value::as_array) {
                Some(cell) => {
                    // A table takes the caret in a cell once it is selected
                    let state = app.session.active()?;
                    if !state.selection.shapes.contains(&id) && state.selection.text.as_ref().is_none_or(|text| text.shape != id) {
                        out.push(Step::click(At::Shape(id)));
                    }
                    out.push(Step::click(At::Cell(id, cell.first()?.as_u64()? as usize, cell.get(1)?.as_u64()? as usize)));
                }
                None => out.push(Step::new(At::Shape(id), Do::Double)),
            }
            out.push(ctrl(Key::A, "Ctrl+A"));
            if !value.is_empty() {
                out.push(typed(value));
            } else {
                out.push(key(Key::Delete, "Del"));
            }
            out.push(key(Key::Escape, "Esc"));
            Plan::doc(out)
        }
        "text.find" if only(p, &["text"]) => {
            let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
            out.push(click("Find"));
            typed_field(&mut out, At::Field("Find what:".to_owned(), Find::Lowest), text("text")?, true);
            out.push(lowest("Close"));
            Plan::doc(out).map(Plan::lenient)
        }
        "text.replace" if only(p, &["text", "with"]) => {
            let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
            out.push(click("Replace"));
            typed_field(&mut out, At::Field("Find what:".to_owned(), Find::Lowest), text("text")?, false);
            typed_field(&mut out, At::Field("Replace with:".to_owned(), Find::Lowest), text("with")?, false);
            out.push(lowest("Replace All"));
            out.push(lowest("Close"));
            Plan::doc(out).map(Plan::lenient)
        }
        _ => None,
    }
}

/// The slide indices a command names by `ids` (slide ids), `indices` or `index`
fn slide_indices(app: &SlideApp, p: &Value) -> Vec<usize> {
    let Some(state) = app.session.active() else { return Vec::new() };
    if let Some(ids) = p.get("ids").and_then(Value::as_array) {
        return ids.iter().filter_map(Value::as_u64).filter_map(|id| state.doc.slides.iter().position(|slide| u64::from(slide.id.0) == id)).collect();
    }
    if let Some(indices) = p.get("indices").and_then(Value::as_array) {
        return indices.iter().filter_map(Value::as_u64).map(|index| index as usize).collect();
    }
    vec![p.get("index").and_then(Value::as_u64).map_or(state.selection.slide, |index| index as usize)]
}

fn slides(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let count = state.doc.slides.len();
    let now = state.selection.slide;
    let index = slide_indices(app, p).first().copied().unwrap_or(now);
    if index >= count {
        return None;
    }
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let menu = |entry: &str| Plan::doc(vec![Step::context(At::Thumb(index)), item(entry)]).map(Plan::lenient);
    match command {
        "slide.next" | "slide.previous" | "slide.first" | "slide.last" => {
            if let Some(show) = app.show.as_ref() {
                let at = show.state.slide;
                // Next and previous go a step of the slide's animations first, where it has them, as in the show
                let moved = Check::ShowFrom(at, show.state.step);
                let (step, check) = match command {
                    "slide.next" => (key(Key::Right, "→"), moved),
                    "slide.previous" => (key(Key::Left, "←"), moved),
                    "slide.first" => (key(Key::Home, "Home"), Check::ShowAt(0)),
                    _ => (key(Key::End, "End"), Check::ShowAt(count - 1)),
                };
                return Some(Plan { steps: vec![step], check, chain: None, lenient: false, after: true, selects: false });
            }
            let to = match command {
                "slide.next" => (now + 1).min(count - 1),
                "slide.previous" => now.saturating_sub(1),
                "slide.first" => 0,
                _ => count - 1,
            };
            (to != now).then(|| Plan::doc(vec![Step::click(At::Thumb(to))])).flatten()
        }
        "slide.delete" => {
            let indices = slide_indices(app, p);
            let mut out: Vec<Step> =
                indices.iter().enumerate().map(|(i, at)| Step::new(At::Thumb(*at), Do::Click(if i == 0 { Mods::NONE } else { CTRL }))).collect();
            out.push(key(Key::Delete, "Del"));
            Plan::doc(out).map(Plan::lenient)
        }
        "slide.duplicate" => menu("Duplicate Slide"),
        "slide.reset" => menu("Reset Slide"),
        "slide.hide" => {
            let hidden = state.doc.slides[index].hidden;
            let want = p.get("hidden").and_then(Value::as_bool).unwrap_or(!hidden);
            (want != hidden).then(|| menu(if want { "Hide Slide" } else { "Show Slide" })).flatten()
        }
        "slide.layout" => {
            let mut out: Vec<Step> = (index != now).then(|| Step::click(At::Thumb(index))).into_iter().collect();
            out.extend(tab(app, "Home"));
            out.push(click("Layout"));
            out.push(item(layout_name(app, p.get("layout")?)?));
            Plan::doc(out).map(Plan::lenient)
        }
        "slide.move" => {
            if p.get("ids").is_some_and(|ids| ids.as_array().is_none_or(|ids| ids.len() != 1)) {
                return None;
            }
            let from = p.get("from").and_then(Value::as_u64).map_or(index, |from| from as usize);
            let to = p.get("to")?.as_u64()? as usize;
            if to == from || to >= count {
                return None;
            }
            // Dropped on the lower half of a thumbnail it lands after it, on the upper half before it
            let drop = if to > from { At::ThumbHalf(to, true) } else { At::ThumbHalf(to, false) };
            Plan::doc(vec![Step::drag(At::Thumb(from), drop)]).map(Plan::lenient)
        }
        "slide.selectRange" if p.get("add").is_none() => {
            let to = p.get("to")?.as_u64()? as usize;
            let mut out = Vec::new();
            if let Some(from) = p.get("from").and_then(Value::as_u64).map(|from| from as usize).filter(|from| *from != now) {
                out.push(Step::click(At::Thumb(from)));
            }
            out.push(Step::new(At::Thumb(to), Do::Click(SHIFT)));
            Plan::doc(out).map(Plan::lenient)
        }
        "slide.selectSlides" => {
            let add = p.get("add").and_then(Value::as_bool) == Some(true);
            let out: Vec<Step> = slide_indices(app, p)
                .into_iter()
                .enumerate()
                .map(|(i, at)| Step::new(At::Thumb(at), Do::Click(if i == 0 && !add { Mods::NONE } else { CTRL })))
                .collect();
            Plan::doc(out).map(Plan::lenient)
        }
        "slide.notes" if only(p, &["text", "index", "coalesce"]) && app.ui.notes => {
            let mut out: Vec<Step> = (index != now).then(|| Step::click(At::Thumb(index))).into_iter().collect();
            out.push(Step::click(At::Noted("notes")));
            out.push(ctrl(Key::A, "Ctrl+A"));
            let value = text("text")?;
            out.push(if value.is_empty() { key(Key::Delete, "Del") } else { typed(value) });
            out.push(key(Key::Escape, "Esc"));
            Plan::doc(out).map(Plan::lenient)
        }
        // The outline typed in the dialog; headings as markdown with its Markdown box ticked
        "slide.fromOutline" if only(p, &["text", "markdown"]) => {
            let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
            out.extend([click("New Slide options"), item("Slides from Outline…"), Step::click(At::Field("Outline".to_owned(), Find::First))]);
            out.push(typed(text("text")?));
            if p.get("markdown").and_then(Value::as_bool) == Some(true) {
                out.push(Step::click(At::Check("Markdown headings".to_owned())));
            }
            out.push(lowest("Insert"));
            Plan::doc(out).map(Plan::lenient)
        }
        "slide.new" => {
            let mut out: Vec<Step> =
                if matches!(app.ui.tab.as_str(), "Home" | "Insert") { Vec::new() } else { tab(app, "Home").into_iter().collect() };
            match p.get("layout") {
                Some(layout) => {
                    out.push(click("New Slide options"));
                    out.push(item(layout_name(app, layout)?));
                }
                None => out.push(click("New Slide")),
            }
            for (key_name, title) in [("title", true), ("body", false)] {
                let Some(value) = text(key_name).filter(|value| !value.is_empty()) else { continue };
                out.push(Step::new(At::Placeholder(title), Do::Double));
                out.push(typed(value));
                out.push(key(Key::Escape, "Esc"));
            }
            out.push(key(Key::Escape, "Esc"));
            Plan::doc(out).map(Plan::lenient)
        }
        "section.add" => {
            let at = p.get("at").and_then(Value::as_u64).map(|at| at as usize);
            let mut out: Vec<Step> = at.filter(|at| *at != now).map(|at| Step::click(At::Thumb(at))).into_iter().collect();
            out.extend(tab(app, "Home"));
            out.extend([click("Section"), item("Add Section")]);
            if let Some(name) = text("name").filter(|name| *name != "Untitled Section") {
                rename_section(&mut out, "Untitled Section", name);
            }
            Plan::doc(out).map(Plan::lenient)
        }
        "slide.rename" if only(p, &["index", "name"]) => {
            let at = p.get("index").and_then(Value::as_u64).map_or(now, |at| at as usize);
            if at >= count {
                return None;
            }
            let mut out = vec![Step::context(At::Thumb(at)), item("Rename Slide…")];
            typed_field(&mut out, At::Field("Name:".to_owned(), Find::Lowest), text("name")?, false);
            out.push(lowest("Rename"));
            Plan::doc(out).map(Plan::lenient)
        }
        "section.rename" => {
            let section = state.doc.sections.get(p.get("index")?.as_u64()? as usize)?;
            let mut out = Vec::new();
            rename_section(&mut out, &section.name, text("name")?);
            Plan::doc(out).map(Plan::lenient)
        }
        "section.move" => {
            let at = p.get("index")?.as_u64()? as usize;
            let to = p.get("to")?.as_u64()? as usize;
            let section = state.doc.sections.get(at)?;
            let entry = match to as i64 - at as i64 {
                -1 => "Move Section Up",
                1 => "Move Section Down",
                _ => return None,
            };
            Plan::doc(vec![Step::context(At::Named(section.name.clone(), Find::Header)), item(entry)]).map(Plan::lenient)
        }
        "section.removeAll" => {
            let mut out: Vec<Step> = tab(app, "Home").into_iter().collect();
            out.extend([click("Section"), item("Remove All Sections")]);
            Plan::doc(out)
        }
        _ => None,
    }
}

/// A section's header right-clicked, Rename Section…, the name typed, Rename
fn rename_section(out: &mut Vec<Step>, now: &str, name: &str) {
    out.push(Step::context(At::Named(now.to_owned(), Find::Header)));
    out.push(item("Rename Section…"));
    typed_field(out, At::Field("Name:".to_owned(), Find::Lowest), name, false);
    out.push(lowest("Rename"));
}

/// The pane `pane` opens with: its tab and its button
fn pane_button(pane: &str) -> Option<(&'static str, &'static str)> {
    Some(match pane {
        "selection" => ("Home", "Selection Pane"),
        "format" => ("Shape Format", "Format Pane"),
        "animation" => ("Animations", "Animation Pane"),
        "designer" => ("Design", "Design Ideas"),
        "background" => ("Design", "Format Background"),
        "comments" => ("Review", "Show Comments"),
        "thesaurus" => ("Review", "Thesaurus"),
        _ => return None,
    })
}

/// The pane opened, unless it shows already
fn open_pane(app: &SlideApp, out: &mut Vec<Step>, pane: &str) -> Option<()> {
    if app.ui.pane.as_deref() == Some(pane) {
        return Some(());
    }
    // The Format pane from the selected object's own menu, whichever tab its kind brings (Shape or Picture Format)
    if pane == "format" && !app.session.active()?.selection.shapes.is_empty() {
        out.extend([Step::context(At::Sel(Spot::Centre)), item("Format Shape…")]);
        return Some(());
    }
    let (tab_name, button) = pane_button(pane)?;
    out.extend(tab(app, tab_name));
    out.push(click(button));
    Some(())
}

fn view(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    if let Some(plan) = handouts(app, command, p) {
        return Some(plan);
    }
    let on = p.get("on").and_then(Value::as_bool);
    let toggle = |name: &'static str, button: &str| {
        let now = flag_now(app, name);
        let want = on.unwrap_or(!now);
        let mut out: Vec<Step> = tab(app, "View").into_iter().collect();
        // Already so: the pointer shows the control as it is, without a click that would turn it back
        out.push(if want == now { Step::new(At::Named(button.to_owned(), Find::First), Do::Look) } else { click(button) });
        Plan::ui(out, Check::Flag(name, want))
    };
    let views = |button: &str, mode: ViewMode| {
        if app.ui.view == mode && app.show.is_none() {
            return None;
        }
        // Reading view ends with its bar's Close, back to the view it was opened from; a show ends with Esc
        let reading = app.show.as_ref().is_some_and(|show| show.reading);
        let mut out: Vec<Step> = Vec::new();
        if reading {
            out.push(lowest("Close"));
            if app.ui.view == mode {
                return Plan::ui(out, Check::View(mode));
            }
            // The ribbon is as it was before reading view: its View tab is clicked only when another shows
            out.extend(tab(app, "View"));
        } else {
            out.extend(app.show.is_some().then(|| key(Key::Escape, "Esc")));
            out.extend(tab(app, "View"));
        }
        out.push(click(button));
        Plan::ui(out, Check::View(mode))
    };
    match command {
        "view.normal" => views("Normal", ViewMode::Normal),
        "view.sorter" => views("Slide Sorter", ViewMode::Sorter),
        "view.outline" => views("Outline View", ViewMode::Outline),
        "view.notesPage" => views("Notes Page", ViewMode::NotesPage),
        "view.reading" if app.show.is_none() => {
            let mut out: Vec<Step> = tab(app, "View").into_iter().collect();
            out.push(click("Reading View"));
            Plan::ui(out, Check::Reading)
        }
        "view.ruler" => toggle("ruler", "Ruler"),
        "view.gridlines" => toggle("gridlines", "Gridlines"),
        "view.guides" => toggle("guides", "Guides"),
        "view.dark" => toggle("dark", "Dark Mode"),
        "view.grayscale" => toggle("grayscale", "Grayscale"),
        "view.notes" => {
            let want = on.unwrap_or(!app.ui.notes);
            (want != app.ui.notes).then(|| Plan::ui(vec![lowest("Notes")], Check::Flag("notes", want))).flatten()
        }
        "view.collapseRibbon" => {
            let shown = tab_named(&app.ui.tab).map_or("Home", |(_, shown)| shown);
            Plan::ui(vec![Step::new(At::Tab(shown), Do::Double)], Check::Flag("collapsed", !app.ui.ribbon_collapsed))
        }
        "view.zoomIn" | "view.zoomOut" => {
            let from = app.ui.zoom.unwrap_or_else(|| app.canvas_scale());
            let zoom_in = command == "view.zoomIn";
            Plan::ui(vec![lowest(if zoom_in { "Zoom In" } else { "Zoom Out" })], Check::ZoomFrom(from, zoom_in))
        }
        "view.zoom" => {
            let percent = p.get("percent")?.as_f64()?;
            let mut out = Vec::new();
            typed_field(&mut out, At::Field("Zoom level".to_owned(), Find::Lowest), &format!("{}%", number(percent)), true);
            Plan::ui(out, Check::Zoom(Some((percent as f32 / 100.0).clamp(0.1, 4.0))))
        }
        "view.gridOptions" if only(p, &["spacing", "snap"]) => {
            let spacing = p.get("spacing").and_then(Value::as_f64);
            let snap = p.get("snap").and_then(Value::as_bool);
            let mut out: Vec<Step> = tab(app, "View").into_iter().collect();
            out.push(click("Grid Options"));
            // A box already as asked is pointed at, not clicked: its check says so
            match snap {
                Some(snap) if snap != app.session.prefs.snap_to_grid => out.push(Step::click(At::Check("Snap objects to grid".to_owned()))),
                Some(_) => out.push(Step::new(At::Check("Snap objects to grid".to_owned()), Do::Look)),
                None => {}
            }
            if let Some(spacing) = spacing {
                number_field(&mut out, "Spacing (pt):", &number(spacing));
            }
            out.push(click("OK"));
            Plan::ui(out, Check::Grid(spacing, snap))
        }
        "view.fit" if app.ui.zoom.is_some() => Plan::ui(vec![lowest("Fit slide to current window")], Check::Zoom(None)),
        "view.pane" => {
            let pane = p.get("pane").and_then(Value::as_str);
            let mut out = Vec::new();
            // The pane already shows: the pointer goes to the button that shows it and leaves it as it is
            if pane.map(str::to_owned) == app.ui.pane {
                let (tab_name, button) = pane_button(pane?).filter(|(_, button)| *button != "Format Pane")?;
                out.extend(tab(app, tab_name));
                out.push(Step::new(At::Named(button.to_owned(), Find::First), Do::Look));
                return Plan::ui(out, Check::Pane(pane.map(str::to_owned)));
            }
            match pane {
                Some(pane) => open_pane(app, &mut out, pane)?,
                None => out.push(Step::click(At::InPane("Close".to_owned(), 0))),
            }
            Plan::ui(out, Check::Pane(pane.map(str::to_owned)))
        }
        "review.thesaurusPane" if only(p, &["word"]) => {
            let word = p.get("word").and_then(Value::as_str).filter(|word| !word.is_empty());
            let open = app.ui.pane.as_deref() == Some("thesaurus");
            let mut out: Vec<Step> = Vec::new();
            if !open {
                out.extend(tab(app, "Review"));
                out.push(click("Thesaurus"));
            }
            // The word is typed into the pane's search box, as a person looks one up
            match word {
                Some(word) => {
                    typed_field(&mut out, At::Field("Search for a word".to_owned(), Find::First), word, false);
                    Plan::ui(out, Check::Thesaurus(word.to_owned()))
                }
                None if open => None,
                None => Plan::ui(out, Check::Pane(Some("thesaurus".to_owned()))),
            }
        }
        "view.slideMaster" | "view.notesMaster" if only(p, &[]) => {
            let mut out: Vec<Step> = tab(app, "View").into_iter().collect();
            out.push(click(if command == "view.slideMaster" { "Slide Master" } else { "Notes Master" }));
            Plan::doc(out)
        }
        "view.closeMaster" => {
            // Its button is on the master's own tab, which another tab may have replaced
            let shown = match app.session.active()?.selection.target {
                deckcraft_engine::Target::Handout => "Handout Master",
                deckcraft_engine::Target::NotesMaster => "Notes Master",
                _ => "Slide Master",
            };
            let mut out: Vec<Step> = tab(app, shown).into_iter().collect();
            out.push(click("Close Master View"));
            Plan::doc(out)
        }
        // End Review, whose button also shuts the Revisions pane the compare opened
        "review.endCompare" if only(p, &[]) => {
            let mut out: Vec<Step> = tab(app, "Review").into_iter().collect();
            out.push(click("End Review"));
            Plan::doc(out)
        }
        "review.spelling" | "review.accessibility" if only(p, &[]) => {
            let mut out: Vec<Step> = tab(app, "Review").into_iter().collect();
            if command == "review.spelling" {
                out.extend([click("Spelling"), lowest("Done")]);
            } else {
                out.extend([click("Check Accessibility"), lowest("Close")]);
            }
            // A check goes through the slides it finds something on: the slide it ends on is not its result
            Plan::doc(out).map(Plan::lenient)
        }
        "tool.set" => {
            let kind = p.get("kind").and_then(Value::as_str).unwrap_or("select");
            let ink = kind == "ink";
            if !ink && kind != "select" {
                return None;
            }
            let button = match p.get("mode").and_then(Value::as_str) {
                _ if !ink => "Select",
                Some("eraser") => "Eraser",
                Some("highlighter") => "Highlighter",
                _ => "Black Pen",
            };
            let mut out: Vec<Step> = tab(app, "Draw").into_iter().collect();
            out.push(click(button));
            Plan::ui(out, Check::Ink(ink))
        }
        _ => None,
    }
}

/// The Revisions pane's Accept, the Zoom box, the Handout Master's view and its Slides Per Page
fn handouts(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    match command {
        // The change's own Accept in the Revisions pane
        "review.accept" if app.ui.pane.as_deref() == Some("revisions") && only(p, &["index"]) => {
            let index = p.get("index")?.as_u64()? as usize;
            Plan::doc(vec![Step::click(At::InPane("Accept".to_owned(), index))])
        }
        "view.zoomDialog" => dialogs(app, command, p),
        "view.handoutMaster" if only(p, &[]) => {
            let mut out: Vec<Step> = tab(app, "View").into_iter().collect();
            out.push(click("Handout Master"));
            Plan::doc(out)
        }
        // Slides Per Page's menu on the Handout Master tab, its item
        "view.handoutPerPage" if only(p, &["n"]) && app.session.active()?.selection.target == deckcraft_engine::Target::Handout => {
            let n = u8::try_from(p.get("n")?.as_u64()?).ok().filter(|n| [1, 2, 3, 4, 6, 9].contains(n) && *n != app.ui.handout_per_page)?;
            let mut out: Vec<Step> = tab(app, "Handout Master").into_iter().collect();
            out.extend([
                click(&format!("Slides Per Page: {}", app.ui.handout_per_page)),
                item(format!("{n} Slide{}", if n == 1 { "" } else { "s" })),
            ]);
            Plan::ui(out, Check::PerPage(n))
        }
        _ => None,
    }
}

fn show(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    match command {
        "show.end" if app.show.is_some() => Plan::ui(vec![key(Key::Escape, "Esc")], Check::Show(false)),
        "show.fromStart" | "show.fromCurrent" | "show.start" if app.show.is_none() => {
            let from = p.get("from").and_then(Value::as_u64).map(|from| from as usize);
            if p.get("custom").is_some() || p.get("rehearse").is_some() {
                return None;
            }
            let mut out: Vec<Step> =
                from.filter(|from| *from != state.selection.slide).map(|from| Step::click(At::Thumb(from))).into_iter().collect();
            out.extend(tab(app, "Slide Show"));
            let current = command == "show.fromCurrent" || from.is_some_and(|from| from > 0);
            out.push(click(if current { "Play from Current Slide" } else { "Play from Start" }));
            let at = if current { from.unwrap_or(state.selection.slide) } else { 0 };
            let check = if state.doc.slides.get(at).is_some_and(|slide| !slide.hidden) { Check::ShowAt(at) } else { Check::Show(true) };
            Plan::ui(out, check)
        }
        "show.setup" if only(p, &["loop"]) => {
            let want = p.get("loop")?.as_bool()?;
            if want == state.doc.show.loop_until_esc {
                return None;
            }
            let mut out: Vec<Step> = tab(app, "Slide Show").into_iter().collect();
            out.extend([click("Set Up Slide Show"), Step::click(At::Check("Loop continuously until 'Esc'".to_owned())), lowest("OK")]);
            Plan::doc(out)
        }
        "show.customShow" if only(p, &["name", "slides"]) => {
            let slides: Vec<String> = p.get("slides")?.as_array()?.iter().filter_map(Value::as_u64).map(|at| (at + 1).to_string()).collect();
            let mut out: Vec<Step> = tab(app, "Slide Show").into_iter().collect();
            out.push(click("Custom Show"));
            typed_field(&mut out, At::Field("New show name:".to_owned(), Find::Lowest), p.get("name")?.as_str()?, false);
            typed_field(&mut out, At::Field("Slides (e.g. 1,3,5):".to_owned(), Find::Lowest), &slides.join(","), false);
            // Create closes the dialog: no Esc after it
            out.push(lowest("Create"));
            Plan::doc(out)
        }
        _ => None,
    }
}

/// A colour menu: the standard swatch of the colour, the colour typed in its hex box, or its "none" item
fn colour_menu(out: &mut Vec<Step>, p: &Value, opener: &str, none: &str) -> Option<()> {
    out.push(click(opener));
    if p.get("none").and_then(Value::as_bool) == Some(true) || p.get("color").is_some_and(Value::is_null) {
        out.push(item(none));
        return Some(());
    }
    swatch(out, &hex(p)?);
    Some(())
}

/// A two-stop linear gradient set in the Format pane's gradient editor: Shape Fill's Gradient…, Gradient fill, each
/// stop double-clicked and its colour typed in the menu that opens, then the angle typed
fn gradient(app: &SlideApp, out: &mut Vec<Step>, p: &Value) -> Option<()> {
    use deckcraft_model::Fill;
    use deckcraft_model::style::GradientShape;
    let g = p.get("gradient")?;
    if g.as_object()?.keys().any(|key| key != "stops" && key != "angle") {
        return None;
    }
    let stops = g.get("stops")?.as_array()?;
    let mut colours = Vec::new();
    for (at, stop) in stops.iter().enumerate() {
        let pos = stop.get(0)?.as_f64()?;
        let colour = hex(&json!({"color": stop.get(1)?.as_str()?}))?;
        // The editor's new gradient has its two stops at the ends: only their colours are set here
        if stops.len() != 2 || (pos - at as f64).abs() > 1e-6 {
            return None;
        }
        colours.push(colour);
    }
    let angle = g.get("angle").and_then(Value::as_f64).unwrap_or(90.0);
    let id = one_shape(app, p)?;
    let shape = app.session.active()?.shape(id)?.clone();
    let rgb = |c: &deckcraft_model::ColorRef| match &c.base {
        deckcraft_model::ColorBase::Rgb { rgb } if c.mods.is_empty() => Some(format!("{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b)),
        _ => None,
    };
    // A gradient it has already keeps its stops and angle where they are; another fill becomes the editor's new one
    let (now, now_angle): (Vec<Option<String>>, f64) = match &shape.fill {
        Some(Fill::Gradient(now)) if now.stops.len() == 2 => {
            let GradientShape::Linear { angle, .. } = &now.shape else { return None };
            (now.stops.iter().map(|stop| rgb(&stop.color)).collect(), *angle)
        }
        Some(Fill::Gradient(_)) => return None,
        _ => (vec![None, None], 90.0),
    };
    if !(app.ui.pane.as_deref() == Some("format") && app.ui.format_tab == "fill") {
        out.extend(home_unless(app, &["Shape Format"]));
        out.extend([click("Shape Fill options"), item("Gradient…")]);
    }
    if !matches!(shape.fill, Some(Fill::Gradient(_))) {
        out.push(Step::click(At::InPane("Gradient fill".to_owned(), 0)));
    }
    for (at, colour) in colours.iter().enumerate() {
        if now.get(at).cloned().flatten().as_ref() == Some(colour) {
            continue;
        }
        out.push(Step::new(At::Named(format!("Color stop {} of 2", at + 1), Find::First), Do::Double));
        hex_field(out, colour);
    }
    if (angle - now_angle).abs() > 0.5 {
        number_field(out, "Angle", &number(angle));
    }
    Some(())
}

/// A colour in an open colour menu: its standard swatch, else its hex typed
fn swatch(out: &mut Vec<Step>, color: &str) {
    let standard = craft::drawingml::color::STANDARD_COLORS.iter().find(|(rgba, _)| format!("{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b) == color);
    match standard {
        Some((_, name)) => out.push(item(*name)),
        None => hex_field(out, color),
    }
}

/// A text outline's thickness, from the menu's Weight list, before its colour
fn outline_weight(out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let width = p.get("width").and_then(Value::as_f64).unwrap_or(0.75);
    if hex(p).is_some() && width != 0.75 {
        [0.25, 0.5, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0].contains(&width).then_some(())?;
        out.extend([click("Text Outline"), item("Weight"), item(format!("{width} pt"))]);
    }
    Some(())
}

fn format(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out = selecting(app, command, p);
    let home = home_unless(app, &[]);
    match command {
        "format.color" if only(p, &["color"]) => {
            out.extend(home_unless(app, &["Shape Format"]));
            colour_menu(&mut out, p, "Font Color options", "Automatic")?;
        }
        "format.columns" if only(p, &["count", "spacing"]) => {
            // The menu's rows also set an 18 pt gap; a count alone, or another gap, goes through More Columns
            out.extend(home);
            out.extend([click("Columns"), item("More Columns…")]);
            number_field(&mut out, "Number:", &number(p.get("count")?.as_f64()?));
            if let Some(gap) = p.get("spacing").and_then(Value::as_f64) {
                number_field(&mut out, "Spacing (in):", &points(gap));
            }
            out.push(lowest("OK"));
        }
        "format.highlight" if only(p, &["color"]) => {
            out.extend(home);
            colour_menu(&mut out, p, "Text Highlight Color options", "No Color")?;
        }
        "format.textTransparency" if only(p, &["value"]) => {
            let value = p.get("value")?.as_f64()?;
            out.extend(tab(app, "Shape Format"));
            out.push(click("Text Fill"));
            menu_number(&mut out, At::Field("Transparency".to_owned(), Find::Lowest), &format!("{}%", number(value * 100.0)));
        }
        "format.textOutline" if only(p, &["color", "width"]) => {
            out.extend(tab(app, "Shape Format"));
            // The thickness first: a colour typed in its box closes the menu a moment after Enter, under the pointer
            // on its way to Weight
            outline_weight(&mut out, p)?;
            colour_menu(&mut out, p, "Text Outline", "No Outline")?;
        }
        "format.font" if only(p, &["family"]) => {
            out.extend(home);
            typed_field(&mut out, At::Choice("Font".to_owned()), text("family")?, true);
        }
        "format.bullets" | "format.numbering" if only(p, &["on", "char", "scheme"]) => {
            out.extend(home);
            let bullets = command == "format.bullets";
            let opener = if bullets { "Bullets options" } else { "Numbering options" };
            if p.get("on").and_then(Value::as_bool) == Some(false) {
                out.extend([click(opener), item("None")]);
            } else if let Some(ch) = text("char") {
                out.extend([click(opener), item(format!("{ch}  Bullet"))]);
            } else if let Some(scheme) = text("scheme") {
                let rows = [
                    ("arabicPeriod", "1. 2. 3."),
                    ("arabicParenR", "1) 2) 3)"),
                    ("romanUcPeriod", "I. II. III."),
                    ("romanLcPeriod", "i. ii. iii."),
                    ("alphaUcPeriod", "A. B. C."),
                    ("alphaLcParenR", "a) b) c)"),
                    ("alphaLcPeriod", "a. b. c."),
                ];
                out.extend([click(opener), item(rows.iter().find(|(id, _)| *id == scheme)?.1)]);
            } else {
                out.push(click(if bullets { "Bullets" } else { "Numbering" }));
            }
        }
        "format.indent" | "format.outdent" | "format.alignLeft" | "format.alignCenter" | "format.justify" => {
            out.extend(home);
            out.push(click(match command {
                "format.indent" => "Increase List Level",
                "format.outdent" => "Decrease List Level",
                "format.alignLeft" => "Align Left",
                "format.alignCenter" => "Center",
                _ => "Justify",
            }));
        }
        "format.paragraph" | "format.paragraphDialog" => {
            out.extend(home);
            paragraph(&mut out, p)?;
        }
        "format.tabs" if only(p, &["add"]) => {
            let add = p.get("add")?;
            if add.get("align").and_then(Value::as_str).is_some_and(|align| align != "l") {
                return None;
            }
            out.extend(home);
            // Set adds a stop row, last in the list; its position box takes the value, Tab ends the edit
            out.extend([click("Line Spacing"), item("Tabs…"), lowest("Set")]);
            typed_field(&mut out, At::Field("Tab stop position:".to_owned(), Find::Lowest), &points(add.get("pos")?.as_f64()?), false);
            out.extend([key(Key::Tab, "Tab"), lowest("OK")]);
        }
        "format.autofit" | "format.margins" => {
            if app.ui.pane.as_deref() != Some("format") {
                out.extend(tab(app, "Shape Format"));
                out.push(click("Format Pane"));
            }
            out.push(Step::click(At::InPane("Text Options".to_owned(), 0)));
            if command == "format.autofit" {
                let rows = [("none", "Do not Autofit"), ("shrink", "Shrink text on overflow"), ("resize", "Resize shape to fit text")];
                let row = rows.iter().find(|(id, _)| Some(*id) == text("mode"))?.1;
                out.push(Step::click(At::InPane(row.to_owned(), 0)));
            } else {
                for (key_name, field_name) in [("left", "Left"), ("right", "Right"), ("top", "Top"), ("bottom", "Bottom")] {
                    let Some(value) = p.get(key_name).and_then(Value::as_f64) else { continue };
                    out.push(Step::click(At::InPane(field_name.to_owned(), 0)));
                    out.push(ctrl(Key::A, "Ctrl+A"));
                    out.push(typed(&points(value)));
                    out.push(key(Key::Tab, "Tab"));
                }
            }
        }
        "format.painter" if only(p, &["sticky", "on"]) => {
            out.extend(home);
            let sticky = p.get("sticky").and_then(Value::as_bool) == Some(true);
            out.push(Step::new(At::Named("Format".to_owned(), Find::First), if sticky { Do::Double } else { Do::Click(Mods::NONE) }));
        }
        "format.painterApply" => {
            let id = *named(p).first()?;
            return Plan::doc(vec![Step::click(At::Shape(id))]).map(Plan::lenient);
        }
        _ => return None,
    }
    Plan::doc(out)
}

/// The Paragraph dialog's fields the command sets, then OK; alignment alone is the ribbon's buttons, spacing alone
/// its Line Spacing menu
fn paragraph(out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let given = p.as_object()?;
    if given.keys().all(|key| key == "align" || key == "id" || key == "ids") {
        let rows = [("left", "Align Left"), ("center", "Center"), ("right", "Align Right"), ("justify", "Justify")];
        out.push(click(rows.iter().find(|(id, _)| Some(*id) == p.get("align").and_then(Value::as_str))?.1));
        return Some(());
    }
    if p.get("align").is_some() {
        return None;
    }
    out.push(click("Paragraph…"));
    let fields = [("indentLeft", "Before text"), ("indentRight", "After text"), ("spaceBefore", "Spacing before"), ("spaceAfter", "Spacing after")];
    for (key_name, value) in given {
        match key_name.as_str() {
            "id" | "ids" => {}
            "special" => {
                let shown = match value.as_str()? {
                    "first" => "First line",
                    "hanging" => "Hanging",
                    _ => "None",
                };
                out.extend([Step::click(At::Choice("Special".to_owned())), item(shown)]);
            }
            "specialBy" => number_field(out, "By", &points(value.as_f64()?)),
            "indentFirst" => {
                let by = value.as_f64()?;
                out.extend([Step::click(At::Choice("Special".to_owned())), item(if by < 0.0 { "Hanging" } else { "First line" })]);
                number_field(out, "By", &points(by.abs()));
            }
            "lineSpacing" => {
                out.extend([Step::click(At::Choice("Line spacing".to_owned())), item("Multiple")]);
                number_field(out, "At", &number(value.as_f64()?));
            }
            "lineSpacingPt" => {
                out.extend([Step::click(At::Choice("Line spacing".to_owned())), item("Exactly")]);
                number_field(out, "At", &points(value.as_f64()?));
            }
            other => {
                let name = fields.iter().find(|(id, _)| *id == other)?.1;
                number_field(out, name, &points(value.as_f64()?));
            }
        }
    }
    out.push(lowest("OK"));
    Some(())
}

/// The shape a command works on: the one it names, else the one selected
fn one_shape(app: &SlideApp, p: &Value) -> Option<ShapeId> {
    let ids = named(p);
    match ids.as_slice() {
        [id] => Some(*id),
        [] => match app.session.active()?.selection.shapes.as_slice() {
            [id] => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

/// The steps that select the shape `id` when it is not the selection: its slide, then the shape
fn select_one(app: &SlideApp, id: ShapeId) -> Vec<Step> {
    let mut out: Vec<Step> =
        slide_of(app, id).filter(|slide| *slide != current(app)).map(|slide| Step::click(At::Thumb(slide))).into_iter().collect();
    if app.session.active().is_none_or(|state| state.selection.shapes != [id]) {
        out.push(Step::click(At::Shape(id)));
    }
    out
}

/// The menu's submenu opened by its row, then its item, then Esc where the menu stays open
fn submenu(out: &mut Vec<Step>, opener: &str, row: &str, entry: &str, stays: bool) {
    // The row is pointed at, as a person does: it opens its submenu, which a click on it would close again
    out.extend([click(opener), Step::new(At::Item(row.to_owned()), Do::Look), item(entry)]);
    // A menu that stays open after its pick closes with Esc, once for the submenu and once for the menu
    if stays {
        out.extend([key(Key::Escape, "Esc"), key(Key::Escape, "Esc")]);
    }
}

/// The selection pane's row of a shape, the pane opened first
pub(super) fn pane_row(app: &SlideApp, out: &mut Vec<Step>, name: String, mods: Mods) -> Option<()> {
    open_pane(app, out, "selection")?;
    out.push(Step::new(At::InPane(name, 0), Do::Click(mods)));
    Some(())
}

fn shapes(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out = selecting(app, command, p);
    match command {
        "shape.fill" if only(p, &["color", "none"]) => {
            out.extend(home_unless(app, &["Shape Format"]));
            colour_menu(&mut out, p, "Shape Fill options", "No Fill")?;
        }
        "shape.fill" if only(p, &["gradient"]) => gradient(app, &mut out, p)?,
        "shape.line" if only(p, &["color", "none", "width", "dash"]) => line(app, &mut out, p)?,
        "shape.effects" => effects(app, &mut out, p)?,
        // To the back or the front of the slide's order: the Arrange menu's ends
        "arrange.reorder" if only(p, &["index"]) => {
            let index = p.get("index")?.as_u64()? as usize;
            let last = app.session.active()?.current_slide()?.shapes.len().checked_sub(1)?;
            let entry = match index {
                0 => "Send to Back",
                at if at >= last => "Bring to Front",
                _ => return None,
            };
            out.extend(home_unless(app, &[]));
            out.extend([Step::click(At::Named("Arrange".to_owned(), Find::First)), item(entry)]);
        }
        // Align's choice of the slide or the selected objects first, when it is not the one the command asks for
        "arrange.align" | "arrange.distribute" if only(p, &["edge", "dir", "to"]) => {
            let want = match text("to")? {
                "slide" => true,
                "selection" => false,
                _ => return None,
            };
            let ids = if named(p).is_empty() { app.session.active()?.selection.shapes.clone() } else { named(p) };
            let entry = if command == "arrange.align" {
                let rows = [
                    ("left", "Align Left"),
                    ("center", "Align Center"),
                    ("right", "Align Right"),
                    ("top", "Align Top"),
                    ("middle", "Align Middle"),
                    ("bottom", "Align Bottom"),
                ];
                rows.iter().find(|(id, _)| Some(*id) == text("edge"))?.1
            } else if text("dir") == Some("vertical") {
                "Distribute Vertically"
            } else {
                "Distribute Horizontally"
            };
            out.extend(tab(app, "Shape Format"));
            if crate::ribbon::align_to_slide(app.align_to.as_ref(), &ids) != want {
                out.extend([click("Align"), item(if want { "Align to Slide" } else { "Align Selected Objects" })]);
            }
            out.extend([click("Align"), item(entry)]);
        }
        // Edit Shape's Smooth Corners box, under its shapes
        "shape.smoothCorners" if only(p, &["smoothing"]) => {
            let smoothing = p.get("smoothing")?.as_f64()?;
            out.extend(tab(app, "Shape Format"));
            out.push(click("Edit Shape"));
            menu_number(&mut out, At::Field("Smooth Corners".to_owned(), Find::First), &number(smoothing));
        }
        // Action Settings, from Insert's Action menu: a link to the next slide, or none
        "shape.action" if only(p, &["action", "on"]) => {
            let choice = match text("action")? {
                // Hyperlink to: opens on Next Slide
                "next" => "Hyperlink to:",
                "none" => "None",
                "playMedia" => "Play the shape's media",
                _ => return None,
            };
            out.extend(tab(app, "Insert"));
            out.extend([click("Action"), item("Action Settings…")]);
            match text("on") {
                None | Some("click") => {}
                Some("hover") => out.push(click("Mouse Over")),
                Some(_) => return None,
            }
            out.extend([click(choice), lowest("OK")]);
        }
        "shape.quickStyle" if only(p, &["index"]) => {
            out.extend(tab(app, "Shape Format"));
            out.extend([click("Shape Styles"), item(format!("Quick Style {}", p.get("index")?.as_u64()? + 1))]);
        }
        "shape.merge" if only(p, &["op"]) => {
            out.extend(tab(app, "Shape Format"));
            let shown = deckcraft_engine::cmd::merge::OPS.iter().find(|(op, _)| Some(*op) == text("op"))?.1;
            out.extend([click("Merge Shapes"), item(shown)]);
        }
        "shape.altText" if only(p, &["text"]) => {
            out.extend(tab(app, "Shape Format"));
            out.push(click("Alt Text"));
            out.push(Step::click(At::DialogField));
            out.push(ctrl(Key::A, "Ctrl+A"));
            out.push(typed(text("text")?));
            out.push(lowest("OK"));
        }
        "shape.rename" | "shape.lock" | "shape.visible" | "selection.select" | "selection.showAll" | "selection.hideAll" => {
            return selection_pane(app, command, p);
        }
        "shape.editPoints" => return edit_points(app, p),
        "shape.movePoint" | "shape.addPoint" | "shape.deletePoint" | "shape.pointType" => return points_of(app, command, p),
        "shape.move" | "shape.resize" | "shape.rotate" | "shape.setBounds" | "shape.sizePosition" => return by_hand(app, command, p),
        "shape.connect" => return connect(app, p),
        "shape.freeform" => return freeform(app, p),
        "arrange.nudge" => nudge(app, &mut out, p)?,
        _ => return None,
    }
    Plan::doc(out)
}

/// The outline's colour, then its weight, then its dashes, each from the outline menu
fn line(app: &SlideApp, out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let format = &["Shape Format"];
    let mut tabbed = false;
    if p.get("color").is_some() || p.get("none").is_some() {
        out.extend(home_unless(app, format));
        tabbed = true;
        colour_menu(out, p, "Shape Outline options", "No Outline")?;
    }
    if let Some(width) = p.get("width").and_then(Value::as_f64) {
        let widths = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];
        if widths.iter().any(|w| (w - width).abs() < 1e-6) {
            if !tabbed {
                out.extend(home_unless(app, format));
                tabbed = true;
            }
            submenu(out, "Shape Outline options", "Weight", &format!("{width} pt"), false);
        } else {
            // A weight the menu does not list: the Format Pane's Line Width box
            open_pane(app, out, "format")?;
            // The pane opens on the page it was last on: the Line Width box is on Fill & Line
            if app.ui.format_tab != "fill" {
                out.push(Step::click(At::InPane("Fill & Line".to_owned(), 0)));
            }
            number_field(out, "Width", &points(width));
            tabbed = true;
        }
    }
    if let Some(dash) = p.get("dash").and_then(Value::as_str) {
        let rows = [
            ("solid", "Solid"),
            ("sysDot", "Round Dot"),
            ("sysDash", "Square Dot"),
            ("dash", "Dash"),
            ("dashDot", "Dash Dot"),
            ("lgDash", "Long Dash"),
            ("lgDashDot", "Long Dash Dot"),
        ];
        let shown = rows.iter().find(|(id, _)| *id == dash)?.1;
        if !tabbed {
            out.extend(home_unless(app, format));
        }
        submenu(out, "Shape Outline options", "Dashes", shown, false);
    }
    Some(())
}

/// One effect from the Shape Effects menu: its submenu, then its item
fn effects(app: &SlideApp, out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let given: Vec<&String> = p.as_object()?.keys().filter(|key| !matches!(key.as_str(), "id" | "ids")).collect();
    let [effect] = given.as_slice() else { return None };
    let value = p.get(effect.as_str())?;
    // A glow of a colour: its size, then the colour from Glow Colors
    if effect.as_str() == "glow" && value.get("color").is_some() {
        let r = value.get("radius").and_then(Value::as_f64).unwrap_or(8.0);
        [5.0, 8.0, 11.0, 18.0].contains(&r).then_some(())?;
        let color = hex(value)?;
        out.extend(tab(app, "Shape Format"));
        out.extend([click("Shape Effects"), item("Glow"), item(format!("{r} pt glow")), item("Glow Colors")]);
        swatch(out, &color);
        // The typed colour leaves the menus open: Esc closes each, as a person does
        out.push(Step::new(At::Here, Do::Shut));
        return Some(());
    }
    let pick = |rows: &[(&str, &str)]| rows.iter().find(|(id, _)| Some(*id) == value.as_str()).map(|(_, shown)| (*shown).to_owned());
    let (row, entry) = match effect.as_str() {
        "shadow" => (
            "Shadow",
            pick(&[
                ("none", "No Shadow"),
                ("outer", "Outer"),
                ("bottom", "Bottom"),
                ("center", "Centered"),
                ("inner", "Inner"),
                ("perspective", "Perspective"),
            ])?,
        ),
        "reflection" => ("Reflection", pick(&[("none", "No Reflection"), ("tight", "Tight"), ("half", "Half"), ("full", "Full")])?),
        "glow" => ("Glow", glow(value)?),
        "softEdges" => {
            let r = value.as_f64()?;
            [0.0, 1.0, 2.5, 5.0, 10.0, 25.0].contains(&r).then_some(())?;
            ("Soft Edges", if r == 0.0 { "No Soft Edges".to_owned() } else { format!("{r} pt") })
        }
        _ => return None,
    };
    out.extend(tab(app, "Shape Format"));
    submenu(out, "Shape Effects", row, &entry, true);
    Some(())
}

/// The Glow submenu's item: none, or a size it offers in the theme's colour (one of another colour goes through Glow
/// Colors)
fn glow(value: &Value) -> Option<String> {
    if value.is_null() || value.as_str() == Some("none") {
        return Some("No Glow".to_owned());
    }
    if value.get("color").is_some() {
        return None;
    }
    let r = value.as_f64().or_else(|| value.get("radius").and_then(Value::as_f64))?;
    [5.0, 8.0, 11.0, 18.0].contains(&r).then(|| format!("{r} pt glow"))
}

/// The Selection pane: a row's name, its lock and eye, Show All and Hide All
fn selection_pane(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let mut out = Vec::new();
    match command {
        "shape.rename" => {
            let shape = state.shape(one_shape(app, p)?)?;
            open_pane(app, &mut out, "selection")?;
            out.push(Step::new(At::InPane(shape.name.clone(), 0), Do::Double));
            out.push(ctrl(Key::A, "Ctrl+A"));
            out.push(typed(p.get("name")?.as_str()?));
            out.push(key(Key::Enter, "Enter"));
        }
        "shape.lock" => {
            let shape = state.shape(one_shape(app, p)?)?;
            let lock = p.get("locked").and_then(Value::as_bool).unwrap_or(!shape.locked);
            (lock != shape.locked).then_some(())?;
            pane_row(app, &mut out, format!("{} {}", if lock { "Lock" } else { "Unlock" }, shape.name), Mods::NONE)?;
        }
        "shape.visible" => {
            let shape = state.shape(one_shape(app, p)?)?;
            let show = p.get("visible").and_then(Value::as_bool).unwrap_or(shape.hidden);
            (show == shape.hidden).then_some(())?;
            pane_row(app, &mut out, format!("{} {}", if show { "Show" } else { "Hide" }, shape.name), Mods::NONE)?;
        }
        "selection.select" => {
            let shape = state.shape(one_shape(app, p)?)?;
            let toggle = p.get("toggle").and_then(Value::as_bool) == Some(true) || p.get("add").and_then(Value::as_bool) == Some(true);
            pane_row(app, &mut out, shape.name.clone(), if toggle { CTRL } else { Mods::NONE })?;
            return Plan::doc(out).map(Plan::selects);
        }
        _ => {
            pane_row(app, &mut out, if command == "selection.showAll" { "Show All" } else { "Hide All" }.to_owned(), Mods::NONE)?;
        }
    }
    Plan::doc(out)
}

/// Edit Points from the shape's own menu, or left with Esc
fn edit_points(app: &SlideApp, p: &Value) -> Option<Plan> {
    let editing = app.session.tool.edit_points.is_some();
    let on = p.get("on").and_then(Value::as_bool).unwrap_or(!editing);
    if !on {
        return editing.then(|| Plan::doc(vec![key(Key::Escape, "Esc")])).flatten();
    }
    let id = one_shape(app, p)?;
    let mut out: Vec<Step> = select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Thumb(_))).collect();
    out.extend([Step::context(At::Shape(id)), item("Edit Points")]);
    Plan::doc(out)
}

/// A connector from the Shapes gallery, dragged from the site of one shape to the facing site of the other
fn connect(app: &SlideApp, p: &Value) -> Option<Plan> {
    let shape_id = |key: &str| p.get(key).and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok()).map(ShapeId);
    let (from, to) = (shape_id("from")?, shape_id("to")?);
    if p.get("fromSite").is_some() || p.get("toSite").is_some() {
        return None;
    }
    let (a, b) = (xfrm(app, from)?, xfrm(app, to)?);
    let (ca, cb) = ((a.x + a.w / 2.0, a.y + a.h / 2.0), (b.x + b.w / 2.0, b.y + b.h / 2.0));
    let (dx, dy) = (cb.0 - ca.0, cb.1 - ca.1);
    // The sites facing each other along the longer way between the centres
    let (start, end) = if dx.abs() >= dy.abs() {
        let s = dx.signum();
        ((ca.0 + s * a.w / 2.0, ca.1), (cb.0 - s * b.w / 2.0, cb.1))
    } else {
        let s = dy.signum();
        ((ca.0, ca.1 + s * a.h / 2.0), (cb.0, cb.1 - s * b.h / 2.0))
    };
    let mut out: Vec<Step> = tab(app, "Insert").into_iter().collect();
    out.extend([click("Shapes"), item(preset("straightConnector1")?)]);
    out.push(Step::drag(At::SlidePoint(start.0, start.1), At::SlidePoint(end.0, end.1)));
    Plan::doc(out)
}

/// Freeform or Curve from the Shapes gallery, a click at each point, a double click at the last (or a click back on
/// the first, to close it)
fn freeform(app: &SlideApp, p: &Value) -> Option<Plan> {
    let points: Vec<(f64, f64)> =
        p.get("points")?.as_array()?.iter().filter_map(|at| Some((at.as_array()?.first()?.as_f64()?, at.get(1)?.as_f64()?))).collect();
    let (first, last) = (*points.first()?, points.len().checked_sub(1).filter(|last| *last > 0)?);
    let smooth = p.get("smooth").and_then(Value::as_bool) == Some(true);
    let closed = p.get("closed").and_then(Value::as_bool) == Some(true);
    let mut out: Vec<Step> = tab(app, "Insert").into_iter().collect();
    out.extend([click("Shapes"), item(if smooth { "Curve" } else { "Freeform: Shape" })]);
    for (i, (x, y)) in points.iter().enumerate() {
        let at = At::SlidePoint(*x, *y);
        out.push(if i == last && !closed { Step::new(at, Do::Double) } else { Step::click(at) });
    }
    if closed {
        out.push(Step::click(At::SlidePoint(first.0, first.1)));
    }
    Plan::doc(out)
}

/// The arrow keys, 6 points a press
fn nudge(app: &SlideApp, out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let (dx, dy) = (p.get("dx").and_then(Value::as_f64).unwrap_or(0.0), p.get("dy").and_then(Value::as_f64).unwrap_or(0.0));
    let presses = |d: f64| (d / 6.0).round() as i64;
    let whole = |d: f64| (d - presses(d) as f64 * 6.0).abs() < 1e-6;
    (whole(dx) && whole(dy)).then_some(())?;
    if let [id] = named(p).as_slice() {
        *out = select_one(app, *id);
    }
    // Each press shows as one more keycap, so how many there were can be counted
    for (d, plus, minus) in [(dx, (Key::Right, &RIGHTS), (Key::Left, &LEFTS)), (dy, (Key::Down, &DOWNS), (Key::Up, &UPS))] {
        let (k, shown) = if d > 0.0 { plus } else { minus };
        out.extend((0..presses(d).unsigned_abs() as usize).map(|n| key(k, shown[n.min(shown.len() - 1)])));
    }
    Some(())
}

/// An arrow's keycaps after one, two, … presses
const RIGHTS: [&str; 6] = ["→", "→ →", "→ → →", "→ → → →", "→ → → → →", "→ → → → → →"];
const LEFTS: [&str; 6] = ["←", "← ←", "← ← ←", "← ← ← ←", "← ← ← ← ←", "← ← ← ← ← ←"];
const DOWNS: [&str; 6] = ["↓", "↓ ↓", "↓ ↓ ↓", "↓ ↓ ↓ ↓", "↓ ↓ ↓ ↓ ↓", "↓ ↓ ↓ ↓ ↓ ↓"];
const UPS: [&str; 6] = ["↑", "↑ ↑", "↑ ↑ ↑", "↑ ↑ ↑ ↑", "↑ ↑ ↑ ↑ ↑", "↑ ↑ ↑ ↑ ↑ ↑"];

/// Edit Points: the shape's own menu opens it; a vertex is dragged, or right-clicked for its menu
fn points_of(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let id = one_shape(app, p)?;
    if p.get("path").and_then(Value::as_u64).is_some_and(|path| path != 0) {
        return None;
    }
    let mut out: Vec<Step> = select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Thumb(_))).collect();
    let mut chain = Vec::new();
    if app.session.tool.edit_points != Some(id) {
        out.extend([Step::context(At::Shape(id)), item("Edit Points")]);
        chain.push(("shape.editPoints".to_owned(), json!({"on": true, "id": id.0})));
    }
    let index = |key: &str| p.get(key).and_then(Value::as_u64).map(|at| at as usize);
    match command {
        "shape.movePoint" => {
            out.push(Step::drag(At::Vertex(id, index("index")?), At::SlidePoint(p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)));
        }
        "shape.deletePoint" => out.extend([Step::context(At::Vertex(id, index("index")?)), item("Delete Point")]),
        "shape.pointType" => {
            let shown = match p.get("type")?.as_str()? {
                "smooth" => "Smooth Point",
                "straight" => "Straight Point",
                _ => "Corner Point",
            };
            out.extend([Step::context(At::Vertex(id, index("index")?)), item(shown)]);
        }
        _ => {
            if p.get("t").and_then(Value::as_f64).is_some_and(|t| (t - 0.5).abs() > 1e-6) {
                return None;
            }
            out.extend([Step::context(At::Segment(id, index("segment")?)), item("Add Point")]);
        }
    }
    chain.push((command.to_owned(), p.clone()));
    let mut plan = Plan::doc(out)?;
    plan.chain = Some(chain);
    Some(plan)
}

/// Moves, sizes and turns done by hand: the shape dragged, a handle dragged, the rotation knob dragged round; a
/// turned shape's size, and a scale, typed in the ribbon's Size boxes
fn by_hand(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let id = one_shape(app, p)?;
    let x = xfrm(app, id)?;
    let num = |key: &str| p.get(key).and_then(Value::as_f64);
    if p.get("lockAspect").is_some() || p.get("gesture").is_some() {
        return None;
    }
    let mut out: Vec<Step> = select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Thumb(_))).collect();
    let (nx, ny) = match command {
        "shape.move" => (num("x").unwrap_or(x.x + num("dx").unwrap_or(0.0)), num("y").unwrap_or(x.y + num("dy").unwrap_or(0.0))),
        _ => (num("x").unwrap_or(x.x), num("y").unwrap_or(x.y)),
    };
    let (w, h) = (num("w").unwrap_or(x.w), num("h").unwrap_or(x.h));
    let rot = match command {
        "shape.rotate" => num("deg").or_else(|| num("by").map(|by| x.rot + by))?,
        _ => num("rot").unwrap_or(x.rot),
    };
    if command == "shape.sizePosition" && (p.get("scaleW").is_some() || p.get("scaleH").is_some()) {
        if ["x", "y", "w", "h", "rot"].iter().any(|key| p.get(*key).is_some()) {
            return None;
        }
        out.extend(select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Shape(_))));
        out.extend(tab(app, "Shape Format"));
        out.push(click("Size and Position…"));
        for (key_name, field_name) in [("scaleH", "Scale Height"), ("scaleW", "Scale Width")] {
            if let Some(value) = num(key_name) {
                number_field(&mut out, field_name, &format!("{}%", number(value)));
            }
        }
        out.push(lowest("OK"));
        return Plan::doc(out);
    }
    let moved = (nx - x.x).abs() > 0.01 || (ny - x.y).abs() > 0.01;
    let sized = (w - x.w).abs() > 0.01 || (h - x.h).abs() > 0.01;
    let turned = (rot - x.rot).abs() > 0.01;
    // A move off what the canvas shows, or back from there: no drag reaches it, the Size and Position box does
    let shown = |at: Option<Rect>| at.zip(app.canvas_rect()).is_some_and(|(at, canvas)| canvas.shrink(8.0).contains(at.center()));
    let reached = shown(shape_point(app, id)) && shown(on_point(app, nx + x.w / 2.0, ny + x.h / 2.0));
    if command == "shape.move" && moved && !reached {
        return position_box(app, id, (nx, ny));
    }
    if moved {
        out.push(Step::drag(At::Shape(id), At::MovedTo(id, nx, ny)));
    }
    if sized {
        // Bounds given as numbers are typed in the Size boxes, where their values show; a turned shape keeps its centre
        // as it is sized, which the Size boxes do too
        if x.rot.abs() > 0.01 || turned || command == "shape.setBounds" {
            out.extend(select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Shape(_))));
            out.extend(tab(app, "Shape Format"));
            for (value, now, field_name) in [(h, x.h, "Height"), (w, x.w, "Width")] {
                if (value - now).abs() > 0.01 {
                    typed_field(&mut out, At::Field(field_name.to_owned(), Find::Highest), &points(value), true);
                }
            }
        } else {
            if !moved {
                out.extend(select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Shape(_))));
            }
            let handle = match ((w - x.w).abs() > 0.01, (h - x.h).abs() > 0.01) {
                (true, true) => 4,
                (true, false) => 3,
                _ => 5,
            };
            out.push(Step::drag(At::Handle(id, handle), At::SlidePoint(nx + w, ny + h)));
        }
    }
    if turned {
        if !moved && !sized {
            out.extend(select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Shape(_))));
        }
        out.push(Step::drag(At::Knob(id), At::KnobTurned(id, rot)));
    }
    Plan::doc(out).map(Plan::lenient)
}

/// The shape selected (through the Selection pane when no click takes it), its Size and Position box opened, its
/// Horizontal and Vertical typed, OK: the box sends its size and turn with them
fn position_box(app: &SlideApp, id: ShapeId, (nx, ny): (f64, f64)) -> Option<Plan> {
    let x = xfrm(app, id)?;
    let ids = json!({ "ids": [id] });
    let mut out = selecting(app, "shape.sizePosition", &ids);
    out.extend(tab(app, "Shape Format"));
    out.push(click("Size and Position…"));
    for (value, now, name) in [(nx, x.x, "Horizontal"), (ny, x.y, "Vertical")] {
        if (value - now).abs() > 0.01 {
            number_field(&mut out, name, &points(value));
        }
    }
    out.push(lowest("OK"));
    let mut plan = Plan::doc(out)?.lenient();
    let sent = json!({"x": nx, "y": ny, "w": x.w, "h": x.h, "rot": x.rot, "lockAspect": false, "ids": [id]});
    plan.chain = Some(vec![("shape.sizePosition".to_owned(), sent)]);
    Some(plan)
}

/// A new object's box: once it is in, dragged by its middle to the box's place and by its corner to the box's size
fn into_box(out: &mut Vec<Step>, p: &Value, text_box: bool) -> Option<()> {
    let Some(rect) = p.get("rect") else { return Some(()) };
    let at = |i: usize| rect.get(i).and_then(Value::as_f64);
    let (x, y, w, h) = (at(0)?, at(1)?, at(2)?, at(3)?);
    // A text box's height follows its text
    out.push(Step::drag(At::Sel(Spot::Handle(4)), At::Sel(if text_box { Spot::Wide(w) } else { Spot::Sized(w, h) })));
    out.push(Step::drag(At::Sel(Spot::Centre), At::Sel(Spot::MovedTo(x, y))));
    Some(())
}

/// Its title and data set on the chart just made, as a person does
fn made_chart(out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let kind =
        deckcraft_model::chart::ChartType::MAIN.iter().find(|kind| format!("{kind:?}").eq_ignore_ascii_case(text("type").unwrap_or("column")))?;
    let made = deckcraft_model::chart::Chart::sample(*kind);
    // The made chart's own tab shows once it is selected: its title and data are set there
    let title = p.get("title").and_then(Value::as_str).filter(|title| Some(*title) != made.title.as_deref());
    if title.is_some() || p.get("categories").is_some() || p.get("series").is_some() {
        out.push(Step::click(At::Tab("Chart Design")));
    }
    if let Some(title) = p.get("title").and_then(Value::as_str).filter(|title| Some(*title) != made.title.as_deref()) {
        out.extend([click("Chart Elements"), item("Chart Title…")]);
        typed_field(out, At::Field("Title:".to_owned(), Find::Lowest), title, false);
        out.push(lowest("OK"));
    }
    if p.get("categories").is_some() || p.get("series").is_some() {
        let mut data = p.clone();
        if data.get("categories").is_none() {
            data["categories"] = json!(made.categories);
        }
        if data.get("series").is_none() {
            data["series"] = made.series.iter().map(|one| json!({"name": one.name, "values": one.values})).collect();
        }
        sheet(out, &made, &data)?;
    }
    Some(())
}

/// The Zoom picker: its kind, then a tick by each slide or section, then Insert
fn zoom(app: &SlideApp, out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let state = app.session.active()?;
    let (kind, key, shown) = match text("kind").unwrap_or("slide") {
        "slide" => (0u8, "slides", "Slide Zoom"),
        "section" => (1, "sections", "Section Zoom"),
        "summary" => (2, "slides", "Summary Zoom"),
        _ => return None,
    };
    let mut want: Vec<usize> = p.get(key)?.as_array()?.iter().map(|at| at.as_u64().map(|at| at as usize)).collect::<Option<_>>()?;
    want.sort_unstable();
    want.dedup();
    let labels: Vec<String> = if kind == 1 {
        state.doc.sections.iter().map(|section| section.name.clone()).collect()
    } else {
        state.doc.slides.iter().enumerate().map(|(i, slide)| format!("{}. {}", i + 1, slide.title().lines().next().unwrap_or("").trim())).collect()
    };
    // The picker keeps what was ticked while it stays the same kind
    let ticked: &[usize] = if app.insert_zoom.kind == kind { &app.insert_zoom.picked } else { &[] };
    out.push(click("Zoom"));
    if app.insert_zoom.kind != kind {
        out.push(click(shown));
    }
    for (i, label) in labels.iter().enumerate() {
        if want.contains(&i) != ticked.contains(&i) {
            out.push(Step::click(At::Check(label.clone())));
        }
    }
    if want.iter().any(|at| *at >= labels.len()) || want.is_empty() {
        return None;
    }
    out.push(lowest("Insert"));
    Some(())
}

fn insert(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out: Vec<Step> = tab(app, "Insert").into_iter().collect();
    match command {
        "insert.textBox" if only(p, &["rect", "text"]) => {
            // Text Box arms the drawing of a box, which is dragged out on the slide where the command puts it (the
            // slide's middle when it names no place), and typed in once it has the caret
            let size = app.session.active()?.doc.slide_size;
            let at = |i: usize| p.get("rect").and_then(|rect| rect.get(i)).and_then(Value::as_f64);
            let (w, h) = (at(2).unwrap_or(216.0), at(3).unwrap_or(36.0));
            let (x, y) = (at(0).unwrap_or((size.width - w) / 2.0), at(1).unwrap_or((size.height - h) / 2.0));
            // A box with no width grows with its text from a click: not drawn here
            if w < 1.0 {
                return None;
            }
            out.push(click("Text Box"));
            out.push(Step::drag(At::SlidePoint(x, y), At::SlidePoint(x + w, y + h)));
            if let Some(value) = text("text").filter(|value| !value.is_empty()) {
                out.push(typed(value));
            }
            out.push(key(Key::Escape, "Esc"));
            into_box(&mut out, p, true)?;
        }
        "insert.table" if only(p, &["rows", "cols", "rect"]) => {
            let (rows, cols) = (p.get("rows")?.as_u64()?, p.get("cols")?.as_u64()?);
            if rows > 8 || cols > 10 {
                return None;
            }
            out.extend([click("Table"), Step::click(At::Grid(rows as usize, cols as usize))]);
            into_box(&mut out, p, false)?;
        }
        "insert.chart" if only(p, &["type", "rect", "categories", "series", "title"]) => {
            let rows = [
                ("column", "Clustered Column"),
                ("bar", "Clustered Bar"),
                ("line", "Line"),
                ("pie", "Pie"),
                ("doughnut", "Doughnut"),
                ("area", "Area"),
                ("scatter", "Scatter"),
            ];
            let shown = rows.iter().find(|(id, _)| *id == text("type").unwrap_or("column"))?.1;
            out.extend([click("Chart"), item(shown)]);
            // Its data and title first, while the new chart is where the window put it and its own tab shows; then it
            // is sized and moved into place
            made_chart(&mut out, p)?;
            into_box(&mut out, p, false)?;
        }
        "insert.icon" if only(p, &["name", "rect"]) => {
            let icon = deckcraft_engine::icons::find(text("name")?)?;
            out.push(click("Icons"));
            typed_field(&mut out, At::Field("Search icons".to_owned(), Find::First), &icon.label.to_lowercase(), false);
            out.push(item(icon.label));
            into_box(&mut out, p, false)?;
        }
        "insert.smartArt" if only(p, &["kind", "items"]) => {
            let rows = [
                ("list", "Basic List"),
                ("process", "Basic Process"),
                ("cycle", "Basic Cycle"),
                ("hierarchy", "Hierarchy"),
                ("pyramid", "Pyramid"),
                ("matrix", "Matrix"),
            ];
            let shown = rows.iter().find(|(id, _)| Some(*id) == text("kind"))?.1;
            out.extend([click("Diagram"), lowest(shown)]);
            if let Some(items) = p.get("items").and_then(Value::as_array) {
                let lines: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                if lines.iter().any(|line| line.starts_with('\t')) {
                    return None;
                }
                typed_field(&mut out, At::Field("Diagram items".to_owned(), Find::Lowest), &lines.join("\n"), false);
            } else {
                // No items: the box's sample lines are taken out, and the diagram comes with the command's own sample text
                out.extend([Step::click(At::Field("Diagram items".to_owned(), Find::Lowest)), ctrl(Key::A, "Ctrl+A"), key(Key::Delete, "Del")]);
            }
            out.push(lowest("Insert"));
        }
        "insert.wordArt" if only(p, &["text", "style"]) => {
            let style = p.get("style").and_then(Value::as_u64).unwrap_or(0);
            out.extend([click("Decorative Text"), item(format!("Decorative Text style {}", style + 1))]);
            if let Some(value) = text("text") {
                // Into its text, which is all taken and typed over
                out.push(Step::new(At::Sel(Spot::Centre), Do::Double));
                out.push(ctrl(Key::A, "Ctrl+A"));
                out.push(typed(value));
            }
            out.push(key(Key::Escape, "Esc"));
        }
        "insert.hyperlink" if only(p, &["url"]) => {
            let mut steps = selecting(app, command, p);
            steps.append(&mut out);
            out = steps;
            out.push(click("Link"));
            typed_field(&mut out, At::Field("Address:".to_owned(), Find::Lowest), text("url")?, false);
            out.push(lowest("OK"));
        }
        // The dialog opens on English (United States), the first format and updating, and always sends its language:
        // a call that names no language gets the dialog's, and is checked against what the dialog sends
        "insert.dateTime" if text("language").is_none_or(|language| language == "en-US") && only(p, &["format", "language", "update"]) => {
            out.push(click("Date & Time"));
            let format = text("format").unwrap_or("datetime1");
            let rows = crate::dialogs::date_time::date_rows("en-US");
            let sample = rows.iter().find(|(kind, _)| *kind == format)?.1.clone();
            // The format and the box the dialog already shows as asked are pointed at, not clicked: their check says so
            out.push(Step::new(At::Named(sample, Find::Lowest), if format == "datetime1" { Do::Look } else { Do::Click(Mods::default()) }));
            let update = p.get("update").and_then(Value::as_bool).unwrap_or(true);
            out.push(Step::new(At::Check("Update automatically".to_owned()), if update { Do::Look } else { Do::Click(Mods::default()) }));
            out.push(lowest("OK"));
            let mut plan = Plan::doc(out)?.lenient();
            plan.chain = Some(vec![(command.to_owned(), json!({"format": format, "update": update, "language": "en-US"}))]);
            return Some(plan);
        }
        "insert.slideNumber" => out.push(click("Slide Number")),
        "insert.zoom" if only(p, &["kind", "slides", "sections"]) => zoom(app, &mut out, p)?,
        "insert.actionButton" if only(p, &["kind", "rect"]) => {
            p.get("rect")?;
            // The shape the kind draws, by the name its tile shows; a kind that links to the next slide sets that link
            // in Action Settings once it is drawn
            let (shown, links) = match text("kind").unwrap_or("custom") {
                "forward" | "next" => ("Go Forward or Next", true),
                "information" => ("Get Information", false),
                "movie" => ("Video", false),
                "document" => ("Document", false),
                "sound" => ("Sound", false),
                "help" => ("Help", false),
                "custom" => ("Custom", false),
                _ => return None,
            };
            out.extend([click("Shapes"), item(format!("Action Button: {shown}"))]);
            out.push(Step::new(At::NewBox, Do::Drag));
            if links {
                out.extend([click("Action"), item("Action Settings…"), click("Hyperlink to:"), lowest("OK")]);
            }
        }
        _ => return None,
    }
    Plan::doc(out).map(Plan::lenient)
}

/// The table a command works on, its cell `[r, c]` from the values' key
fn cell(p: &Value, key: &str) -> Option<(usize, usize)> {
    let at = p.get(key)?.as_array()?;
    Some((at.first()?.as_u64()? as usize, at.get(1)?.as_u64()? as usize))
}

fn table(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let id = named(p)
        .first()
        .copied()
        .or_else(|| state.selection.shapes.first().copied())
        .or_else(|| state.selection.text.as_ref().map(|text| text.shape))?;
    let mut out: Vec<Step> = select_one(app, id).into_iter().filter(|step| matches!(step.at, At::Thumb(_))).collect();
    let selected = state.selection.shapes.contains(&id) || state.selection.text.as_ref().is_some_and(|text| text.shape == id);
    let pick = |out: &mut Vec<Step>| {
        if !selected {
            out.push(Step::click(At::Shape(id)));
        }
    };
    match command {
        "table.merge" | "table.selectCells" => {
            let (from, to) = (cell(p, "from")?, cell(p, "to")?);
            pick(&mut out);
            // The caret goes in the first cell, so the drag from it takes cells and does not move the table
            out.push(Step::click(At::Cell(id, from.0, from.1)));
            out.push(Step::drag(At::Cell(id, from.0, from.1), At::Cell(id, to.0, to.1)));
            if command == "table.merge" {
                out.extend(tab(app, "Layout"));
                out.push(click("Merge Cells"));
            }
        }
        "table.split" => {
            let at = cell(p, "cell")?;
            pick(&mut out);
            out.push(Step::click(At::Cell(id, at.0, at.1)));
            out.extend(tab(app, "Layout"));
            out.push(click("Split Cells"));
        }
        "table.cellFill" => {
            pick(&mut out);
            in_cells(&mut out, id, p)?;
            out.extend(tab(app, "Table Design"));
            colour_menu(&mut out, p, "Shading options", "No Fill")?;
        }
        "table.cellAlign" if only(p, &["align", "anchor", "cells"]) => {
            pick(&mut out);
            in_cells(&mut out, id, p)?;
            let align = p.get("align").and_then(Value::as_str);
            if let Some(align) = align {
                out.extend(tab(app, "Home"));
                let rows = [("left", "Align Left"), ("center", "Center"), ("right", "Align Right"), ("justify", "Justify")];
                out.push(click(rows.iter().find(|(id, _)| *id == align)?.1));
            }
            // The vertical place on the Layout tab, after the horizontal one on Home
            if align.is_none() || p.get("anchor").is_some() {
                if align.is_some() {
                    out.push(Step::click(At::Tab("Layout")));
                } else {
                    out.extend(tab(app, "Layout"));
                }
                let shown = match p.get("anchor").and_then(Value::as_str) {
                    Some("middle") => "Center",
                    Some("bottom") => "Bottom",
                    _ => "Top",
                };
                out.push(lowest(shown));
            }
        }
        "table.options" => {
            let given: Vec<(&String, &Value)> = p.as_object()?.iter().filter(|(key, _)| key.as_str() != "id").collect();
            let table = match &state.shape(id)?.kind {
                deckcraft_model::ShapeKind::Table(table) => table.clone(),
                _ => return None,
            };
            let mut clicks = Vec::new();
            for (name, want) in given {
                let (now, shown) = match name.as_str() {
                    "headerRow" => (table.first_row, "Header Row"),
                    "totalRow" => (table.last_row, "Total Row"),
                    "bandedRows" => (table.band_row, "Banded Rows"),
                    "bandedColumns" => (table.band_col, "Banded Columns"),
                    "firstColumn" => (table.first_col, "First Column"),
                    "lastColumn" => (table.last_col, "Last Column"),
                    _ => return None,
                };
                if want.as_bool()? != now {
                    clicks.push(click(shown));
                }
            }
            if clicks.is_empty() {
                return None;
            }
            pick(&mut out);
            out.extend(tab(app, "Table Design"));
            out.extend(clicks);
        }
        "table.borders" => {
            pick(&mut out);
            in_cells(&mut out, id, p)?;
            borders(app, &mut out, p)?;
        }
        "table.drawLine" => {
            let (from, to) = (p.get("from")?.as_array()?, p.get("to")?.as_array()?);
            let at = |v: &Vec<Value>| Some(At::SlidePoint(v.first()?.as_f64()?, v.get(1)?.as_f64()?));
            pick(&mut out);
            out.extend(tab(app, "Table Design"));
            out.push(click("Draw Table"));
            out.push(Step::drag(at(from)?, at(to)?));
            out.push(click("Draw Table"));
        }
        "table.eraseLine" => {
            let at = p.get("at")?.as_array()?;
            pick(&mut out);
            out.extend(tab(app, "Table Design"));
            out.push(click("Table Eraser"));
            out.push(Step::click(At::SlidePoint(at.first()?.as_f64()?, at.get(1)?.as_f64()?)));
            out.push(click("Table Eraser"));
        }
        // The size typed in the Layout tab's Height or Width box, with the caret in a cell of that row or column
        "table.columnWidth" | "table.rowHeight" if only(p, &["row", "col", "height", "width"]) => {
            let (at, (name, key)) = if command == "table.rowHeight" {
                ((p.get("row")?.as_u64()? as usize, 0), ("Height", "height"))
            } else {
                ((0, p.get("col")?.as_u64()? as usize), ("Width", "width"))
            };
            let size = p.get(key)?.as_f64()?;
            pick(&mut out);
            let editing = state.selection.text.as_ref().and_then(|text| text.cell.filter(|_| text.shape == id));
            let in_line = editing.is_some_and(|cell| if command == "table.rowHeight" { cell.0 == at.0 } else { cell.1 == at.1 });
            if !in_line {
                out.push(Step::click(At::Cell(id, at.0, at.1)));
            }
            out.extend(tab(app, "Layout"));
            typed_field(&mut out, At::Field(name.to_owned(), Find::Lowest), &points(size), true);
        }
        _ => return None,
    }
    Plan::doc(out).map(Plan::lenient)
}

/// Borders: the pen's colour and weight first, from the Borders menu, then the border it draws
fn borders(app: &SlideApp, out: &mut Vec<Step>, p: &Value) -> Option<()> {
    let which = [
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
    let shown = which.iter().find(|(id, _)| Some(*id) == p.get("which").and_then(Value::as_str))?.1;
    if !only(p, &["which", "color", "width", "cells", "dash"]) {
        return None;
    }
    out.extend(tab(app, "Table Design"));
    // The pen first, then the border it draws. A colour typed in its box leaves the Borders menu open: its next row is
    // picked in it, not opened again (a click on Borders would close it)
    let mut open = false;
    if p.get("color").is_some() {
        out.extend([click("Borders"), item("Pen Color")]);
        let color = hex(p)?;
        let standard =
            craft::drawingml::color::STANDARD_COLORS.iter().find(|(rgba, _)| format!("{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b) == color);
        match standard {
            Some((_, name)) => out.push(item(*name)),
            None => {
                hex_field(out, &color);
                open = true;
            }
        }
    }
    if let Some(width) = p.get("width").and_then(Value::as_f64) {
        if !(0.25..=6.0).contains(&width) {
            return None;
        }
        if !std::mem::take(&mut open) {
            out.push(click("Borders"));
        }
        out.push(item("Pen Weight"));
        if [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0].iter().any(|w| (w - width).abs() < 1e-6) {
            out.push(item(format!("{width} pt")));
        } else {
            // Another weight is typed in the box under the list; Enter puts it in and leaves the Borders menu open, so
            // its next row is picked in it (an Esc to close it could reach the table and let go of its cells)
            let at = At::Field("Other weight".to_owned(), Find::First);
            out.push(Step::click(at.clone()));
            out.push(Step::new(at, Do::Triple));
            out.push(typed(&number(width)));
            out.push(key(Key::Enter, "Enter"));
            open = true;
        }
    }
    if let Some(dash) = p.get("dash").and_then(Value::as_str) {
        let rows = [("solid", "Solid"), ("dash", "Dash"), ("sysDot", "Dot"), ("dashDot", "Dash Dot"), ("lgDash", "Long Dash")];
        let style = rows.iter().find(|(id, _)| *id == dash)?.1;
        if !std::mem::take(&mut open) {
            out.push(click("Borders"));
        }
        out.extend([item("Pen Style"), item(style)]);
    }
    if !open {
        out.push(click("Borders"));
    }
    out.push(item(shown));
    Some(())
}

/// The cells a table command names, picked in the table: one cell clicked, a block dragged across from its first
/// cell; a list that is not one block of cells has no way
fn in_cells(out: &mut Vec<Step>, id: ShapeId, p: &Value) -> Option<()> {
    let Some(cells) = p.get("cells") else { return Some(()) };
    let cells: Vec<(usize, usize)> =
        cells.as_array()?.iter().map(|at| Some((at.get(0)?.as_u64()? as usize, at.get(1)?.as_u64()? as usize))).collect::<Option<_>>()?;
    let (top, left) = (cells.iter().map(|at| at.0).min()?, cells.iter().map(|at| at.1).min()?);
    let (bottom, right) = (cells.iter().map(|at| at.0).max()?, cells.iter().map(|at| at.1).max()?);
    if cells.len() != (bottom - top + 1) * (right - left + 1) {
        return None;
    }
    out.push(Step::click(At::Cell(id, top, left)));
    if (top, left) != (bottom, right) {
        out.push(Step::drag(At::Cell(id, top, left), At::Cell(id, bottom, right)));
    }
    Some(())
}

/// A chart's type, its elements (title, legend, data labels, gridlines) and its data, each through the Chart Design tab
fn charts(app: &SlideApp, command: &str, p: &Value, mut out: Vec<Step>) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    match command {
        "chart.type" if only(p, &["type"]) => {
            use deckcraft_model::chart::ChartType;
            let kind = ChartType::MAIN
                .iter()
                .chain(ChartType::OFFICE_2016.iter())
                .find(|kind| format!("{kind:?}").eq_ignore_ascii_case(text("type").unwrap_or("")))?;
            out.extend(tab(app, "Chart Design"));
            out.extend([click("Change Chart Type"), item(kind.label())]);
        }
        "chart.options" if only(p, &["title", "legend", "dataLabels", "gridlines"]) => {
            let chart = chart_of(app, p)?;
            out.extend(tab(app, "Chart Design"));
            let start = out.len();
            if let Some(title) = p.get("title") {
                let want = title.as_str().filter(|title| !title.is_empty());
                if want != chart.title.as_deref() {
                    out.extend([click("Chart Elements"), item("Chart Title…")]);
                    typed_field(&mut out, At::Field("Title:".to_owned(), Find::Lowest), want.unwrap_or(""), false);
                    if want.is_none() {
                        out.push(key(Key::Delete, "Del"));
                    }
                    out.push(lowest("OK"));
                }
            }
            if let Some(legend) = p.get("legend") {
                let want = legend.as_str();
                let row = match want {
                    None => "None",
                    Some("t") => "Top",
                    Some("b") => "Bottom",
                    Some("l") => "Left",
                    Some("r") => "Right",
                    Some(_) => return None,
                };
                if want != chart.legend.as_deref() {
                    out.extend([click("Chart Elements"), item("Legend"), item(row)]);
                } else {
                    // Already as asked: its row pointed at in the open submenu, its check beside the pointer
                    out.extend([
                        click("Chart Elements"),
                        Step::new(At::Item("Legend".to_owned()), Do::Look),
                        Step::new(At::Item(row.to_owned()), Do::Look),
                    ]);
                }
            }
            for (name, row, now) in [("dataLabels", "Data Labels", chart.data_labels), ("gridlines", "Gridlines", chart.gridlines)] {
                if let Some(want) = p.get(name)
                    && want.as_bool()? != now
                {
                    out.extend([click("Chart Elements"), item(row)]);
                }
            }
            if out.len() == start {
                return None;
            }
            // The menu left open on a row only pointed at closes, its submenu first
            if out.last().is_some_and(|step| matches!(step.act, Do::Look)) {
                out.extend([key(Key::Escape, "Esc"), key(Key::Escape, "Esc")]);
            }
        }
        "chart.data" if only(p, &["categories", "series"]) => {
            let chart = chart_of(app, p)?;
            out.extend(tab(app, "Chart Design"));
            sheet(&mut out, chart, p)?;
        }
        _ => return None,
    }
    Plan::doc(out)
}

fn motion(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out = selecting(app, command, p);
    if command.starts_with("transition.") {
        return transitions(app, command, p);
    }
    match command {
        // A motion path from the Animations tab's gallery: its own path, as the tile gives it
        "animation.set" if text("class") == Some("path") && only(p, &["effect", "class", "ids"]) => {
            out.extend(tab(app, "Animations"));
            out.push(click(super::super::animation(text("effect")?)?));
            return Plan::doc(out);
        }
        // The shape with the animations selected, then Animation Painter
        "animation.painter" if only(p, &["id"]) && app.session.anim_painter.is_none() => {
            let id = ShapeId(u32::try_from(p.get("id")?.as_u64()?).ok()?);
            let animated = state.doc.slides.get(state.selection.slide)?.animations.iter().any(|anim| anim.shape == id);
            if !animated {
                return None;
            }
            let mut out = selecting(app, command, &json!({ "ids": [id] }));
            out.extend(tab(app, "Animations"));
            out.push(click("Animation Painter"));
            return Plan::ui(out, Check::Painter(true));
        }
        // The armed painter: the shape it goes on clicked
        "animation.painterApply" if app.session.anim_painter.is_some() && only(p, &["ids"]) => {
            let [id] = named(p)[..] else { return None };
            if slide_of(app, id) != Some(state.selection.slide) {
                return None;
            }
            return Plan::doc(vec![Step::click(At::Shape(id))]);
        }
        "chart.type" | "chart.options" | "chart.data" => return charts(app, command, p, out),
        "animation.add" if only(p, &["effect", "class"]) => {
            use deckcraft_model::anim::{ANIMATIONS, AnimClass};
            let class = match text("class") {
                None => None,
                Some("emphasis" | "emph") => Some(AnimClass::Emphasis),
                Some("exit") => Some(AnimClass::Exit),
                Some("path" | "motion" | "motionPath") => Some(AnimClass::Path),
                Some("media") => return None,
                Some(_) => Some(AnimClass::Entrance),
            };
            let row = ANIMATIONS.iter().find(|row| Some(row.0) == text("effect") && class.is_none_or(|class| row.2 == class))?;
            // The menu lists the classes in turn: an effect whose name an earlier class has too is that name's later row
            let order = [AnimClass::Entrance, AnimClass::Emphasis, AnimClass::Exit, AnimClass::Path];
            let rank = |class: AnimClass| order.iter().position(|at| *at == class).unwrap_or(order.len());
            let before = ANIMATIONS.iter().filter(|other| other.1 == row.1 && rank(other.2) < rank(row.2)).count();
            out.extend(tab(app, "Animations"));
            out.push(click("Add Animation"));
            out.push(if before == 0 { item(row.1) } else { Step::click(At::Nth(row.1.to_owned(), before)) });
        }
        "animation.timing" if only(p, &["index", "start", "duration", "delay"]) => {
            let slide = state.doc.slides.get(state.selection.slide)?;
            let index = p.get("index").and_then(Value::as_u64).map(|at| at as usize);
            // The ribbon's Timing boxes work on the first effect of the selected shape
            let effect = match index {
                Some(at) => slide.animations.get(at)?,
                None => slide.animations.iter().find(|anim| state.selection.shapes.first() == Some(&anim.shape))?,
            };
            // One effect of a shape with several is picked in the pane first, so the boxes change it alone
            let several = slide.animations.iter().filter(|anim| anim.shape == effect.shape).count() > 1;
            match index.filter(|_| several) {
                Some(at) => {
                    let (name, nth) = pane_row_of(state, slide, at)?;
                    out = Vec::new();
                    open_pane(app, &mut out, "animation")?;
                    out.push(Step::click(At::InPane(name, nth)));
                }
                None => out = select_one(app, effect.shape),
            }
            out.extend(tab(app, "Animations"));
            if let Some(start) = text("start") {
                let shown = match start {
                    "withPrevious" => "With Previous",
                    "afterPrevious" => "After Previous",
                    _ => "On Click",
                };
                out.extend([Step::click(At::Choice("Start".to_owned())), item(shown)]);
            }
            for (key_name, field_name) in [("duration", "Duration"), ("delay", "Delay")] {
                if let Some(ms) = p.get(key_name).and_then(Value::as_f64) {
                    typed_field(&mut out, At::Field(field_name.to_owned(), Find::First), &number(ms / 1000.0), true);
                }
            }
        }
        "animation.preview" => {
            out.extend(tab(app, "Animations"));
            out.push(click("Preview"));
            return Plan::ui(out, Check::Pane(app.ui.pane.clone()));
        }
        // Each effect removed from the pane, the last row first, so the rows above keep their places
        "animation.clear" if p.get("index").and_then(Value::as_u64).is_none_or(|at| at as usize == state.selection.slide) => {
            let slide = state.doc.slides.get(state.selection.slide)?;
            if slide.animations.is_empty() {
                return None;
            }
            let mut out = Vec::new();
            open_pane(app, &mut out, "animation")?;
            for at in (0..slide.animations.len()).rev() {
                let (name, nth) = pane_row_of(state, slide, at)?;
                out.extend([Step::new(At::InPane(name, nth), Do::Context), item("Remove")]);
            }
            return Plan::doc(out);
        }
        "animation.remove" | "animation.move" if p.get("index").is_some() => {
            let slide = state.doc.slides.get(state.selection.slide)?;
            let at = p.get("index")?.as_u64()? as usize;
            let (name, nth) = pane_row_of(state, slide, at)?;
            let entry = if command == "animation.remove" {
                "Remove"
            } else {
                match p.get("to")?.as_u64()? as i64 - at as i64 {
                    -1 => "Move Up",
                    1 => "Move Down",
                    _ => return None,
                }
            };
            let mut out = Vec::new();
            open_pane(app, &mut out, "animation")?;
            out.extend([Step::new(At::InPane(name, nth), Do::Context), item(entry)]);
            return Plan::doc(out);
        }
        _ => return None,
    }
    Plan::doc(out)
}
/// The animation pane's row of effect `at`: rows are named by their shape, as the pane names it, and two shapes may
/// share a name, so the row is the one of that name as many rows down as rows of that name come before it
fn pane_row_of(state: &deckcraft_engine::DocState, slide: &deckcraft_model::Slide, at: usize) -> Option<(String, usize)> {
    let shown = |anim: &deckcraft_model::anim::Animation| {
        state
            .shapes()
            .iter()
            .find(|s| s.id == anim.shape)
            .map(|s| s.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Shape {}", anim.shape))
    };
    let name = shown(slide.animations.get(at)?);
    let nth = slide.animations.iter().take(at).filter(|anim| shown(anim) == name).count();
    Some((name, nth))
}

/// The Transitions tab: the gallery, Effect Options, the timing boxes and Sound
fn transitions(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out = selecting(app, command, p);
    match command {
        "transition.set" if only(p, &["kind", "option", "duration", "index"]) => {
            if p.get("index").and_then(Value::as_u64).is_some_and(|at| at as usize != state.selection.slide) {
                return None;
            }
            let kind = text("kind")?;
            let shown = deckcraft_model::anim::TRANSITIONS.iter().find(|row| row.0 == kind)?.1;
            out.extend(tab(app, "Transitions"));
            out.push(click(shown));
            if let Some(option) = text("option") {
                out.extend([click("Effect Options"), item(deckcraft_model::anim::transition_option_label(kind, option))]);
            }
            if let Some(ms) = p.get("duration").and_then(Value::as_f64) {
                typed_field(&mut out, At::Field("Duration".to_owned(), Find::First), &number(ms / 1000.0), true);
            }
        }
        "transition.options" if only(p, &["option"]) => {
            let kind = state.doc.slides.get(state.selection.slide)?.transition.as_ref()?.kind.clone();
            out.extend(tab(app, "Transitions"));
            out.extend([click("Effect Options"), item(deckcraft_model::anim::transition_option_label(&kind, text("option")?))]);
        }
        "transition.timing" if only(p, &["duration", "after"]) => {
            out.extend(tab(app, "Transitions"));
            if let Some(ms) = p.get("duration").and_then(Value::as_f64) {
                typed_field(&mut out, At::Field("Duration".to_owned(), Find::First), &number(ms / 1000.0), true);
            }
            if let Some(ms) = p.get("after").and_then(Value::as_f64) {
                let on =
                    state.doc.slides.get(state.selection.slide)?.transition.as_ref().is_some_and(|transition| transition.advance_after_ms.is_some());
                if !on {
                    out.push(Step::click(At::Check("After".to_owned())));
                }
                typed_field(&mut out, At::Field("After".to_owned(), Find::Lowest), &number(ms / 1000.0), true);
            }
        }
        "transition.sound" => {
            let shown = if p.get("none").and_then(Value::as_bool) == Some(true) {
                "[No Sound]".to_owned()
            } else {
                if !only(p, &["builtin"]) {
                    return None;
                }
                let rows = [
                    ("chime", "Chime"),
                    ("click", "Click"),
                    ("camera", "Camera"),
                    ("whoosh", "Whoosh"),
                    ("drumRoll", "Drum Roll"),
                    ("laser", "Laser"),
                ];
                rows.iter().find(|(id, _)| Some(*id) == text("builtin"))?.1.to_owned()
            };
            out.extend(tab(app, "Transitions"));
            out.extend([Step::click(At::Choice("Sound".to_owned())), item(shown)]);
        }
        "transition.applyAll" => {
            out.extend(tab(app, "Transitions"));
            out.push(click("Apply To All"));
        }
        _ => return None,
    }
    Plan::doc(out)
}

fn diagram(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let graphic = deckcraft_engine::cmd::smartart::selected(state);
    let row = |rows: &[(&str, &str)], key: &str| rows.iter().find(|(id, _)| Some(*id) == text(key)).map(|(_, shown)| (*shown).to_owned());
    let mut out = selecting(app, command, p);
    let in_text_pane = |out: &mut Vec<Step>, index: usize| {
        if find_pane_open(app) {
            out.push(click("Text Pane"));
        }
        out.push(Step::click(At::Nth("Diagram text".to_owned(), index)));
    };
    match command {
        // A node with its text after the last one: the text pane's + Add on the last row, the text typed in the row it
        // adds, and the row letting go of the keyboard, which keeps the text
        "smartArt.addNode" if only(p, &["text"]) && text("text").is_some_and(|text| !text.is_empty()) => {
            let (_, d) = graphic?;
            let last = d.nodes.len().checked_sub(1)?;
            if d.nodes[last].level != 0 {
                return None;
            }
            out.extend(tab(app, "Diagram Design"));
            in_text_pane(&mut out, last);
            out.extend([lowest("+ Add"), typed(text("text")?), Step::new(At::Here, Do::Blur)]);
        }
        "smartArt.addNode" if only(p, &["position"]) => {
            graphic?;
            let rows = [
                ("after", "Add Shape After"),
                ("before", "Add Shape Before"),
                ("above", "Add Shape Above"),
                ("below", "Add Shape Below"),
                ("assistant", "Add Assistant"),
            ];
            out.extend(tab(app, "Diagram Design"));
            out.extend([click("Add Shape"), item(row(&rows, "position").unwrap_or_else(|| "Add Shape After".to_owned()))]);
        }
        "smartArt.layout" | "smartArt.colors" | "smartArt.style" => {
            graphic?;
            out.extend(tab(app, "Diagram Design"));
            let (opener, shown) = match command {
                "smartArt.layout" => ("Layouts", row(&deckcraft_engine::cmd::smartart::LAYOUTS, "kind")?),
                "smartArt.colors" => ("Change Colors", row(&deckcraft_engine::cmd::smartart::COLORS, "colors")?),
                _ => ("Diagram Styles", row(&deckcraft_engine::cmd::smartart::STYLES, "style")?),
            };
            out.extend([click(opener), item(shown)]);
        }
        "smartArt.toText" | "smartArt.toShapes" => {
            graphic?;
            out.extend(tab(app, "Diagram Design"));
            out.extend([click("Convert"), item(if command == "smartArt.toText" { "Convert to Text" } else { "Convert to Shapes" })]);
        }
        "smartArt.promote" | "smartArt.demote" | "smartArt.removeNode" => {
            graphic?;
            out.extend(tab(app, "Diagram Design"));
            in_text_pane(&mut out, p.get("index")?.as_u64()? as usize);
            // The row's own keys: Tab demotes it and Shift+Tab promotes it, as the ribbon's buttons do the row last
            // typed in
            out.push(match command {
                "smartArt.promote" => Step::key(Key::Tab, SHIFT, "Shift+Tab"),
                "smartArt.demote" => key(Key::Tab, "Tab"),
                _ => lowest("Remove"),
            });
        }
        "smartArt.setNodes" if only(p, &["index", "text"]) => {
            graphic?;
            out.extend(tab(app, "Diagram Design"));
            in_text_pane(&mut out, p.get("index")?.as_u64()? as usize);
            out.push(ctrl(Key::A, "Ctrl+A"));
            out.push(typed(text("text")?));
            // A click off the row puts its text in; Tab there would demote it, Enter add a row
            out.push(click("Type your text here"));
        }
        "smartArt.fromText" if only(p, &["kind"]) => {
            let kind = text("kind").unwrap_or("list");
            let shown = deckcraft_engine::cmd::smartart::LAYOUTS.iter().find(|(id, _)| *id == kind)?.1;
            out.extend(tab(app, "Home"));
            out.extend([click("Convert to Diagram"), item(shown)]);
        }
        _ => return None,
    }
    Plan::doc(out).map(Plan::lenient)
}

/// Whether the diagram's text pane needs its button: its rows do not show yet
fn find_pane_open(app: &SlideApp) -> bool {
    !app.ui.pane.as_deref().is_some_and(|pane| pane == "smartart")
}

fn design(app: &SlideApp, ctx: &Context, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let mut out: Vec<Step> = Vec::new();
    match command {
        "design.background" if p.get("color").is_some() && only(p, &["color", "all"]) => {
            open_pane(app, &mut out, "background")?;
            out.push(Step::click(At::InPane("Solid fill".to_owned(), 0)));
            colour_menu(&mut out, p, "Color color", "Automatic")?;
            if p.get("all").and_then(Value::as_bool) == Some(true) {
                out.push(Step::click(At::InPane("Apply to All".to_owned(), 0)));
            }
        }
        // A tile clicked goes on every slide; for the selected slide alone, the tile's own menu
        "design.background" if only(p, &["style", "all"]) => {
            out.extend(tab(app, "Design"));
            let tile = format!("Style {}", p.get("style")?.as_u64()?);
            out.push(click("Background Styles"));
            if p.get("all").and_then(Value::as_bool) == Some(true) {
                out.push(item(tile));
            } else {
                out.push(Step::context(At::Item(tile)));
                out.push(item("Apply to Selected Slides"));
            }
        }
        "design.background" if only(p, &["reset"]) => {
            out.extend(tab(app, "Design"));
            out.extend([click("Background Styles"), item("Reset Slide Background")]);
        }
        "design.hideBackgroundGraphics" => {
            let slide = state.doc.slides.get(state.selection.slide)?;
            let hidden = !slide.show_master_shapes;
            if p.get("hide").and_then(Value::as_bool).unwrap_or(!hidden) == hidden {
                return None;
            }
            open_pane(app, &mut out, "background")?;
            out.push(Step::click(At::InPane("Hide background graphics".to_owned(), 0)));
        }
        "design.headerFooter" if only(p, &["date", "slideNumber", "footer", "footerText", "hideOnTitle", "all"]) => {
            let hf = &state.doc.header_footer;
            let all = p.get("all").and_then(Value::as_bool) != Some(false);
            out.extend(tab(app, "Insert"));
            out.push(click("Header & Footer"));
            for (key_name, now, shown) in [
                ("date", hf.date, "Date and time"),
                ("slideNumber", hf.slide_number, "Slide number"),
                ("footer", hf.footer, "Footer"),
                ("hideOnTitle", hf.hide_on_title, "Don't show on title slide"),
            ] {
                if p.get(key_name).and_then(Value::as_bool).is_some_and(|want| want != now) {
                    out.push(Step::click(At::Check(shown.to_owned())));
                }
            }
            let footer_text = text("footerText").map_or_else(|| hf.footer_text.clone(), str::to_owned);
            if footer_text != hf.footer_text {
                typed_field(&mut out, At::Field("Footer text:".to_owned(), Find::Lowest), &footer_text, false);
            }
            out.push(lowest(if all { "Apply to All" } else { "Apply" }));
            let chain = vec![(
                "design.headerFooter".to_owned(),
                json!({
                    "date": p.get("date").and_then(Value::as_bool).unwrap_or(hf.date),
                    "dateText": hf.date_text,
                    "slideNumber": p.get("slideNumber").and_then(Value::as_bool).unwrap_or(hf.slide_number),
                    "footer": p.get("footer").and_then(Value::as_bool).unwrap_or(hf.footer),
                    "footerText": footer_text,
                    "hideOnTitle": p.get("hideOnTitle").and_then(Value::as_bool).unwrap_or(hf.hide_on_title),
                    "all": all,
                }),
            )];
            let mut plan = Plan::doc(out)?;
            plan.chain = Some(chain);
            return Some(plan);
        }
        "design.applyIdea" if only(p, &["id", "slide"]) => {
            let index = p.get("slide").and_then(Value::as_u64).map_or(state.selection.slide, |at| at as usize);
            let ideas = deckcraft_engine::cmd::ideas::ideas_for(&state.doc, index);
            let shown = ideas.iter().find(|(id, _)| Some(*id) == text("id"))?.1.to_string();
            if index != state.selection.slide {
                out.push(Step::click(At::Thumb(index)));
            }
            open_pane(app, &mut out, "designer")?;
            out.push(Step::click(At::InPane(shown, 0)));
            return Plan::doc(out).map(Plan::lenient);
        }
        // How the content is scaled is chosen in Page Setup, where the choice shows: its size picked, Maximize ticked or
        // left as it is (ensure fit), then OK
        "design.slideSize" if only(p, &["preset", "scale"]) && p.get("scale").is_some() => {
            let rows = [("standard", "Standard (4:3)"), ("widescreen", "Widescreen (16:9)")];
            let shown = rows.iter().find(|(id, _)| Some(*id) == text("preset"))?.1;
            let maximize = match text("scale")? {
                "maximize" => true,
                "ensureFit" => false,
                _ => return None,
            };
            out.extend(tab(app, "Design"));
            out.extend([click("Slide Size"), item("Page Setup…")]);
            out.extend([Step::click(At::Choice("Slides sized for:".to_owned())), item(shown)]);
            let check = At::Check("Maximize content (else ensure fit)".to_owned());
            out.push(if maximize { Step::click(check) } else { Step::new(check, Do::Look) });
            out.push(lowest("OK"));
        }
        "design.slideSize" if only(p, &["preset"]) => {
            let rows = [("standard", "Standard (4:3)"), ("widescreen", "Widescreen (16:9)")];
            let shown = rows.iter().find(|(id, _)| Some(*id) == text("preset"))?.1;
            out.extend(tab(app, "Design"));
            out.extend([click("Slide Size"), item(shown)]);
        }
        "design.theme" if only(p, &["name"]) => {
            let name = text("name")?;
            out.extend(tab(app, "Design"));
            // A theme the gallery does not show is in its More grid
            if find(ctx, name, Find::First).is_none() || app.ui.tab != "Design" {
                out.push(Step::click(At::Named("More".to_owned(), Find::Leftmost)));
            }
            out.push(item(name));
        }
        _ => return None,
    }
    Plan::doc(out)
}

fn comments(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    let index = || p.get("index").and_then(Value::as_u64).map(|at| at as usize);
    let mut out: Vec<Step> = Vec::new();
    match command {
        "comment.add" if only(p, &["text", "id", "x", "y"]) => {
            let state = app.session.active()?;
            let id = named(p).first().copied();
            if let Some(id) = id {
                out.extend(select_one(app, id));
            }
            let at = p.get("x").and_then(Value::as_f64).zip(p.get("y").and_then(Value::as_f64));
            // At a point: the slide's own menu opened right there, which places the comment where it was opened; else
            // the Review tab's, which places it at the slide's corner
            match at {
                Some((x, y)) => {
                    if state.selection.text.as_ref().is_some_and(|text| !text.notes) {
                        out.push(key(Key::Escape, "Esc"));
                    }
                    out.extend([Step::context(At::SlidePoint(x, y)), item("New Comment")]);
                }
                None => {
                    out.extend(tab(app, "Review"));
                    out.push(click("New Comment"));
                }
            }
            typed_field(&mut out, At::Field("Comment".to_owned(), Find::Lowest), text("text")?, false);
            out.push(lowest("Post"));
        }
        "comment.reply" => {
            open_pane(app, &mut out, "comments")?;
            out.push(Step::click(At::InPane("Add a reply".to_owned(), index()?)));
            out.push(typed(text("text")?));
            out.push(key(Key::Enter, "Enter"));
        }
        "comment.resolve" if p.get("resolved").and_then(Value::as_bool) != Some(false) => {
            open_pane(app, &mut out, "comments")?;
            out.push(Step::click(At::InPane("Resolve".to_owned(), index()?)));
        }
        "comment.delete" if p.get("all").is_none() => {
            open_pane(app, &mut out, "comments")?;
            out.push(Step::click(At::InPane("Delete".to_owned(), index()?)));
        }
        "comment.next" if only(p, &[]) => {
            out.extend(tab(app, "Review"));
            out.push(click("Next"));
            return Plan::doc(out).map(Plan::lenient);
        }
        _ => return None,
    }
    Plan::doc(out)
}

/// A free spot on the slide: a point no shape covers, near its top left
fn free_spot(app: &SlideApp) -> Option<(f64, f64)> {
    let state = app.session.active()?;
    let slide = state.doc.slides.get(state.selection.slide)?;
    let size = state.doc.slide_size;
    let covered = |x: f64, y: f64| {
        slide.shapes.iter().any(|shape| {
            let b = deckcraft_engine::cmd::xfrm_of(&state.doc, &state.selection, shape);
            x >= b.x - 4.0 && x <= b.x + b.w + 4.0 && y >= b.y - 4.0 && y <= b.y + b.h + 4.0
        })
    };
    (1..10).flat_map(|i| (1..10).map(move |j| (size.width * f64::from(j) / 10.0, size.height * f64::from(i) / 10.0))).find(|(x, y)| !covered(*x, *y))
}

fn guides(app: &SlideApp, command: &str, p: &Value) -> Option<Plan> {
    let state = app.session.active()?;
    let size = state.doc.slide_size;
    let mut out = Vec::new();
    match command {
        "guide.add" if only(p, &["vertical", "pos"]) => {
            let vertical = p.get("vertical")?.as_bool()?;
            let (x, y) = free_spot(app)?;
            out.extend([
                Step::context(At::SlidePoint(x, y)),
                item("Grid and Guides"),
                item(if vertical { "Add Vertical Guide" } else { "Add Horizontal Guide" }),
            ]);
            let middle = if vertical { size.width / 2.0 } else { size.height / 2.0 };
            if let Some(pos) = p.get("pos").and_then(Value::as_f64).filter(|pos| (pos - middle).abs() > 0.01) {
                out.push(Step::drag(At::Guide(state.doc.guides.len()), At::GuideMoved(state.doc.guides.len(), pos)));
            }
        }
        "guide.move" => {
            let index = p.get("index")?.as_u64()? as usize;
            state.doc.guides.get(index)?;
            out.push(Step::drag(At::Guide(index), At::GuideMoved(index, p.get("pos")?.as_f64()?)));
        }
        "guide.delete" => {
            let index = p.get("index")?.as_u64()? as usize;
            state.doc.guides.get(index)?;
            // Dragged off the slide past its top or left side
            out.push(Step::drag(At::Guide(index), At::GuideMoved(index, -60.0)));
        }
        // The guides there moved to their places, the rest added from the slide's menu (each comes in the middle) and
        // dragged there, the ones past them dragged off, last first
        "guide.set" if only(p, &["guides"]) => {
            let want: Vec<(bool, f64)> = p
                .get("guides")?
                .as_array()?
                .iter()
                .map(|guide| Some((guide.get("vertical")?.as_bool()?, guide.get("pos")?.as_f64()?)))
                .collect::<Option<_>>()?;
            let now = &state.doc.guides;
            for (i, (vertical, pos)) in want.iter().copied().enumerate() {
                match now.get(i) {
                    Some(guide) if guide.vertical != vertical => return None,
                    Some(guide) => {
                        if (guide.pos - pos).abs() > 0.01 {
                            out.push(Step::drag(At::Guide(i), At::GuideMoved(i, pos)));
                        }
                    }
                    None => {
                        let (x, y) = free_spot(app)?;
                        out.extend([
                            Step::context(At::SlidePoint(x, y)),
                            item("Grid and Guides"),
                            item(if vertical { "Add Vertical Guide" } else { "Add Horizontal Guide" }),
                        ]);
                        let middle = if vertical { size.width / 2.0 } else { size.height / 2.0 };
                        if (pos - middle).abs() > 0.01 {
                            out.push(Step::drag(At::Guide(i), At::GuideMoved(i, pos)));
                        }
                    }
                }
            }
            for i in (want.len()..now.len()).rev() {
                out.push(Step::drag(At::Guide(i), At::GuideMoved(i, -60.0)));
            }
        }
        _ => return None,
    }
    Plan::doc(out).map(Plan::lenient)
}

/// Where a place of [`super::At`] that this file plans is on screen now
pub(super) fn place(app: &SlideApp, ctx: &Context, at: &At) -> Option<Rect> {
    let state = app.session.active()?;
    let point = |at: Pos2| Rect::from_center_size(at, Vec2::ZERO);
    let slide_point = |x: f64, y: f64| on_screen(app, x, y, 0.0, 0.0).map(|rect| point(rect.center())).or_else(|| on_point(app, x, y));
    match at {
        At::SlidePoint(x, y) => slide_point(*x, *y),
        At::Handle(id, k) => handle(app, *id, *k).map(point),
        At::Knob(id) => knob(app, *id, None).map(point),
        At::KnobTurned(id, deg) => knob(app, *id, Some(*deg)).map(point),
        At::Vertex(id, index) => {
            let shape = state.shape(*id)?;
            let vertices = deckcraft_engine::cmd::points::slide_vertices(&state.doc, &state.selection, shape);
            let v = vertices.first()?.get(*index)?;
            slide_point(v.x, v.y)
        }
        At::Segment(id, index) => {
            let shape = state.shape(*id)?;
            let vertices = deckcraft_engine::cmd::points::slide_vertices(&state.doc, &state.selection, shape);
            let path = vertices.first()?;
            let (a, b) = (path.get(index.checked_sub(1)?)?, path.get(*index)?);
            let (mx, my) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            if deckcraft_engine::cmd::points::segment_kind_of(shape, 0, *index) == Some("straight") {
                return slide_point(mx, my);
            }
            // A curve's middle is off the line between its ends: it is looked for across that line, where the curve is
            // half way along
            let length = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
            let (nx, ny) = (-(b.y - a.y) / length, (b.x - a.x) / length);
            let mut best: Option<(f64, f64, f64)> = None;
            for k in -240..=240 {
                let d = f64::from(k) * 0.5;
                let at = deckcraft_engine::geom::Point::new(mx + nx * d, my + ny * d);
                if let Some((0, end, t)) = deckcraft_engine::cmd::points::segment_at(&state.doc, &state.selection, shape, at, 1.0)
                    && end == *index
                    && best.is_none_or(|(off, ..)| (t - 0.5).abs() < off)
                {
                    best = Some(((t - 0.5).abs(), at.x, at.y));
                }
            }
            let (_, x, y) = best?;
            slide_point(x, y)
        }
        At::Guide(index) | At::GuideMoved(index, _) => {
            let size = state.doc.slide_size;
            let guide = state.doc.guides.get(*index).copied().or_else(|| {
                // A guide just added sits in the middle until it is drawn
                matches!(at, At::Guide(_)).then_some(deckcraft_model::DrawGuide { vertical: true, pos: size.width / 2.0 })
            })?;
            let pos = match at {
                At::GuideMoved(_, pos) => *pos,
                _ => guide.pos,
            };
            // Taken near the slide's edge, where shapes are least
            if guide.vertical { slide_point(pos, size.height * 0.04) } else { slide_point(size.width * 0.04, pos) }
        }
        At::ThumbHalf(index, lower) => {
            // Near the thumbnail's lower edge, where the drop's line shows after it; before it, just above its top edge,
            // in the gap the line shows in (on the thumbnail's own upper part the list still drops after it)
            let rect = thumb(app, ctx, Some(*index))?;
            Some(point(if *lower { rect.center() + Vec2::new(0.0, rect.height() * 0.42) } else { Pos2::new(rect.center().x, rect.top() - 4.0) }))
        }
        At::Placeholder(title) => {
            let slide = state.doc.slides.get(state.selection.slide)?;
            let found = slide.shapes.iter().find(|shape| {
                shape.ph.as_ref().is_some_and(|ph| {
                    let is_title = matches!(ph.kind, deckcraft_model::PhType::Title | deckcraft_model::PhType::CtrTitle);
                    let is_body = matches!(ph.kind, deckcraft_model::PhType::Body | deckcraft_model::PhType::Obj | deckcraft_model::PhType::SubTitle);
                    if *title { is_title } else { is_body }
                })
            })?;
            shape(app, found.id).map(|rect| point(rect.center()))
        }
        At::Noted(name) => craft::automation::pointer::noted(ctx, *name).map(|rect| point(rect.center())),
        At::MovedTo(id, x, y) => {
            let now = xfrm(app, *id)?;
            slide_point(x + now.w / 2.0, y + now.h / 2.0)
        }
        At::Sel(spot) => spot_on(app, *state.selection.shapes.first()?, *spot),
        // Only once the window selected what it made: the shape under where it lands is another one
        At::Made(floor, spot) => match state.selection.shapes[..] {
            [id] if id.0 > floor.0 => spot_on(app, id, *spot),
            _ => None,
        },
        At::InPane(name, nth) => in_pane(ctx, name, *nth),
        At::Nth(name, nth) => nth_named(ctx, name, *nth, None),
        At::DialogField => dialog_field(ctx),
        At::InText(para, at) => {
            let text = state.selection.text.clone()?;
            super::super::caret(app, text.shape, text.cell, Some((*para, *at))).map(|at| point(at + Vec2::new(2.0, 0.0)))
        }
        At::Word(id, para, at) => super::super::caret(app, *id, None, Some((*para, *at))).map(point),
        At::Grid(rows, cols) => grid_square(ctx, *rows, *cols),
        // A slider's track runs between its ends less a handle's half width each side
        At::Along(name, t) => find(ctx, name, Find::First).map(|rect| {
            let inset = (rect.height() / 2.0).min(rect.width() / 4.0);
            point(Pos2::new(rect.left() + inset + (rect.width() - 2.0 * inset) * t.clamp(0.0, 1.0), rect.center().y))
        }),
        At::Sheet(row, col) => craft::automation::pointer::noted(ctx, ("chart data cell", *row as u32, *col as u32)).map(|rect| point(rect.center())),
        _ => None,
    }
}

/// The chart's data sheet opened with Edit Data and typed to the categories and series `p` gives, then OK: its
/// cells that differ from `chart`'s, with rows and series added first where it has fewer
fn sheet(out: &mut Vec<Step>, chart: &deckcraft_model::chart::Chart, p: &Value) -> Option<()> {
    let categories: Vec<String> = p.get("categories")?.as_array()?.iter().map(|at| at.as_str().map(str::to_owned)).collect::<Option<_>>()?;
    let series = p.get("series")?.as_array()?;
    let mut want: Vec<Vec<String>> = vec![vec![String::new()]];
    for one in series {
        want[0].push(one.get("name")?.as_str()?.to_owned());
    }
    for (at, category) in categories.iter().enumerate() {
        let mut row = vec![category.clone()];
        for one in series {
            let value = one.get("values")?.as_array()?.get(at).and_then(Value::as_f64);
            row.push(value.map(|value| value.to_string()).unwrap_or_default());
        }
        want.push(row);
    }
    let (rows, cols) = (chart.categories.len() + 1, chart.series.len() + 1);
    if want.len() < 2 || want[0].len() < 2 {
        return None;
    }
    let now = |row: usize, col: usize| -> String {
        match (row, col) {
            (0, 0) => String::new(),
            (0, col) => chart.series.get(col - 1).map(|one| one.name.clone()).unwrap_or_default(),
            (row, 0) => chart.categories.get(row - 1).cloned().unwrap_or_default(),
            (row, col) => chart
                .series
                .get(col - 1)
                .and_then(|one| one.values.get(row - 1).copied().flatten())
                .map(|value| value.to_string())
                .unwrap_or_default(),
        }
    };
    out.push(click("Edit Data"));
    // Rows and series taken in turn: each click moves the buttons as the dialog grows, and the pointer goes to each
    // button anew, not twice onto a place that moved under it
    let row_steps: Vec<&str> = (rows..want.len()).map(|_| "+ Row").chain((want.len()..rows).map(|_| "Remove Row")).collect();
    let series_steps: Vec<&str> = (cols..want[0].len()).map(|_| "+ Series").chain((want[0].len()..cols).map(|_| "Remove Series")).collect();
    for at in 0..row_steps.len().max(series_steps.len()) {
        out.extend(row_steps.get(at).copied().map(lowest));
        out.extend(series_steps.get(at).copied().map(lowest));
    }
    for (row, cells) in want.iter().enumerate() {
        for (col, cell) in cells.iter().enumerate() {
            if *cell == now(row, col) {
                continue;
            }
            out.push(Step::click(At::Sheet(row, col)));
            // Typing in a picked cell takes its old text, Enter keeps it; an empty one is cleared with Delete
            if cell.is_empty() {
                out.push(key(Key::Delete, "Del"));
            } else {
                out.extend([typed(cell), key(Key::Enter, "Enter")]);
            }
        }
    }
    out.push(lowest("OK"));
    Some(())
}

/// The chart a chart command works on: the one it names, else the one selected
fn chart_of<'a>(app: &'a SlideApp, p: &Value) -> Option<&'a deckcraft_model::chart::Chart> {
    let state = app.session.active()?;
    let ids = named(p);
    let id = ids.first().copied().or_else(|| state.selection.shapes.first().copied())?;
    match &state.shape(id)?.kind {
        deckcraft_model::ShapeKind::Chart(chart) => Some(chart.as_ref()),
        _ => None,
    }
}

/// Where `spot` is on shape `id`
fn spot_on(app: &SlideApp, id: ShapeId, spot: Spot) -> Option<Rect> {
    let point = |at: Pos2| Rect::from_center_size(at, Vec2::ZERO);
    let slide_point = |x: f64, y: f64| on_screen(app, x, y, 0.0, 0.0).map(|rect| point(rect.center())).or_else(|| on_point(app, x, y));
    let now = xfrm(app, id)?;
    match spot {
        Spot::Centre => match grab(app, id) {
            None => shape(app, id).map(|rect| point(rect.center())),
            Some((dx, dy)) => slide_point(now.x + now.w / 2.0 + dx, now.y + now.h / 2.0 + dy).filter(|rect| rect.center().is_finite()),
        },
        Spot::Handle(k) => handle(app, id, k).map(point),
        Spot::MovedTo(x, y) => {
            let (dx, dy) = grab(app, id).unwrap_or_default();
            slide_point(x + now.w / 2.0 + dx, y + now.h / 2.0 + dy).filter(|rect| rect.center().is_finite())
        }
        Spot::Wide(w) => slide_point(now.x + w, now.y + now.h),
        Spot::Sized(w, h) => slide_point(now.x + w, now.y + h),
    }
}

/// The square of the table size picker that shows (8 rows of 10 under its label) for `rows` by `cols`
fn grid_square(ctx: &Context, rows: usize, cols: usize) -> Option<Rect> {
    const GAP: f32 = 3.0;
    let picker = nth_named(ctx, "Insert Table", 0, None)?;
    let step = (picker.width() + GAP) / 10.0;
    let top = picker.bottom() - 8.0 * step + GAP;
    let centre = Pos2::new(picker.left() + (cols as f32 - 0.5) * step - GAP / 2.0, top + (rows as f32 - 0.5) * step - GAP / 2.0);
    Some(Rect::from_center_size(centre, Vec2::splat(step - GAP)))
}

/// A slide point that is off the slide (a guide dragged off it): on the canvas, past the slide's edge
fn on_point(app: &SlideApp, x: f64, y: f64) -> Option<Rect> {
    let slide = app.slide_rect()?;
    let scale = app.canvas_scale();
    let at = slide.left_top() + Vec2::new(x as f32 * scale, y as f32 * scale);
    Some(Rect::from_center_size(at, Vec2::ZERO))
}

/// A resize handle of an upright shape: 0 top left, then clockwise
fn handle(app: &SlideApp, id: ShapeId, k: u8) -> Option<Pos2> {
    let rect = shape(app, id)?;
    let (l, c, r) = (rect.left(), rect.center().x, rect.right());
    let (t, m, b) = (rect.top(), rect.center().y, rect.bottom());
    Some(match k {
        0 => Pos2::new(l, t),
        1 => Pos2::new(c, t),
        2 => Pos2::new(r, t),
        3 => Pos2::new(r, m),
        4 => Pos2::new(r, b),
        5 => Pos2::new(c, b),
        6 => Pos2::new(l, b),
        _ => Pos2::new(l, m),
    })
}

/// The rotation knob above the shape's top side, at its turn now or turned to `deg`
fn knob(app: &SlideApp, id: ShapeId, deg: Option<f64>) -> Option<Pos2> {
    let rect = shape(app, id)?;
    let x = xfrm(app, id)?;
    let reach = rect.height() / 2.0 + 24.0;
    let turn = deg.unwrap_or(x.rot).to_radians() as f32;
    Some(rect.center() + Vec2::new(turn.sin() * reach, -turn.cos() * reach))
}

fn accessible(ctx: &Context) -> Vec<(String, Rect)> {
    let host = craft::ui::runtime::windows::WindowHost::of(ctx);
    let Some(tree) = host.access_tree_view(ViewportId::ROOT) else { return Vec::new() };
    let screen = ctx.content_rect();
    tree.keys()
        .into_iter()
        .filter_map(|key| Some((tree.name_of(key)?.to_owned(), tree.bounds_of(key)?)))
        .filter(|(_, rect)| rect.is_finite() && rect.is_positive() && screen.contains(rect.center()))
        .collect()
}

/// The `nth` control named `name`, top to bottom, inside `within` when given
fn nth_named(ctx: &Context, name: &str, nth: usize, within: Option<Rect>) -> Option<Rect> {
    let want = squash(name);
    let mut found: Vec<Rect> = accessible(ctx)
        .into_iter()
        .filter(|(named, rect)| squash(named) == want && within.is_none_or(|within| within.contains(rect.center())))
        .map(|(_, rect)| rect)
        .collect();
    found.sort_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
    found.dedup_by(|a, b| a.center().distance(b.center()) < 1.0);
    found.get(nth).copied()
}

/// The `nth` control named `name` in the pane that shows
fn in_pane(ctx: &Context, name: &str, nth: usize) -> Option<Rect> {
    // The pane's title bar, with its Close, sits just above what it notes
    let pane = craft::automation::pointer::noted(ctx, "pane")?.expand(40.0);
    // The row is taken by its name, at its left: a row's right part may be a bar of its own that takes the press
    // A pane's row may carry its name twice (the row and its name's cell): one per row counts
    let want = squash(name);
    let mut rows: Vec<Rect> =
        accessible(ctx).into_iter().filter(|(named, rect)| squash(named) == want && pane.contains(rect.center())).map(|(_, rect)| rect).collect();
    rows.sort_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
    rows.dedup_by(|a, b| (a.center().y - b.center().y).abs() < a.height().min(b.height()) / 2.0);
    let row = *rows.get(nth)?;
    Some(Rect::from_min_size(row.min, egui::vec2((row.width() * 0.35).min(120.0), row.height())))
}

/// The text box of the dialog that shows: the text field nearest the window's middle
fn dialog_field(ctx: &Context) -> Option<Rect> {
    let host = craft::ui::runtime::windows::WindowHost::of(ctx);
    let tree = host.access_tree_view(ViewportId::ROOT)?;
    let middle = ctx.content_rect().center();
    tree.keys()
        .into_iter()
        .filter(|key| {
            let role = tree.role_of(*key);
            role == Some(craft::ui::contract::Role::TEXT_INPUT) || role == Some(craft::ui::contract::Role::MULTILINE_TEXT_INPUT)
        })
        .filter_map(|key| tree.bounds_of(key))
        .filter(|rect| rect.is_finite() && rect.is_positive())
        .min_by(|a, b| a.center().distance(middle).total_cmp(&b.center().distance(middle)))
}

/// Where a click takes shape `id` on screen: its centre, or the nearest point of it no other shape covers
pub(super) fn shape_point(app: &SlideApp, id: ShapeId) -> Option<Rect> {
    let Some((dx, dy)) = grab(app, id) else { return shape(app, id).map(|rect| Rect::from_center_size(rect.center(), Vec2::ZERO)) };
    let now = xfrm(app, id)?;
    let (x, y) = (now.x + now.w / 2.0 + dx, now.y + now.h / 2.0 + dy);
    if !(x.is_finite() && y.is_finite()) {
        return None;
    }
    on_screen(app, x, y, 0.0, 0.0).map(|rect| Rect::from_center_size(rect.center(), Vec2::ZERO)).or_else(|| on_point(app, x, y))
}

/// The shape a hit belongs to, whatever part of it was hit
fn hit_id(hit: &deckcraft_engine::tools::Hit) -> ShapeId {
    use deckcraft_engine::tools::Hit;
    match *hit {
        Hit::Resize { id, .. }
        | Hit::Rotate { id }
        | Hit::Adjust { id, .. }
        | Hit::Handle { id, .. }
        | Hit::Vertex { id, .. }
        | Hit::Warp { id, .. }
        | Hit::LineEnd { id, .. }
        | Hit::Shape { id, .. }
        | Hit::Frame { id }
        | Hit::TableColumn { id, .. }
        | Hit::TableRow { id, .. } => id,
    }
}

/// Where a shape is taken to move it, from its middle when the middle is not its own: the nearest point around it that
/// is (an icon's middle may be hollow, and a press there takes what is behind it)
fn grab(app: &SlideApp, id: ShapeId) -> Option<(f64, f64)> {
    let now = xfrm(app, id)?;
    let (cx, cy) = (now.x + now.w / 2.0, now.y + now.h / 2.0);
    // The point and the points around it are all the shape's: a press a hair off still takes it, not what is behind
    let ours = |dx: f64, dy: f64| {
        [(0.0, 0.0), (-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)].iter().all(|(ox, oy)| {
            let at = deckcraft_engine::geom::Point::new(cx + dx + ox, cy + dy + oy);
            app.session.press_hit(at, 0.0).is_some_and(|hit| hit_id(&hit) == id)
        })
    };
    // Only another shape over the centre moves the grab: a centre nothing covers is the shape's own
    let centre = app.session.press_hit(deckcraft_engine::geom::Point::new(cx, cy), 0.0);
    if centre.as_ref().is_none_or(|hit| hit_id(hit) == id) || ours(0.0, 0.0) {
        return None;
    }
    for ring in 1..=16u8 {
        let r = f64::from(ring) / 34.0;
        for k in 0..16u8 {
            let a = f64::from(k) * std::f64::consts::TAU / 16.0;
            let (dx, dy) = (a.cos() * now.w * r, a.sin() * now.h * r);
            if ours(dx, dy) {
                return Some((dx, dy));
            }
        }
    }
    // A thin outline (an icon's stroke): the point of it nearest the centre that a press takes, looked for finely. The
    // canvas takes a press within 4 screen pixels of what is drawn; half of that is asked here, so the press still lands
    let tol = 2.0 / app.canvas_view.zoom.max(0.01);
    let mut best: Option<(f64, f64, f64)> = None;
    for gy in -24..=24i32 {
        for gx in -24..=24i32 {
            let (dx, dy) = (f64::from(gx) * now.w / 50.0, f64::from(gy) * now.h / 50.0);
            let at = deckcraft_engine::geom::Point::new(cx + dx, cy + dy);
            let near = |ox: f64, oy: f64| {
                app.session.press_hit(deckcraft_engine::geom::Point::new(at.x + ox, at.y + oy), tol).is_some_and(|hit| hit_id(&hit) == id)
            };
            if near(0.0, 0.0) && (near(-1.0, 0.0) || near(1.0, 0.0)) && (near(0.0, -1.0) || near(0.0, 1.0)) {
                let d = dx.hypot(dy);
                if best.is_none_or(|(b, ..)| d < b) {
                    best = Some((d, dx, dy));
                }
            }
        }
    }
    // Nowhere a press takes it: a press anywhere would take what is behind it, so the way is not made at all
    best.map(|(_, dx, dy)| (dx, dy)).or(Some((f64::NAN, f64::NAN)))
}
