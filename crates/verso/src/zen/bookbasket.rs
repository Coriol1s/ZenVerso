//! Native Rust port of `bookbasket-koreader` (`ericthebanana0612/bookbasket-koreader`):
//! IRCHighway `#ebooks` search, provider filtering, reading basket, DCC SEND
//! transfers, TLS strict & SPKI public-key pinning (with first-time certificate
//! inspection & approval), EPUB unwrapping & structural validation, clean
//! `Title - Author.epub` filename suggestions, download history, and local
//! library management.
//!
//! All network and disk operations are designed to run on background threads
//! (`Job`) with cooperative cancellation (`CancelFlag`) and live progress
//! snapshots (`Progress`) so the main UI thread never blocks.

use crate::store::Store;
use crate::zen::sources;
use anyhow::{Context, Result, anyhow, bail, ensure};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const IRC_HOST: &str = "irc.irchighway.net";
pub const IRC_PORT: u16 = 6697;
pub const IRC_CHANNEL: &str = "ebooks";
pub const MAX_CATALOG_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_BOOK_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_EPUB_EXPANDED: u64 = 192 * 1024 * 1024;
pub const MAX_RESULTS: usize = 600;
pub const MAX_BASKET: usize = 1000;
pub const MAX_HISTORY: usize = 1000;
pub const KEY_OBSERVATION_TTL_SECS: u64 = 10 * 60;
/// Wait after `366` (end of `#ebooks` NAMES) before the first request, so the
/// channel's services see us as settled. The stream is read throughout.
const IRC_SETTLE_SECS: u64 = 8;
/// Socket read timeout for the IRC control connection: short so waits keep
/// polling and `PING`s are answered promptly.
const IRC_READ_TIMEOUT: Duration = Duration::from_millis(250);
/// If the primary search bot (`@search`) does not acknowledge within this window,
/// automatically try the alternate official `#ebooks` search bot (`@searchook`)
/// on the same already-settled connection.
const IRC_BOT_FALLBACK_SECS: u64 = 12;
const IRC_SEARCH_COOLDOWN_SECS: u64 = 15;

/// Previously observed IPv4 route for IRCHighway's legacy key (routing hint
/// only, never a trust root — identical to `bookbasket-koreader`).
pub const KNOWN_ROUTE_PIN: &str = "69b3ad05ac4c09b4b72eebc269373c569f07f9764f50e9c609b819777fb097ab";
pub const KNOWN_ROUTE_IPV4: &str = "66.207.167.12";

const SETTINGS_FILE: &str = "zen-bookbasket.json";
const BASKET_FILE: &str = "zen-bookbasket-basket.json";
const HISTORY_FILE: &str = "zen-bookbasket-history.json";
const PROVIDERS_PREFS_FILE: &str = "zen-bookbasket-provider-prefs.json";
const PROVIDERS_KNOWN_FILE: &str = "zen-bookbasket-providers.json";
const LAST_SEARCH_FILE: &str = "zen-bookbasket-last.json";
const KEY_OBS_FILE: &str = "zen-bookbasket-key-obs.json";
const LAST_SEARCH_STAMP_FILE: &str = "zen-bookbasket-last-stamp";

/// Protected `/mnt/us` subtrees that BookBasket file operations may never target.
const PROTECTED_PREFIXES: [&str; 8] =
    ["kmc", "libkh", "privesc_marker", "JAILBROKEN", "koreader", "ZenReader.sh", "KOReader.sh", "documents/Downloads"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsMode {
    #[default]
    Strict,
    Pinned,
}

impl TlsMode {
    pub fn label(self) -> &'static str {
        match self {
            TlsMode::Strict => "Strict",
            TlsMode::Pinned => "Approved key",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookBasketConfig {
    pub nickname: String,
    pub search_bot: String,
    pub download_dir: String,
    pub move_destination: String,
    pub epub_only: bool,
    pub search_timeout_secs: u64,
    pub download_timeout_secs: u64,
    pub tls_mode: TlsMode,
    pub tls_pin: String,
    pub cached_route_ip: String,
}

impl Default for BookBasketConfig {
    fn default() -> Self {
        Self {
            nickname: generate_nickname(),
            search_bot: "search".to_owned(),
            download_dir: String::new(),
            move_destination: String::new(),
            epub_only: true,
            search_timeout_secs: 90,
            download_timeout_secs: 180,
            tls_mode: TlsMode::Strict,
            tls_pin: String::new(),
            cached_route_ip: String::new(),
        }
    }
}

impl BookBasketConfig {
    fn path(store: &Store) -> PathBuf {
        store.root().join(SETTINGS_FILE)
    }

    pub fn load(store: &Store) -> Self {
        let path = Self::path(store);
        let mut cfg: Self = match fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            Some(c) => c,
            None => {
                let c = Self::default();
                let _ = c.save(store);
                c
            }
        };
        cfg.fix();
        cfg
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let mut clean = self.clone();
        clean.fix();
        let bytes = serde_json::to_vec_pretty(&clean)?;
        crate::store::atomic_bytes(&Self::path(store), &bytes)
    }

    pub fn fix(&mut self) {
        if !valid_nickname(&self.nickname) {
            self.nickname = generate_nickname();
        }
        if !valid_nickname(&self.search_bot) {
            self.search_bot = "search".to_owned();
        }
        self.search_timeout_secs = self.search_timeout_secs.clamp(15, 300);
        self.download_timeout_secs = self.download_timeout_secs.clamp(30, 1800);
        self.tls_pin = self.tls_pin.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
        if self.tls_mode == TlsMode::Pinned && !is_valid_pin(&self.tls_pin) {
            self.tls_mode = TlsMode::Strict;
        }
    }

    /// Resolved directory where BookBasket saves downloaded books.
    pub fn resolved_download_dir(&self, store: &Store) -> PathBuf {
        let trimmed = self.download_dir.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() && is_safe_user_dir(&p) {
                return p;
            }
        }
        sources::folder(store).join("BookBasket")
    }

    /// Resolved destination for moving downloaded books into the main library.
    pub fn resolved_move_dir(&self, store: &Store) -> PathBuf {
        let trimmed = self.move_destination.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() && is_safe_user_dir(&p) {
                return p;
            }
        }
        sources::folder(store)
    }
}

pub fn generate_nickname() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let pid = std::process::id() as u128;
    let hash = Sha256::digest(format!("bb:{nanos}:{pid}").as_bytes());
    format!("bb{:02x}{:02x}{:02x}{:02x}", hash[0], hash[1], hash[2], hash[3])
}

pub fn alternate_nick(base: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let hash = Sha256::digest(format!("alt:{base}:{nanos}").as_bytes());
    let prefix: String = base.chars().take(23).collect();
    format!("{prefix}_{:02x}{:02x}{:02x}", hash[0], hash[1], hash[2])
}

pub fn valid_nickname(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 30 {
        return false;
    }
    bytes[0].is_ascii_alphabetic() && bytes[1..].iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

pub fn valid_irc_provider(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 31 {
        return false;
    }
    bytes.iter().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'[' | b']' | b'\\' | b'^' | b'{' | b'|' | b'}' | b'`')
    })
}

fn valid_provider_name(name: &str) -> bool {
    if !valid_irc_provider(name) {
        return false;
    }
    !matches!(
        name.to_ascii_lowercase().as_str(),
        "search"
            | "searchook"
            | "searchbot"
            | "chanserv"
            | "nickserv"
            | "operserv"
            | "memoserv"
            | "hostserv"
            | "botserv"
    )
}

pub fn is_valid_pin(pin: &str) -> bool {
    pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_safe_user_dir(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let s = path.to_string_lossy();
    if s.contains("..") {
        return false;
    }
    if let Some(rest) = s.strip_prefix("/mnt/us/") {
        for p in PROTECTED_PREFIXES {
            if rest == p || rest.starts_with(&format!("{p}/")) {
                return false;
            }
        }
    }
    true
}

/// Shared progress + cancellation handle for long-running IRC/DCC jobs.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub phase: String,
    pub bytes: u64,
    pub total: u64,
}

#[derive(Clone, Default)]
pub struct JobControl {
    cancelled: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    waker: Option<crate::platform::Waker>,
}

impl JobControl {
    #[cfg(test)]
    pub fn new(initial_phase: &str) -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(Mutex::new(Progress { phase: initial_phase.to_owned(), bytes: 0, total: 0 })),
            waker: None,
        }
    }

    pub fn with_waker(initial_phase: &str, waker: crate::platform::Waker) -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(Mutex::new(Progress { phase: initial_phase.to_owned(), bytes: 0, total: 0 })),
            waker: Some(waker),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn set_phase(&self, phase: impl Into<String>) {
        if let Ok(mut p) = self.progress.lock() {
            p.phase = phase.into();
            p.bytes = 0;
            p.total = 0;
        }
        let _ = crate::platform::awake::postpone_sleep();
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    pub fn set_transfer(&self, phase: impl Into<String>, bytes: u64, total: u64) {
        if let Ok(mut p) = self.progress.lock() {
            p.phase = phase.into();
            p.bytes = bytes;
            p.total = total;
        }
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    pub fn snapshot(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    fn check(&self, deadline: Instant) -> Result<()> {
        if self.is_cancelled() {
            bail!("Operation cancelled");
        }
        if Instant::now() >= deadline {
            let phase = self.snapshot().phase;
            if phase.is_empty() {
                bail!("Operation timed out");
            }
            bail!("Operation timed out ({phase})");
        }
        Ok(())
    }

    fn sleep_cancellable(&self, dur: Duration, deadline: Instant) -> Result<()> {
        let until = Instant::now() + dur;
        while Instant::now() < until {
            self.check(deadline)?;
            let rem = until.saturating_duration_since(Instant::now());
            std::thread::sleep(rem.min(Duration::from_millis(200)));
        }
        Ok(())
    }
}

/// One book returned by an IRCHighway search catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrcBook {
    pub key: String,
    pub full: String,
    pub server: String,
    pub title: String,
    pub author: String,
    pub format: String,
    pub size: String,
}

impl IrcBook {
    pub fn subtitle(&self) -> String {
        let author = if self.author.is_empty() { "Unknown author" } else { self.author.as_str() };
        format!("{} · {} · {} · {}", author, self.format.to_uppercase(), self.size, self.server)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCount {
    pub name: String,
    pub count: usize,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub query: String,
    pub all_total: usize,
    pub total: usize,
    pub parse_errors: usize,
    pub truncated: bool,
    pub providers: Vec<ProviderCount>,
    pub books: Vec<IrcBook>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderMode {
    #[default]
    All,
    Selected,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderPrefs {
    pub mode: ProviderMode,
    pub selected: Vec<String>,
}

impl ProviderPrefs {
    pub fn load(store: &Store) -> Self {
        fs::read(store.root().join(PROVIDERS_PREFS_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::store::atomic_bytes(&store.root().join(PROVIDERS_PREFS_FILE), &bytes)
    }

    pub fn enabled(&self, name: &str) -> bool {
        match self.mode {
            ProviderMode::All => true,
            ProviderMode::Selected => self.selected.iter().any(|s| s.eq_ignore_ascii_case(name)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderState {
    pub mode: ProviderMode,
    pub providers: Vec<ProviderCount>,
    pub query: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SearchSnapshot {
    query: String,
    at: u64,
    content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub at: u64,
    pub title: String,
    pub author: String,
    pub key: String,
    pub path: String,
    pub status: String,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadResult {
    pub title: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub existing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    pub server: String,
    pub nickname: String,
    pub tls_mode: TlsMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyObservation {
    pub observation_id: String,
    pub host: String,
    pub ipv4: String,
    pub fingerprint: String,
    pub valid_until: u64,
    pub observed_at: u64,
    pub route_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadedBook {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub clean_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameItem {
    pub from: String,
    pub to: String,
    pub path: PathBuf,
    pub destination: PathBuf,
    pub reason: Option<String>,
}

// ============================================================================
// Pure-Rust X.509 DER SPKI + Validity parser (no extra crypto crates required)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertInfo {
    pub spki_sha256: [u8; 32],
    pub not_before: u64,
    pub not_after: u64,
}

type DerTlv<'a> = (u8, &'a [u8], &'a [u8], &'a [u8]);

fn read_der_tlv(input: &[u8]) -> Result<DerTlv<'_>> {
    ensure!(!input.is_empty(), "truncated DER");
    let tag = input[0];
    ensure!(input.len() >= 2, "truncated DER length");
    let len_byte = input[1];
    let (len, header_len) = if len_byte & 0x80 == 0 {
        (usize::from(len_byte), 2)
    } else {
        let count = usize::from(len_byte & 0x7f);
        ensure!(count > 0 && count <= 4 && input.len() >= 2 + count, "invalid DER length");
        let mut l = 0usize;
        for &b in &input[2..2 + count] {
            l = (l << 8) | usize::from(b);
        }
        (l, 2 + count)
    };
    let end = header_len.checked_add(len).context("DER length overflow")?;
    ensure!(end <= input.len(), "DER value out of bounds");
    Ok((tag, &input[..end], &input[header_len..end], &input[end..]))
}

/// Parses an X.509 DER leaf certificate to extract the SHA-256 of its raw
/// `SubjectPublicKeyInfo` (identical to Go's `leaf.RawSubjectPublicKeyInfo`)
/// and its `notBefore` / `notAfter` Unix timestamps.
pub fn parse_x509_spki_and_validity(cert_der: &[u8]) -> Result<CertInfo> {
    let (tag, _, cert_seq, _) = read_der_tlv(cert_der)?;
    ensure!(tag == 0x30, "certificate is not a DER SEQUENCE");
    let (tbs_tag, _, mut tbs, _) = read_der_tlv(cert_seq)?;
    ensure!(tbs_tag == 0x30, "TBSCertificate is not a DER SEQUENCE");

    // Optional explicit [0] version
    if tbs.first() == Some(&0xA0) {
        let (_, _, _, rest) = read_der_tlv(tbs)?;
        tbs = rest;
    }
    // serialNumber
    let (_, _, _, tbs) = read_der_tlv(tbs)?;
    // signature AlgorithmIdentifier
    let (_, _, _, tbs) = read_der_tlv(tbs)?;
    // issuer Name
    let (_, _, _, tbs) = read_der_tlv(tbs)?;
    // validity SEQUENCE { notBefore, notAfter }
    let (val_tag, _, val_body, tbs) = read_der_tlv(tbs)?;
    ensure!(val_tag == 0x30, "Validity is not a DER SEQUENCE");
    let (nb_tag, _, nb_bytes, val_rest) = read_der_tlv(val_body)?;
    let (na_tag, _, na_bytes, _) = read_der_tlv(val_rest)?;
    let not_before = parse_asn1_time(nb_tag, nb_bytes)?;
    let not_after = parse_asn1_time(na_tag, na_bytes)?;
    // subject Name
    let (_, _, _, tbs) = read_der_tlv(tbs)?;
    // subjectPublicKeyInfo SEQUENCE (exact raw TLV bytes)
    let (spki_tag, spki_raw, _, _) = read_der_tlv(tbs)?;
    ensure!(spki_tag == 0x30, "SubjectPublicKeyInfo is not a DER SEQUENCE");

    let digest = Sha256::digest(spki_raw);
    let mut spki_sha256 = [0u8; 32];
    spki_sha256.copy_from_slice(&digest);
    Ok(CertInfo { spki_sha256, not_before, not_after })
}

fn parse_asn1_time(tag: u8, bytes: &[u8]) -> Result<u64> {
    let s = std::str::from_utf8(bytes).context("ASN.1 time not UTF-8")?;
    let s = s.strip_suffix('Z').context("ASN.1 time missing Z")?;
    let (year, rest): (i64, &str) = match tag {
        0x17 => {
            // UTCTime: YYMMDDHHMMSS
            ensure!(s.len() >= 10, "short UTCTime");
            let yy: i64 = s[0..2].parse()?;
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            (year, &s[2..])
        }
        0x18 => {
            // GeneralizedTime: YYYYMMDDHHMMSS
            ensure!(s.len() >= 12, "short GeneralizedTime");
            let year: i64 = s[0..4].parse()?;
            (year, &s[4..])
        }
        _ => bail!("unexpected ASN.1 time tag 0x{tag:02x}"),
    };
    let month: i64 = rest[0..2].parse()?;
    let day: i64 = rest[2..4].parse()?;
    let hour: i64 = rest[4..6].parse()?;
    let min: i64 = rest[6..8].parse()?;
    let sec: i64 = if rest.len() >= 10 { rest[8..10].parse()? } else { 0 };
    ensure!((1..=12).contains(&month) && (1..=31).contains(&day), "invalid ASN.1 date");
    let days = days_from_civil(year, month, day);
    let unix = days * 86_400 + hour * 3_600 + min * 60 + sec;
    ensure!(unix >= 0, "ASN.1 time before epoch");
    Ok(unix as u64)
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn hex_decode_32(hex: &str) -> Result<[u8; 32]> {
    ensure!(is_valid_pin(hex), "IRC pin must be 64 hexadecimal characters");
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?;
    }
    Ok(out)
}

fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

// ============================================================================
// Rustls TLS Verifiers: Strict, Pinned SPKI, and TLS-only Key Inspection Probe
// ============================================================================

#[derive(Debug)]
struct PinnedSpkiVerifier {
    expected_pin: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedSpkiVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let info = parse_x509_spki_and_validity(end_entity.as_ref())
            .map_err(|e| rustls::Error::General(format!("certificate parse failed: {e}")))?;
        if !ct_eq_32(&info.spki_sha256, &self.expected_pin) {
            return Err(rustls::Error::General("IRC public key pin mismatch".into()));
        }
        let secs = now.as_secs();
        if secs < info.not_before || secs > info.not_after {
            return Err(rustls::Error::General("pinned IRC certificate is not currently valid".into()));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// TLS-only certificate inspection verifier. Never used for IRC protocol
/// registration, search, or downloads.
#[derive(Debug)]
struct ProbeCertVerifier {
    provider: Arc<CryptoProvider>,
    observed: Arc<Mutex<Option<CertInfo>>>,
}

impl ServerCertVerifier for ProbeCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let info = parse_x509_spki_and_validity(end_entity.as_ref())
            .map_err(|e| rustls::Error::General(format!("certificate parse failed: {e}")))?;
        let secs = now.as_secs();
        if secs < info.not_before || secs > info.not_after {
            return Err(rustls::Error::General("IRC certificate is not currently valid".into()));
        }
        if let Ok(mut slot) = self.observed.lock() {
            *slot = Some(info);
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_client_config(cfg: &BookBasketConfig) -> Result<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    match cfg.tls_mode {
        TlsMode::Strict => {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .context("TLS protocol setup failed")?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(Arc::new(config))
        }
        TlsMode::Pinned => {
            let pin = hex_decode_32(&cfg.tls_pin)?;
            let verifier = Arc::new(PinnedSpkiVerifier { expected_pin: pin, provider: provider.clone() });
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .context("TLS protocol setup failed")?
                .dangerous()
                .with_custom_certificate_verifier(verifier)
                .with_no_client_auth();
            Ok(Arc::new(config))
        }
    }
}

pub fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
    {
        return false;
    }
    if o[0] == 0 || o[0] >= 224 {
        return false;
    }
    // CGNAT 100.64.0.0/10
    if o[0] == 100 && (64..=127).contains(&o[1]) {
        return false;
    }
    // Benchmark 198.18.0.0/15
    if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
        return false;
    }
    true
}

fn parse_public_ipv4(raw: &str) -> Option<Ipv4Addr> {
    let ip: Ipv4Addr = raw.trim().parse().ok()?;
    is_public_ipv4(ip).then_some(ip)
}

fn resolve_ipv4(host: &str, port: u16) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(addrs) = (host, port).to_socket_addrs() {
        for addr in addrs {
            if let IpAddr::V4(v4) = addr.ip()
                && is_public_ipv4(v4)
                && !out.contains(&v4)
            {
                out.push(v4);
            }
        }
    }
    out
}

fn preferred_routes(cfg: &BookBasketConfig) -> Vec<Ipv4Addr> {
    if cfg.tls_mode != TlsMode::Pinned || !is_valid_pin(&cfg.tls_pin) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(ip) = parse_public_ipv4(&cfg.cached_route_ip) {
        out.push(ip);
    }
    if cfg.tls_pin.eq_ignore_ascii_case(KNOWN_ROUTE_PIN)
        && let Some(ip) = parse_public_ipv4(KNOWN_ROUTE_IPV4)
        && !out.contains(&ip)
    {
        out.push(ip);
    }
    out
}

fn is_tls_trust_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("invalid peer certificate")
        || lower.contains("unknownissuer")
        || lower.contains("notvalidforname")
        || lower.contains("public key pin mismatch")
        || lower.contains("certificate is not currently valid")
        || lower.contains("certificate parse failed")
}

fn dial_tls_endpoint(
    ip: Ipv4Addr,
    port: u16,
    server_name: &str,
    tls_cfg: Arc<ClientConfig>,
    connect_timeout: Duration,
    ctrl: &JobControl,
    deadline: Instant,
) -> Result<StreamOwned<ClientConnection, TcpStream>> {
    ctrl.check(deadline)?;
    let rem = deadline.saturating_duration_since(Instant::now());
    let addr = SocketAddr::new(IpAddr::V4(ip), port);
    let tcp = TcpStream::connect_timeout(&addr, connect_timeout.min(rem).max(Duration::from_millis(500)))
        .with_context(|| format!("TCP connection to {addr} failed"))?;
    tcp.set_read_timeout(Some(IRC_READ_TIMEOUT))?;
    tcp.set_write_timeout(Some(Duration::from_millis(500)))?;
    let name = ServerName::try_from(server_name.to_owned()).map_err(|_| anyhow!("invalid TLS server name"))?;
    let conn = ClientConnection::new(tls_cfg, name).context("TLS client init failed")?;
    let mut stream = StreamOwned::new(conn, tcp);
    let handshake_deadline = deadline.min(Instant::now() + Duration::from_secs(10));
    while stream.conn.is_handshaking() {
        ctrl.check(deadline)?;
        if Instant::now() >= handshake_deadline {
            bail!("TLS handshake with {addr} timed out");
        }
        match stream.conn.complete_io(&mut stream.sock) {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(anyhow!("TLS handshake with {addr} failed: {e}")),
        }
    }
    let _ = stream.sock.set_write_timeout(Some(Duration::from_secs(12)));
    Ok(stream)
}

/// First-time TLS certificate inspection (strictly TLS-only: never sends IRC
/// nickname, registration, or search). Matches `bookbasket-koreader`'s
/// `irc-key-probe`.
pub fn probe_server_key(store: &Store, cfg: &BookBasketConfig, ctrl: &JobControl) -> Result<KeyObservation> {
    if cfg.tls_mode != TlsMode::Strict || !cfg.tls_pin.is_empty() {
        bail!("A key is already configured. Verify any replacement independently and use manual certificate trust.");
    }
    let deadline = Instant::now() + Duration::from_secs(cfg.search_timeout_secs);
    let _conn = IrcConnGuard::acquire(ctrl, deadline)?;
    let _ = fs::remove_file(store.root().join(KEY_OBS_FILE));
    let mut failures = Vec::new();

    for round in 0..3 {
        if let Err(e) = ctrl.check(deadline) {
            if !ctrl.is_cancelled() && !failures.is_empty() {
                bail!("Certificate inspection timed out: {}", failures.join("; "));
            }
            return Err(e);
        }
        if round > 0 {
            ctrl.set_phase("Retrying certificate discovery");
            ctrl.sleep_cancellable(Duration::from_secs(2), deadline)?;
        }
        ctrl.set_phase("Resolving IRC server");
        let dns_ips = resolve_ipv4(IRC_HOST, IRC_PORT);
        let mut routes: Vec<(Ipv4Addr, &'static str)> = dns_ips.into_iter().map(|ip| (ip, "DNS")).collect();
        if let Some(hint) = parse_public_ipv4(KNOWN_ROUTE_IPV4)
            && !routes.iter().any(|(ip, _)| *ip == hint)
        {
            routes.push((hint, "historical IPv4 hint"));
        }
        for (ip, source) in routes {
            if let Err(e) = ctrl.check(deadline) {
                if !ctrl.is_cancelled() && !failures.is_empty() {
                    bail!("Certificate inspection timed out: {}", failures.join("; "));
                }
                return Err(e);
            }
            ctrl.set_phase(format!("Inspecting server certificate ({source})"));
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let observed = Arc::new(Mutex::new(None));
            let verifier = Arc::new(ProbeCertVerifier { provider: provider.clone(), observed: observed.clone() });
            let tls_cfg = Arc::new(
                ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .context("TLS setup failed")?
                    .dangerous()
                    .with_custom_certificate_verifier(verifier)
                    .with_no_client_auth(),
            );
            match dial_tls_endpoint(ip, IRC_PORT, IRC_HOST, tls_cfg, Duration::from_secs(7), ctrl, deadline) {
                Ok(_stream) => {
                    ctrl.check(deadline)?;
                    let info = observed
                        .lock()
                        .ok()
                        .and_then(|g| g.clone())
                        .context("IRC peer did not present a certificate")?;
                    let now = unix_now();
                    let nonce = Sha256::digest(format!("obs:{now}:{ip}:{}", hex_encode(&info.spki_sha256)).as_bytes());
                    let obs = KeyObservation {
                        observation_id: hex_encode(&nonce[..16]),
                        host: IRC_HOST.to_owned(),
                        ipv4: ip.to_string(),
                        fingerprint: hex_encode(&info.spki_sha256),
                        valid_until: info.not_after,
                        observed_at: now,
                        route_source: source.to_owned(),
                    };
                    let bytes = serde_json::to_vec_pretty(&obs)?;
                    crate::store::atomic_bytes(&store.root().join(KEY_OBS_FILE), &bytes)?;
                    return Ok(obs);
                }
                Err(e) => {
                    if ctrl.is_cancelled() {
                        return Err(e);
                    }
                    failures.push(format!("{ip} ({source}): {e}"));
                }
            }
        }
    }
    ctrl.check(deadline)?;
    if failures.is_empty() {
        bail!("No reachable public IPv4 IRC endpoint");
    }
    bail!("Certificate inspection failed: {}", failures.join("; "))
}

/// Re-verifies the observed key on the same endpoint with pinned TLS before
/// persisting it, matching `bookbasket-koreader`'s `irc-key-approve`.
pub fn approve_server_key(store: &Store, obs: &KeyObservation, ctrl: &JobControl) -> Result<BookBasketConfig> {
    let mut cfg = BookBasketConfig::load(store);
    if cfg.tls_mode != TlsMode::Strict || !cfg.tls_pin.is_empty() {
        bail!("A key is already configured. Use manual certificate trust to replace it.");
    }
    let saved: KeyObservation = serde_json::from_slice(
        &fs::read(store.root().join(KEY_OBS_FILE)).context("No pending server key; inspect the certificate again")?,
    )
    .context("Invalid pending server key; inspect again")?;
    let now = unix_now();
    ensure!(
        saved.observation_id == obs.observation_id
            && saved.fingerprint.eq_ignore_ascii_case(&obs.fingerprint)
            && is_valid_pin(&saved.fingerprint)
            && saved.host == IRC_HOST
            && now >= saved.observed_at
            && now.saturating_sub(saved.observed_at) <= KEY_OBSERVATION_TTL_SECS
            && now < saved.valid_until,
        "Pending key is different, invalid or expired; inspect again"
    );
    let ip = parse_public_ipv4(&saved.ipv4).context("Invalid observed IPv4 route")?;
    let deadline = Instant::now() + Duration::from_secs(cfg.search_timeout_secs);
    cfg.tls_mode = TlsMode::Pinned;
    cfg.tls_pin = saved.fingerprint.to_ascii_lowercase();
    ctrl.set_phase("Checking the selected key again");
    let tls_cfg = tls_client_config(&cfg)?;
    let _conn = IrcConnGuard::acquire(ctrl, deadline)?;
    let _stream = dial_tls_endpoint(ip, IRC_PORT, IRC_HOST, tls_cfg, Duration::from_secs(10), ctrl, deadline)?;
    ctrl.check(deadline)?;
    cfg.cached_route_ip = ip.to_string();
    cfg.save(store)?;
    let _ = fs::remove_file(store.root().join(KEY_OBS_FILE));
    Ok(cfg)
}

// ============================================================================
// IRC Protocol Message Parser & Session
// ============================================================================

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IrcMessage {
    pub prefix: String,
    pub command: String,
    pub args: Vec<String>,
    pub trailing: String,
}

impl IrcMessage {
    pub fn parse(raw: &str) -> Self {
        let mut m = Self::default();
        let mut line = raw.trim();
        if line.starts_with('@')
            && let Some((_, rest)) = line.split_once(' ')
        {
            line = rest.trim_start();
        }
        if let Some(after) = line.strip_prefix(':')
            && let Some((prefix, rest)) = after.split_once(' ')
        {
            m.prefix = prefix.to_owned();
            line = rest.trim_start();
        }
        if let Some((head, tail)) = line.split_once(" :") {
            m.trailing = tail.to_owned();
            line = head;
        }
        let mut fields = line.split_whitespace();
        if let Some(cmd) = fields.next() {
            m.command = cmd.to_ascii_uppercase();
            m.args = fields.map(str::to_owned).collect();
        }
        m
    }

    pub fn sender(&self) -> &str {
        self.prefix.split('!').next().unwrap_or("")
    }

    pub fn target(&self, nick: &str) -> bool {
        self.args.first().is_some_and(|a| a.eq_ignore_ascii_case(nick))
    }
}

fn search_sender(sender: &str, configured: &str) -> bool {
    let s = sender.trim();
    if s.is_empty() {
        return false;
    }
    if !configured.is_empty() && s.eq_ignore_ascii_case(configured) {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    lower == "search" || lower == "searchook" || lower == "searchbot" || lower.starts_with("search")
}

fn fallback_search_bot(primary: &str) -> Option<&'static str> {
    if primary.eq_ignore_ascii_case("search") {
        Some("searchook")
    } else if primary.eq_ignore_ascii_case("searchook") {
        Some("search")
    } else {
        None
    }
}

/// Strips mIRC color (`\x03NN,MM`) and formatting control bytes so bot notices
/// can be matched and shown cleanly.
fn strip_irc_formatting(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x03' => {
                // Up to 2 foreground digits, optional comma + up to 2 background digits.
                let mut digits = 0;
                while digits < 2 && chars.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                    chars.next();
                    digits += 1;
                }
                if digits > 0 && chars.peek() == Some(&',') {
                    let mut lookahead = chars.clone();
                    lookahead.next();
                    if lookahead.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                        chars.next();
                        let mut bg = 0;
                        while bg < 2 && chars.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                            chars.next();
                            bg += 1;
                        }
                    }
                }
            }
            '\x02' | '\x0f' | '\x11' | '\x16' | '\x1d' | '\x1e' | '\x1f' => {}
            _ => out.push(c),
        }
    }
    out.trim().to_owned()
}

fn channel_provider_names(trailing: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in trailing.split_whitespace() {
        let name = word.trim_start_matches(['~', '&', '@', '%', '+']);
        if name.len() != word.len() && valid_provider_name(name) {
            out.push(name.to_owned());
        }
    }
    out
}

pub fn merge_provider_names(groups: &[&[String]]) -> Vec<String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for group in groups {
        for name in *group {
            if valid_provider_name(name) {
                map.insert(name.to_ascii_lowercase(), name.clone());
            }
        }
    }
    map.into_values().collect()
}

struct IrcSession<S: Read + Write = StreamOwned<ClientConnection, TcpStream>> {
    reader: BufReader<S>,
    line_buf: Vec<u8>,
    nick: String,
    server: String,
    providers: Vec<String>,
    /// Declared last so the socket closes before the next connection may start.
    _conn: Option<IrcConnGuard>,
}

/// Set while an IRC control connection exists. IRCHighway limits connections
/// per IP, so search, download, provider refresh and the connection check
/// never overlap, even if two jobs are started at once.
static IRC_CONNECTION_ACTIVE: AtomicBool = AtomicBool::new(false);

struct IrcConnGuard;

impl IrcConnGuard {
    fn try_acquire() -> Option<Self> {
        if IRC_CONNECTION_ACTIVE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            Some(Self)
        } else {
            None
        }
    }

    /// Waits (cancellably, until `deadline`) for any other IRC connection to end.
    fn acquire(ctrl: &JobControl, deadline: Instant) -> Result<Self> {
        loop {
            if let Some(g) = Self::try_acquire() {
                return Ok(g);
            }
            ctrl.set_phase("Waiting for the other IRC connection to finish");
            ctrl.sleep_cancellable(Duration::from_millis(250), deadline)?;
        }
    }
}

impl Drop for IrcConnGuard {
    fn drop(&mut self) {
        IRC_CONNECTION_ACTIVE.store(false, Ordering::Release);
    }
}

const MAX_IRC_LINE_BYTES: usize = 64 * 1024;

/// Reads one `\n`-terminated IRC line into `raw` and decodes it lossily so
/// legacy Latin-1/CP1252 bytes in MOTDs, topics, or `#ebooks` notices never
/// abort the stream. Preserves partial reads in `raw` across `WouldBlock`,
/// `TimedOut`, `Interrupted`, and `stop_at` boundaries.
fn read_irc_line_lossy<R: BufRead>(
    reader: &mut R,
    raw: &mut Vec<u8>,
    ctrl: &JobControl,
    deadline: Instant,
    stop_at: Option<Instant>,
) -> Result<Option<String>> {
    let mut discarding = raw.len() > MAX_IRC_LINE_BYTES;
    loop {
        ctrl.check(deadline)?;
        if let Some(limit) = stop_at
            && Instant::now() >= limit
        {
            return Ok(None);
        }
        let mut chunk = Vec::new();
        let target: &mut Vec<u8> = if discarding { &mut chunk } else { &mut *raw };
        match reader.read_until(b'\n', target) {
            Ok(0) => {
                if raw.is_empty() {
                    bail!("IRC server closed the connection");
                }
                let line = String::from_utf8_lossy(raw).into_owned();
                raw.clear();
                return Ok(Some(line));
            }
            Ok(_) => {
                if discarding {
                    if chunk.ends_with(b"\n") {
                        let line = String::from_utf8_lossy(raw).into_owned();
                        raw.clear();
                        return Ok(Some(line));
                    }
                    continue;
                }
                if raw.ends_with(b"\n") {
                    if raw.len() > MAX_IRC_LINE_BYTES {
                        raw.truncate(MAX_IRC_LINE_BYTES);
                    }
                    let line = String::from_utf8_lossy(raw).into_owned();
                    raw.clear();
                    return Ok(Some(line));
                }
                if raw.len() > MAX_IRC_LINE_BYTES {
                    raw.truncate(MAX_IRC_LINE_BYTES);
                    discarding = true;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                if !raw.is_empty() {
                    let line = String::from_utf8_lossy(raw).into_owned();
                    raw.clear();
                    return Ok(Some(line));
                }
                bail!("IRC server closed the connection");
            }
            Err(e) => return Err(e.into()),
        }
    }
}

impl<S: Read + Write> IrcSession<S> {
    fn write_line(&mut self, line: &str) -> Result<()> {
        ensure!(!line.contains(['\r', '\n', '\0']), "invalid IRC line");
        let stream = self.reader.get_mut();
        stream.write_all(format!("{line}\r\n").as_bytes())?;
        stream.flush()?;
        Ok(())
    }

    fn next_message_until(
        &mut self,
        ctrl: &JobControl,
        deadline: Instant,
        stop_at: Option<Instant>,
    ) -> Result<Option<IrcMessage>> {
        loop {
            let Some(line) = read_irc_line_lossy(&mut self.reader, &mut self.line_buf, ctrl, deadline, stop_at)? else {
                return Ok(None);
            };
            let m = IrcMessage::parse(&line);
            if m.command == "PING" {
                let token = if !m.trailing.is_empty() {
                    m.trailing.as_str()
                } else {
                    m.args.first().map_or("", String::as_str)
                };
                self.write_line(&format!("PONG :{token}"))?;
                continue;
            }
            if m.command == "PRIVMSG" && m.target(&self.nick) && m.trailing == "\x01VERSION\x01" {
                let sender = m.sender().to_owned();
                if valid_irc_provider(&sender) {
                    let _ = self.write_line(&format!("NOTICE {sender} :\x01VERSION BookBasket ZenVerso\x01"));
                }
                continue;
            }
            if m.command == "ERROR" {
                bail!("IRC server closed the connection: {}", m.trailing);
            }
            return Ok(Some(m));
        }
    }

    fn next_message(&mut self, ctrl: &JobControl, deadline: Instant) -> Result<IrcMessage> {
        self.next_message_until(ctrl, deadline, None)?.context("IRC server closed the connection")
    }

    /// Registers `USER`/`NICK`, waits for `001` (`RPL_WELCOME`), and — when
    /// `join` is true — only then sends `JOIN #ebooks` and waits for `366`
    /// (`RPL_ENDOFNAMES`).
    fn register_and_join(&mut self, base_nick: &str, join: bool, ctrl: &JobControl, deadline: Instant) -> Result<()> {
        ctrl.set_phase("Waiting for IRC registration");
        self.write_line(&format!("USER {} 0 * :{}", self.nick, self.nick))?;
        self.write_line(&format!("NICK {}", self.nick))?;
        let mut registered = false;
        loop {
            let m = self.next_message(ctrl, deadline)?;
            match m.command.as_str() {
                "433" => {
                    self.nick = alternate_nick(base_nick);
                    self.write_line(&format!("NICK {}", self.nick))?;
                }
                "001" => {
                    if let Some(assigned) = m.args.first()
                        && !assigned.is_empty()
                    {
                        self.nick = assigned.clone();
                    }
                    self.server = m.prefix.clone();
                    if !join {
                        return Ok(());
                    }
                    if !registered {
                        registered = true;
                        ctrl.set_phase("Joining #ebooks catalogue channel");
                        self.write_line(&format!("JOIN #{IRC_CHANNEL}"))?;
                    }
                }
                "353" => {
                    if registered
                        && m.target(&self.nick)
                        && m.args.get(2).is_some_and(|c| c.eq_ignore_ascii_case(&format!("#{IRC_CHANNEL}")))
                    {
                        let found = channel_provider_names(&m.trailing);
                        self.providers = merge_provider_names(&[&self.providers, &found]);
                    }
                }
                "366" => {
                    if registered
                        && m.target(&self.nick)
                        && m.args.get(1).is_some_and(|c| c.eq_ignore_ascii_case(&format!("#{IRC_CHANNEL}")))
                    {
                        return Ok(());
                    }
                }
                "403" | "471" | "473" | "474" | "475" | "476" | "477" => {
                    bail!("IRC channel unavailable (numeric {})", m.command);
                }
                "432" | "436" | "437" | "464" | "465" => {
                    bail!("IRC registration rejected (numeric {})", m.command);
                }
                _ => {}
            }
        }
    }

    /// Waits for `dur` while actively reading the IRC stream so `PING` and CTCP
    /// `VERSION` messages are answered during the post-join wait and the
    /// search cooldown.
    fn settle(&mut self, dur: Duration, ctrl: &JobControl, deadline: Instant) -> Result<()> {
        let until = Instant::now() + dur;
        while Instant::now() < until {
            if let Some(m) = self.next_message_until(ctrl, deadline, Some(until))? {
                if m.command == "KICK" && m.args.get(1).is_some_and(|u| u.eq_ignore_ascii_case(&self.nick)) {
                    bail!("Kicked from #{IRC_CHANNEL}: {}", m.trailing);
                }
                if m.command == "353"
                    && m.target(&self.nick)
                    && m.args.get(2).is_some_and(|c| c.eq_ignore_ascii_case(&format!("#{IRC_CHANNEL}")))
                {
                    let found = channel_provider_names(&m.trailing);
                    self.providers = merge_provider_names(&[&self.providers, &found]);
                }
            }
        }
        Ok(())
    }
}

impl IrcSession {
    fn disconnect(mut self) {
        let _ = self.write_line("QUIT :Goodbye");
        let _ = self.reader.get_ref().sock.shutdown(std::net::Shutdown::Both);
    }
}

fn open_irc_session(
    store: &Store,
    cfg: &BookBasketConfig,
    join: bool,
    ctrl: &JobControl,
    deadline: Instant,
) -> Result<IrcSession> {
    let tls_cfg = tls_client_config(cfg)?;
    // Held across every dial and retry below, then moved into the session.
    let mut conn_guard = Some(IrcConnGuard::acquire(ctrl, deadline)?);
    let mut routes = preferred_routes(cfg);
    let mut last_err: Option<anyhow::Error> = None;

    for attempt in 0..3 {
        if let Err(e) = ctrl.check(deadline) {
            if !ctrl.is_cancelled()
                && let Some(prev) = last_err
            {
                return Err(prev);
            }
            return Err(e);
        }
        if attempt > 0 {
            ctrl.set_phase("Retrying IRC connection");
            ctrl.sleep_cancellable(Duration::from_secs(2), deadline)?;
        }
        let mut candidates = routes.clone();
        for ip in resolve_ipv4(IRC_HOST, IRC_PORT) {
            if !candidates.contains(&ip) {
                candidates.push(ip);
            }
        }
        if candidates.is_empty() {
            last_err = Some(anyhow!("DNS lookup for {IRC_HOST} returned no public IPv4 addresses"));
            routes.clear();
            continue;
        }

        ctrl.set_phase("Connecting to IRC");
        let mut connected: Option<(Ipv4Addr, StreamOwned<ClientConnection, TcpStream>)> = None;
        let mut dial_errs = Vec::new();
        for ip in candidates {
            if let Err(e) = ctrl.check(deadline) {
                if !ctrl.is_cancelled() && !dial_errs.is_empty() {
                    bail!("All IRC endpoints for {IRC_HOST}:{IRC_PORT} failed: {}", dial_errs.join("; "));
                }
                return Err(e);
            }
            match dial_tls_endpoint(ip, IRC_PORT, IRC_HOST, tls_cfg.clone(), Duration::from_secs(7), ctrl, deadline) {
                Ok(stream) => {
                    let _ = stream.sock.set_read_timeout(Some(IRC_READ_TIMEOUT));
                    connected = Some((ip, stream));
                    break;
                }
                Err(e) => {
                    if ctrl.is_cancelled() {
                        return Err(e);
                    }
                    dial_errs.push(format!("{ip}: {e}"));
                }
            }
        }
        let Some((remote_ip, stream)) = connected else {
            let err_msg = format!("All IRC endpoints for {IRC_HOST}:{IRC_PORT} failed: {}", dial_errs.join("; "));
            // Don't waste retry attempts (and risk timing out) when every reachable
            // server failed TLS certificate or SPKI pin verification.
            if !dial_errs.is_empty() && dial_errs.iter().all(|m| is_tls_trust_error(m)) {
                bail!("{err_msg}");
            }
            last_err = Some(anyhow!("{err_msg}"));
            routes.clear();
            continue;
        };

        let mut sess = IrcSession {
            reader: BufReader::new(stream),
            line_buf: Vec::new(),
            nick: cfg.nickname.clone(),
            server: String::new(),
            providers: Vec::new(),
            _conn: None,
        };
        let reg_res = sess.register_and_join(&cfg.nickname, join, ctrl, deadline);

        match reg_res {
            Ok(()) => {
                if cfg.tls_mode == TlsMode::Pinned && cfg.cached_route_ip != remote_ip.to_string() {
                    let mut updated = cfg.clone();
                    updated.cached_route_ip = remote_ip.to_string();
                    let _ = updated.save(store);
                }
                sess._conn = conn_guard.take();
                return Ok(sess);
            }
            Err(e) => {
                sess.disconnect();
                if ctrl.is_cancelled() {
                    return Err(e);
                }
                last_err = Some(e);
                routes.clear();
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("could not connect to IRC")))
}

/// Tests TLS + IRC registration (`USER`/`NICK` -> `001`), matching `irc-check`.
pub fn check_irc(store: &Store, cfg: &BookBasketConfig, ctrl: &JobControl) -> Result<CheckResult> {
    let deadline = Instant::now() + Duration::from_secs(cfg.search_timeout_secs);
    let sess = open_irc_session(store, cfg, false, ctrl, deadline)?;
    let result = CheckResult { server: sess.server.clone(), nickname: sess.nick.clone(), tls_mode: cfg.tls_mode };
    sess.disconnect();
    Ok(result)
}

// ============================================================================
// DCC SEND Parser & Safe Receiver
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DccOffer {
    pub filename: String,
    pub ip: Ipv4Addr,
    pub port: u16,
    pub size: u64,
}

/// Returns the text after a case-insensitive `DCC SEND` prefix (CTCP `\x01`
/// markers stripped). Uses `.get(..)` so a multi-byte character can't panic.
fn dcc_send_args(trailing: &str) -> Option<&str> {
    let text = trailing.trim_matches('\x01').trim();
    let after_dcc = text.get(..3).filter(|p| p.eq_ignore_ascii_case("DCC")).map(|_| &text[3..])?;
    if !after_dcc.starts_with(char::is_whitespace) {
        return None;
    }
    let after_ws = after_dcc.trim_start();
    let after_send = after_ws.get(..4).filter(|p| p.eq_ignore_ascii_case("SEND")).map(|_| &after_ws[4..])?;
    if !after_send.starts_with(char::is_whitespace) {
        return None;
    }
    Some(after_send.trim_start())
}

/// Parses a CTCP `DCC SEND` offer (supporting both quoted filenames and
/// unquoted filenames with spaces, matching `dcc/dcc.go`) and enforces
/// public-IPv4-only, safe filename, and bounded size rules.
pub fn parse_dcc_offer(trailing: &str, max_size: u64) -> Result<DccOffer> {
    let rest = dcc_send_args(trailing).context("not a DCC SEND offer")?;
    let (filename, ip_str, port_str, size_str) = if let Some(quoted) = rest.strip_prefix('"') {
        // `<ip> <port> <size>` never contain quotes, so the last quote closes
        // the name even when the name itself contains quotes. Anything after
        // the size (a reverse-DCC token) is ignored.
        let end = quoted.rfind('"').context("unterminated quoted DCC filename")?;
        let fname = quoted[..end].trim();
        let parts: Vec<&str> = quoted[end + 1..].split_whitespace().collect();
        ensure!(parts.len() >= 3, "incomplete DCC SEND parameters");
        (fname, parts[0], parts[1], parts[2])
    } else {
        // Parse the trailing `<ip> <port> <size>` tokens from the right so
        // unquoted filenames containing spaces still parse cleanly.
        let mut tokens: Vec<(usize, usize, &str)> = Vec::new();
        let mut i = 0;
        let bytes = rest.as_bytes();
        while i < bytes.len() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            tokens.push((start, i, &rest[start..i]));
        }
        ensure!(tokens.len() >= 4, "incomplete DCC SEND parameters");
        let n = tokens.len();
        let ip_tok = tokens[n - 3];
        let port_tok = tokens[n - 2];
        let size_tok = tokens[n - 1];
        let fname = rest[..ip_tok.0].trim_end();
        (fname, ip_tok.2, port_tok.2, size_tok.2)
    };
    let ip = match ip_str.parse::<u32>() {
        Ok(n) => Ipv4Addr::from(n),
        Err(_) => ip_str.parse::<Ipv4Addr>().context("invalid DCC IP address")?,
    };
    ensure!(is_public_ipv4(ip), "DCC endpoint must be a public IPv4 address");
    let port: u16 = port_str.parse().context("invalid DCC port")?;
    ensure!(port >= 1, "invalid DCC port");
    let size: u64 = size_str.parse().context("invalid DCC file size")?;
    ensure!(size > 0 && size <= max_size, "DCC offer exceeds allowed size ({size} bytes)");
    ensure!(
        !filename.is_empty()
            && filename.len() <= 240
            && filename != "."
            && filename != ".."
            && !filename.contains(['/', '\\', '\r', '\n', '\0']),
        "unsafe DCC filename"
    );
    Ok(DccOffer { filename: filename.to_owned(), ip, port, size })
}

fn receive_dcc(offer: &DccOffer, phase: &str, ctrl: &JobControl, deadline: Instant) -> Result<Vec<u8>> {
    ctrl.check(deadline)?;
    ctrl.set_transfer(phase, 0, offer.size);
    let rem = deadline.saturating_duration_since(Instant::now());
    let addr = SocketAddr::new(IpAddr::V4(offer.ip), offer.port);
    let mut sock = TcpStream::connect_timeout(&addr, Duration::from_secs(45).min(rem).max(Duration::from_secs(1)))
        .with_context(|| format!("DCC connection to {addr} failed"))?;
    sock.set_read_timeout(Some(Duration::from_millis(500)))?;
    let _ = sock.set_write_timeout(Some(Duration::from_millis(500)));

    let mut data = Vec::with_capacity((offer.size as usize).min(2 * 1024 * 1024));
    let mut buf = [0u8; 4096];
    let mut received: u64 = 0;
    let mut last_progress = Instant::now();
    while received < offer.size {
        ctrl.check(deadline)?;
        let want = ((offer.size - received) as usize).min(buf.len());
        match sock.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                received += n as u64;
                // Standard DCC acknowledgement (cumulative bytes received mod 2^32).
                let _ = sock.write_all(&(received as u32).to_be_bytes());
                if last_progress.elapsed() >= Duration::from_millis(250) || received == offer.size {
                    ctrl.set_transfer(phase, received, offer.size);
                    last_progress = Instant::now();
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
    ensure!(received == offer.size, "download size didn't match DCC file size ({received} of {})", offer.size);
    Ok(data)
}

// ============================================================================
// Catalogue Parser (exact Rust port of core/search_parser.go::parseLineV2)
// ============================================================================

const SUPPORTED_EXTS: [&str; 25] = [
    "epub", "mobi", "azw", "azw3", "pdf", "fb2", "rtf", "txt", "html", "htm", "lit", "doc", "docx", "odt", "cbr",
    "cbz", "cdr", "jpg", "png", "zip", "rar", "7z", "m4b", "mp3", "djvu",
];

const ARCHIVE_INNER_FMTS: [&str; 10] = ["epub", "mobi", "azw3", "azw", "pdf", "fb2", "rtf", "txt", "html", "lit"];

fn extract_info_size(info: &str) -> Option<String> {
    let s = info.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        let dot = i;
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == dot + 1 {
            i = dot;
        }
    }
    let num_end = i;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let unit_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    let unit = s[unit_start..i].to_ascii_uppercase();
    if matches!(unit.as_str(), "B" | "KB" | "MB" | "GB" | "TB" | "KIB" | "MIB" | "GIB" | "TIB") {
        let end = i;
        if num_end > 0 {
            return Some(s[..end].trim().to_owned());
        }
    }
    None
}

fn strip_percent_hex_prefix(stem: &str) -> &str {
    if let Some(rest) = stem.strip_prefix('%')
        && let Some(end) = rest.find('%')
        && end > 0
        && rest[..end].bytes().all(|b| b.is_ascii_hexdigit())
    {
        let after = &rest[end + 1..];
        if after.starts_with(char::is_whitespace) {
            return after.trim_start();
        }
    }
    stem
}

fn archive_inner_format(stem: &str) -> Option<&'static str> {
    let trimmed = stem.trim_end_matches(')').trim_end();
    let lower = trimmed.to_ascii_lowercase();
    for fmt in ARCHIVE_INNER_FMTS {
        if let Some(prefix) = lower.strip_suffix(fmt)
            && prefix.ends_with(['.', '(', ' '])
        {
            return Some(fmt);
        }
    }
    None
}

pub fn parse_search_line(raw: &str) -> Result<IrcBook> {
    let line = raw.trim();
    ensure!(line.starts_with('!'), "invalid record prefix");
    let (full, size) = if let Some(idx) = line.rfind("::INFO::") {
        let info = line[idx + "::INFO::".len()..].trim();
        let sz = extract_info_size(info).unwrap_or_else(|| "N/A".to_owned());
        (line[..idx].trim().to_owned(), sz)
    } else {
        (line.to_owned(), "N/A".to_owned())
    };
    let split = full.find([' ', '\t']).filter(|&i| i > 1).context("missing provider")?;
    let server = full[1..split].to_owned();
    let filename = full[split..].trim();
    let dot = filename.rfind('.').filter(|&i| i > 0 && i + 1 < filename.len()).context("unknown file format")?;
    let mut format = filename[dot + 1..].to_ascii_lowercase();
    ensure!(SUPPORTED_EXTS.contains(&format.as_str()), "unknown file format");
    let raw_stem = filename[..dot].trim();
    if matches!(format.as_str(), "zip" | "rar" | "7z")
        && let Some(inner) = archive_inner_format(raw_stem)
    {
        format = inner.to_owned();
    }
    let stem = strip_percent_hex_prefix(raw_stem);
    let (author, title) = if let Some((a, t)) = stem.split_once(" - ") {
        (a.trim().to_owned(), t.trim().to_owned())
    } else {
        (String::new(), stem.trim().to_owned())
    };
    ensure!(!title.is_empty(), "empty title");
    ensure!(
        valid_irc_provider(&server) && full.len() <= 460 && !full.contains(['\r', '\n', '\0']),
        "invalid catalogue entry"
    );
    let key = hex_encode(&Sha256::digest(full.as_bytes()));
    Ok(IrcBook { key, full, server, title, author, format, size })
}

pub fn build_catalog(text: &str, query: &str, epub_only: bool, prefs: &ProviderPrefs) -> Catalog {
    let mut parsed = Vec::new();
    let mut parse_errors = 0usize;
    for line in text.lines() {
        if line.trim_start().starts_with('!') {
            match parse_search_line(line) {
                Ok(b) => parsed.push(b),
                Err(_) => parse_errors += 1,
            }
        }
    }
    parsed.sort_by(|a, b| a.server.cmp(&b.server));

    let mut seen: HashSet<String> = HashSet::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut books: Vec<IrcBook> = Vec::new();
    let mut all_total = 0usize;
    let mut total = 0usize;

    for book in parsed {
        if epub_only && book.format != "epub" {
            continue;
        }
        if !seen.insert(book.key.clone()) {
            continue;
        }
        let lower = book.server.to_ascii_lowercase();
        if !counts.contains_key(&lower) {
            names.push(book.server.clone());
        }
        *counts.entry(lower).or_insert(0) += 1;
        all_total += 1;
        if !prefs.enabled(&book.server) {
            continue;
        }
        total += 1;
        if books.len() < MAX_RESULTS {
            books.push(book);
        }
    }
    let merged = merge_provider_names(&[&names]);
    let providers = merged
        .into_iter()
        .map(|name| {
            let count = counts.get(&name.to_ascii_lowercase()).copied().unwrap_or(0);
            ProviderCount { enabled: prefs.enabled(&name), name, count }
        })
        .collect();
    Catalog {
        query: query.to_owned(),
        all_total,
        total,
        parse_errors,
        truncated: total > books.len(),
        providers,
        books,
    }
}

fn read_catalogue_bytes(raw: &[u8], filename: &str) -> Result<String> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(io::Cursor::new(raw)).context("invalid catalogue ZIP")?;
        let mut selected: Option<usize> = None;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            if entry.is_dir() || !entry.name()?.to_ascii_lowercase().ends_with(".txt") {
                continue;
            }
            ensure!(selected.is_none(), "catalogue archive contains multiple text files");
            ensure!(entry.size() <= MAX_CATALOG_BYTES, "oversized catalogue archive");
            selected = Some(i);
        }
        let idx = selected.context("no text catalogue found in ZIP")?;
        let mut entry = archive.by_index(idx)?;
        let mut out = Vec::new();
        entry.by_ref().take(MAX_CATALOG_BYTES + 1).read_to_end(&mut out)?;
        ensure!(out.len() as u64 <= MAX_CATALOG_BYTES, "catalogue content exceeds allowed size");
        Ok(String::from_utf8_lossy(&out).into_owned())
    } else if lower.ends_with(".txt") {
        ensure!(raw.len() as u64 <= MAX_CATALOG_BYTES, "catalogue content exceeds allowed size");
        Ok(String::from_utf8_lossy(raw).into_owned())
    } else {
        bail!("unsupported catalogue format: {filename}")
    }
}

fn rate_limit_search(store: &Store, sess: &mut IrcSession, ctrl: &JobControl, deadline: Instant) -> Result<()> {
    let stamp = store.root().join(LAST_SEARCH_STAMP_FILE);
    if let Ok(meta) = fs::metadata(&stamp)
        && let Ok(modified) = meta.modified()
        && let Ok(elapsed) = SystemTime::now().duration_since(modified)
    {
        let cooldown = Duration::from_secs(IRC_SEARCH_COOLDOWN_SECS);
        if elapsed < cooldown {
            ctrl.set_phase("Waiting between search requests");
            sess.settle(cooldown - elapsed, ctrl, deadline)?;
        }
    }
    let _ = fs::write(&stamp, b"IRC search\n");
    Ok(())
}

impl<S: Read + Write> IrcSession<S> {
    /// Sends `@<bot> <query>` to `#ebooks` and waits for the catalogue `DCC SEND`
    /// offer (or `None` when the search bot explicitly reports no matches).
    ///
    /// If the primary bot does not acknowledge within `fallback_after`, automatically
    /// tries the alternate official `#ebooks` search bot (`@search` <-> `@searchook`)
    /// on the same already-settled connection.
    fn run_search_offer(
        &mut self,
        bot: &str,
        query: &str,
        fallback_after: Duration,
        ctrl: &JobControl,
        deadline: Instant,
    ) -> Result<Option<DccOffer>> {
        self.write_line(&format!("PRIVMSG #{IRC_CHANNEL} :@{bot} {query}"))?;
        ctrl.set_phase("Waiting for catalogue results");

        let mut fallback_bot = fallback_search_bot(bot);
        let mut fallback_at = fallback_bot.map(|_| Instant::now() + fallback_after);

        loop {
            let Some(m) = self.next_message_until(ctrl, deadline, fallback_at)? else {
                if let Some(fb) = fallback_bot.take() {
                    fallback_at = None;
                    ctrl.set_phase(format!("@{bot} did not reply; trying @{fb}"));
                    self.write_line(&format!("PRIVMSG #{IRC_CHANNEL} :@{fb} {query}"))?;
                    continue;
                }
                bail!("IRC server closed the connection");
            };
            if m.command == "KICK" && m.args.get(1).is_some_and(|u| u.eq_ignore_ascii_case(&self.nick)) {
                bail!("Kicked from #{IRC_CHANNEL}: {}", strip_irc_formatting(&m.trailing));
            }
            if m.target(&self.nick) && matches!(m.command.as_str(), "404" | "442" | "439") {
                let reason = strip_irc_formatting(&m.trailing);
                if reason.is_empty() {
                    bail!("IRC search rejected (numeric {})", m.command);
                }
                bail!("IRC search rejected ({}: {reason})", m.command);
            }
            if !m.target(&self.nick) {
                continue;
            }
            let sender = m.sender();
            let from_search = search_sender(sender, bot);
            if m.command == "NOTICE" && from_search {
                let clean = strip_irc_formatting(&m.trailing);
                let lower = clean.to_ascii_lowercase();
                log::info!("bookbasket: NOTICE from {sender}: {clean}");
                if lower.contains("search denied")
                    || lower.contains("denied")
                    || lower.contains("too short")
                    || lower.contains("must be at least")
                    || lower.contains("already have")
                    || (lower.contains("wait") && (lower.contains("second") || lower.contains("minute")))
                {
                    bail!("IRC search denied: {clean}");
                }
                if lower.contains("no results")
                    || lower.contains("no matches")
                    || lower.contains(" 0 matches")
                    || lower.contains("returned 0 ")
                    || lower.contains("sorry")
                {
                    return Ok(None);
                }
                if lower.contains("accepted") {
                    fallback_bot = None;
                    fallback_at = None;
                    ctrl.set_phase("Search accepted; waiting for catalogue");
                } else if lower.contains("matches") {
                    fallback_bot = None;
                    fallback_at = None;
                    ctrl.set_phase("Matches found; waiting for catalogue");
                }
                continue;
            }
            if m.command != "PRIVMSG" || dcc_send_args(&m.trailing).is_none() {
                continue;
            }
            let is_elevated = self.providers.iter().any(|p| p.eq_ignore_ascii_case(sender));
            if !from_search && !is_elevated {
                continue;
            }
            let offer = match parse_dcc_offer(&m.trailing, MAX_CATALOG_BYTES) {
                Ok(o) => o,
                Err(_) if !from_search => continue,
                Err(e) => return Err(e),
            };
            let lower_file = offer.filename.to_ascii_lowercase();
            let looks_like_catalogue = lower_file.contains("_results_for")
                || lower_file.contains("results_for")
                || lower_file.contains("results for")
                || (from_search && (lower_file.ends_with(".zip") || lower_file.ends_with(".txt")));
            if !looks_like_catalogue {
                continue;
            }
            return Ok(Some(offer));
        }
    }
}

/// Searches IRCHighway `#ebooks` via `@<search_bot> <query>`, downloads and
/// parses the DCC catalogue, caches the raw snapshot + discovered providers,
/// and returns the filtered [`Catalog`].
pub fn search_irc(store: &Store, cfg: &BookBasketConfig, query: &str, ctrl: &JobControl) -> Result<Catalog> {
    let query = query.trim();
    ensure!(
        !query.is_empty() && query.len() <= 200 && !query.contains(['\r', '\n', '\0']),
        "enter a search of 1–200 characters"
    );
    let prefs = ProviderPrefs::load(store);
    let deadline = Instant::now() + Duration::from_secs(cfg.search_timeout_secs);

    let mut sess = open_irc_session(store, cfg, true, ctrl, deadline)?;
    let run = (|| -> Result<(String, Vec<String>)> {
        ctrl.set_phase(format!("Joined #{IRC_CHANNEL}; waiting {IRC_SETTLE_SECS}s before searching"));
        // The fixed waits get their own bound so a short search timeout can't
        // expire during them.
        let wait_deadline = Instant::now() + Duration::from_secs(IRC_SETTLE_SECS + IRC_SEARCH_COOLDOWN_SECS + 10);
        sess.settle(Duration::from_secs(IRC_SETTLE_SECS), ctrl, wait_deadline)?;
        rate_limit_search(store, &mut sess, ctrl, wait_deadline)?;
        let bot = cfg.search_bot.trim_start_matches('@');
        // The search timeout covers the bot's reply and the catalogue transfer;
        // connecting, joining and the waits above have already used part of
        // the first deadline.
        let deadline = Instant::now() + Duration::from_secs(cfg.search_timeout_secs);
        let Some(offer) =
            sess.run_search_offer(bot, query, Duration::from_secs(IRC_BOT_FALLBACK_SECS), ctrl, deadline)?
        else {
            return Ok((String::new(), sess.providers.clone()));
        };
        let raw = receive_dcc(&offer, "Receiving catalogue", ctrl, deadline)?;
        ctrl.set_phase("Parsing search results");
        let text = read_catalogue_bytes(&raw, &offer.filename)?;
        Ok((text, sess.providers.clone()))
    })();
    sess.disconnect();
    let (content, providers) = run?;
    let snapshot = SearchSnapshot { query: query.to_owned(), at: unix_now(), content: content.clone() };
    let _ = crate::store::atomic_bytes(&store.root().join(LAST_SEARCH_FILE), &serde_json::to_vec(&snapshot)?);
    if !providers.is_empty() {
        let merged = merge_provider_names(&[&providers]);
        let _ = crate::store::atomic_bytes(&store.root().join(PROVIDERS_KNOWN_FILE), &serde_json::to_vec(&merged)?);
    }
    Ok(build_catalog(&content, query, cfg.epub_only, &prefs))
}

/// Re-applies current `epub_only` and provider preferences locally to the last
/// saved catalogue without sending a new IRC search.
pub fn last_search(store: &Store, cfg: &BookBasketConfig) -> Result<Catalog> {
    let bytes = fs::read(store.root().join(LAST_SEARCH_FILE)).context("No saved search yet")?;
    let snap: SearchSnapshot = serde_json::from_slice(&bytes)?;
    let prefs = ProviderPrefs::load(store);
    Ok(build_catalog(&snap.content, &snap.query, cfg.epub_only, &prefs))
}

/// Returns the current provider list with per-provider counts from the last
/// search snapshot.
pub fn provider_state(store: &Store, cfg: &BookBasketConfig) -> ProviderState {
    let prefs = ProviderPrefs::load(store);
    let known: Vec<String> = fs::read(store.root().join(PROVIDERS_KNOWN_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut from_last: Vec<String> = Vec::new();
    let mut query = String::new();
    if let Ok(bytes) = fs::read(store.root().join(LAST_SEARCH_FILE))
        && let Ok(snap) = serde_json::from_slice::<SearchSnapshot>(&bytes)
    {
        query = snap.query.clone();
        let all_cat = build_catalog(&snap.content, &snap.query, cfg.epub_only, &ProviderPrefs::default());
        for p in all_cat.providers {
            counts.insert(p.name.to_ascii_lowercase(), p.count);
            from_last.push(p.name);
        }
    }
    let all_names = merge_provider_names(&[&known, &from_last, &prefs.selected]);
    let providers = all_names
        .into_iter()
        .map(|name| {
            let count = counts.get(&name.to_ascii_lowercase()).copied().unwrap_or(0);
            ProviderCount { enabled: prefs.enabled(&name), name, count }
        })
        .collect();
    ProviderState { mode: prefs.mode, providers, query }
}

pub fn toggle_provider(store: &Store, cfg: &BookBasketConfig, name: &str) -> Result<ProviderState> {
    let state = provider_state(store, cfg);
    let mut selected = Vec::new();
    let mut found = false;
    for item in &state.providers {
        let mut on = item.enabled;
        if item.name.eq_ignore_ascii_case(name) {
            on = !on;
            found = true;
        }
        if on {
            selected.push(item.name.clone());
        }
    }
    ensure!(found, "unknown provider");
    let prefs = ProviderPrefs { mode: ProviderMode::Selected, selected };
    prefs.save(store)?;
    Ok(provider_state(store, cfg))
}

pub fn set_all_providers(store: &Store, cfg: &BookBasketConfig, all: bool) -> Result<ProviderState> {
    let prefs = if all {
        ProviderPrefs { mode: ProviderMode::All, selected: Vec::new() }
    } else {
        ProviderPrefs { mode: ProviderMode::Selected, selected: Vec::new() }
    };
    prefs.save(store)?;
    Ok(provider_state(store, cfg))
}

/// Joins `#ebooks` and refreshes the list of live elevated provider nicks.
pub fn refresh_providers(store: &Store, cfg: &BookBasketConfig, ctrl: &JobControl) -> Result<ProviderState> {
    let deadline = Instant::now() + Duration::from_secs(cfg.search_timeout_secs);
    let sess = open_irc_session(store, cfg, true, ctrl, deadline)?;
    let providers = merge_provider_names(&[&sess.providers]);
    sess.disconnect();
    crate::store::atomic_bytes(&store.root().join(PROVIDERS_KNOWN_FILE), &serde_json::to_vec(&providers)?)?;
    Ok(provider_state(store, cfg))
}

// ============================================================================
// Basket & Download History
// ============================================================================

pub fn read_basket(store: &Store) -> Vec<IrcBook> {
    fs::read(store.root().join(BASKET_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_basket(store: &Store, books: &[IrcBook]) -> Result<()> {
    crate::store::atomic_bytes(&store.root().join(BASKET_FILE), &serde_json::to_vec_pretty(books)?)
}

pub fn add_to_basket(store: &Store, additions: &[IrcBook]) -> Result<Vec<IrcBook>> {
    let mut books = read_basket(store);
    for b in additions {
        if !books.iter().any(|old| old.key == b.key) {
            ensure!(books.len() < MAX_BASKET, "basket limit reached");
            books.push(b.clone());
        }
    }
    save_basket(store, &books)?;
    Ok(books)
}

pub fn remove_from_basket(store: &Store, key: &str) -> Result<Vec<IrcBook>> {
    let mut books = read_basket(store);
    books.retain(|b| b.key != key);
    save_basket(store, &books)?;
    Ok(books)
}

pub fn read_history(store: &Store) -> Vec<HistoryRecord> {
    fs::read(store.root().join(HISTORY_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn append_history(store: &Store, rec: HistoryRecord) {
    let mut entries = read_history(store);
    entries.push(rec);
    if entries.len() > MAX_HISTORY {
        let drop = entries.len() - MAX_HISTORY;
        entries.drain(0..drop);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&entries) {
        let _ = crate::store::atomic_bytes(&store.root().join(HISTORY_FILE), &bytes);
    }
}

// ============================================================================
// EPUB Unwrapping, Structural Validation & Clean Filenames
// ============================================================================

/// Unwraps a raw EPUB or a ZIP containing a single EPUB (or returns raw bytes
/// for other formats when `epub_only` is off).
pub fn unwrap_book_bytes(raw: &[u8], filename: &str, require_epub: bool) -> Result<(Vec<u8>, String)> {
    let ext = Path::new(filename).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "epub" {
        return Ok((raw.to_vec(), "epub".to_owned()));
    }
    if ext == "zip" {
        let mut archive = zip::ZipArchive::new(io::Cursor::new(raw)).context("invalid ZIP archive")?;
        let mut match_idx: Option<(usize, String)> = None;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let ename = entry.name()?.into_owned();
            let eext = Path::new(&ename).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let ok_fmt = if require_epub {
                eext == "epub"
            } else {
                matches!(eext.as_str(), "epub" | "mobi" | "azw" | "azw3" | "pdf" | "fb2" | "cbz")
            };
            if !ok_fmt {
                continue;
            }
            ensure!(match_idx.is_none(), "archive contains multiple book files");
            ensure!(entry.size() <= MAX_BOOK_BYTES, "extracted book exceeds size limit");
            match_idx = Some((i, eext));
        }
        let (idx, found_ext) = match_idx.context("no suitable eBook found in ZIP archive")?;
        let mut entry = archive.by_index(idx)?;
        let mut out = Vec::new();
        entry.by_ref().take(MAX_BOOK_BYTES + 1).read_to_end(&mut out)?;
        ensure!(out.len() as u64 <= MAX_BOOK_BYTES, "invalid extracted book size");
        return Ok((out, found_ext));
    }
    if !require_epub && matches!(ext.as_str(), "mobi" | "azw" | "azw3" | "pdf" | "fb2" | "cbz") {
        return Ok((raw.to_vec(), ext));
    }
    bail!("unsupported book wrapper: .{ext}")
}

/// Validates EPUB ZIP structure, `mimetype == "application/epub+zip"`,
/// `META-INF/container.xml`, and bounded total uncompressed bytes (matching
/// `validateEPUB` in `bookbasket-koreader`).
pub fn validate_epub_bytes(raw: &[u8]) -> Result<()> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(raw)).context("invalid EPUB ZIP")?;
    ensure!(archive.len() <= 10_000, "EPUB has too many entries");
    let mut total: u64 = 0;
    let mut has_mime = false;
    let mut has_container = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        ensure!(entry.size() <= MAX_EPUB_EXPANDED.saturating_sub(total), "oversized EPUB contents");
        total += entry.size();
        let ename = entry.name()?.into_owned();
        if ename == "mimetype" {
            let mut buf = Vec::new();
            entry.take(1025).read_to_end(&mut buf)?;
            ensure!(buf.as_slice().trim_ascii() == b"application/epub+zip", "invalid EPUB mimetype");
            has_mime = true;
        } else {
            let mut sink = io::sink();
            let copied = io::copy(&mut entry.by_ref().take(MAX_EPUB_EXPANDED), &mut sink)?;
            if ename == "META-INF/container.xml" && copied > 0 {
                has_container = true;
            }
        }
    }
    ensure!(has_mime && has_container, "missing EPUB structure (mimetype or container.xml)");
    Ok(())
}

/// Strips `^[a-f0-9]{12} | ` prefixes, `(retail)`/`[retail]` tags, and extra
/// whitespace (matching `cleanBookStem` in `bookbasket-koreader`).
pub fn clean_book_stem(raw: &str) -> String {
    let mut s = raw.trim().to_owned();
    // Strip leading 12-hex-char prefix + "|"
    if let Some((head, tail)) = s.split_once('|') {
        let h = head.trim();
        if h.len() == 12 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
            s = tail.trim().to_owned();
        }
    }
    // Strip (retail) and [retail] case-insensitively
    for needle in ["(retail)", "[retail]"] {
        loop {
            let lower = s.to_ascii_lowercase();
            let Some(pos) = lower.find(needle) else { break };
            s.replace_range(pos..pos + needle.len(), " ");
        }
    }
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_matches(|c| c == ' ' || c == '.').to_owned()
}

pub fn filename_for_book(title: &str, author: &str, ext: &str) -> String {
    let mut base = title.trim().to_owned();
    let author = author.trim();
    if !author.is_empty() {
        if base.is_empty() {
            base = author.to_owned();
        } else {
            base = format!("{base} - {author}");
        }
    }
    let cleaned = clean_book_stem(&base);
    let mut safe = String::new();
    for ch in cleaned.chars() {
        let c = if (ch as u32) < 32
            || ch as u32 == 127
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            '_'
        } else {
            ch
        };
        if safe.len() + c.len_utf8() > 150 {
            break;
        }
        safe.push(c);
    }
    let stem = safe.trim_matches(|c| c == ' ' || c == '.');
    let stem = if stem.is_empty() { "BookBasket" } else { stem };
    let ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let ext = if ext.is_empty() { "epub" } else { ext.as_str() };
    format!("{stem}.{ext}")
}

fn commit_book_bytes(dir: &Path, raw: &[u8], title: &str, author: &str, ext: &str) -> Result<DownloadResult> {
    fs::create_dir_all(dir)?;
    let digest = Sha256::digest(raw);
    let name = filename_for_book(title, author, ext);
    let stem = name.strip_suffix(&format!(".{ext}")).unwrap_or(&name);

    for i in 0..100 {
        let candidate = if i == 0 { name.clone() } else { format!("{stem} ({}).{ext}", i + 1) };
        let dst = dir.join(&candidate);
        if dst.exists() {
            if let Ok(existing_bytes) = fs::read(&dst)
                && Sha256::digest(&existing_bytes) == digest
            {
                return Ok(DownloadResult {
                    title: title.to_owned(),
                    path: dst,
                    bytes: raw.len() as u64,
                    existing: true,
                });
            }
            continue;
        }
        crate::store::atomic_bytes(&dst, raw)?;
        sources::mark_arrived();
        return Ok(DownloadResult { title: title.to_owned(), path: dst, bytes: raw.len() as u64, existing: false });
    }
    bail!("could not choose an unused filename in {}", dir.display())
}

/// Downloads one IRC book over `#ebooks` + DCC SEND, validates it, saves it
/// atomically into `download_dir`, registers it in ZenVerso's library, and
/// records the attempt in `zen-bookbasket-history.json`.
pub fn download_irc_book(
    store: &Store,
    cfg: &BookBasketConfig,
    book: &IrcBook,
    ctrl: &JobControl,
) -> Result<DownloadResult> {
    let dir = cfg.resolved_download_dir(store);
    ensure!(is_safe_user_dir(&dir), "choose a download folder outside protected Kindle/KOReader paths");
    let deadline = Instant::now() + Duration::from_secs(cfg.download_timeout_secs);

    let res = (|| -> Result<DownloadResult> {
        let mut sess = open_irc_session(store, cfg, true, ctrl, deadline)?;
        let raw_res = (|| -> Result<(Vec<u8>, String)> {
            ctrl.set_phase(format!("Joined #{IRC_CHANNEL}; waiting {IRC_SETTLE_SECS}s before requesting"));
            let wait_deadline = Instant::now() + Duration::from_secs(IRC_SETTLE_SECS + 10);
            sess.settle(Duration::from_secs(IRC_SETTLE_SECS), ctrl, wait_deadline)?;
            sess.write_line(&format!("PRIVMSG #{IRC_CHANNEL} :{}", book.full))?;
            // The download timeout covers the provider's queue and the transfer.
            let deadline = Instant::now() + Duration::from_secs(cfg.download_timeout_secs);
            ctrl.set_phase(format!("Waiting for transfer from {}", book.server));
            loop {
                let m = sess.next_message(ctrl, deadline)?;
                if m.command == "KICK" && m.args.get(1).is_some_and(|u| u.eq_ignore_ascii_case(&sess.nick)) {
                    bail!("Kicked from #{IRC_CHANNEL}: {}", strip_irc_formatting(&m.trailing));
                }
                if m.target(&sess.nick) && matches!(m.command.as_str(), "404" | "442" | "439") {
                    let reason = strip_irc_formatting(&m.trailing);
                    if reason.is_empty() {
                        bail!("IRC download request rejected (numeric {})", m.command);
                    }
                    bail!("IRC download request rejected ({}: {reason})", m.command);
                }
                if !m.target(&sess.nick) || !m.sender().eq_ignore_ascii_case(&book.server) {
                    continue;
                }
                if m.command == "NOTICE" {
                    let clean = strip_irc_formatting(&m.trailing);
                    let lower = clean.to_ascii_lowercase();
                    if lower.contains("try another server")
                        || lower.contains("doesn't exist")
                        || lower.contains("does not exist")
                        || lower.contains("file not found")
                    {
                        bail!("selected provider ({}) is unavailable — try another provider", book.server);
                    }
                    if lower.contains("queue") || lower.contains("sending") || lower.contains("slot") {
                        ctrl.set_phase(format!("{}: queued / preparing transfer", book.server));
                    }
                    continue;
                }
                if m.command != "PRIVMSG" || dcc_send_args(&m.trailing).is_none() {
                    continue;
                }
                let offer = parse_dcc_offer(&m.trailing, MAX_BOOK_BYTES)?;
                let raw = receive_dcc(&offer, "Downloading book", ctrl, deadline)?;
                return Ok((raw, offer.filename));
            }
        })();
        sess.disconnect();
        let (raw, dcc_filename) = raw_res?;

        ctrl.set_phase("Checking book file");
        let (book_bytes, ext) = unwrap_book_bytes(&raw, &dcc_filename, cfg.epub_only)?;
        if ext == "epub" {
            validate_epub_bytes(&book_bytes)?;
        }
        ctrl.set_phase("Saving book");
        let committed = commit_book_bytes(&dir, &book_bytes, &book.title, &book.author, &ext)?;
        let _ = sources::register_in_library(store, &committed.path, &book.title, &book.author);
        Ok(committed)
    })();

    match &res {
        Ok(ok) => append_history(
            store,
            HistoryRecord {
                at: unix_now(),
                title: book.title.clone(),
                author: book.author.clone(),
                key: book.key.clone(),
                path: ok.path.to_string_lossy().into_owned(),
                status: "success".into(),
                error: String::new(),
            },
        ),
        Err(e) => append_history(
            store,
            HistoryRecord {
                at: unix_now(),
                title: book.title.clone(),
                author: book.author.clone(),
                key: book.key.clone(),
                path: String::new(),
                status: "failed".into(),
                error: format!("{e:#}"),
            },
        ),
    }
    res
}

// ============================================================================
// Downloaded Books, Clean Filenames & Verified Library Move
// ============================================================================

fn supported_book_file(name: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "epub" | "mobi" | "azw" | "azw3" | "pdf" | "fb2" | "cbz")
}

pub fn suggest_clean_filename(path: &Path, history_map: &HashMap<PathBuf, (String, String)>) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("BookBasket.epub");
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("epub").to_ascii_lowercase();
    if let Some((title, author)) = history_map.get(path) {
        return filename_for_book(title, author, &ext);
    }
    if ext == "epub"
        && let Ok(meta) = crate::library::read_metadata(path)
        && !meta.title.trim().is_empty()
        && !meta.authors.trim().is_empty()
    {
        return filename_for_book(&meta.title, &meta.authors, "epub");
    }
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let cleaned = clean_book_stem(stem);
    if cleaned.is_empty() { name.to_owned() } else { format!("{cleaned}.{ext}") }
}

fn history_name_map(store: &Store) -> HashMap<PathBuf, (String, String)> {
    let mut map = HashMap::new();
    for rec in read_history(store) {
        if rec.status == "success"
            && !rec.path.is_empty()
            && !rec.title.trim().is_empty()
            && !rec.author.trim().is_empty()
        {
            map.insert(PathBuf::from(&rec.path), (rec.title, rec.author));
        }
    }
    map
}

pub fn list_downloaded(store: &Store, cfg: &BookBasketConfig) -> Vec<DownloadedBook> {
    let dir = cfg.resolved_download_dir(store);
    let Ok(entries) = fs::read_dir(&dir) else { return Vec::new() };
    let history = history_name_map(store);
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !supported_book_file(&name) {
            continue;
        }
        let clean_name = suggest_clean_filename(&path, &history);
        out.push(DownloadedBook { name, path, size: meta.len(), clean_name });
    }
    out.sort_by_key(|a| a.name.to_ascii_lowercase());
    out
}

pub fn rename_plan(store: &Store, cfg: &BookBasketConfig) -> Vec<RenameItem> {
    let dir = cfg.resolved_download_dir(store);
    let books = list_downloaded(store, cfg);
    let mut out = Vec::new();
    for b in books {
        if b.clean_name == b.name {
            continue;
        }
        let dst = dir.join(&b.clean_name);
        let reason = if b.path.to_string_lossy().eq_ignore_ascii_case(&dst.to_string_lossy()) {
            Some("Case-only rename is not supported".to_owned())
        } else if dst.exists() {
            Some("Destination filename already exists".to_owned())
        } else {
            None
        };
        out.push(RenameItem { from: b.name, to: b.clean_name, path: b.path, destination: dst, reason });
    }
    out
}

/// Verified copy + SHA-256 check + removal of source file (matching
/// `bookbasket-koreader`'s verified two-phase move/rename safety).
pub fn move_or_rename_book(store: &Store, src: &Path, dst: &Path) -> Result<()> {
    ensure!(src.is_file(), "Book file is no longer available");
    ensure!(dst.parent().is_some_and(is_safe_user_dir), "Destination folder is inside a protected path");
    ensure!(!src.to_string_lossy().eq_ignore_ascii_case(&dst.to_string_lossy()), "Book is already at that location");
    ensure!(!dst.exists(), "A book with that filename already exists");
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = fs::read(src)?;
    let expected = Sha256::digest(&data);
    crate::store::atomic_bytes(dst, &data)?;
    let verified = Sha256::digest(fs::read(dst)?);
    ensure!(expected == verified, "Verified copy checksum mismatch; original kept");
    fs::remove_file(src)?;
    let title = dst.file_stem().and_then(|s| s.to_str()).unwrap_or("Book");
    let _ = sources::register_in_library(store, dst, title, "");
    sources::mark_arrived();
    Ok(())
}

pub fn delete_downloaded_book(path: &Path) -> Result<()> {
    ensure!(path.is_file(), "Book file is no longer available");
    ensure!(path.parent().is_some_and(is_safe_user_dir), "Refused to delete outside user book folder");
    fs::remove_file(path)?;
    sources::mark_arrived();
    Ok(())
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_irc_catalogue_lines_filters_providers_and_deduplicates() {
        let sample = "\
Search results for Dune
!Oatmeal Frank Herbert - Dune.epub ::INFO:: 1.4MB
!Oatmeal Frank Herbert - Dune.epub ::INFO:: 1.4MB
!Browsed %deadbeef% Frank Herbert - Dune Messiah (epub).zip ::INFO:: 980KB
!Browsed Frank Herbert - Dune.mobi ::INFO:: 2.1MB
!InvalidLineWithoutExt ::INFO:: 100KB
";
        let all = build_catalog(sample, "Dune", true, &ProviderPrefs::default());
        assert_eq!(all.all_total, 2, "deduplicates identical entries and filters mobi when epub_only");
        assert_eq!(all.total, 2);
        assert_eq!(all.books.len(), 2);
        assert_eq!(all.books[0].server, "Browsed");
        assert_eq!(all.books[0].title, "Dune Messiah (epub)");
        assert_eq!(all.books[0].author, "Frank Herbert");
        assert_eq!(all.books[0].format, "epub");
        assert_eq!(all.books[0].size, "980KB");
        assert_eq!(all.books[1].server, "Oatmeal");
        assert_eq!(all.books[1].title, "Dune");

        let selected = ProviderPrefs { mode: ProviderMode::Selected, selected: vec!["Oatmeal".into()] };
        let filtered = build_catalog(sample, "Dune", true, &selected);
        assert_eq!(filtered.all_total, 2);
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.books[0].server, "Oatmeal");

        // Non-EPUB included when epub_only is false.
        let with_mobi = build_catalog(sample, "Dune", false, &ProviderPrefs::default());
        assert_eq!(with_mobi.all_total, 3);
    }

    #[test]
    fn parses_dcc_send_and_rejects_private_or_unsafe_offers() {
        // 66.207.167.12 = 1120904972
        let ok = parse_dcc_offer(
            "\x01DCC SEND \"SearchBot_results_for_dune.txt.zip\" 1120904972 45123 2048\x01",
            MAX_CATALOG_BYTES,
        )
        .unwrap();
        assert_eq!(ok.filename, "SearchBot_results_for_dune.txt.zip");
        assert_eq!(ok.ip, Ipv4Addr::new(66, 207, 167, 12));
        assert_eq!(ok.port, 45123);
        assert_eq!(ok.size, 2048);

        // Quoted filename containing spaces (e.g. multi-word search catalogue or book title).
        let quoted_spaces = parse_dcc_offer(
            "\x01DCC SEND \"SearchBot_results_for_frank herbert (dune).txt.zip\" 1120904972 45125 8192\x01",
            MAX_CATALOG_BYTES,
        )
        .unwrap();
        assert_eq!(quoted_spaces.filename, "SearchBot_results_for_frank herbert (dune).txt.zip");
        assert_eq!(quoted_spaces.ip, Ipv4Addr::new(66, 207, 167, 12));
        assert_eq!(quoted_spaces.port, 45125);
        assert_eq!(quoted_spaces.size, 8192);

        // Quoted filename with internal quotes, dotted IPv4, and an extra trailing token.
        let quoted_extra = parse_dcc_offer(
            "\x01DCC SEND \"He Said \"Dune\" - Frank Herbert.epub\" 66.207.167.12 45126 16384 99\x01",
            MAX_BOOK_BYTES,
        )
        .unwrap();
        assert_eq!(quoted_extra.filename, "He Said \"Dune\" - Frank Herbert.epub");
        assert_eq!(quoted_extra.ip, Ipv4Addr::new(66, 207, 167, 12));
        assert_eq!(quoted_extra.port, 45126);
        assert_eq!(quoted_extra.size, 16384);

        // Unquoted filename containing spaces (common on IRCHighway bots).
        let unquoted =
            parse_dcc_offer("\x01dcc send Frank Herbert - Dune.epub 1120904972 45124 4096\x01", MAX_BOOK_BYTES)
                .unwrap();
        assert_eq!(unquoted.filename, "Frank Herbert - Dune.epub");
        assert_eq!(unquoted.ip, Ipv4Addr::new(66, 207, 167, 12));
        assert_eq!(unquoted.port, 45124);
        assert_eq!(unquoted.size, 4096);

        // Multi-byte UTF-8 non-DCC PRIVMSG must never panic on prefix check.
        assert!(dcc_send_args("こんにちは世界").is_none());
        assert!(parse_dcc_offer("こんにちは世界", MAX_BOOK_BYTES).is_err());

        // Private IP 192.168.1.1 = 3232235777 must be rejected.
        assert!(parse_dcc_offer("DCC SEND book.epub 3232235777 5000 100", MAX_BOOK_BYTES).is_err());
        // Path traversal filename must be rejected.
        assert!(parse_dcc_offer("DCC SEND ../evil.epub 1120904972 5000 100", MAX_BOOK_BYTES).is_err());
    }

    #[test]
    fn reads_non_utf8_and_partial_irc_lines_across_timeouts() {
        struct ChunkedReader {
            steps: std::collections::VecDeque<io::Result<Vec<u8>>>,
        }
        impl Read for ChunkedReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.steps.pop_front() {
                    Some(Ok(bytes)) => {
                        let n = bytes.len().min(buf.len());
                        buf[..n].copy_from_slice(&bytes[..n]);
                        Ok(n)
                    }
                    Some(Err(e)) => Err(e),
                    None => Ok(0),
                }
            }
        }
        // Line 1 contains invalid UTF-8 bytes (Windows-1252 smart quote 0x92 and 0xE9)
        // split across a TimedOut error; Line 2 is a normal IRC welcome.
        let mut steps = std::collections::VecDeque::new();
        steps.push_back(Ok(b":irc.irchighway.net NOTICE * :Welcome \x92 caf\xe9 ".to_vec()));
        steps.push_back(Err(io::Error::new(io::ErrorKind::TimedOut, "poll")));
        steps.push_back(Ok(b"readers!\r\n:irc.irchighway.net 001 bb1234 :Welcome\r\n".to_vec()));

        let mut reader = BufReader::new(ChunkedReader { steps });
        let mut raw = Vec::new();
        let ctrl = JobControl::new("Testing");
        let deadline = Instant::now() + Duration::from_secs(5);

        let line1 = read_irc_line_lossy(&mut reader, &mut raw, &ctrl, deadline, None).unwrap().unwrap();
        let m1 = IrcMessage::parse(&line1);
        assert_eq!(m1.command, "NOTICE");
        assert!(m1.trailing.contains("readers!"), "partial line before TimedOut must be preserved");

        let line2 = read_irc_line_lossy(&mut reader, &mut raw, &ctrl, deadline, None).unwrap().unwrap();
        let m2 = IrcMessage::parse(&line2);
        assert_eq!(m2.command, "001");
        assert_eq!(m2.args.first().map(String::as_str), Some("bb1234"));

        assert!(is_tls_trust_error("TLS handshake failed: invalid peer certificate: UnknownIssuer"));
        assert!(is_tls_trust_error("IRC public key pin mismatch"));
        assert!(!is_tls_trust_error("TCP connection to 1.2.3.4:6697 failed: timed out"));
    }

    #[test]
    fn cleans_filenames_and_unwraps_validates_epub_zip() {
        assert_eq!(clean_book_stem("abcdef012345 | Dune (retail)"), "Dune");
        assert_eq!(filename_for_book("Dune (retail)", "Frank Herbert", "epub"), "Dune - Frank Herbert.epub");

        // Build a minimal valid EPUB in memory, wrap it in a .zip, unwrap & validate.
        let mut epub_buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(io::Cursor::new(&mut epub_buf));
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zw.start_file("mimetype", opts).unwrap();
            zw.write_all(b"application/epub+zip").unwrap();
            zw.start_file("META-INF/container.xml", opts).unwrap();
            zw.write_all(b"<container/>").unwrap();
            zw.finish().unwrap();
        }
        let mut wrapper_buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(io::Cursor::new(&mut wrapper_buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Dune.epub", opts).unwrap();
            zw.write_all(&epub_buf).unwrap();
            zw.finish().unwrap();
        }
        let (unwrapped, ext) = unwrap_book_bytes(&wrapper_buf, "Dune.epub.zip", true).unwrap();
        assert_eq!(ext, "epub");
        validate_epub_bytes(&unwrapped).unwrap();
    }

    #[test]
    fn x509_der_spki_and_validity_parser_extracts_exact_pin_and_dates() {
        // Minimal hand-built DER Certificate with UTCTime notBefore=240101000000Z,
        // notAfter=300101000000Z, and a dummy SPKI SEQUENCE { 0x05, 0x00 }.
        fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
            let mut out = vec![tag, body.len() as u8];
            out.extend_from_slice(body);
            out
        }
        let version = tlv(0xA0, &tlv(0x02, &[0x02]));
        let serial = tlv(0x02, &[0x01]);
        let alg = tlv(0x30, &[]);
        let issuer = tlv(0x30, &[]);
        let mut val_body = Vec::new();
        val_body.extend(tlv(0x17, b"240101000000Z"));
        val_body.extend(tlv(0x17, b"300101000000Z"));
        let validity = tlv(0x30, &val_body);
        let subject = tlv(0x30, &[]);
        let spki = tlv(0x30, &[0x05, 0x00]);
        let mut tbs_body = Vec::new();
        for part in [&version, &serial, &alg, &issuer, &validity, &subject, &spki] {
            tbs_body.extend_from_slice(part);
        }
        let tbs = tlv(0x30, &tbs_body);
        let cert = tlv(0x30, &tbs);

        let info = parse_x509_spki_and_validity(&cert).unwrap();
        let expected_hash = Sha256::digest(&spki);
        assert_eq!(info.spki_sha256.as_slice(), expected_hash.as_slice());
        assert!(info.not_before < info.not_after);
        // 2024-01-01T00:00:00Z == 1704067200
        assert_eq!(info.not_before, 1_704_067_200);
    }

    #[test]
    fn basket_history_and_verified_move_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let book = parse_search_line("!Oatmeal Frank Herbert - Dune.epub ::INFO:: 1.4MB").unwrap();
        let basket = add_to_basket(&store, std::slice::from_ref(&book)).unwrap();
        assert_eq!(basket.len(), 1);
        let basket = remove_from_basket(&store, &book.key).unwrap();
        assert!(basket.is_empty());

        let src = dir.path().join("BookBasket/abcdef012345 | Dune (retail).epub");
        let dst = dir.path().join("Books/Dune.epub");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        fs::write(&src, b"dummy epub bytes").unwrap();
        move_or_rename_book(&store, &src, &dst).unwrap();
        assert!(!src.exists());
        assert!(dst.is_file());
    }

    #[test]
    fn irc_session_joins_only_after_001_and_answers_pings_during_settle() {
        assert_eq!(IRC_SETTLE_SECS, 8);
        assert!(IRC_READ_TIMEOUT <= Duration::from_millis(500));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut reader = BufReader::new(sock.try_clone().unwrap());
            let mut line = String::new();

            // Expect USER then NICK (no JOIN yet).
            line.clear();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("USER reader "), "got {line:?}");
            line.clear();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "NICK reader");

            // Send a PING and a 433 nick-in-use before 001; still must not JOIN.
            sock.write_all(b"PING :pre001\r\n").unwrap();
            sock.flush().unwrap();
            line.clear();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "PONG :pre001");

            sock.write_all(b":irc.test 433 * reader :Nickname is already in use\r\n").unwrap();
            sock.flush().unwrap();
            line.clear();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("NICK "), "expected alternate NICK, got {line:?}");
            let assigned = line.trim().strip_prefix("NICK ").unwrap().to_owned();
            assert_ne!(assigned, "reader");

            // Now send 001 -> client must send JOIN #ebooks only now.
            sock.write_all(format!(":irc.test 001 {assigned} :Welcome\r\n").as_bytes()).unwrap();
            sock.flush().unwrap();
            line.clear();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "JOIN #ebooks");

            // Send NAMES (353) and End of NAMES (366).
            sock.write_all(format!(":irc.test 353 {assigned} = #ebooks :@SearchBot +Oatmeal regular\r\n").as_bytes())
                .unwrap();
            sock.write_all(format!(":irc.test 366 {assigned} #ebooks :End of /NAMES list.\r\n").as_bytes()).unwrap();
            sock.flush().unwrap();

            // Wait briefly into the client's settle window, then send PING and
            // verify PONG arrives promptly before the search PRIVMSG.
            std::thread::sleep(Duration::from_millis(120));
            sock.write_all(b"PING :during-settle\r\n").unwrap();
            sock.flush().unwrap();

            line.clear();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "PONG :during-settle");

            line.clear();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "PRIVMSG #ebooks :@search dune");

            // Simulate @search staying silent until fallback fires -> client must
            // automatically try @searchook on the same settled connection.
            line.clear();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "PRIVMSG #ebooks :@searchook dune");

            // Exact SearchOok wire replies (mIRC colors + 'returned 1000 matches' + quoted filename with space).
            sock.write_all(
                format!(
                    ":SearchOok!ook@only.ook NOTICE {assigned} :\x031,9\x16\x02<<SearchBot>>\x02\x16 Your search for \"\x0312,09dune\x0301,09\" has been accepted. Searching...\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
            sock.write_all(
                format!(
                    ":SearchOok!ook@only.ook NOTICE {assigned} :\x031,9\x16\x02<<SearchBot>>\x02\x16 Your search for \"\x0312,09dune\x0301,09\" returned 1000 matches. Sending results to you as\x0312 SearchOok_results_for_ dune.txt.zip\x0301,09. Search took 1.51 seconds.\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
            sock.write_all(
                format!(
                    ":SearchOok!ook@only.ook PRIVMSG {assigned} :\x01DCC SEND \"SearchOok_results_for_ dune.txt.zip\" 1451616920 2058 21300\x01\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
            sock.flush().unwrap();
        });

        let stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(IRC_READ_TIMEOUT)).unwrap();
        let mut sess = IrcSession {
            reader: BufReader::new(stream),
            line_buf: Vec::new(),
            nick: "reader".into(),
            server: String::new(),
            providers: Vec::new(),
            _conn: None,
        };
        let ctrl = JobControl::new("Testing");
        let deadline = Instant::now() + Duration::from_secs(5);

        sess.register_and_join("reader", true, &ctrl, deadline).unwrap();
        assert_eq!(sess.providers, vec!["Oatmeal".to_owned()]);

        let start = Instant::now();
        sess.settle(Duration::from_millis(450), &ctrl, deadline).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(400));

        let offer = sess
            .run_search_offer("search", "dune", Duration::from_millis(350), &ctrl, deadline)
            .unwrap()
            .expect("expected fallback DCC offer");
        assert_eq!(offer.filename, "SearchOok_results_for_ dune.txt.zip");
        assert_eq!(offer.ip, Ipv4Addr::new(86, 133, 234, 152));
        assert_eq!(offer.port, 2058);
        assert_eq!(offer.size, 21300);

        assert_eq!(
            strip_irc_formatting("\x031,9\x16\x02<<SearchBot>>\x02\x16 Your search for \"\x0312,09dune\x0301,09\""),
            "<<SearchBot>> Your search for \"dune\""
        );

        server.join().unwrap();
    }

    #[test]
    fn irc_conn_guard_serializes_connections() {
        let ctrl = JobControl::new("Guard");
        let deadline = Instant::now() + Duration::from_secs(5);
        let first = IrcConnGuard::acquire(&ctrl, deadline).unwrap();
        assert!(IrcConnGuard::try_acquire().is_none(), "second parallel connection must be blocked");

        let acquired = Arc::new(AtomicBool::new(false));
        let acquired_bg = acquired.clone();
        let waiter = std::thread::spawn(move || {
            let c = JobControl::new("Waiter");
            let _g = IrcConnGuard::acquire(&c, Instant::now() + Duration::from_secs(5)).unwrap();
            acquired_bg.store(true, Ordering::Release);
        });

        std::thread::sleep(Duration::from_millis(100));
        assert!(!acquired.load(Ordering::Acquire), "waiter must not acquire while first is active");
        drop(first);
        waiter.join().unwrap();
        assert!(acquired.load(Ordering::Acquire));
    }

    #[test]
    #[ignore = "hits live irc.irchighway.net:6697"]
    fn live_irchighway_search_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let mut cfg = BookBasketConfig::load(&store);
        let ctrl = JobControl::new("Live probe");
        let obs = probe_server_key(&store, &cfg, &ctrl).expect("probe_server_key failed");
        cfg = approve_server_key(&store, &obs, &ctrl).expect("approve_server_key failed");
        let cat = search_irc(&store, &cfg, "foundation", &ctrl).expect("search_irc failed");
        let snap = fs::read_to_string(store.root().join(LAST_SEARCH_FILE)).unwrap_or_default();
        eprintln!(
            "LIVE SEARCH OK: query={:?} total={} all_total={} parse_errors={} providers={} snap_len={} first={:?}",
            cat.query,
            cat.total,
            cat.all_total,
            cat.parse_errors,
            cat.providers.len(),
            snap.len(),
            cat.books.first().map(|b| (&b.title, &b.author, &b.server))
        );
        if cat.all_total == 0 {
            eprintln!("SNAP PREVIEW: {}", &snap[..snap.len().min(500)]);
        }
        assert!(cat.all_total > 0, "expected real catalogue hits from IRCHighway");
    }
}
