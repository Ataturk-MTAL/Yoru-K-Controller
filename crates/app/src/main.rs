//! Yörü-K Kontrolcü — iced arayüzü.
//!
//! Slint sürümüyle (`crates/app`) aynı protokol/transport/control katmanlarını
//! kullanır; değişen yalnızca sunum katmanıdır.

mod backend;
mod camera;
mod canvas_cache;
mod key_registry;
mod key_settings;
mod map;
mod message;
mod state;
mod styles;
mod theme;
mod update;
mod view;

use iced::keyboard::{self, key::Named, Key};
use iced::{event, mouse, window, Event, Font, Size, Subscription, Task};

use backend::Backend;
use camera::Camera;
use message::{Dir, Message, Modal, Screen, Step, Tab};
use state::App;

/// Başlangıç pencere boyutu (Slint: `preferred-width/height`).
const WINDOW_SIZE: Size = Size::new(1280.0, 960.0);
/// En küçük pencere boyutu (Slint: `min-width/height`).
const MIN_WINDOW_SIZE: Size = Size::new(1024.0, 768.0);

fn main() -> iced::Result {
    #[cfg(debug_assertions)]
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                // Hedef, crate adıyla aynı olmalı: `app-iced` → `app` yeniden
                // adlandırmasından sonra eski hedef hiçbir satırı eşleştirmiyordu.
                .add_directive("app=debug".parse().expect("geçersiz log filtresi")),
        )
        .init();

    // `tokio::task::spawn_blocking` (port/kamera listesi, anahtar ayarları,
    // harita döşemeleri) bir tokio runtime bağlamı ister; bu guard ana
    // thread'e o bağlamı verir. Guard `run()` boyunca canlı kalmalıdır.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime başlatılamadı");
    let _runtime_guard = runtime.enter();

    iced::application(boot, update::update, view::view)
        .title("Yörü-K Kontrolcü")
        .theme(App::theme)
        .subscription(subscription)
        .window(window::Settings {
            size: WINDOW_SIZE,
            min_size: Some(MIN_WINDOW_SIZE),
            // Kapatma isteğini kendimiz karşılıyoruz: çıkmadan önce robota
            // STOP gitmeli, yoksa motor son hızında kalır.
            exit_on_close_request: false,
            platform_specific: platform_settings(),
            ..window::Settings::default()
        })
        .font(include_bytes!("../assets/fonts/Saira-Regular.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/Saira-Medium.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/Saira-SemiBold.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/SpaceMono-Regular.ttf").as_slice())
        .default_font(Font::with_name("Saira"))
        .run()
}

/// macOS: içerik alanı başlık çubuğunun altına uzatılır.
///
/// Uygulamanın kendi araç çubuğu kaldırıldı (bkz. `view::island`); üstte tek
/// şerit kalsın diye o şeridin işini sistemin başlık çubuğu görüyor. Üç ayar
/// birlikte çalışıyor:
///
/// * `fullsize_content_view` — içerik pencerenin en üstünden başlar
/// * `titlebar_transparent` — başlık çubuğunun zemini içeriği örtmez
/// * `title_hidden` — "Yörü-K Kontrolcü" yazısı gizlenir, yoksa ortada duran
///   ada ile aynı yere düşerdi
///
/// Trafik ışıkları (kapat/küçült/tam ekran) yerinde kalır ve ilk ~28 px hâlâ
/// sistemin sürükleme bandıdır — bu yüzden hiçbir kontrol oraya konmuyor
/// (`theme::TITLEBAR_INSET`). Pencereyi sürükleme yeteneği de böyle korunuyor:
/// kendi `window::drag` bölgemizi yazsaydık, harita canvas'ının üstünde fare
/// olaylarını yutan bir katman doğardı.
#[cfg(target_os = "macos")]
fn platform_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific {
        title_hidden: true,
        titlebar_transparent: true,
        fullsize_content_view: true,
    }
}

/// Diğer platformlar: sistem başlık çubuğu olduğu gibi kalır.
///
/// Windows'ta iced başlık çubuğuna içerik koymaya izin vermiyor
/// (`iced_core::window::settings::windows::PlatformSpecific` yalnızca
/// `drag_and_drop`, `skip_taskbar`, `undecorated_shadow`, `corner_preference`
/// sunuyor); aynı görünüm için `decorations: false` ile kendi başlık şeridimizi
/// çizmek gerekirdi — snap, çift tıkla büyüt ve sistem menüsü dahil. Kalıcı bir
/// bakım yükü; ada zaten her platformda yüzüyor, tek fark üstünde sistemin
/// kendi şeridinin durması.
#[cfg(not(target_os = "macos"))]
fn platform_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific::default()
}

/// Boot — arka plan thread'lerini kurar, port ve kamera listelerini yükler.
fn boot() -> (App, Task<Message>) {
    let backend = Backend::start();
    let camera = Camera::start_pipeline();

    let app = App::new(backend, camera);
    let load_keys = key_settings::load_registry(&app.key_panel);
    (
        app,
        Task::batch([
            Task::perform(backend::list_serial_ports(), Message::PortsLoaded),
            Task::perform(camera::list_cameras(), Message::CamerasLoaded),
            load_keys,
        ]),
    )
}

fn subscription(app: &App) -> Subscription<Message> {
    let mut subscriptions = vec![
        backend::events().map(Message::Robot),
        camera::updates().map(Message::Camera),
        window::close_requests().map(|_id| Message::CloseRequested),
    ];

    // Sürüş kısayolları yalnızca Sürüş ekranında: ayar ekranında harf yazmak
    // (robot adı, kumanda etiketi) robotu hareket ettirmemeli. Diğer ekranlara
    // yalnızca sürüş hattı kapalıyken geçilebildiği için acil durdurmaya da
    // orada ihtiyaç yok.
    if app.screen == Screen::Drive {
        subscriptions.push(hotkeys());
    }

    // Joystick sürüklenirken fare bırakması canvas'a ulaşmayabilir: imleç
    // başka bir widget'ın üstündeyse olayı o yutar ve bilek merkeze dönmez.
    // Sürükleme sürerken bırakmayı global olarak dinliyoruz.
    if app.joystick.dragging {
        subscriptions.push(pointer_release());
    }

    Subscription::batch(subscriptions)
}

/// Sol fare tuşunun bırakılması — hangi widget yutarsa yutsun yakalanır.
fn pointer_release() -> Subscription<Message> {
    event::listen_with(|event, _status, _window| match event {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::JoystickReleased)
        }
        _ => None,
    })
}

/// Klavye kısayolları — Slint `FocusScope` `key-pressed/released` karşılığı.
///
/// `listen_with` bir **fn pointer** ister; yakalayan closure kabul edilmez.
fn hotkeys() -> Subscription<Message> {
    event::listen_with(|event, status, _window| {
        // Acil durdurma odağa bakmaz. `text_input` boşluk karakterini metne
        // ekleyip olayı yutuyor (`iced_widget/src/text_input.rs:1015-1032`:
        // `' '.is_control()` false), yani host alanı odaktayken aşağıdaki
        // `Captured` kontrolü Space'i sessizce yiyordu — motor çalışırken
        // belgelenmiş acil kısayol odağa göre ölüyordu. Boşluk ne geçerli bir
        // IPv4 adresinde ne de port numarasında yer alır; alan bir boşluk almış
        // olsa bile durdurma her zaman kazanır.
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Space),
            ..
        }) = &event
        {
            return Some(Message::EmergencyStop);
        }

        // Diğer tuşlarda odaktaki metin alanı kazanır — IP adresi yazarken
        // robotun hareket etmesini engeller.
        if status == event::Status::Captured {
            return None;
        }

        match event {
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => on_key_down(key),
            Event::Keyboard(keyboard::Event::KeyReleased { key, .. }) => on_key_up(key),
            _ => None,
        }
    })
}

fn on_key_down(key: Key) -> Option<Message> {
    if let Some(dir) = direction(&key) {
        return Some(Message::DirPressed(dir));
    }

    match key {
        Key::Named(Named::Space) => Some(Message::EmergencyStop),
        Key::Named(Named::Escape) => Some(Message::ModalClosed),
        // Bağlan/kes ve liste yenileme, masaüstü uygulamalarının alışılmış
        // tuşlarında: Enter birincil eylemi onaylar, F5 yeniler.
        Key::Named(Named::Enter) => Some(Message::ConnectionToggleRequested),
        Key::Named(Named::F5) => Some(Message::RefreshRequested),
        Key::Character(c) => match c.as_str() {
            "1" => Some(Message::GearSelected(1)),
            "2" => Some(Message::GearSelected(2)),
            "3" => Some(Message::GearSelected(3)),
            "l" | "L" => Some(Message::LightToggled),
            "b" | "B" => Some(Message::BrakeToggled),
            "c" | "C" => Some(Message::TabSelected(Tab::Camera)),
            "m" | "M" => Some(Message::TabSelected(Tab::Map)),
            "t" | "T" => Some(Message::ThemeToggled),
            // Sürüş harflerinden (W/A/S/D) uzak duran, kalan serbest harfler.
            // "Motor BAŞLAT" için `m` alınamazdı: `m` Harita sekmesi.
            "r" | "R" => Some(Message::MotorStartRequested),
            "v" | "V" => Some(Message::CameraToggleRequested),
            "n" | "N" => Some(Message::DetectionToggled),
            "g" | "G" => Some(Message::GpsToggled),
            // Gönderim aralığı köşeli parantezlerde; `−`/`+` haritanın zoom'u.
            // İkisi de aynı tuşlara düşseydi, panelde bir sayı harita
            // sekmesinde başka bir sayıyı değiştiriyor olurdu.
            "[" => Some(Message::IntervalStepped(Step::Down)),
            "]" => Some(Message::IntervalStepped(Step::Up)),
            // `=` de kabul: klavye düzenlerinin çoğunda `+` Shift'li.
            "+" | "=" => Some(Message::MapZoomStepped(Step::Up)),
            "-" => Some(Message::MapZoomStepped(Step::Down)),
            // Sol/sağ ters — tuşların klavyedeki sol/sağ sırası, kontrolün
            // sol/sağ motoruyla eşleşiyor.
            "," => Some(Message::ReverseLeftToggled),
            "." => Some(Message::ReverseRightToggled),
            "?" => Some(Message::ModalOpened(Modal::Shortcuts)),
            _ => None,
        },
        _ => None,
    }
}

fn on_key_up(key: Key) -> Option<Message> {
    direction(&key).map(Message::DirReleased)
}

/// WASD ve ok tuşları aynı yöne düşer.
fn direction(key: &Key) -> Option<Dir> {
    match key {
        Key::Named(Named::ArrowUp) => Some(Dir::Forward),
        Key::Named(Named::ArrowDown) => Some(Dir::Backward),
        Key::Named(Named::ArrowLeft) => Some(Dir::Left),
        Key::Named(Named::ArrowRight) => Some(Dir::Right),
        Key::Character(c) => match c.as_str() {
            "w" | "W" => Some(Dir::Forward),
            "s" | "S" => Some(Dir::Backward),
            "a" | "A" => Some(Dir::Left),
            "d" | "D" => Some(Dir::Right),
            _ => None,
        },
        _ => None,
    }
}
