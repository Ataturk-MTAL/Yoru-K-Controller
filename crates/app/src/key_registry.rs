//! Radyo anahtarı kaydı — hangi robota hangi anahtarın, hangi kumandaya hangi
//! numaranın verildiğinin yerel defteri.
//!
//! Kumanda numarasının tek kuralı **asla iki kumandaya aynı numara
//! verilmemesi**: her numaranın kendi sayaç aralığı var, aynı numaralı iki
//! kumanda birbirinin paketlerini tekrar saldırısı gibi gösterir. Bu yüzden
//! numara gönderimden ÖNCE ayrılıp diske yazılıyor; yükleme başarısız olsa da
//! numara yanmış sayılıyor (bkz. `Registry::reserve_remote_no`).
//!
//! İşlemler kaydı yerinde değiştirmiyor, yeni bir kopya döndürüyor: diske
//! yazma başarısız olursa bellekteki kayıt eski hâlinde kalsın.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use transport::auth_shell::{is_valid_key_hex, MAX_REMOTE_NO};

/// Kayıt dosyasının adı (`<config_dir>/yoru-k/` altında).
const FILE_NAME: &str = "anahtar-kaydi.json";
/// Anahtar uzunluğu (bayt).
const KEY_BYTES: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    pub robots: Vec<Robot>,
}

/// Bir robot (TCU) ve onun anahtarı.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Robot {
    pub name: String,
    pub key_hex: String,
    /// TCU'dan (ya da ilk kumandadan) `auth info` ile öğrenilen KCV.
    pub kcv: Option<String>,
    pub created_at: String,
    pub tcu_loaded_at: Option<String>,
    /// Bir sonraki kumandaya verilecek numara; yalnızca artar.
    pub next_rc_no: u8,
    pub remotes: Vec<Remote>,
}

/// `Debug` anahtarı yazmasın: `Message` loglanırsa anahtar loga sızmamalı.
impl fmt::Debug for Robot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Robot")
            .field("name", &self.name)
            .field("key_hex", &"<gizli>")
            .field("kcv", &self.kcv)
            .field("next_rc_no", &self.next_rc_no)
            .field("remotes", &self.remotes.len())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    pub no: u8,
    pub label: String,
    pub loaded_at: String,
    /// Anahtar yenilendi: bu kumanda artık eski anahtarı taşıyor.
    #[serde(default)]
    pub retired: bool,
}

impl Robot {
    /// Henüz verilmemiş numara sayısı.
    pub fn remaining_numbers(&self) -> u8 {
        MAX_REMOTE_NO.saturating_sub(self.next_rc_no)
    }
}

impl Registry {
    /// Yeni robot ekler. Ad boş olamaz ve benzersiz olmalı.
    pub fn with_robot(&self, name: &str, key_hex: String, now: String) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Robot adı boş olamaz.".into());
        }
        if self.robots.iter().any(|robot| robot.name == name) {
            return Err(format!("'{name}' adında bir robot zaten kayıtlı."));
        }
        let mut next = self.clone();
        next.robots.push(Robot {
            name: name.to_string(),
            key_hex,
            kcv: None,
            created_at: now,
            tcu_loaded_at: None,
            next_rc_no: 0,
            remotes: Vec::new(),
        });
        Ok(next)
    }

    /// Sıradaki kumanda numarasını ayırır: `next_rc_no` bir artmış kayıt + numara.
    ///
    /// Dönen kayıt gönderimden ÖNCE diske yazılmalı.
    pub fn reserve_remote_no(&self, index: usize) -> Result<(Self, u8), String> {
        let robot = self.robot(index)?;
        let no = robot.next_rc_no;
        if no >= MAX_REMOTE_NO {
            return Err(format!(
                "{MAX_REMOTE_NO} kumanda numarasının hepsi kullanıldı — önce \"Anahtarı yenile\" ile yeni anahtar üretip TCU'ya ve kumandaya yükleyin."
            ));
        }
        let updated = Robot {
            next_rc_no: no + 1,
            ..robot.clone()
        };
        Ok((self.replace(index, updated), no))
    }

    /// TCU yüklemesini kaydeder; bilinen KCV'den farklıysa reddeder.
    pub fn record_tcu(&self, index: usize, kcv: &str, now: String) -> Result<Self, String> {
        let robot = self.robot(index)?;
        check_kcv(robot.kcv.as_deref(), kcv)?;
        let updated = Robot {
            kcv: Some(kcv.to_ascii_uppercase()),
            tcu_loaded_at: Some(now),
            ..robot.clone()
        };
        Ok(self.replace(index, updated))
    }

    /// Kumanda yüklemesini kaydeder.
    ///
    /// Numara daha önce ayrılmış (`< next_rc_no`) ve aktif bir kumandada
    /// olmamalı; KCV biliniyorsa eşleşmeli, bilinmiyorsa buradan öğrenilir.
    pub fn record_remote(
        &self,
        index: usize,
        no: u8,
        label: &str,
        kcv: &str,
        now: String,
    ) -> Result<Self, String> {
        let robot = self.robot(index)?;
        if no >= robot.next_rc_no {
            return Err(format!("Kumanda numarası {no} ayrılmamış."));
        }
        if robot.remotes.iter().any(|r| r.no == no && !r.retired) {
            return Err(format!("Kumanda numarası {no} zaten başka bir kumandada."));
        }
        check_kcv(robot.kcv.as_deref(), kcv)?;

        let mut remotes = robot.remotes.clone();
        remotes.push(Remote {
            no,
            label: label.trim().to_string(),
            loaded_at: now,
            retired: false,
        });
        let updated = Robot {
            kcv: Some(kcv.to_ascii_uppercase()),
            remotes,
            ..robot.clone()
        };
        Ok(self.replace(index, updated))
    }

    /// Anahtarı yeniler: numaralama 0'dan başlar, KCV ve TCU tarihi silinir,
    /// eski kumandalar geçmişte "eski anahtar" olarak kalır.
    pub fn renew_key(&self, index: usize, key_hex: String) -> Result<Self, String> {
        let robot = self.robot(index)?;
        let updated = Robot {
            key_hex,
            kcv: None,
            tcu_loaded_at: None,
            next_rc_no: 0,
            remotes: robot
                .remotes
                .iter()
                .map(|r| Remote {
                    retired: true,
                    ..r.clone()
                })
                .collect(),
            ..robot.clone()
        };
        Ok(self.replace(index, updated))
    }

    /// KCV'si verilen değerle eşleşen robotların adları.
    pub fn names_with_kcv(&self, kcv: &str) -> Vec<&str> {
        self.robots
            .iter()
            .filter(|robot| {
                robot
                    .kcv
                    .as_deref()
                    .is_some_and(|known| known.eq_ignore_ascii_case(kcv))
            })
            .map(|robot| robot.name.as_str())
            .collect()
    }

    fn robot(&self, index: usize) -> Result<&Robot, String> {
        self.robots
            .get(index)
            .ok_or_else(|| "Seçili robot kayıtta yok.".to_string())
    }

    fn replace(&self, index: usize, robot: Robot) -> Self {
        let mut next = self.clone();
        next.robots[index] = robot;
        next
    }
}

/// Bilinen KCV ile karttan okunan KCV'yi karşılaştırır.
pub fn check_kcv(known: Option<&str>, read: &str) -> Result<(), String> {
    match known {
        Some(known) if !known.eq_ignore_ascii_case(read) => Err(format!(
            "KCV uyuşmuyor: kayıtta {known}, kartta {read}. Kart başka bir anahtar taşıyor ya da kayıt dosyası değişmiş."
        )),
        _ => Ok(()),
    }
}

/// İşletim sisteminin CSPRNG'sinden 128 bitlik anahtar (32 küçük hex).
pub fn generate_key() -> Result<String, String> {
    let mut bytes = [0u8; KEY_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| format!("Rastgele anahtar üretilemedi: {e}"))?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    debug_assert!(is_valid_key_hex(&key));
    Ok(key)
}

/// `<config_dir>/yoru-k/anahtar-kaydi.json`; yapılandırma klasörü yoksa `None`.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("yoru-k").join(FILE_NAME))
}

/// Kaydı okur; dosya yoksa boş kayıt. Bozuk dosya HATA — boş kayıtla devam
/// edilseydi ilk kaydetme mevcut anahtarların üstüne yazardı.
pub fn load(path: &Path) -> Result<Registry, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("Anahtar kaydı okunamadı ({}): {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Registry::default()),
        Err(e) => Err(format!("Anahtar kaydı açılamadı ({}): {e}", path.display())),
    }
}

/// Kaydı atomik yazar: geçici dosya + `rename`. Unix'te izin 0600 — dosya
/// anahtar taşıyor.
pub fn save(path: &Path, registry: &Registry) -> Result<(), String> {
    write_atomic(path, registry)
        .map_err(|e| format!("Anahtar kaydı yazılamadı ({}): {e}", path.display()))
}

fn write_atomic(path: &Path, registry: &Registry) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(registry).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");

    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    // `mode` yalnızca yeni dosyada geçerli; artık bir tmp kalmışsa izni düzelt.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)
}

/// Şimdiki zaman, UTC RFC 3339 (`2026-12-05T14:03:00Z`).
pub fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_utc(secs)
}

/// Unix saniyesini UTC RFC 3339'a çevirir (Hinnant `civil_from_days`).
fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "00112233445566778899aabbccddeeff";
    const KEY_B: &str = "ffeeddccbbaa99887766554433221100";

    fn one_robot() -> Registry {
        Registry::default()
            .with_robot("Yörü-K 1", KEY_A.into(), "t0".into())
            .unwrap()
    }

    #[test]
    fn json_roundtrip_through_file() {
        let registry = one_robot().record_tcu(0, "abcdef", "t1".into()).unwrap();
        let (registry, no) = registry.reserve_remote_no(0).unwrap();
        let registry = registry
            .record_remote(0, no, "Kumanda A", "ABCDEF", "t2".into())
            .unwrap();

        let dir = std::env::temp_dir().join(format!("yoru-k-test-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        save(&path, &registry).unwrap();
        assert_eq!(load(&path).unwrap(), registry);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_is_empty_but_corrupt_file_is_error() {
        let dir = std::env::temp_dir().join(format!("yoru-k-test-bad-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        assert_eq!(load(&path).unwrap(), Registry::default());
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "{ bozuk").unwrap();
        assert!(load(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_empty_and_duplicate_names() {
        assert!(Registry::default()
            .with_robot("  ", KEY_A.into(), "t".into())
            .is_err());
        assert!(one_robot()
            .with_robot("Yörü-K 1", KEY_B.into(), "t".into())
            .is_err());
    }

    #[test]
    fn numbers_are_never_reused_and_stop_at_sixteen() {
        let mut registry = one_robot();
        for expected in 0..MAX_REMOTE_NO {
            let (next, no) = registry.reserve_remote_no(0).unwrap();
            assert_eq!(no, expected);
            registry = next;
        }
        assert_eq!(registry.robots[0].remaining_numbers(), 0);
        assert!(registry.reserve_remote_no(0).is_err());
    }

    #[test]
    fn failed_load_burns_the_number() {
        let (reserved, no) = one_robot().reserve_remote_no(0).unwrap();
        // Yükleme başarısız: kayıt yalnızca ayrılmış hâliyle kalır.
        let (_, next_no) = reserved.reserve_remote_no(0).unwrap();
        assert_eq!((no, next_no), (0, 1));
    }

    #[test]
    fn record_remote_requires_reservation_and_rejects_duplicates() {
        let registry = one_robot();
        assert!(registry
            .record_remote(0, 0, "", "ABCDEF", "t".into())
            .is_err());
        let (registry, no) = registry.reserve_remote_no(0).unwrap();
        let registry = registry
            .record_remote(0, no, "", "ABCDEF", "t".into())
            .unwrap();
        assert!(registry
            .record_remote(0, no, "", "ABCDEF", "t".into())
            .is_err());
    }

    #[test]
    fn kcv_mismatch_is_detected() {
        assert!(check_kcv(None, "ABCDEF").is_ok());
        assert!(check_kcv(Some("abcdef"), "ABCDEF").is_ok());
        assert!(check_kcv(Some("ABCDEF"), "123456").is_err());

        let registry = one_robot().record_tcu(0, "ABCDEF", "t".into()).unwrap();
        assert!(registry.record_tcu(0, "123456", "t".into()).is_err());
        let (registry, no) = registry.reserve_remote_no(0).unwrap();
        assert!(registry
            .record_remote(0, no, "", "123456", "t".into())
            .is_err());
    }

    #[test]
    fn remote_teaches_kcv_when_tcu_not_loaded_yet() {
        let (registry, no) = one_robot().reserve_remote_no(0).unwrap();
        let registry = registry
            .record_remote(0, no, "", "abcdef", "t".into())
            .unwrap();
        assert_eq!(registry.robots[0].kcv.as_deref(), Some("ABCDEF"));
        assert_eq!(registry.names_with_kcv("ABCDEF"), vec!["Yörü-K 1"]);
    }

    #[test]
    fn renew_resets_numbering_and_retires_remotes() {
        let registry = one_robot().record_tcu(0, "ABCDEF", "t".into()).unwrap();
        let (registry, no) = registry.reserve_remote_no(0).unwrap();
        let registry = registry
            .record_remote(0, no, "A", "ABCDEF", "t".into())
            .unwrap();

        let renewed = registry.renew_key(0, KEY_B.into()).unwrap();
        let robot = &renewed.robots[0];
        assert_eq!(robot.key_hex, KEY_B);
        assert_eq!(robot.next_rc_no, 0);
        assert_eq!(robot.kcv, None);
        assert_eq!(robot.tcu_loaded_at, None);
        assert!(robot.remotes.iter().all(|r| r.retired));
        // Eski kumandanın numarası yeni anahtarla yeniden verilebilir.
        let (renewed, no) = renewed.reserve_remote_no(0).unwrap();
        assert!(renewed
            .record_remote(0, no, "B", "123456", "t".into())
            .is_ok());
    }

    #[test]
    fn debug_never_prints_the_key() {
        assert!(!format!("{:?}", one_robot()).contains(KEY_A));
    }

    #[test]
    fn generated_keys_are_valid_and_distinct() {
        let a = generate_key().unwrap();
        assert!(is_valid_key_hex(&a));
        assert_ne!(a, generate_key().unwrap());
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    }
}
