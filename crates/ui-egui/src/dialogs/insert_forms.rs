use crate::SlideApp;
use craft::ui::choice::Segmented;
use craft::ui::contract::{Bind, Entry, Show as _};
use craft::ui::dialog::DialogHost;
use craft::ui::patterns::form_dialogs::{DialogFields, FieldValue, HostedParamDialog, Param, ParamDialog, ParamKind, ParamLayout, ParamResult};
use egui::Context;
use serde_json::{Value, json};

fn form(ctx: &Context, id: &'static str, title: &'static str, fields: DialogFields, rows: Vec<Param>, ok: &'static str) -> HostedParamDialog {
    // The title and OK button are looked up each frame; the rows in the language the form opened in.
    HostedParamDialog::new(ctx, id, fields, move |fields| {
        ParamDialog::new(id, crate::i18n::t(title), rows.clone())
            .values(Bind::bound(fields))
            .layout(ParamLayout::Document)
            .caption_column(true)
            .ok_label(crate::i18n::t(ok).to_owned().into())
    })
}

/// The table dimensions form.
pub(crate) mod table {
    use super::{Context, DialogFields, DialogHost, HostedParamDialog, Param, ParamKind, ParamResult, SlideApp, Value, form, json};

    /// Opens the table dimensions with positive row and column counts.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, _: &Value) -> HostedParamDialog {
        form(
            ctx,
            "table",
            "Insert Table",
            DialogFields::new(),
            vec![
                Param::new("cols", tl!("Number of columns:"), ParamKind::int(Some(1), None, 5)),
                Param::new("rows", tl!("Number of rows:"), ParamKind::int(Some(1), None, 2)),
            ],
            "Insert",
        )
    }

    /// Inserts a table with the accepted dimensions.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        app.run("insert.table", json!({"rows": result.fields.int("rows"), "cols": result.fields.int("cols")})).map(|_| ())
    }
}

/// The comment composition form.
pub(crate) mod comment {
    use super::{Context, DialogFields, DialogHost, FieldValue, HostedParamDialog, Param, ParamKind, ParamResult, SlideApp, Value, form, json};

    /// Opens a multiline comment editor; one opened from the slide's menu keeps the point it was opened at.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, params: &Value) -> HostedParamDialog {
        let mut fields = DialogFields::new();
        let mut rows = vec![Param::new("text", tl!("Comment"), ParamKind::text("")).multiline(4).hint(tl!("Comment")).full_width()];
        if params.get("x").is_some() && params.get("y").is_some() {
            fields.set("at", FieldValue::Json(json!([params["x"], params["y"]])));
            rows.push(Param::custom("at", "", |ui, _, _| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover())).shown(false));
        }
        form(ctx, "comment", "New Comment", fields, rows, "Post")
    }

    /// Posts nonblank text, at the point it was opened at if any, and shows its comment pane.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        let text = result.fields.text("text").unwrap_or_default();
        if !text.trim().is_empty() {
            let mut params = json!({"text": text});
            if let Some(FieldValue::Json(at)) = result.fields.get("at") {
                params["x"] = at[0].clone();
                params["y"] = at[1].clone();
            }
            app.run("comment.add", params)?;
            app.ui.pane = Some("comments".into());
        }
        Ok(())
    }
}

/// The chart title form.
pub(crate) mod chart_title {
    use super::{Context, DialogFields, DialogHost, FieldValue, HostedParamDialog, Param, ParamKind, ParamResult, SlideApp, Value, form, json};

    /// Opens the chart's title for editing, carrying the chart.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, params: &Value) -> HostedParamDialog {
        let title = params.get("title").and_then(Value::as_str).unwrap_or_default();
        let mut fields = DialogFields::from_pairs([("title", title)]);
        fields.set("id", FieldValue::Json(params.get("id").cloned().unwrap_or_default()));
        let rows =
            vec![Param::new("title", tl!("Title:"), ParamKind::text("")), Param::new("id", "id", ParamKind::int(Some(0), None, 0)).shown(false)];
        form(ctx, "chartTitle", "Chart Title", fields, rows, "OK")
    }

    /// Sets the title; an empty one takes the title off.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        let title = result.fields.text("title").unwrap_or_default();
        let title = if title.trim().is_empty() { Value::Null } else { json!(title) };
        app.run("chart.options", json!({"title": title, "id": result.fields.get("id")})).map(|_| ())
    }
}

/// The outline insertion form.
pub(crate) mod outline {
    use super::{Context, DialogFields, DialogHost, HostedParamDialog, Param, ParamKind, ParamResult, SlideApp, Value, form, json};
    use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
    use craft::ui::text::TextField;

    /// Opens an outline editor that preserves indentation.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, _: &Value) -> HostedParamDialog {
        form(
            ctx,
            "outline",
            "Slides from Outline",
            DialogFields::new(),
            vec![
                Param::read_only_text(
                    "note",
                    "",
                    tl!("Paste or type an outline. Unindented lines become slide titles; tab-indented lines become bullets."),
                )
                .full_width(),
                // Tab indents the line it is typed on, as the note says, and does not leave the field
                Param::custom("text", tl!("Outline"), |ui, fields, _| {
                    let before = fields.text("text").unwrap_or_default().to_owned();
                    let mut text = before.clone();
                    let out = TextField::new(tl!("Outline"), Bind::bound(&mut text))
                        .lines(10)
                        .open_at_start()
                        .mono()
                        .tab_inserts(true)
                        .placeholder(tl!("Outline"))
                        .sizing(Sizing::FillWidth)
                        .show(ui);
                    if text != before {
                        fields.set("text", text);
                    }
                    out.response
                })
                .opens_with("")
                .full_width(),
                // Markdown: `#` headings are slides and `-` items their bullets
                Param::new("markdown", tl!("Markdown headings"), ParamKind::bool(false)),
            ],
            "Insert",
        )
    }

    /// Inserts slides from the accepted outline.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        let mut params = json!({"text": result.fields.text("text").unwrap_or_default()});
        if result.fields.bool("markdown") == Some(true) {
            params["markdown"] = json!(true);
        }
        app.run("slide.fromOutline", params).map(|_| ())
    }
}

fn rename(ctx: &Context, params: &Value, id: &'static str, title: &'static str, target: Option<&'static str>) -> HostedParamDialog {
    let mut fields = DialogFields::from_pairs([("name", params.get("name").and_then(Value::as_str).unwrap_or_default())]);
    let mut rows = vec![Param::new("name", tl!("Name:"), ParamKind::text(""))];
    if let Some(key) = target {
        // The target travels with its answer, including section index zero.
        fields.set(key, FieldValue::Json(params.get(key).cloned().unwrap_or_default()));
        rows.push(Param::new(key, key, ParamKind::int(Some(0), None, 0)).shown(false));
    }
    form(ctx, id, title, fields, rows, "Rename")
}

fn finish_rename(app: &mut SlideApp, result: &ParamResult) -> Result<(), String> {
    let fields = &result.fields;
    let name = fields.text("name").unwrap_or_default();
    let (command, params) = if fields.contains("slide") {
        ("slide.rename", json!({"index": fields.get("slide"), "name": name}))
    } else if fields.contains("index") {
        ("section.rename", json!({"index": fields.get("index"), "name": name}))
    } else if fields.contains("id") {
        ("shape.rename", json!({"id": fields.get("id"), "name": name}))
    } else {
        ("master.renameLayout", json!({"name": name}))
    };
    app.run(command, params).map(|_| ())
}

/// The section rename form.
pub(crate) mod rename_section {
    use super::{Context, DialogHost, HostedParamDialog, ParamResult, SlideApp, Value, finish_rename, rename};

    /// Opens a name editor carrying the section index.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, params: &Value) -> HostedParamDialog {
        rename(ctx, params, "renameSection", "Rename Section", Some("index"))
    }

    /// Renames the section carried by the answer.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        finish_rename(app, result)
    }
}

/// The shape rename form.
pub(crate) mod rename_shape {
    use super::{Context, DialogHost, HostedParamDialog, ParamResult, SlideApp, Value, finish_rename, rename};

    /// Opens a name editor carrying the shape id.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, params: &Value) -> HostedParamDialog {
        rename(ctx, params, "renameShape", "Rename", Some("id"))
    }

    /// Renames the shape carried by the answer.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        finish_rename(app, result)
    }
}

/// The slide rename form.
pub(crate) mod rename_slide {
    use super::{Context, DialogHost, HostedParamDialog, ParamResult, SlideApp, Value, finish_rename, rename};

    /// Opens a name editor carrying the slide's index.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, params: &Value) -> HostedParamDialog {
        rename(ctx, params, "renameSlide", "Rename Slide", Some("slide"))
    }

    /// Renames the slide carried by the answer.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        finish_rename(app, result)
    }
}

/// The layout rename form.
pub(crate) mod rename_layout {
    use super::{Context, DialogHost, HostedParamDialog, ParamResult, SlideApp, Value, finish_rename, rename};

    /// Opens the layout name editor.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, params: &Value) -> HostedParamDialog {
        rename(ctx, params, "renameLayout", "Rename Layout", None)
    }

    /// Renames the active layout.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        finish_rename(app, result)
    }
}

/// The linear equation insertion form.
pub(crate) mod equation {
    use super::{Context, DialogFields, DialogHost, HostedParamDialog, Param, ParamKind, ParamResult, SlideApp, Value, form, json};

    /// Opens the equation editor with its linear notation guide.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, _: &Value) -> HostedParamDialog {
        form(
            ctx,
            "equation",
            "Equation",
            DialogFields::new(),
            vec![
                Param::read_only_text("note", "", tl!("Type an equation in linear form (e.g. a^2+b^2=c^2, x=(-b±√(b^2-4ac))/2a).")).full_width(),
                Param::new("eq", tl!("Equation"), ParamKind::text("")).hint(tl!("Equation")).full_width(),
            ],
            "Insert",
        )
    }

    /// Inserts and formats a nonempty equation through registered commands.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        let text = result.fields.text("eq").unwrap_or_default();
        if text.is_empty() {
            return Ok(());
        }
        let pretty = crate::dialogs::equation::pretty_equation(text);
        let size = app.session.active().map(|s| s.doc.slide_size).unwrap_or(deckcraft_model::defaults::WIDE);
        app.run("insert.textBox", json!({"rect": [size.width / 2.0 - 150.0, size.height / 2.0 - 25.0, 300, 50], "text": pretty}))?;
        app.run("text.exit", json!({}))?;
        app.run("format.font", json!({"family": "Liberation Serif"}))?;
        app.run("format.italic", json!({"on": true}))?;
        app.run("format.size", json!({"size": 28})).map(|_| ())
    }
}

/// The diagram insertion form.
pub(crate) mod smartart {
    use super::*;

    /// Opens diagram kinds as segments alongside the item editor.
    pub(crate) fn open(_: &SlideApp, ctx: &Context, _: &Value) -> HostedParamDialog {
        let kind = Param::custom("kind", tl!("Graphic"), |ui, fields, custom| {
            let entries: Vec<_> = [
                ("list", "Basic List"),
                ("process", "Basic Process"),
                ("cycle", "Basic Cycle"),
                ("hierarchy", "Hierarchy"),
                ("pyramid", "Pyramid"),
                ("matrix", "Matrix"),
            ]
            .into_iter()
            .map(|(id, label)| Entry::new(id.to_owned(), crate::i18n::t(label)))
            .collect();
            let mut value = fields.text("kind").unwrap_or("process").to_owned();
            let shown = Segmented::new(tl!("Graphic"), Bind::bound(&mut value), &entries).show(ui);
            custom.gesture(&shown.events);
            if !shown.events.is_empty() {
                fields.set("kind", value);
            }
            shown.response
        })
        .opens_with("process");
        form(
            ctx,
            "smartart",
            "Choose a Diagram Graphic",
            DialogFields::new(),
            vec![
                Param::read_only_text("note", "", tl!("Pick a graphic; type one item per line.")).full_width(),
                kind,
                Param::new("text", tl!("Diagram items"), ParamKind::text("Plan\nBuild\nLaunch")).multiline(5).hint(tl!("Diagram items")).full_width(),
            ],
            "Insert",
        )
    }

    /// Inserts the nonblank lines without trimming their contents.
    pub(crate) fn finish(app: &mut SlideApp, result: &ParamResult, _: &mut DialogHost) -> Result<(), String> {
        let fields = &result.fields;
        let items: Vec<_> = fields.text("text").unwrap_or_default().lines().filter(|line| !line.trim().is_empty()).collect();
        app.run("insert.smartArt", json!({"kind": fields.text("kind"), "items": items}))?;
        app.ui.pane = Some("smartart".into());
        Ok(())
    }
}
