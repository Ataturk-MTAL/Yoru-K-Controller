//! Radyo anahtarı yükleme — TCU ve kumanda kartlarının Zephyr kabuğu üzerinden.
//!
//! Sürüş hattından (`serial_worker`) tamamen ayrı: burada ikili paket yok,
//! satır tabanlı bir kabuk konuşması var (`auth key …`, `auth info`). Kabuk
//! yazılanı geri yankılıyor, araya istemi (`uart:~$ `), ANSI kaçışlarını ve
//! log satırlarını katıyor. Bu yüzden yalnızca `auth: ` ile başlayan satırlar
//! ve bilinen hata satırları okunuyor; geri kalan her şey — anahtarı içeren
//! yankı dahil — hiçbir yere yazılmadan atılıyor.

use std::io::{self, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use crate::serial_worker::friendly_serial_error;

/// Kabuk konsolunun hızı (UART 115200 8N1).
pub const SHELL_BAUD: u32 = 115_200;
/// Bir kumanda anahtarının taşıyabileceği en büyük numara + 1.
pub const MAX_REMOTE_NO: u8 = 16;
/// Anahtar uzunluğu (128 bit = 32 hex karakter).
pub const KEY_HEX_LEN: usize = 32;

/// Port açılışı ESP32 DevKitC'yi DTR/RTS üzerinden resetleyebiliyor; açılış
/// mesajları bitene kadar beklenip atılıyor.
const BOOT_DRAIN: Duration = Duration::from_secs(2);
/// Boş satıra karşılık gelen istem için kısa bekleme.
const PROMPT_DRAIN: Duration = Duration::from_millis(300);
/// Komut başına yanıt zaman aşımı.
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// Tek `read` çağrısının bekleme süresi.
const READ_POLL: Duration = Duration::from_millis(50);

/// `auth info` yanıtı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthInfo {
    /// Anahtar kontrol değeri (6 hex) — aynı anahtar her kartta aynı KCV'yi verir.
    pub kcv: String,
    /// Kartın kumanda numarası.
    pub no: u8,
    pub tx: u32,
    pub rx: u32,
}

/// Kabuktan okunan anlamlı bir yanıt satırı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthReply {
    /// `auth: yuklendi no=<n>`
    Loaded { no: u8 },
    /// `auth: kcv=<6 hex> no=<n> tx=<u32> rx=<u32>`
    Info(AuthInfo),
    /// `auth: anahtar=yok`
    NoKey,
    /// Kartın bildirdiği hata (anahtar içerebilecek kısımlar maskelenmiş).
    Error(String),
}

/// 32 hex karakterlik geçerli bir anahtar mı?
pub fn is_valid_key_hex(key: &str) -> bool {
    key.len() == KEY_HEX_LEN && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Tek satırı yorumlar; anlamsız satırlar (yankı, istem, log) `None`.
pub fn parse_line(raw: &str) -> Option<AuthReply> {
    let line = strip_ansi(raw);
    let line = line.trim();

    if let Some(body) = line.strip_prefix("auth: ") {
        return Some(parse_auth_body(body).unwrap_or_else(|| AuthReply::Error(redact_key(line))));
    }

    // Log satırları (`[00:00:01.234,000] <inf> …`) hata ifadesi içerse bile
    // kartın komuta verdiği yanıt değil.
    if line.starts_with('[') {
        return None;
    }
    const ERROR_HINTS: [&str; 5] = [
        "olmali",
        "yuklenemedi",
        "not found",
        "unknown parameter",
        "wrong parameter",
    ];
    ERROR_HINTS
        .iter()
        .any(|hint| line.contains(hint))
        .then(|| AuthReply::Error(redact_key(line)))
}

/// `auth: ` sonrasını çözer; tanınmayan biçim `None` (çağıran hata sayar).
fn parse_auth_body(body: &str) -> Option<AuthReply> {
    if body == "anahtar=yok" {
        return Some(AuthReply::NoKey);
    }
    if let Some(no) = body.strip_prefix("yuklendi no=") {
        return no.trim().parse().ok().map(|no| AuthReply::Loaded { no });
    }

    let field = |name: &str| {
        body.split_whitespace()
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    let kcv = field("kcv")?;
    if kcv.len() != 6 || !kcv.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(AuthReply::Info(AuthInfo {
        kcv: kcv.to_ascii_uppercase(),
        no: field("no")?.parse().ok()?,
        tx: field("tx")?.parse().ok()?,
        rx: field("rx")?.parse().ok()?,
    }))
}

/// ANSI/VT100 kaçışlarını ve kontrol karakterlerini atar.
pub fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI: `ESC [ … <0x40..=0x7E>`; diğerleri tek karakterlik kaçış.
            if chars.next_if_eq(&'[').is_some() {
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        break;
                    }
                }
            } else {
                chars.next();
            }
        } else if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out
}

/// 32+ karakterlik hex dizilerini maskeler — hata metni anahtarı taşımasın.
fn redact_key(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut run = String::new();
    for c in line.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        out.push_str(if run.len() >= KEY_HEX_LEN {
            "<anahtar>"
        } else {
            &run
        });
        run.clear();
        out.push(c);
    }
    out.pop(); // zincire eklenen bekçi boşluğu
    out
}

/// Anahtarı yükler ve ardından `auth info` ile doğrular.
///
/// `remote_no` `None` ise TCU (`auth key <hex>`), `Some(n)` ise kumanda
/// (`auth key <hex> <n>`). Dönüş: kartın onayladığı numara + `auth info`
/// (anahtar yoksa `None`). Bloklayan çağrı — UI thread'inde çalıştırılmamalı.
pub fn load_key(
    port_name: &str,
    key_hex: &str,
    remote_no: Option<u8>,
) -> Result<(u8, Option<AuthInfo>), String> {
    validate_load(key_hex, remote_no)?;
    let mut port = open(port_name)?;
    load_key_on(&mut port, key_hex, remote_no, REPLY_TIMEOUT)
}

/// Yalnızca `auth info` okur. Bloklayan çağrı.
pub fn read_info(port_name: &str) -> Result<Option<AuthInfo>, String> {
    let mut port = open(port_name)?;
    info_on(&mut port, REPLY_TIMEOUT)
}

fn validate_load(key_hex: &str, remote_no: Option<u8>) -> Result<(), String> {
    if !is_valid_key_hex(key_hex) {
        return Err("Kayıttaki anahtar geçersiz (32 hex karakter olmalı).".into());
    }
    if remote_no.is_some_and(|no| no >= MAX_REMOTE_NO) {
        return Err(format!("Kumanda numarası 0..{} olmalı.", MAX_REMOTE_NO - 1));
    }
    Ok(())
}

fn load_key_on<P: Read + Write>(
    port: &mut P,
    key_hex: &str,
    remote_no: Option<u8>,
    timeout: Duration,
) -> Result<(u8, Option<AuthInfo>), String> {
    let command = match remote_no {
        Some(no) => format!("auth key {key_hex} {no}"),
        None => format!("auth key {key_hex}"),
    };
    let loaded_no = match exchange(port, &command, timeout)? {
        AuthReply::Loaded { no } => no,
        AuthReply::Error(e) => return Err(format!("Kart anahtarı reddetti: {e}")),
        other => return Err(format!("Beklenmeyen yanıt: {other:?}")),
    };
    Ok((loaded_no, info_on(port, timeout)?))
}

fn info_on<P: Read + Write>(port: &mut P, timeout: Duration) -> Result<Option<AuthInfo>, String> {
    match exchange(port, "auth info", timeout)? {
        AuthReply::Info(info) => Ok(Some(info)),
        AuthReply::NoKey => Ok(None),
        AuthReply::Error(e) => Err(format!("Kart hata bildirdi: {e}")),
        AuthReply::Loaded { .. } => Err("Beklenmeyen yanıt: 'yuklendi'".into()),
    }
}

/// Portu açar, olası reset açılışını bekler ve kabuğu isteme getirir.
fn open(port_name: &str) -> Result<Box<dyn serialport::SerialPort>, String> {
    let mut port = serialport::new(port_name, SHELL_BAUD)
        .timeout(READ_POLL)
        .open()
        .map_err(|e| friendly_serial_error(&e.to_string()))?;

    // DevKitC'de DTR/RTS EN ve IO0'a bağlı; ikisi de bırakılmazsa kart reset
    // ya da indirme modunda kalır.
    if let Err(e) = port
        .write_data_terminal_ready(false)
        .and_then(|_| port.write_request_to_send(false))
    {
        tracing::debug!(error = %e, "DTR/RTS bırakılamadı — devam ediliyor");
    }

    drain(&mut port, BOOT_DRAIN)?;
    write_line(&mut port, "")?;
    drain(&mut port, PROMPT_DRAIN)?;
    Ok(port)
}

/// Süre dolana kadar gelen her şeyi okuyup atar.
fn drain<P: Read>(port: &mut P, duration: Duration) -> Result<(), String> {
    let deadline = Instant::now() + duration;
    let mut chunk = [0u8; 256];
    while Instant::now() < deadline {
        read_some(port, &mut chunk)?;
    }
    Ok(())
}

fn write_line<P: Write>(port: &mut P, line: &str) -> Result<(), String> {
    port.write_all(format!("{line}\r\n").as_bytes())
        .and_then(|_| port.flush())
        .map_err(|e| friendly_serial_error(&e.to_string()))
}

/// Okuma zaman aşımı normal; yalnızca gerçek hatalar `Err`.
fn read_some<P: Read>(port: &mut P, chunk: &mut [u8]) -> Result<usize, String> {
    match port.read(chunk) {
        // Bazı sürücüler zaman aşımında 0 döndürüyor; döngü dönmesin diye kısa uyku.
        Ok(0) => {
            thread::sleep(READ_POLL);
            Ok(0)
        }
        Ok(n) => Ok(n),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Ok(0)
        }
        Err(e) => Err(friendly_serial_error(&e.to_string())),
    }
}

/// Komutu gönderir ve ilk anlamlı yanıt satırını döndürür.
fn exchange<P: Read + Write>(
    port: &mut P,
    command: &str,
    timeout: Duration,
) -> Result<AuthReply, String> {
    write_line(port, command)?;

    let deadline = Instant::now() + timeout;
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 256];
    while Instant::now() < deadline {
        let n = read_some(port, &mut chunk)?;
        pending.extend_from_slice(&chunk[..n]);
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            if let Some(reply) = parse_line(&String::from_utf8_lossy(&line)) {
                return Ok(reply);
            }
        }
    }
    Err(
        "Kart yanıt vermedi — doğru portu seçtiğinizden ve kartın açık olduğundan emin olun."
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const KEY: &str = "00112233445566778899aabbccddeeff";

    /// Her `\r\n` ile biten yazıma sıradaki hazır yanıtı okuma tamponuna koyan sahte port.
    struct FakePort {
        replies: VecDeque<&'static str>,
        rx: VecDeque<u8>,
        written: String,
    }

    impl FakePort {
        fn new(replies: &[&'static str]) -> Self {
            Self {
                replies: replies.iter().copied().collect(),
                rx: VecDeque::new(),
                written: String::new(),
            }
        }
    }

    impl Write for FakePort {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.push_str(&String::from_utf8_lossy(buf));
            if buf.ends_with(b"\r\n") {
                if let Some(reply) = self.replies.pop_front() {
                    self.rx.extend(reply.bytes());
                }
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for FakePort {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.rx.is_empty() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let n = buf.len().min(self.rx.len());
            for slot in buf.iter_mut().take(n) {
                *slot = self.rx.pop_front().unwrap();
            }
            Ok(n)
        }
    }

    #[test]
    fn parses_info_line_with_ansi_and_prompt_noise() {
        let line = "\x1b[1;32mauth: kcv=a1b2c3 no=2 tx=10 rx=4294967295\x1b[0m\r\n";
        assert_eq!(
            parse_line(line),
            Some(AuthReply::Info(AuthInfo {
                kcv: "A1B2C3".into(),
                no: 2,
                tx: 10,
                rx: u32::MAX
            }))
        );
    }

    #[test]
    fn parses_loaded_and_no_key() {
        assert_eq!(
            parse_line("auth: yuklendi no=7\r"),
            Some(AuthReply::Loaded { no: 7 })
        );
        assert_eq!(parse_line("auth: anahtar=yok"), Some(AuthReply::NoKey));
    }

    #[test]
    fn ignores_echo_prompt_and_log_lines() {
        assert_eq!(parse_line(&format!("uart:~$ auth key {KEY} 3\r\n")), None);
        assert_eq!(parse_line(&format!("\x1b[m\x1b[8Dauth key {KEY}")), None);
        assert_eq!(parse_line("auth info"), None);
        assert_eq!(parse_line("uart:~$ "), None);
        assert_eq!(
            parse_line("[00:00:01.234,000] <inf> auth: anahtar yuklenemedi"),
            None
        );
    }

    #[test]
    fn recognises_error_lines_and_masks_key() {
        assert_eq!(
            parse_line("\x1b[31mkumanda numarasi 0..15 olmali\x1b[0m"),
            Some(AuthReply::Error("kumanda numarasi 0..15 olmali".into()))
        );
        assert_eq!(
            parse_line("anahtar yuklenemedi: -5"),
            Some(AuthReply::Error("anahtar yuklenemedi: -5".into()))
        );
        let Some(AuthReply::Error(text)) =
            parse_line(&format!("anahtar 32 hex karakter olmali: {KEY}"))
        else {
            panic!("hata satırı tanınmadı");
        };
        assert!(!text.contains(KEY), "anahtar maskelenmedi: {text}");
        assert!(text.contains("<anahtar>"));
        // Tanınmayan `auth: ` biçimi de hatadır (örn. komut yok).
        assert!(matches!(
            parse_line("auth: command not found"),
            Some(AuthReply::Error(_))
        ));
    }

    #[test]
    fn rejects_malformed_kcv() {
        assert!(matches!(
            parse_line("auth: kcv=zz no=0 tx=0 rx=0"),
            Some(AuthReply::Error(_))
        ));
    }

    #[test]
    fn remote_load_skips_echo_and_reads_both_replies() {
        let mut port = FakePort::new(&[
            "auth key 0011…\r\n\x1b[1;32mauth: yuklendi no=3\x1b[0m\r\nuart:~$ ",
            "auth info\r\nauth: kcv=ABCDEF no=3 tx=0 rx=0\r\nuart:~$ ",
        ]);
        let (no, info) = load_key_on(&mut port, KEY, Some(3), Duration::from_millis(200)).unwrap();
        assert_eq!(no, 3);
        assert_eq!(info.unwrap().kcv, "ABCDEF");
        assert_eq!(port.written, format!("auth key {KEY} 3\r\nauth info\r\n"));
    }

    #[test]
    fn tcu_load_reports_board_error() {
        let mut port = FakePort::new(&["anahtar yuklenemedi: -5\r\n"]);
        let err = load_key_on(&mut port, KEY, None, Duration::from_millis(200)).unwrap_err();
        assert!(err.contains("yuklenemedi"), "{err}");
    }

    #[test]
    fn exchange_times_out_without_reply() {
        let mut port = FakePort::new(&["uart:~$ "]);
        assert!(info_on(&mut port, Duration::from_millis(100)).is_err());
    }

    #[test]
    fn validate_rejects_bad_key_and_number() {
        assert!(validate_load("abc", None).is_err());
        assert!(validate_load(KEY, Some(16)).is_err());
        assert!(validate_load(KEY, Some(15)).is_ok());
    }
}
