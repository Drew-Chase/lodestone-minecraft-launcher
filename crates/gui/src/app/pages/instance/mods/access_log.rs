//! The Mods tab's access log dialog: one mod's activity table (see `pages/instance/activity`) in a modal.

use aurora_leaf::Icon;
use iced::Element;

use crate::app::components::modal::Modal;
use crate::app::lang;
use crate::app::pages::instance::activity::view::{body, footer};
use crate::app::pages::instance::activity::{AccessLog, LogMessage};
use crate::app::theme::color;

/// The width of the dialog's card: wide enough for a path beside its counts.
const WIDTH: f32 = 940.0;

/// The dialog's card.
pub fn view(dialog: &AccessLog) -> Element<'_, LogMessage> {
    Modal::new(lang::t_with("activity.title", &[("name", dialog.name.as_str())]), body(dialog))
        .subtitle(lang::t("activity.subtitle"))
        .icon(Icon::lucide().activity(), color::primary(), color::primary_tint())
        .footer(footer(dialog))
        .on_close(LogMessage::Close)
        .close_on_scrim(true)
        .width(WIDTH)
        .into()
}
