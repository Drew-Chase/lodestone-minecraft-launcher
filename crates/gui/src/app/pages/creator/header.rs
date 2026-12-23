//! The top of the creator page: who the creator is, the account found on each platform, and the controls over their projects.

use aurora_leaf::Icon;
use iced::widget::{Row, Space, Text, column, container, image, row, stack, text_input};
use iced::{Background, Border, Element, Fill, Length, Padding, alignment};
use lodestone_platforms::{ContentType, CreatorKind};

use super::{AVATAR_SIZE, Account, CreatorPage, Message, Relation, Sort};
use crate::app::components::button::Variant;
use crate::app::components::chip::chip_row;
use crate::app::components::hint::hint;
use crate::app::components::icon_button::ghost_button_style;
use crate::app::components::{IconButton, Select, TextButton, input, platform_logo};
use crate::app::lang;
use crate::app::pages::discover::card::glyph;
use crate::app::pages::discover::{Artwork, Asset, Source, short_count, tab_label};
use crate::app::scale;
use crate::app::theme::{color, fonts};

/// The width of the filter field.
const SEARCH_WIDTH: f32 = 240.0;
/// The width of the sort selector.
const SORT_WIDTH: f32 = 190.0;
/// The widest the creator's own words run.
const BIO_WIDTH: f32 = 720.0;

/// The back control, the creator, their accounts and the controls.
pub(super) fn view(page: &CreatorPage) -> Element<'_, Message> {
    let back = TextButton::labeled_icon(Icon::lucide().chevron_left(), lang::t("creator.back"), Variant::Ghost).on_press(Message::Back);
    let mut parts: Vec<Element<'_, Message>> = vec![back.into(), identity(page), accounts(page)];
    parts.extend(failures(page));
    if !page.items.is_empty() {
        parts.push(controls(page));
    }
    column(parts).spacing(18).padding(Padding::new(0.0).top(22).bottom(18)).width(Fill).into()
}

/// The creator's picture, name and words, with how much they have published.
fn identity(page: &CreatorPage) -> Element<'_, Message> {
    let own = page.creator.as_ref().and_then(|creator| page.profile(creator.source));
    let mut words: Vec<Element<'_, Message>> = vec![
        Text::new(page.name())
            .size(28)
            .font(fonts::Inter::EXTRA_BOLD)
            .color(color::text_headline())
            .into(),
    ];
    if let Some(bio) = own.and_then(|own| own.bio.as_deref()) {
        words.push(
            container(Text::new(bio).size(14).font(fonts::Inter::REGULAR).color(color::text_default()))
                .max_width(BIO_WIDTH)
                .into(),
        );
    }
    let downloads: u64 = page.items.iter().map(|item| item.shown.downloads).sum();
    let mut facts: Vec<String> = Vec::new();
    if own.is_some_and(|own| own.kind == CreatorKind::Organization) {
        facts.push(lang::t("creator.organization").to_string());
    }
    if !page.items.is_empty() {
        facts.push(lang::t_count("creator.projects", page.items.len()));
        facts.push(lang::t_with("creator.downloads", &[("count", short_count(downloads).as_str())]));
    }
    if !facts.is_empty() {
        words.push(
            Text::new(facts.join("  ·  "))
                .size(12)
                .font(fonts::JetBrainsMono::REGULAR)
                .color(color::text_muted())
                .into(),
        );
    }
    row![avatar(page), column(words).spacing(8).width(Fill)]
        .spacing(20)
        .align_y(alignment::Vertical::Center)
        .into()
}

/// The creator's picture in a circle, or a figure in its place.
fn avatar(page: &CreatorPage) -> Element<'_, Message> {
    let art = page.loads.art(page.avatar_url(), |url| Asset::Icon {
        url: url.to_string(),
        px: scale::device_px(AVATAR_SIZE),
    });
    match art {
        Artwork::Loaded(handle) => image(handle.clone())
            .width(AVATAR_SIZE)
            .height(AVATAR_SIZE)
            .border_radius(AVATAR_SIZE / 2.0)
            .into(),
        Artwork::Loading | Artwork::Scene => container(glyph(Icon::lucide().user(), AVATAR_SIZE * 0.4, color::text_muted()))
            .width(AVATAR_SIZE)
            .height(AVATAR_SIZE)
            .align_x(alignment::Horizontal::Center)
            .align_y(alignment::Vertical::Center)
            .style(|_| container::Style {
                background: Some(Background::Color(color::surface_bg3())),
                border: Border {
                    radius: (AVATAR_SIZE / 2.0).into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into(),
    }
}

/// A chip for each account found, and a line while platforms are still being searched.
fn accounts(page: &CreatorPage) -> Element<'_, Message> {
    let relations = page.relations();
    let mut chips: Vec<Element<'_, Message>> = page
        .found_accounts()
        .map(|(source, profile)| {
            let relation = relations
                .iter()
                .find(|(on, _)| *on == source)
                .map_or(Relation::SameName, |(_, relation)| *relation);
            account(source, relation, !page.hidden.contains(&source), profile.web_url.as_deref())
        })
        .collect();
    let searching = page.accounts.iter().any(|(_, account)| *account == Account::Loading);
    if searching {
        chips.push(note(lang::t("creator.searching")));
    } else if chips.is_empty() && !page.accounts.iter().any(|(_, account)| matches!(account, Account::Failed(_))) {
        chips.push(note(lang::t("creator.not_found")));
    }
    chip_row(chips)
}

/// A quiet line of text beside the chips, as tall as they are.
fn note<'a>(text: &'static str) -> Element<'a, Message> {
    container(Text::new(text).size(13).font(fonts::Inter::REGULAR).color(color::text_muted()))
        .height(36)
        .align_y(alignment::Vertical::Center)
        .into()
}

/// One account: the platform, how sure it is that the account is the creator's, and the way to its page. A press shows or hides its
/// projects.
fn account<'a>(source: Source, relation: Relation, shown: bool, web_url: Option<&str>) -> Element<'a, Message> {
    let ink = if shown { color::text_headline() } else { color::text_muted() };
    let mut face = row![
        platform_logo::logo(source.logo(), 14.0),
        Text::new(source.name()).size(13).font(fonts::Inter::SEMI_BOLD).color(ink),
    ]
    .spacing(8)
    .align_y(alignment::Vertical::Center);
    let label = match relation {
        Relation::Own => None,
        Relation::Confirmed => Some((lang::t("creator.confirmed"), color::primary())),
        Relation::SameName => Some((lang::t("creator.same_name"), color::text_muted())),
    };
    if let Some((label, tint)) = label {
        face = face.push(Text::new(label).size(12).font(fonts::Inter::MEDIUM).color(tint));
    }
    if !shown {
        face = face.push(glyph(Icon::lucide().eye_off(), 13.0, color::text_muted()));
    }
    let toggle = TextButton::content(face)
        .variant(Variant::Ghost)
        .padding(Padding::new(0.0).left(12).right(12).top(9).bottom(9))
        .on_press(Message::Toggle(source));
    let explained = match (shown, relation) {
        (false, _) => lang::t_with("creator.hint.show", &[("platform", source.name())]),
        (true, Relation::Own) => lang::t_with("creator.hint.hide", &[("platform", source.name())]),
        (true, Relation::Confirmed) => lang::t("creator.hint.confirmed").to_string(),
        (true, Relation::SameName) => lang::t("creator.hint.same_name").to_string(),
    };
    let mut parts = row![hint(toggle, explained)].spacing(4).align_y(alignment::Vertical::Center);
    if let Some(url) = web_url {
        let open = IconButton::new(Icon::lucide().external_link())
            .size(36.0)
            .radius(10.0)
            .icon_size(14.0)
            .style(ghost_button_style())
            .on_press(Message::OpenWeb(url.to_string()));
        parts = parts.push(hint(open, lang::t_with("resource.open_in", &[("platform", source.name())])));
    }
    parts.into()
}

/// A line for each platform that could not be searched, with a way to try again.
fn failures(page: &CreatorPage) -> Vec<Element<'_, Message>> {
    page.accounts
        .iter()
        .filter_map(|(source, account)| match account {
            Account::Failed(error) => Some((*source, error)),
            Account::Loading | Account::Found(_) | Account::Missing => None,
        })
        .map(|(source, error)| {
            let text = lang::t_with("creator.failed", &[("platform", source.name()), ("error", error.as_str())]);
            row![
                glyph(Icon::lucide().info(), 14.0, color::text_muted()),
                container(Text::new(text).size(13).font(fonts::Inter::REGULAR).color(color::text_muted())).max_width(BIO_WIDTH),
                TextButton::ghost(lang::t("creator.retry")).on_press(Message::Retry(source)),
            ]
            .spacing(10)
            .align_y(alignment::Vertical::Center)
            .into()
        })
        .collect()
}

/// The content filters, the filter field and the sort. They wrap onto another line in a narrow window.
fn controls(page: &CreatorPage) -> Element<'_, Message> {
    let contents = page.contents();
    let mut parts: Vec<Element<'_, Message>> = Vec::new();
    // One kind of project needs no filter.
    if contents.len() > 1 {
        parts.push(content_chip(page, None));
        parts.extend(contents.into_iter().map(|content| content_chip(page, Some(content))));
    }
    let field = stack![
        text_input(lang::t("creator.search"), &page.query)
            .on_input(Message::Query)
            .style(input::style)
            .size(13)
            .padding(Padding::new(0.0).left(34).right(14).top(10).bottom(10))
            .width(Length::Fixed(SEARCH_WIDTH)),
        container(glyph(Icon::lucide().search(), 14.0, color::text_placeholder()))
            .height(Fill)
            .align_y(alignment::Vertical::Center)
            .padding(Padding::new(0.0).left(12)),
    ]
    .width(SEARCH_WIDTH);
    parts.push(field.into());
    parts.push(
        Select::new(Sort::ALL.map(Sort::label), Sort::ALL.iter().position(|sort| *sort == page.sort))
            .on_select(Message::SortSelected)
            .width(Length::Fixed(SORT_WIDTH))
            .into(),
    );
    column![
        container(Space::new().width(Fill).height(1)).style(|_| container::Style {
            background: Some(Background::Color(color::surface_line())),
            ..container::Style::default()
        }),
        container(
            Row::with_children(parts)
                .spacing(8)
                .align_y(alignment::Vertical::Center)
                .wrap()
                .vertical_spacing(8)
        )
        .width(Fill),
    ]
    .spacing(18)
    .into()
}

/// One content filter: every type, or one.
fn content_chip(page: &CreatorPage, content: Option<ContentType>) -> Element<'_, Message> {
    let active = page.content == content;
    let label = content.map_or_else(|| lang::t("creator.all"), tab_label);
    TextButton::content(
        Text::new(label)
            .size(13)
            .font(if active { fonts::Inter::SEMI_BOLD } else { fonts::Inter::MEDIUM })
            .color(if active { color::primary() } else { color::text_muted() }),
    )
    .variant(Variant::Ghost)
    .padding(Padding::new(0.0).left(14).right(14).top(9).bottom(9))
    .on_press(Message::Content(content))
    .into()
}
