//! Ayar modu — solda bölüm listesi, sağda seçili bölüm.
//!
//! "Robotlar" bölümü iki katmanlı: önce her robot bir kart; karta tıklayınca
//! robotun kendi ekranı açılır ve ayarları sekmelere bölünür (`RobotTab`).
//! Yeni bölüm `SettingsSection`'a, yeni robot ayarı `RobotTab`'a eklenir.

use iced::widget::{
    button, column, container, pick_list, row, scrollable, stack, text, text_input, Space,
};
use iced::{Alignment, Border, Color, Element, Fill, Padding, Shadow, Theme, Vector};

use super::modal;
use crate::key_registry::Robot;
use crate::key_settings::{self, KeyMsg, KeyPanel, RobotTab, SettingsSection};
use crate::message::Message;
use crate::state::App;
use crate::styles;
use crate::theme::{
    self, CONTROL_HEIGHT, FIELD_PADDING_X, FIELD_PADDING_Y, FONT_LG, FONT_MD, FONT_SM, FONT_XL,
    RADIUS_FULL, SIDEBAR_WIDTH, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, TITLEBAR_INSET,
};
use crate::view::widgets::{icon_button, section_title, separator};

/// Etiket sütunu genişliği (ayrıntı satırları).
const LABEL_WIDTH: f32 = 120.0;
/// Robot kartının boyutu.
const CARD_WIDTH: f32 = 260.0;
/// Material extended FAB yüksekliği.
const FAB_HEIGHT: f32 = 56.0;

type TextStyle = fn(&Theme) -> text::Style;
type ButtonStyle = fn(&Theme, button::Status) -> button::Style;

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
        SettingsSection::Robots => match app.key_panel.selected_robot() {
            Some(robot) => robot_screen(app, robot),
            None => robot_grid(&app.key_panel),
        },
    };
    let page = container(scrollable(body).height(Fill))
        .width(Fill)
        .height(Fill)
        .padding(Padding::new(SPACE_XL).top(SPACE_XL + TITLEBAR_INSET))
        .style(styles::page);

    // Kart listesinde ana eylem yüzen düğme; dialog en üst katman.
    let panel = &app.key_panel;
    let on_grid = panel.selected_robot().is_none() && panel.registry.is_some();
    let mut layers = vec![page.into()];
    if on_grid {
        layers.push(fab(panel));
    }
    if panel.new_robot_open {
        layers.push(new_robot_dialog(panel));
    }
    stack(layers).into()
}

// ── Kart listesi ────────────────────────────────────────

fn robot_grid(panel: &KeyPanel) -> Element<'_, Message> {
    let header = column![
        text("Robotlar").size(FONT_XL),
        text("Her robotun kendi radyo anahtarı var. Ayarlarını görmek için robota tıklayın.")
            .size(FONT_SM)
            .style(styles::text_secondary),
    ]
    .spacing(SPACE_SM);

    let Some(registry) = &panel.registry else {
        // Kayıt okunamadı: bozuk dosyanın üstüne yazmamak için her şey kilitli.
        return column![header, status_line(panel)].spacing(SPACE_LG).into();
    };

    let cards: Element<'_, Message> = if registry.robots.is_empty() {
        text("Henüz robot yok — sağ alttaki “Yeni robot” ile ekleyin.")
            .size(FONT_SM)
            .style(styles::text_tertiary)
            .into()
    } else {
        row(registry
            .robots
            .iter()
            .enumerate()
            .map(|(index, robot)| robot_card(panel, index, robot)))
        .spacing(SPACE_LG)
        .wrap()
        .into()
    };

    column![
        header,
        cards,
        status_line(panel),
        // Yüzen düğme son satırı örtmesin.
        Space::new().height(FAB_HEIGHT + SPACE_XL),
    ]
    .spacing(SPACE_LG)
    .into()
}

fn robot_card<'a>(panel: &KeyPanel, index: usize, robot: &'a Robot) -> Element<'a, Message> {
    let active = robot.remotes.iter().filter(|r| !r.retired).count();
    let (tcu, tcu_style): (&str, TextStyle) = if robot.tcu_loaded_at.is_some() {
        ("TCU yüklü", styles::text_success)
    } else {
        ("TCU yüklenmedi", styles::text_warning)
    };

    let body = column![
        text(robot.name.as_str()).size(FONT_LG),
        text(tcu).size(FONT_SM).style(tcu_style),
        text(format!(
            "{active} kumanda · {} numara kaldı",
            robot.remaining_numbers()
        ))
        .size(FONT_SM)
        .style(styles::text_secondary),
        text(format!("KCV {}", robot.kcv.as_deref().unwrap_or("—")))
            .size(FONT_SM)
            .font(theme::mono())
            .style(styles::text_tertiary),
    ]
    .spacing(SPACE_SM);

    button(body)
        .width(CARD_WIDTH)
        .padding(SPACE_LG)
        .style(styles::secondary)
        .on_press_maybe(
            panel
                .busy
                .is_none()
                .then_some(Message::Key(KeyMsg::RobotSelected(index))),
        )
        .into()
}

/// Material "extended FAB": sağ altta yüzen, gölgeli hap düğme.
fn fab(panel: &KeyPanel) -> Element<'_, Message> {
    let button = button(
        text("+  Yeni robot")
            .size(FONT_MD)
            .align_y(Alignment::Center),
    )
    .height(FAB_HEIGHT)
    .padding([0.0, SPACE_XL + SPACE_SM])
    .style(|theme: &Theme, status| {
        let base = styles::accent(theme, status);
        button::Style {
            border: Border {
                radius: RADIUS_FULL.into(),
                ..base.border
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..base
        }
    })
    .on_press_maybe(
        panel
            .is_idle()
            .then_some(Message::Key(KeyMsg::NewRobotOpened)),
    );

    container(button)
        .align_right(Fill)
        .align_bottom(Fill)
        .padding(SPACE_XL + SPACE_SM)
        .into()
}

/// Ad soran dialog; Enter ya da "Ekle" robotu ekler ve ekranını açar.
fn new_robot_dialog(panel: &KeyPanel) -> Element<'_, Message> {
    let can_add = panel.is_idle() && !panel.new_name.trim().is_empty();
    let add = can_add.then_some(Message::Key(KeyMsg::NewRobotPressed));
    let error: Element<'_, Message> = match &panel.status {
        Some(Err(error)) => text(error.as_str())
            .size(FONT_SM)
            .style(styles::text_error)
            .into(),
        _ => Space::new().into(),
    };

    let body = column![
        text("Yeni robot").size(FONT_XL),
        text("Robota yeni bir radyo anahtarı üretilir. Sonra TCU'ya ve kumandaya yüklersiniz.")
            .size(FONT_SM)
            .style(styles::text_secondary),
        text_input("Robot adı", &panel.new_name)
            .id(key_settings::new_robot_input_id())
            .on_input(|name| Message::Key(KeyMsg::NewNameChanged(name)))
            .on_submit_maybe(add.clone())
            .padding([FIELD_PADDING_Y, FIELD_PADDING_X])
            .size(FONT_SM)
            .style(styles::input),
        error,
        row![
            Space::new().width(Fill),
            action_button(
                "Vazgeç",
                styles::ghost,
                Some(Message::Key(KeyMsg::NewRobotCancelled))
            ),
            action_button("Ekle", styles::accent, add),
        ]
        .spacing(SPACE_SM),
    ]
    .spacing(SPACE_LG);

    modal::scrim(modal::panel(body), Message::Key(KeyMsg::NewRobotCancelled))
}

// ── Robot ekranı ────────────────────────────────────────

fn robot_screen<'a>(app: &'a App, robot: &'a Robot) -> Element<'a, Message> {
    let panel = &app.key_panel;
    let header = row![
        button(text("← Robotlar").size(FONT_SM))
            .height(CONTROL_HEIGHT)
            .style(styles::ghost)
            .on_press(Message::Key(KeyMsg::RobotClosed)),
        text(robot.name.as_str()).size(FONT_XL),
    ]
    .spacing(SPACE_LG)
    .align_y(Alignment::Center);

    let tabs = row(RobotTab::ALL.iter().map(|tab| {
        button(text(tab.label()).size(FONT_SM).center())
            .width(120.0)
            .height(CONTROL_HEIGHT)
            .style(styles::segment(*tab == panel.robot_tab))
            .on_press(Message::Key(KeyMsg::RobotTabSelected(*tab)))
            .into()
    }))
    .spacing(SPACE_SM);

    let body = match panel.robot_tab {
        RobotTab::Key => key_tab(app, robot),
        RobotTab::Remotes => remotes_tab(app, robot),
    };

    column![
        header,
        tabs,
        separator(),
        port_row(app),
        body,
        status_line(panel)
    ]
    .spacing(SPACE_LG)
    .into()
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

/// Kart işleri için ortak kapı: kayıt yüklü, iş yok, port seçili.
fn board_ready(app: &App) -> bool {
    app.key_panel.is_idle() && app.serial_port.is_some()
}

fn key_tab<'a>(app: &'a App, robot: &'a Robot) -> Element<'a, Message> {
    let panel = &app.key_panel;
    let ready = board_ready(app);
    let key: String = if panel.reveal_key {
        robot.key_hex.clone()
    } else {
        "•".repeat(robot.key_hex.len())
    };

    let details = column![
        detail("KCV", robot.kcv.clone().unwrap_or_else(|| "—".into())),
        detail("Oluşturma", robot.created_at.clone()),
        detail(
            "TCU",
            robot
                .tcu_loaded_at
                .clone()
                .unwrap_or_else(|| "yüklenmedi".into())
        ),
        row![
            text("Anahtar")
                .size(FONT_SM)
                .width(LABEL_WIDTH)
                .style(styles::text_secondary),
            text(key).size(FONT_SM).font(theme::mono()),
            button(text(if panel.reveal_key { "Gizle" } else { "Göster" }).size(FONT_SM))
                .style(styles::ghost)
                .on_press(Message::Key(KeyMsg::KeyRevealToggled)),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_SM);

    let board = row![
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

    column![
        card(column![section_title("ANAHTAR"), details, board].spacing(SPACE_MD)),
        card(
            column![
                section_title("ANAHTARI YENİLE"),
                text("Kumanda kaybolur ya da çalınırsa: yeni anahtar üretilir, TCU'ya ve kalan kumandalara yeniden yüklenir.")
                    .size(FONT_SM)
                    .style(styles::text_secondary),
                renew_row(panel),
            ]
            .spacing(SPACE_MD)
        ),
    ]
    .spacing(SPACE_LG)
    .into()
}

fn renew_row(panel: &KeyPanel) -> Element<'_, Message> {
    if !panel.confirm_renew {
        return action_button(
            "Anahtarı yenile",
            styles::danger,
            key_action(KeyMsg::RenewPressed, panel.is_idle()),
        );
    }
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
}

fn remotes_tab<'a>(app: &'a App, robot: &'a Robot) -> Element<'a, Message> {
    let panel = &app.key_panel;
    let remaining = robot.remaining_numbers();
    let next = if remaining == 0 {
        "Numara kalmadı — Anahtar sekmesinden anahtarı yenileyin.".to_string()
    } else {
        format!(
            "Sıradaki kumanda numarası {} ({remaining} numara kaldı).",
            robot.next_rc_no
        )
    };

    let load = card(
        column![
            section_title("YENİ KUMANDA"),
            text(next).size(FONT_SM).style(styles::text_secondary),
            row![
                text_input("Kumanda etiketi (isteğe bağlı)", &panel.remote_label)
                    .on_input(|label| Message::Key(KeyMsg::RemoteLabelChanged(label)))
                    .padding([FIELD_PADDING_Y, FIELD_PADDING_X])
                    .size(FONT_SM)
                    .style(styles::input)
                    .width(Fill),
                action_button(
                    "Kumandaya yükle",
                    styles::accent,
                    key_action(KeyMsg::RemoteLoadPressed, board_ready(app) && remaining > 0),
                ),
            ]
            .spacing(SPACE_SM)
            .align_y(Alignment::Center),
        ]
        .spacing(SPACE_MD),
    );

    let history: Element<'_, Message> = if robot.remotes.is_empty() {
        text("Henüz kumanda yüklenmedi.")
            .size(FONT_SM)
            .style(styles::text_tertiary)
            .into()
    } else {
        column(robot.remotes.iter().rev().map(|remote| {
            let label = if remote.label.is_empty() {
                "(etiketsiz)"
            } else {
                remote.label.as_str()
            };
            let (state, style): (&str, TextStyle) = if remote.retired {
                (" · eski anahtar", styles::text_tertiary)
            } else {
                ("", styles::text_primary)
            };
            text(format!(
                "no {} · {label} · {}{state}",
                remote.no, remote.loaded_at
            ))
            .size(FONT_SM)
            .font(theme::mono())
            .style(style)
            .into()
        }))
        .spacing(SPACE_SM)
        .into()
    };

    column![
        load,
        card(column![section_title("KUMANDA GEÇMİŞİ"), history].spacing(SPACE_MD)),
    ]
    .spacing(SPACE_LG)
    .into()
}

// ── Ortak parçalar ──────────────────────────────────────

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Fill)
        .padding(SPACE_LG)
        .style(styles::card)
        .into()
}

fn key_action(msg: KeyMsg, enabled: bool) -> Option<Message> {
    enabled.then_some(Message::Key(msg))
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

fn action_button<'a>(
    label: &'a str,
    style: ButtonStyle,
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
    let (message, style): (String, TextStyle) = match (panel.busy, &panel.status) {
        (Some(label), _) => (label.to_string(), styles::text_accent),
        (None, Some(Ok(note))) => (note.clone(), styles::text_success),
        (None, Some(Err(error))) => (error.clone(), styles::text_error),
        (None, None) => (String::new(), styles::text_secondary),
    };
    text(message).size(FONT_SM).style(style).into()
}
