//! Ayar modu — solda bölüm listesi, sağda seçili bölüm.
//!
//! Şimdilik tek bölüm var ("Radyo anahtarı"); yeni bölüm `SettingsSection`'a
//! eklenip `section_view`'a bir kol yazılarak gelir.

use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input};
use iced::{Alignment, Element, Fill, Padding};

use crate::key_registry::Robot;
use crate::key_settings::{KeyMsg, KeyPanel, SettingsSection};
use crate::message::Message;
use crate::state::App;
use crate::styles;
use crate::theme::{
    self, CONTROL_HEIGHT, FIELD_PADDING_X, FIELD_PADDING_Y, FONT_LG, FONT_SM, SIDEBAR_WIDTH,
    SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, TITLEBAR_INSET,
};
use crate::view::widgets::{icon_button, section_title, separator};

/// Etiket sütunu genişliği (ayrıntı satırları).
const LABEL_WIDTH: f32 = 120.0;

pub fn view(app: &App) -> Element<'_, Message> {
    row![nav(app), section_view(app)].height(Fill).into()
}

/// Sol bölüm listesi + mod menüsüne dönüş.
fn nav(app: &App) -> Element<'_, Message> {
    let sections = SettingsSection::ALL.iter().map(|section| {
        button(text(section.label()).size(FONT_SM))
            .width(Fill)
            .height(CONTROL_HEIGHT)
            .style(styles::segment(*section == app.settings_section))
            .on_press(Message::SettingsSectionSelected(*section))
            .into()
    });

    // İş portu tutarken dönülmez: sürüşe geçilip aynı port açılabilirdi.
    let back = button(text("← Mod menüsü").size(FONT_SM))
        .width(Fill)
        .height(CONTROL_HEIGHT)
        .style(styles::ghost)
        .on_press_maybe(
            app.key_panel
                .busy
                .is_none()
                .then_some(Message::ModeMenuRequested),
        );

    let content = column![
        section_title("AYARLAR"),
        column(sections).spacing(SPACE_SM),
        container(back).height(Fill).align_bottom(Fill),
    ]
    .spacing(SPACE_LG);

    container(content)
        .width(SIDEBAR_WIDTH * 0.75)
        .height(Fill)
        .padding(Padding::new(SPACE_XL).top(SPACE_XL + TITLEBAR_INSET))
        .style(styles::sidebar)
        .into()
}

fn section_view(app: &App) -> Element<'_, Message> {
    let body = match app.settings_section {
        SettingsSection::RadioKey => radio_key(app),
    };
    container(scrollable(body).height(Fill))
        .width(Fill)
        .height(Fill)
        .padding(Padding::new(SPACE_XL).top(SPACE_XL + TITLEBAR_INSET))
        .style(styles::page)
        .into()
}

// ── Radyo anahtarı ──────────────────────────────────────

fn radio_key(app: &App) -> Element<'_, Message> {
    let panel = &app.key_panel;
    let mut content = column![
        text("Radyo anahtarı").size(FONT_LG),
        text(
            "Her robotun kendi anahtarı var. Anahtar bir kez TCU'ya, sonra her kumandaya \
             sıradaki numarayla yüklenir. Kumanda değişirse aynı anahtar yeni kumandaya \
             yeni numarayla yüklenir; kumanda kaybolursa anahtarı yenileyin."
        )
        .size(FONT_SM)
        .style(styles::text_secondary),
        port_row(app),
        separator(),
    ]
    .spacing(SPACE_LG);

    if panel.registry.is_none() {
        // Kayıt okunamadı: bozuk dosyanın üstüne yazmamak için her şey kilitli.
        return content.push(status_line(panel)).into();
    }

    content = content.push(robot_list(panel)).push(new_robot_row(panel));
    if let Some(robot) = panel.selected_robot() {
        content = content
            .push(separator())
            .push(robot_details(panel, robot))
            .push(actions(app, robot));
    }
    content.push(status_line(panel)).into()
}

fn port_row(app: &App) -> Element<'_, Message> {
    row![
        text("Seri port:")
            .size(FONT_SM)
            .width(LABEL_WIDTH)
            .style(styles::text_secondary),
        pick_list(
            app.available_ports.as_slice(),
            app.serial_port.as_ref(),
            Message::PortSelected,
        )
        .placeholder("TCU ya da kumandanın portu")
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

fn robot_list(panel: &KeyPanel) -> Element<'_, Message> {
    let Some(registry) = &panel.registry else {
        return column![].into();
    };
    if registry.robots.is_empty() {
        return text("Kayıtlı robot yok — aşağıdan ekleyin.")
            .size(FONT_SM)
            .style(styles::text_tertiary)
            .into();
    }
    let buttons = registry.robots.iter().enumerate().map(|(index, robot)| {
        button(text(robot.name.as_str()).size(FONT_SM))
            .height(CONTROL_HEIGHT)
            .style(styles::segment(panel.selected == Some(index)))
            .on_press_maybe(
                panel
                    .busy
                    .is_none()
                    .then_some(Message::Key(KeyMsg::RobotSelected(index))),
            )
            .into()
    });
    column![
        section_title("ROBOTLAR"),
        row(buttons).spacing(SPACE_SM).wrap()
    ]
    .spacing(SPACE_MD)
    .into()
}

fn new_robot_row(panel: &KeyPanel) -> Element<'_, Message> {
    let can_add = panel.is_idle() && !panel.new_name.trim().is_empty();
    row![
        text_input("Yeni robot adı", &panel.new_name)
            .on_input(|name| Message::Key(KeyMsg::NewNameChanged(name)))
            .padding([FIELD_PADDING_Y, FIELD_PADDING_X])
            .size(FONT_SM)
            .style(styles::input)
            .width(Fill),
        button(text("Yeni robot").size(FONT_SM).center())
            .height(CONTROL_HEIGHT)
            .style(styles::accent)
            .on_press_maybe(can_add.then_some(Message::Key(KeyMsg::NewRobotPressed))),
    ]
    .spacing(SPACE_SM)
    .align_y(Alignment::Center)
    .into()
}

fn robot_details<'a>(panel: &'a KeyPanel, robot: &'a Robot) -> Element<'a, Message> {
    let key: String = if panel.reveal_key {
        robot.key_hex.clone()
    } else {
        "•".repeat(robot.key_hex.len())
    };
    let remaining = robot.remaining_numbers();

    let mut details = column![
        detail("KCV", robot.kcv.clone().unwrap_or_else(|| "—".into())),
        detail("Oluşturma", robot.created_at.clone()),
        detail(
            "TCU",
            robot
                .tcu_loaded_at
                .clone()
                .unwrap_or_else(|| "yüklenmedi".into())
        ),
        detail(
            "Sıradaki no",
            if remaining == 0 {
                "yok — anahtarı yenileyin".into()
            } else {
                format!("{} ({remaining} numara kaldı)", robot.next_rc_no)
            }
        ),
        row![
            text("Anahtar")
                .size(FONT_SM)
                .width(LABEL_WIDTH)
                .style(styles::text_secondary),
            text(key).size(FONT_SM).font(theme::mono()).width(Fill),
            button(text(if panel.reveal_key { "Gizle" } else { "Göster" }).size(FONT_SM))
                .style(styles::ghost)
                .on_press(Message::Key(KeyMsg::KeyRevealToggled)),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_SM);

    if !robot.remotes.is_empty() {
        details = details.push(section_title("KUMANDALAR"));
        for remote in &robot.remotes {
            let label = if remote.label.is_empty() {
                "(etiketsiz)"
            } else {
                remote.label.as_str()
            };
            let state = if remote.retired {
                " · eski anahtar"
            } else {
                ""
            };
            details = details.push(
                text(format!(
                    "no {} · {label} · {}{state}",
                    remote.no, remote.loaded_at
                ))
                .size(FONT_SM)
                .style(if remote.retired {
                    styles::text_tertiary
                } else {
                    styles::text_primary
                }),
            );
        }
    }
    details.into()
}

fn detail<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    row![
        text(label)
            .size(FONT_SM)
            .width(LABEL_WIDTH)
            .style(styles::text_secondary),
        text(value).size(FONT_SM).font(theme::mono()),
    ]
    .into()
}

fn actions<'a>(app: &'a App, robot: &'a Robot) -> Element<'a, Message> {
    let panel = &app.key_panel;
    let ready = panel.is_idle() && app.serial_port.is_some();
    let key_action = |msg: KeyMsg, enabled: bool| enabled.then_some(Message::Key(msg));

    let board_row = row![
        action_button(
            "TCU'ya yükle",
            styles::accent,
            key_action(KeyMsg::TcuLoadPressed, ready)
        ),
        action_button(
            "Doğrula",
            styles::secondary,
            key_action(KeyMsg::VerifyPressed, ready)
        ),
    ]
    .spacing(SPACE_SM);

    let remote_row = row![
        text_input("Kumanda etiketi (isteğe bağlı)", &panel.remote_label)
            .on_input(|label| Message::Key(KeyMsg::RemoteLabelChanged(label)))
            .padding([FIELD_PADDING_Y, FIELD_PADDING_X])
            .size(FONT_SM)
            .style(styles::input)
            .width(Fill),
        action_button(
            "Kumandaya yükle",
            styles::accent,
            key_action(
                KeyMsg::RemoteLoadPressed,
                ready && robot.remaining_numbers() > 0
            ),
        ),
    ]
    .spacing(SPACE_SM)
    .align_y(Alignment::Center);

    let renew: Element<'_, Message> = if panel.confirm_renew {
        row![
            text("Eski anahtarlı tüm kumandalar çalışmaz olur. Emin misiniz?")
                .size(FONT_SM)
                .style(styles::text_warning)
                .width(Fill),
            action_button(
                "Yenile",
                styles::danger,
                key_action(KeyMsg::RenewConfirmed, panel.is_idle())
            ),
            action_button(
                "Vazgeç",
                styles::secondary,
                Some(Message::Key(KeyMsg::RenewCancelled))
            ),
        ]
        .spacing(SPACE_SM)
        .align_y(Alignment::Center)
        .into()
    } else {
        action_button(
            "Anahtarı yenile",
            styles::danger,
            key_action(KeyMsg::RenewPressed, panel.is_idle()),
        )
    };

    column![board_row, remote_row, renew]
        .spacing(SPACE_MD)
        .into()
}

fn action_button<'a>(
    label: &'a str,
    style: fn(&iced::Theme, button::Status) -> button::Style,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    button(text(label).size(FONT_SM).center())
        .height(CONTROL_HEIGHT)
        .padding([0.0, SPACE_LG])
        .style(style)
        .on_press_maybe(on_press)
        .into()
}

fn status_line(panel: &KeyPanel) -> Element<'_, Message> {
    let (message, style): (String, fn(&iced::Theme) -> text::Style) =
        match (panel.busy, &panel.status) {
            (Some(label), _) => (label.to_string(), styles::text_accent),
            (None, Some(Ok(note))) => (note.clone(), styles::text_success),
            (None, Some(Err(error))) => (error.clone(), styles::text_error),
            (None, None) => (String::new(), styles::text_secondary),
        };
    text(message).size(FONT_SM).style(style).into()
}
