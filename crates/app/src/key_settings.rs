//! Ayar modu — "Radyo anahtarı" bölümünün durumu ve işleyişi.
//!
//! Kayıt kuralları `key_registry`'de, kabuk konuşması `transport::auth_shell`'de.
//! Burada yalnızca ikisini birleştiren arka plan işleri ve panel durumu var.
//! Seri port ve dosya I/O'su `spawn_blocking` ile UI thread'inin dışında
//! çalışıyor; aynı anda tek iş çalışır (`busy`), böylece iki iş aynı kaydın
//! farklı kopyalarını diske yazamaz.

use std::path::{Path, PathBuf};

use iced::Task;
use transport::auth_shell::{self, AuthInfo};

use crate::key_registry::{self, Registry};
use crate::message::Message;

/// Ayar ekranının sol listesindeki bölümler.
///
/// Şimdilik tek bölüm var; yeni parametre bölümleri buraya ve `ALL`'a eklenir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Robots,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 1] = [SettingsSection::Robots];

    pub fn label(self) -> &'static str {
        match self {
            SettingsSection::Robots => "Robotlar",
        }
    }
}

/// Açık robotun sekmeleri; yeni robot ayarları buraya ve `ALL`'a eklenir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotTab {
    Key,
    Remotes,
}

impl RobotTab {
    pub const ALL: [RobotTab; 2] = [RobotTab::Key, RobotTab::Remotes];

    pub fn label(self) -> &'static str {
        match self {
            RobotTab::Key => "Anahtar",
            RobotTab::Remotes => "Kumandalar",
        }
    }
}

/// "Robotlar" bölümünün kullanıcı eylemleri.
#[derive(Debug, Clone)]
pub enum KeyMsg {
    /// Robot kartına tıklandı: robotun ekranı açılır.
    RobotSelected(usize),
    /// Robot ekranından kart listesine dönüş.
    RobotClosed,
    RobotTabSelected(RobotTab),
    /// Yüzen "+ Yeni robot" düğmesi: ad soran dialog açılır.
    NewRobotOpened,
    NewRobotCancelled,
    NewNameChanged(String),
    NewRobotPressed,
    TcuLoadPressed,
    RemoteLabelChanged(String),
    RemoteLoadPressed,
    VerifyPressed,
    RenewPressed,
    RenewConfirmed,
    RenewCancelled,
    KeyRevealToggled,
}

/// Arka plan işinin sonucu.
#[derive(Debug, Clone)]
pub struct JobOutcome {
    /// Diske yazılmış son kayıt. Hata durumunda da dolu olabilir: kumanda
    /// yüklemesi başarısız olsa bile ayrılan numara yazılmıştır ve bellekteki
    /// kayıt da onu yansıtmalı.
    pub registry: Option<Registry>,
    pub result: Result<String, String>,
    pub info: Option<AuthInfo>,
}

impl JobOutcome {
    fn failed(error: String) -> Self {
        Self {
            registry: None,
            result: Err(error),
            info: None,
        }
    }
}

#[derive(Debug)]
pub struct KeyPanel {
    pub path: Option<PathBuf>,
    /// `None`: kayıt henüz yüklenmedi ya da okunamadı — tüm eylemler kilitli.
    pub registry: Option<Registry>,
    /// Açık robot; `None` iken kart listesi görünür.
    pub selected: Option<usize>,
    pub robot_tab: RobotTab,
    pub new_name: String,
    pub remote_label: String,
    /// Çalışan işin etiketi ("TCU'ya yükleniyor…").
    pub busy: Option<&'static str>,
    pub status: Option<Result<String, String>>,
    pub confirm_renew: bool,
    pub reveal_key: bool,
    /// "Yeni robot" dialog'u açık mı.
    pub new_robot_open: bool,
    /// Son okunan `auth info`.
    pub info: Option<AuthInfo>,
}

impl KeyPanel {
    pub fn new() -> Self {
        Self {
            path: key_registry::default_path(),
            registry: None,
            selected: None,
            robot_tab: RobotTab::Key,
            new_name: String::new(),
            remote_label: String::new(),
            busy: None,
            status: None,
            confirm_renew: false,
            reveal_key: false,
            new_robot_open: false,
            info: None,
        }
    }

    pub fn selected_robot(&self) -> Option<&key_registry::Robot> {
        self.registry.as_ref()?.robots.get(self.selected?)
    }

    /// Kayıt yüklü ve iş çalışmıyor — eylem düğmelerinin ortak kapısı.
    pub fn is_idle(&self) -> bool {
        self.registry.is_some() && self.busy.is_none()
    }
}

/// Kayıt dosyasını arka planda okur (boot'ta).
pub fn load_registry(panel: &KeyPanel) -> Task<Message> {
    let Some(path) = panel.path.clone() else {
        return Task::done(Message::KeyRegistryLoaded(Err(
            "Yapılandırma klasörü bulunamadı; anahtar kaydı kullanılamıyor.".into(),
        )));
    };
    Task::perform(blocking(move || key_registry::load(&path)), |result| {
        Message::KeyRegistryLoaded(result.and_then(|r| r))
    })
}

pub fn registry_loaded(panel: &mut KeyPanel, result: Result<Registry, String>) {
    match result {
        Ok(registry) => panel.registry = Some(registry),
        Err(error) => panel.status = Some(Err(error)),
    }
}

pub fn job_done(panel: &mut KeyPanel, outcome: JobOutcome) {
    panel.busy = None;
    if let Some(registry) = outcome.registry {
        panel.registry = Some(registry);
    }
    if outcome.info.is_some() {
        panel.info = outcome.info;
    }
    panel.status = Some(outcome.result);
}

/// `port`: seçili seri port (sürüş paneliyle ortak seçim).
pub fn update(panel: &mut KeyPanel, port: Option<String>, msg: KeyMsg) -> Task<Message> {
    match msg {
        KeyMsg::RobotSelected(index) => {
            open_robot(panel, Some(index));
            Task::none()
        }
        KeyMsg::RobotClosed => {
            open_robot(panel, None);
            Task::none()
        }
        KeyMsg::RobotTabSelected(tab) => {
            panel.robot_tab = tab;
            panel.confirm_renew = false;
            Task::none()
        }
        KeyMsg::NewRobotOpened => {
            panel.new_robot_open = true;
            panel.new_name.clear();
            panel.status = None;
            // Dialog açılır açılmaz yazılabilsin.
            iced::widget::operation::focus(new_robot_input_id())
        }
        KeyMsg::NewRobotCancelled => {
            panel.new_robot_open = false;
            panel.status = None;
            Task::none()
        }
        KeyMsg::NewNameChanged(name) => {
            panel.new_name = name;
            Task::none()
        }
        KeyMsg::RemoteLabelChanged(label) => {
            panel.remote_label = label;
            Task::none()
        }
        KeyMsg::KeyRevealToggled => {
            panel.reveal_key = !panel.reveal_key;
            Task::none()
        }
        KeyMsg::RenewPressed => {
            panel.confirm_renew = panel.selected_robot().is_some();
            Task::none()
        }
        KeyMsg::RenewCancelled => {
            panel.confirm_renew = false;
            Task::none()
        }
        action => run_action(panel, port, action),
    }
}

/// "Yeni robot" dialog'undaki ad alanının kimliği (odak için).
pub fn new_robot_input_id() -> iced::widget::Id {
    iced::widget::Id::new("yeni-robot-adi")
}

/// Robot ekranını aç/kapat; önceki robotun geçici durumu taşınmaz.
fn open_robot(panel: &mut KeyPanel, index: Option<usize>) {
    panel.selected = index;
    panel.robot_tab = RobotTab::Key;
    panel.confirm_renew = false;
    panel.reveal_key = false;
    panel.remote_label.clear();
    // Çalışan işin sonucu, açılan ekranda da görünsün diye korunur.
    if panel.busy.is_none() {
        panel.status = None;
    }
}

/// Kayıt ya da kart üzerinde iş başlatan eylemler.
fn run_action(panel: &mut KeyPanel, port: Option<String>, action: KeyMsg) -> Task<Message> {
    // Düğmeler zaten kilitli; kapı burada da var çünkü mesaj sıraya girmiş olabilir.
    let (Some(registry), Some(path), None) =
        (panel.registry.clone(), panel.path.clone(), panel.busy)
    else {
        return Task::none();
    };
    let selected = panel.selected.filter(|i| *i < registry.robots.len());

    match (action, selected, port) {
        (KeyMsg::NewRobotPressed, _, _) => {
            let next = key_registry::generate_key()
                .and_then(|key| registry.with_robot(&panel.new_name, key, key_registry::now()));
            match next {
                Ok(next) => {
                    panel.new_name.clear();
                    panel.new_robot_open = false;
                    panel.selected = Some(next.robots.len() - 1);
                    start(panel, "Kaydediliyor…", move || {
                        save_job(&path, next, "Robot eklendi. Şimdi TCU'ya yükleyin.")
                    })
                }
                Err(error) => fail(panel, error),
            }
        }
        (KeyMsg::RenewConfirmed, Some(index), _) => {
            panel.confirm_renew = false;
            match key_registry::generate_key().and_then(|key| registry.renew_key(index, key)) {
                Ok(next) => start(panel, "Kaydediliyor…", move || {
                    save_job(
                        &path,
                        next,
                        "Anahtar yenilendi. Yeni anahtarı TCU'ya ve kumandaya yükleyin; eski kumandalar artık çalışmaz.",
                    )
                }),
                Err(error) => fail(panel, error),
            }
        }
        (KeyMsg::VerifyPressed, _, Some(port)) => start(panel, "Kart okunuyor…", move || {
            verify_job(&registry, &port)
        }),
        (KeyMsg::TcuLoadPressed, Some(index), Some(port)) => {
            start(panel, "TCU'ya yükleniyor…", move || {
                tcu_job(&path, registry, index, &port)
            })
        }
        (KeyMsg::RemoteLoadPressed, Some(index), Some(port)) => {
            let label = std::mem::take(&mut panel.remote_label);
            start(panel, "Kumandaya yükleniyor…", move || {
                remote_job(&path, registry, index, &label, &port)
            })
        }
        (KeyMsg::VerifyPressed | KeyMsg::TcuLoadPressed | KeyMsg::RemoteLoadPressed, _, None) => {
            fail(panel, "Önce bir seri port seçin.".into())
        }
        _ => Task::none(),
    }
}

fn fail(panel: &mut KeyPanel, error: String) -> Task<Message> {
    panel.status = Some(Err(error));
    Task::none()
}

fn start(
    panel: &mut KeyPanel,
    label: &'static str,
    job: impl FnOnce() -> JobOutcome + Send + 'static,
) -> Task<Message> {
    panel.busy = Some(label);
    panel.status = None;
    Task::perform(blocking(job), |result| {
        Message::KeyJobDone(result.unwrap_or_else(JobOutcome::failed))
    })
}

/// Bloklayan işi tokio'nun bloklayan havuzunda çalıştırır.
async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| format!("Arka plan işi çöktü: {e}"))
}

fn save_job(path: &Path, registry: Registry, note: &str) -> JobOutcome {
    match key_registry::save(path, &registry) {
        Ok(()) => JobOutcome {
            registry: Some(registry),
            result: Ok(note.to_string()),
            info: None,
        },
        Err(error) => JobOutcome::failed(error),
    }
}

fn verify_job(registry: &Registry, port: &str) -> JobOutcome {
    match auth_shell::read_info(port) {
        Ok(Some(info)) => {
            let names = registry.names_with_kcv(&info.kcv);
            let note = if names.is_empty() {
                format!("KCV {} kayıtlı hiçbir robotla eşleşmiyor.", info.kcv)
            } else {
                format!("KCV {} → {}", info.kcv, names.join(", "))
            };
            JobOutcome {
                registry: None,
                result: Ok(note),
                info: Some(info),
            }
        }
        Ok(None) => JobOutcome::failed("Kartta yüklü anahtar yok.".into()),
        Err(error) => JobOutcome::failed(error),
    }
}

fn tcu_job(path: &Path, registry: Registry, index: usize, port: &str) -> JobOutcome {
    let key = registry.robots[index].key_hex.clone();
    let info = match auth_shell::load_key(port, &key, None) {
        Ok((_, Some(info))) => info,
        Ok((_, None)) => {
            return JobOutcome::failed(
                "Kart yüklemeyi onayladı ama 'auth info' anahtar göstermiyor.".into(),
            )
        }
        Err(error) => return JobOutcome::failed(error),
    };
    let outcome = registry
        .record_tcu(index, &info.kcv, key_registry::now())
        .map(|next| save_job(path, next, &format!("TCU'ya yüklendi (KCV {}).", info.kcv)))
        .unwrap_or_else(JobOutcome::failed);
    JobOutcome {
        info: Some(info),
        ..outcome
    }
}

/// Numara ayrılır ve DİSKE YAZILIR, sonra gönderilir. Gönderim başarısız
/// olursa numara yanmış kalır — tekrar kullanmak iki kumandaya aynı numarayı
/// vermek olurdu.
fn remote_job(
    path: &Path,
    registry: Registry,
    index: usize,
    label: &str,
    port: &str,
) -> JobOutcome {
    let (reserved, no) = match registry.reserve_remote_no(index) {
        Ok(pair) => pair,
        Err(error) => return JobOutcome::failed(error),
    };
    if let Err(error) = key_registry::save(path, &reserved) {
        return JobOutcome::failed(format!("{error} — kumandaya hiçbir şey gönderilmedi."));
    }

    let burned = |error: String| JobOutcome {
        registry: Some(reserved.clone()),
        result: Err(format!(
            "{error} — {no} numarası yandı; tekrar denemede {} kullanılacak.",
            no + 1
        )),
        info: None,
    };

    let key = &reserved.robots[index].key_hex;
    let (loaded_no, info) = match auth_shell::load_key(port, key, Some(no)) {
        Ok((loaded_no, Some(info))) => (loaded_no, info),
        Ok((_, None)) => {
            return burned("Kart yüklemeyi onayladı ama 'auth info' anahtar göstermiyor".into())
        }
        Err(error) => return burned(error),
    };
    if loaded_no != no || info.no != no {
        return JobOutcome {
            info: Some(info.clone()),
            ..burned(format!(
                "Kart farklı numara bildirdi (beklenen {no}, yüklenen {loaded_no}, info {})",
                info.no
            ))
        };
    }

    let recorded = reserved.record_remote(index, no, label, &info.kcv, key_registry::now());
    let outcome = match recorded {
        Ok(next) => match key_registry::save(path, &next) {
            Ok(()) => JobOutcome {
                registry: Some(next),
                result: Ok(format!(
                    "Kumandaya {no} numarasıyla yüklendi (KCV {}).",
                    info.kcv
                )),
                info: None,
            },
            Err(error) => burned(format!("Kumanda yüklendi ama kayda yazılamadı: {error}")),
        },
        Err(error) => burned(error),
    };
    JobOutcome {
        info: Some(info),
        ..outcome
    }
}
