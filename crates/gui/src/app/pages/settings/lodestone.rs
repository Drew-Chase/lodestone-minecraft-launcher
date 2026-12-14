//! The Lodestone account card on the Accounts tab: the launcher's sign-in to the Lodestone website. Each control sends a
//! [`Action`] that the root carries out, since the sign-in task and the session it keeps are the root's.

use aurora_leaf::Icon;
use iced::widget::{Space, column, row, text};
use iced::{Element, Fill, alignment};

use super::{Message, card};
use crate::app::components::TextButton;
use crate::app::components::button::Variant;
use crate::app::lang;
use crate::app::lodestone_account::{Action, Failure, LodestoneAccount, State};
use crate::app::theme::{color, fonts};

/// The card for the Lodestone account.
pub fn view(account: &LodestoneAccount) -> Element<'_, Message> {
    let body: Element<'_, Message> = match account.state() {
        State::SignedOut => signed_out(),
        State::Starting => muted(lang::t("settings.lodestone.starting")),
        State::Waiting {
            user_code, verification_uri, ..
        } => waiting(user_code, verification_uri),
        State::SignedIn { user, device, .. } => {
            let name = user.username.as_deref().or(user.display_name.as_deref()).unwrap_or(user.email.as_str());
            signed_in(name, &device.name, account.keyring_unavailable())
        }
        State::Failed(failure) => failed(failure),
    };
    card(lang::t("settings.lodestone.title"), lang::t("settings.lodestone.subtitle"), body)
}

/// A muted line of text.
fn muted<'a>(line: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(line).size(13).font(fonts::Inter::REGULAR).color(color::text_muted()).into()
}

/// Signed out: what the account is for, and the Sign in button.
fn signed_out<'a>() -> Element<'a, Message> {
    row![
        container_fill(muted(lang::t("settings.lodestone.signed_out_hint"))),
        TextButton::labeled_icon(Icon::lucide().log_in(), lang::t("settings.lodestone.sign_in"), Variant::Primary)
            .on_press(Message::Lodestone(Action::SignIn)),
    ]
    .spacing(16)
    .align_y(alignment::Vertical::Center)
    .into()
}

/// Waiting: the code large, where to enter it, and the controls that copy it, open the page again, or stop.
fn waiting<'a>(user_code: &'a str, verification_uri: &'a str) -> Element<'a, Message> {
    let code = text(user_code).size(32).font(fonts::JetBrainsMono::SEMI_BOLD).color(color::primary());
    let hint = muted(lang::t_with("settings.lodestone.waiting_hint", &[("url", verification_uri)]));
    let buttons = row![
        TextButton::labeled_icon(Icon::lucide().copy(), lang::t("settings.lodestone.copy_code"), Variant::Ghost)
            .on_press(Message::Lodestone(Action::CopyCode)),
        TextButton::labeled_icon(Icon::lucide().external_link(), lang::t("settings.lodestone.open_browser"), Variant::Ghost)
            .on_press(Message::Lodestone(Action::OpenBrowser)),
        Space::new().width(Fill),
        TextButton::ghost(lang::t("common.cancel")).on_press(Message::Lodestone(Action::Cancel)),
    ]
    .spacing(12)
    .align_y(alignment::Vertical::Center);
    column![code, hint, buttons].spacing(12).width(Fill).into()
}

/// Signed in: the account's name, this computer's device name, and Sign out.
/// Without a keyring, a note that the sign-in lasts until the launcher closes.
fn signed_in<'a>(name: &'a str, device: &'a str, no_keyring: bool) -> Element<'a, Message> {
    let mut details = column![
        text(name).size(15).font(fonts::Inter::SEMI_BOLD).color(color::text_headline()),
        muted(lang::t_with("settings.lodestone.device", &[("device", device)])),
    ]
    .spacing(4);
    if no_keyring {
        details = details.push(muted(lang::t("settings.lodestone.no_keyring")));
    }
    row![
        container_fill(details.into()),
        TextButton::labeled_icon(Icon::lucide().log_out(), lang::t("settings.lodestone.sign_out"), Variant::Ghost)
            .on_press(Message::Lodestone(Action::SignOut)),
    ]
    .spacing(16)
    .align_y(alignment::Vertical::Center)
    .into()
}

/// Failed: the reason, Try again, and for a full device allowance the page where a device can be removed.
fn failed(failure: &Failure) -> Element<'_, Message> {
    let reason = text(failure.reason()).size(13).font(fonts::Inter::REGULAR).color(color::amber());
    let mut buttons = row![
        TextButton::labeled_icon(Icon::lucide().rotate_ccw(), lang::t("settings.lodestone.try_again"), Variant::Primary)
            .on_press(Message::Lodestone(Action::SignIn)),
    ]
    .spacing(12)
    .align_y(alignment::Vertical::Center);
    if matches!(failure, Failure::DeviceLimit { .. }) {
        buttons = buttons.push(
            TextButton::labeled_icon(
                Icon::lucide().external_link(),
                lang::t("settings.lodestone.manage_devices"),
                Variant::Ghost,
            )
            .on_press(Message::Lodestone(Action::OpenDevicesPage)),
        );
    }
    column![reason, buttons].spacing(12).width(Fill).into()
}

/// `content` stretched to take the row's spare width, so the button after it keeps the right edge.
fn container_fill(content: Element<'_, Message>) -> Element<'_, Message> {
    iced::widget::container(content).width(Fill).into()
}
