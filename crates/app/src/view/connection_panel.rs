//! Bağlantı paneli — Slint `components/connection_panel.slint` karşılığı.

use iced::widget::{button, column, pick_list, row, text};
use iced::{Alignment, Element, Fill, Theme};

use crate::message::Message;
use crate::state::App;
use crate::styles;
use crate::theme::{
    Tokens, CONTROL_HEIGHT, FIELD_PADDING_X, FIELD_PADDING_Y, FONT_SM, SPACE_MD, SPACE_SM,
};
use crate::view::widgets::{icon_button, section_title, status_chip};

/// Seri port satırındaki "Port:" etiketinin genişliği (Slint: 34px).
const LABEL_WIDTH: f32 = 34.0;

/// Seri bağlantının kullanıcıya görünen adı.
///
/// Aynı bağlantı iki ayrı yerde iki ayrı isimle yazılıyordu: burada "Seri Port",
/// durum çubuğunda (`view/status_bar.rs`) İngilizce "Serial". Arayüz Türkçe
/// olduğu için Türkçe biçim kazandı. Durum çubuğu da bu adı kullanmalı — iki farklı isim
/// aynı durumu iki ayrı bağlantı gibi gösteriyordu.
const SERIAL_LABEL: &str = "Seri Port";

type ButtonStyleFn = fn(&Theme, button::Status) -> button::Style;
type TextStyleFn = fn(&Theme) -> text::Style;

pub fn view(app: &App) -> Element<'_, Message> {
    column![
        section_title("BAĞLANTI"),
        endpoint_fields(app),
        connect_button(app),
        status_line(app),
    ]
    .spacing(SPACE_MD)
    .into()
}

/// Seri port seçici.
fn endpoint_fields(app: &App) -> Element<'_, Message> {
    if app.available_ports.is_empty() {
        // Boş `pick_list` açıldığında boş bir menü gösteriyordu: liste gerçekten
        // boş mu, yoksa yenilenmedi mi — ayırt edilemiyordu. ↻ düğmesi kalıyor.
        row![
            text("Seri port bulunamadı — kabloyu takıp ↻ ile yenileyin")
                .size(FONT_SM)
                .style(styles::text_secondary)
                .width(Fill),
            icon_button("↻", Some(Message::PortsRefreshRequested)),
        ]
        .spacing(SPACE_SM)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            text("Port:")
                .size(FONT_SM)
                .width(LABEL_WIDTH)
                .style(styles::text_secondary),
            pick_list(
                app.available_ports.as_slice(),
                app.serial_port.as_ref(),
                Message::PortSelected,
            )
            .placeholder("Port seçin")
            .text_size(FONT_SM)
            .padding([FIELD_PADDING_Y, FIELD_PADDING_X])
            .style(styles::field)
            .width(Fill),
            icon_button("↻", Some(Message::PortsRefreshRequested)),
        ]
        .spacing(SPACE_SM)
        .align_y(Alignment::Center)
        .into()
    }
}

/// BAĞLAN / BAĞLANTIYI KES.
fn connect_button(app: &App) -> Element<'_, Message> {
    let (label, message, style): (&str, Option<Message>, ButtonStyleFn) = if app.connected {
        (
            "BAĞLANTIYI KES",
            Some(Message::DisconnectPressed),
            styles::secondary,
        )
    } else if app.connecting {
        // Kilitli: ikinci basış aynı hedefe ikinci bir bağlantı denemesi
        // başlatır. Seri port açılışı gözle görülür sürüyor,
        // etiket olmadan BAĞLAN hiçbir şey yapmamış gibi görünüyordu.
        ("BAĞLANIYOR…", None, styles::accent)
    } else {
        (
            "BAĞLAN",
            app.can_connect().then_some(Message::ConnectPressed),
            styles::accent,
        )
    };

    button(text(label).size(FONT_SM).center())
        .width(Fill)
        .height(CONTROL_HEIGHT)
        .style(style)
        .on_press_maybe(message)
        .into()
}

/// Nokta + "Seri Port — Bağlı" satırı.
fn status_line(app: &App) -> Element<'_, Message> {
    let tokens = if app.is_dark {
        Tokens::dark()
    } else {
        Tokens::light()
    };

    let kind = SERIAL_LABEL;

    let (color, label, style): (_, _, TextStyleFn) = if app.connected {
        (
            tokens.sensor_online,
            format!("{kind} — Bağlı"),
            styles::text_success,
        )
    } else if app.connecting {
        // Üçüncü bir durum: ne bağlı ne kopuk. Kırmızı nokta yanlış bilgi
        // verirdi (hata yok), yeşil de (bağlantı yok) — bekleme tonu.
        (
            tokens.sensor_warning,
            format!("{kind} — Bağlanıyor…"),
            styles::text_warning,
        )
    } else {
        (
            tokens.motor_stopped,
            "Bağlantı yok".to_string(),
            styles::text_tertiary,
        )
    };

    // Nokta çapı ve noktayla etiket arası boşluk `status_chip` içinde sabit:
    // buradaki 10 px, durum çubuğundaki 8 px'lik noktalarla yan yana düştüğünde
    // çap bilgi taşıyormuş gibi görünüyordu.
    status_chip(color, label, FONT_SM, style)
}
