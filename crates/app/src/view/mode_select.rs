//! Açılış ekranı — Sürüş ya da Ayar.
//!
//! İki büyük kart; Sürüş mevcut kontrol ekranını açar, Ayar masaüstü ayar
//! yazılımını (radyo anahtarı, ileride diğer parametreler). Ayar yalnızca
//! sürüş hattı kapalıyken seçilebilir: aynı seri portu kabuk için açıyor.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Fill, Padding};

use crate::message::{Message, Screen};
use crate::state::App;
use crate::styles;
use crate::theme::{FONT_LG, FONT_SM, FONT_XL, SPACE_LG, SPACE_MD, SPACE_XL, TITLEBAR_INSET};

/// Mod kartının boyutu.
const CARD_WIDTH: f32 = 280.0;
const CARD_HEIGHT: f32 = 180.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let settings_hint = if app.is_link_idle() {
        "Radyo anahtarı ve cihaz ayarları"
    } else {
        "Önce sürüş bağlantısını kesin"
    };

    let cards = row![
        mode_card(
            "Sürüş",
            "Kamera, harita ve motor kontrolü",
            Some(Message::ScreenChosen(Screen::Drive)),
        ),
        mode_card(
            "Ayar",
            settings_hint,
            app.is_link_idle()
                .then_some(Message::ScreenChosen(Screen::Settings)),
        ),
    ]
    .spacing(SPACE_XL);

    let content = column![
        text("YÖRÜ-K").size(FONT_XL).style(styles::text_primary),
        text("Mod seçin")
            .size(FONT_SM)
            .style(styles::text_secondary),
        cards,
    ]
    .spacing(SPACE_LG)
    .align_x(Alignment::Center);

    container(content)
        .center(Fill)
        .padding(Padding::ZERO.top(TITLEBAR_INSET))
        .into()
}

/// Büyük seçim kartı; `on_press` `None` ise pasif.
fn mode_card<'a>(title: &'a str, hint: &'a str, on_press: Option<Message>) -> Element<'a, Message> {
    let body = column![
        text(title).size(FONT_LG),
        text(hint).size(FONT_SM).style(styles::text_secondary),
    ]
    .spacing(SPACE_MD)
    .align_x(Alignment::Center);

    button(container(body).center(Fill))
        .width(CARD_WIDTH)
        .height(CARD_HEIGHT)
        .style(styles::secondary)
        .on_press_maybe(on_press)
        .into()
}
