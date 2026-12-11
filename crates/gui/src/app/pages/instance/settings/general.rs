//! The General section: the instance's name, its banner, its icon and the account it plays as. A change to any of them
//! leaves as an [`Edit`].

use std::collections::HashMap;

use iced::widget::{column, container, image, row, text_input};
use iced::{Element, Padding, alignment};

use super::{Edit, Message, scene_index};
use crate::app::components::launch_rows;
use crate::app::components::panel::divided_panel;
use crate::app::components::setting_row::{described_setting, stacked_setting};
use crate::app::components::{Select, TextButton, input, instance_art, instance_icon};
use crate::app::lang;
use crate::app::pages::library::instance::Instance;
use crate::app::pages::library::new_instance::banner;
use crate::app::storage::{AccountRef, StoredAccount, StoredCredentials};
use crate::app::theme::fonts;

/// The banner's preview width. It is drawn in the 16:9 frame the banner uses.
const PREVIEW_WIDTH: f32 = 280.0;
const PREVIEW_HEIGHT: f32 = 158.0;
/// The icon's preview edge.
const ICON_SIZE: f32 = 72.0;
/// The side of the face beside the account picker.
const FACE_SIZE: f32 = 28.0;

/// The accounts the Account row offers: every kept account, and the faces of the Microsoft ones by uuid.
#[derive(Clone, Copy)]
pub struct Accounts<'a> {
    pub credentials: &'a StoredCredentials,
    pub faces: &'a HashMap<String, image::Handle>,
}

/// One row of the section: beside its control on a wide window, and above it on a narrow one, where the control would
/// otherwise be squeezed by its description.
fn setting_row<'a>(narrow: bool, name: impl Into<String>, hint: impl Into<String>, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    if narrow {
        stacked_setting(name, hint, control)
    } else {
        described_setting(name, hint, control)
    }
}

/// The rows of the General section: the name field, the banner preview and the icon preview, each with its button, and the
/// account the instance plays as. A narrow window stacks each row above its control.
pub fn body<'a>(instance: &'a Instance, narrow: bool, accounts: Accounts<'a>) -> Element<'a, Message> {
    let name = text_input(lang::t("instance.settings.name_placeholder"), &instance.name)
        .on_input(|text| Message::Edit(Edit::Name(text)))
        .style(input::style)
        .font(fonts::Inter::REGULAR)
        .size(13)
        .padding(Padding::new(0.0).left(12).right(12).top(8).bottom(8))
        .width(320);

    let picture: Element<'_, Message> = match &instance.art_path {
        Some(path) => instance_art::custom_banner(path),
        None => banner::art(scene_index(instance.biome, instance.art_seed)),
    };
    let banner_control = column![
        container(picture).width(PREVIEW_WIDTH).height(PREVIEW_HEIGHT).clip(true),
        TextButton::ghost(lang::t("instance.settings.change_banner")).on_press(Message::OpenBannerEditor),
    ]
    .spacing(10)
    .align_x(alignment::Horizontal::Right);

    let icon_control = column![
        instance_icon::icon(&instance.icon, ICON_SIZE),
        TextButton::ghost(lang::t("instance.settings.change_icon")).on_press(Message::OpenIconEditor),
    ]
    .spacing(10)
    .align_x(alignment::Horizontal::Right);

    divided_panel(
        vec![
            setting_row(narrow, lang::t("instance.settings.name"), lang::t("instance.settings.name_hint"), name),
            setting_row(
                narrow,
                lang::t("instance.settings.banner"),
                lang::t("instance.settings.banner_hint"),
                banner_control,
            ),
            setting_row(
                narrow,
                lang::t("instance.settings.icon"),
                lang::t("instance.settings.icon_hint"),
                icon_control,
            ),
            account_row(instance, narrow, accounts),
        ],
        launch_rows::panel_padding(),
    )
}

/// The Account row: a picker of the selected account (the default) or one kept account, which every launch of the instance
/// then plays as, with the chosen account's face beside it. A pin whose account was signed out stays listed, marked so, until
/// another choice replaces it, and the launch refuses to start meanwhile.
fn account_row<'a>(instance: &Instance, narrow: bool, accounts: Accounts<'a>) -> Element<'a, Message> {
    let pin = instance.settings.account.as_ref();
    let kept = &accounts.credentials.accounts;
    let mut labels = Vec::with_capacity(kept.len() + 2);
    let mut choices: Vec<Option<AccountRef>> = Vec::with_capacity(kept.len() + 2);
    labels.push(lang::t("instance.settings.account_selected").to_owned());
    choices.push(None);
    for account in kept {
        labels.push(match account {
            StoredAccount::Microsoft(microsoft) => microsoft.username.clone(),
            StoredAccount::Offline { username } => lang::t_with("instance.settings.account_offline", &[("name", username.as_str())]),
        });
        choices.push(Some(AccountRef::of(account)));
    }
    let found = pin.and_then(|pin| accounts.credentials.find(pin));
    let (selected, hint) = match (pin, found) {
        (None, _) => (0, lang::t("instance.settings.account_hint")),
        (Some(_), Some(index)) => (index + 1, lang::t("instance.settings.account_hint")),
        (Some(pin), None) => {
            labels.push(lang::t_with("instance.settings.account_signed_out", &[("name", pin.username())]));
            choices.push(Some(pin.clone()));
            (labels.len() - 1, lang::t("instance.settings.account_signed_out_hint"))
        }
    };
    let picker = Select::new(labels, Some(selected))
        .on_select(move |index| Message::Edit(Edit::Account(choices[index].clone())))
        .width(220);
    let face = found.and_then(|index| match &kept[index] {
        StoredAccount::Microsoft(microsoft) => microsoft.uuid.as_ref().and_then(|uuid| accounts.faces.get(uuid)),
        StoredAccount::Offline { .. } => None,
    });
    let control: Element<'a, Message> = match face {
        Some(face) => row![image(face.clone()).width(FACE_SIZE).height(FACE_SIZE), picker]
            .spacing(10)
            .align_y(alignment::Vertical::Center)
            .into(),
        None => picker.into(),
    };
    setting_row(narrow, lang::t("instance.settings.account"), hint, control)
}
