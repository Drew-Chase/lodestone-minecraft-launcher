//! The Target step: the Minecraft version to move onto, and the loader's build for it.

use iced::widget::{column, row};
use iced::{Alignment, Element, Fill, Padding};

use super::{Load, Message, State, footer, page, warning};
use crate::app::components::badge::{Badge, loader_palette};
use crate::app::components::panel::divided_panel;
use crate::app::components::setting_row::{described_setting, setting};
use crate::app::components::typography;
use crate::app::components::{Select, TextButton, Toggle};
use crate::app::lang;
use crate::app::pages::library::instance::{Instance, Loader};
use crate::app::theme::color;

pub fn view<'a>(state: &'a State, instance: &'a Instance) -> Element<'a, Message> {
    let mut rows = vec![
        setting(lang::t("migrate.target.current"), typography::body(instance.mc_version.clone())),
        setting(lang::t("migrate.target.version"), version_select(state)),
        described_setting(
            lang::t("instance.settings.snapshots"),
            lang::t("migrate.target.snapshots_hint"),
            Toggle::new(state.snapshots).on_toggle(Message::Snapshots(!state.snapshots)),
        ),
    ];
    if instance.loader != Loader::Vanilla {
        let (ink, fill) = loader_palette(instance.loader);
        let badge = Badge::new(instance.loader.label(), ink, fill).with_loader(instance.loader);
        rows.push(setting(
            lang::t("migrate.target.build"),
            row![badge, build_select(state)].spacing(10).align_y(Alignment::Center),
        ));
    }
    let mut content = vec![divided_panel(rows, Padding::new(0.0).left(18.0).right(18.0))];
    content.extend(notes(state, instance));

    let leave = TextButton::ghost(lang::t("common.cancel")).on_press(Message::Leave);
    let next = TextButton::primary(lang::t("migrate.target.next"))
        .on_press(Message::Next)
        .disabled(!state.can_scan());
    column![
        page(
            lang::t_with("migrate.target.title", &[("name", instance.name.as_str())]),
            lang::t("migrate.target.subtitle").to_string(),
            content,
        ),
        footer(String::new(), vec![leave.into(), next.into()]),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

/// The loader's name as its own site writes it. Brand names are not translated.
fn loader_name(loader: Loader) -> &'static str {
    match loader {
        Loader::Vanilla => "Minecraft",
        Loader::Fabric => "Fabric",
        Loader::Forge => "Forge",
        Loader::Quilt => "Quilt",
        Loader::NeoForge => "NeoForge",
    }
}

fn version_select(state: &State) -> Element<'_, Message> {
    let ids: Vec<String> = state
        .versions
        .ready()
        .into_iter()
        .flatten()
        .filter(|version| state.snapshots || !version.snapshot)
        .map(|version| version.id.clone())
        .collect();
    let selected = ids.iter().position(|id| Some(id) == state.version.as_ref());
    Select::new(ids.clone(), selected)
        .placeholder(lang::t("migrate.target.loading"))
        .on_select(move |index| Message::Version(ids[index].clone()))
        .searchable()
        .width(200)
        .into()
}

fn build_select(state: &State) -> Element<'_, Message> {
    let builds: Vec<String> = state.builds.ready().into_iter().flatten().map(|build| build.version.clone()).collect();
    let selected = builds.iter().position(|build| Some(build) == state.build.as_ref());
    let placeholder = match &state.builds {
        Load::Loading => lang::t("migrate.target.loading"),
        Load::Ready(_) | Load::Failed(_) => lang::t("migrate.target.no_build"),
    };
    Select::new(builds.clone(), selected)
        .placeholder(placeholder)
        .on_select(move |index| Message::Build(builds[index].clone()))
        .searchable()
        .width(200)
        .into()
}

/// What stands in the way of the target, or is worth knowing about it.
fn notes<'a>(state: &'a State, instance: &'a Instance) -> Vec<Element<'a, Message>> {
    let mut notes = Vec::new();
    let failed = match (&state.versions, &state.builds) {
        (Load::Failed(error), _) => Some(error),
        (_, Load::Failed(error)) if instance.loader != Loader::Vanilla => Some(error),
        _ => None,
    };
    if let Some(error) = failed {
        notes.push(
            column![
                typography::small(error.clone()).color(color::buttons::danger_background_hover()),
                TextButton::ghost(lang::t("migrate.retry")).on_press(Message::Retry),
            ]
            .spacing(10)
            .into(),
        );
    }
    let version = state.version.as_deref().unwrap_or_default();
    if instance.loader != Loader::Vanilla && state.builds.ready().is_some_and(Vec::is_empty) {
        notes.push(warning(lang::t_with(
            "migrate.target.no_build_note",
            &[("loader", loader_name(instance.loader)), ("version", version)],
        )));
    }
    if version == instance.mc_version {
        notes.push(typography::small(lang::t("migrate.target.same")).color(color::text_muted()).into());
    }
    if state.is_older() {
        notes.push(warning(lang::t("migrate.target.older").to_string()));
    }
    if state.ends_follow() && version != instance.mc_version {
        notes.push(warning(lang::t("migrate.target.ends_follow").to_string()));
    }
    if instance.source_project_id.is_some() {
        notes.push(warning(lang::t("migrate.target.modpack").to_string()));
    }
    notes
}
