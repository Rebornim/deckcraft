use super::arrange::arrange_group;
use super::insert::chart_menu_types;
use super::{Icon, SlideApp, json};
use craft::menu::ribbon::{RibbonGroup, RibbonRow};
use craft::ui::buttons::{Arrangement, Button};
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _, Trigger};
use craft::ui::controls::disclosure::DisclosureGlyph;
use craft::ui::display::Divider;
use craft::ui::menu::{Menu, MenuItem};
use craft::ui::runtime::commands::CommandRef;

/// Opens the chart's editing and arrangement groups.
pub(crate) fn chart_design(app: &mut SlideApp, row: &mut RibbonRow<'_>) {
    row.group(RibbonGroup::new("chart.design", tl!("Chart"), Icon::ChangeChartType.id().into()), |ui| {
        let opener = Button::new(tl!("Change Chart Type"))
            .icon(Icon::ChangeChartType.id())
            .arrangement(Arrangement::Stacked)
            .trailing_icon(DisclosureGlyph::menu_button())
            .show(ui);
        Menu::new(tl!("Change Chart Type")).opened_by(&opener.response, Trigger::Click).show(ui, |ui, cx| {
            let id = app.session.active().and_then(|d| d.selection.shapes.first().copied());
            for kind in chart_menu_types() {
                let Some(kind) = kind else {
                    Divider::horizontal().show(ui);
                    continue;
                };
                let mut params = json!({"type": format!("{kind:?}")});
                if let Some(id) = id {
                    params["id"] = json!(id.0);
                }
                if MenuItem::command(CommandRef::with_params("chart.type", params)).label(kind.label()).show(ui).ran {
                    cx.request_close();
                }
            }
        });
        Button::command(CommandRef::with_params("app.dialog", json!({"id": "chartData"})))
            .icon(Icon::EditData.id())
            .label(tl!("Edit Data"))
            .arrangement(Arrangement::Stacked)
            .show(ui);
        chart_elements(app, ui);
    });
    arrange_group(app, row);
}

/// The chart's title, legend, data labels and gridlines, each set from one menu
fn chart_elements(app: &mut SlideApp, ui: &mut egui::Ui) {
    let chart = app.session.active().and_then(|doc| {
        doc.selected_shapes().into_iter().find_map(|shape| match &shape.kind {
            deckcraft_model::ShapeKind::Chart(chart) => {
                Some((shape.id, chart.title.clone(), chart.legend.clone(), chart.data_labels, chart.gridlines))
            }
            _ => None,
        })
    });
    let opener = Button::new(tl!("Chart Elements"))
        .icon(Icon::ChartElements.id())
        .arrangement(Arrangement::Stacked)
        .trailing_icon(DisclosureGlyph::menu_button())
        .enabled(chart.is_some())
        .show(ui);
    let Some((id, title, legend, labels, gridlines)) = chart else { return };
    Menu::new(tl!("Chart Elements")).opened_by(&opener.response, Trigger::Click).show(ui, |ui, cx| {
        if MenuItem::new(tl!("Chart Title…")).show(ui).ran {
            app.open_dialog("chartTitle", json!({"id": id.0, "title": title}));
            cx.request_close();
        }
        Menu::submenu_row(ui, tl!("Legend"), |ui, cx| {
            for (label, at) in [("None", None), ("Top", Some("t")), ("Bottom", Some("b")), ("Left", Some("l")), ("Right", Some("r"))] {
                let params = json!({"legend": at, "id": id.0});
                if MenuItem::command(CommandRef::with_params("chart.options", params))
                    .label(tl!(label))
                    .radio_mark(legend.as_deref() == at)
                    .show(ui)
                    .ran
                {
                    cx.request_close();
                }
            }
        });
        for (label, key, on) in [("Data Labels", "dataLabels", labels), ("Gridlines", "gridlines", gridlines)] {
            let params = json!({key: !on, "id": id.0});
            if MenuItem::command(CommandRef::with_params("chart.options", params)).label(tl!(label)).check(on).show(ui).ran {
                cx.request_close();
            }
        }
    });
}
