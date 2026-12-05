//! Pure-Rust Hysteria 2 (`hy2://` / `hysteria2://`) client transport.
//!
//! Supports direct UDP/QUIC connections, Salamander UDP obfuscation, TLS SNI /
//! `insecure` / `pinSHA256`, TCP stream tunneling (`0x401`), UDP datagram
//! sessions, and chaining both as first hop (HY2 -> SOCKS5/HTTP/HTTPS/HY2)
//! and as second hop over UDP-capable first hops (SOCKS5 UDP ASSOCIATE or
//! HY2 UDP).

use super::connector::{self, ProxyHop, Target};
use super::error::ChainError;
use crate::space::proxy::ProxyEntry;
use blake2::{Blake2b, Digest};
use bytes::{BufMut, BytesMut};
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, TokioRuntime, UdpPoller};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as TlsError, SignatureScheme};
use sha2::Sha256;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io::{self, IoSliceMut};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{mpsc, Mutex as AsyncMutex};

const H3_STREAM_CONTROL: u8 = 0x00;
const H3_FRAME_HEADERS: u64 = 0x01;
const H3_FRAME_SETTINGS: u64 = 0x04;
const HY2_REQUEST_TCP: u64 = 0x401;
const MAX_H3_FRAME: usize = 64 * 1024;
const MAX_HY2_RESP_STR: usize = 4096;
const MAX_UDP_CHANNEL: usize = 512;
const MAX_REASSEMBLY_PENDING: usize = 64;

pub const OPT_SNI: &str = "hy2_sni";
pub const OPT_INSECURE: &str = "hy2_insecure";
pub const OPT_OBFS: &str = "hy2_obfs";
pub const OPT_OBFS_PASSWORD: &str = "hy2_obfs_password";
pub const OPT_PIN_SHA256: &str = "hy2_pin_sha256";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HopRole {
    FirstHop,
    Profile,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hy2Config {
    pub sni: String,
    pub insecure: bool,
    pub obfs: String,
    pub obfs_password: String,
    pub pin_sha256: String,
}

impl Hy2Config {
    pub fn from_entry(entry: &ProxyEntry) -> Self {
        Self::from_options(&entry.provider_options)
    }

    pub fn from_options(opts: &HashMap<String, String>) -> Self {
        let sni = opts.get(OPT_SNI).map(|v| v.trim()).unwrap_or("").to_owned();
        let insecure = opts
            .get(OPT_INSECURE)
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        let obfs = opts
            .get(OPT_OBFS)
            .map(|v| v.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let obfs_password = opts
            .get(OPT_OBFS_PASSWORD)
            .cloned()
            .unwrap_or_default();
        let pin_sha256 = opts
            .get(OPT_PIN_SHA256)
            .map(|v| normalize_pin_text(v))
            .unwrap_or_default();
        Self {
            sni,
            insecure,
            obfs,
            obfs_password,
            pin_sha256,
        }
    }

    pub fn write_to_options(&self, opts: &mut HashMap<String, String>) {
        set_or_remove(opts, OPT_SNI, self.sni.trim());
        if self.insecure {
            opts.insert(OPT_INSECURE.into(), "true".into());
        } else {
            opts.remove(OPT_INSECURE);
        }
        let obfs = self.obfs.trim().to_ascii_lowercase();
        set_or_remove(opts, OPT_OBFS, &obfs);
        if obfs == "salamander" && !self.obfs_password.is_empty() {
            opts.insert(OPT_OBFS_PASSWORD.into(), self.obfs_password.clone());
        } else {
            opts.remove(OPT_OBFS_PASSWORD);
        }
        let pin = normalize_pin_text(&self.pin_sha256);
        set_or_remove(opts, OPT_PIN_SHA256, &pin);
    }

    pub fn validate(&self) -> Result<(), ChainError> {
        let bad = |msg: &'static str| ChainError::new("proxy_chain_invalid_config", "configuration", msg);
        if self
            .sni
            .chars()
            .chain(self.obfs.chars())
            .chain(self.obfs_password.chars())
            .chain(self.pin_sha256.chars())
            .any(char::is_control)
        {
            return Err(bad("Hysteria 2 options cannot contain control characters."));
        }
        if self.sni.len() > 253 {
            return Err(bad("Hysteria 2 SNI cannot exceed 253 characters."));
        }
        let obfs = self.obfs.trim().to_ascii_lowercase();
        if !obfs.is_empty() && obfs != "salamander" {
            return Err(bad("Only Salamander ('salamander') obfuscation is supported for Hysteria 2."));
        }
        if obfs == "salamander" && self.obfs_password.is_empty() {
            return Err(bad("Hysteria 2 Salamander obfuscation requires an obfuscation password."));
        }
        if !self.pin_sha256.trim().is_empty() && decode_pin_sha256(&self.pin_sha256).is_none() {
            return Err(bad("Hysteria 2 Pin SHA-256 must be a 64-character hex fingerprint."));
        }
        Ok(())
    }
}

fn set_or_remove(opts: &mut HashMap<String, String>, key: &str, value: &str) {
    if value.is_empty() {
        opts.remove(key);
    } else {
        opts.insert(key.into(), value.to_owned());
    }
}

pub fn normalize_pin_text(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("sha256/")
        .or_else(|| trimmed.strip_prefix("SHA256/"))
        .or_else(|| trimmed.strip_prefix("sha-256/"))
        .unwrap_or(trimmed);
    stripped
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | ' '))
        .collect::<String>()
        .to_ascii_lowercase()
}

pub fn decode_pin_sha256(raw: &str) -> Option<[u8; 32]> {
    let clean = normalize_pin_text(raw);
    if clean.len() != 64 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in clean.as_bytes().chunks_exact(2).enumerate() {
        let s = std::str::from_utf8(chunk).ok()?;
        out[i] = u8::from_str_radix(s, 16).ok()?;
    }
    Some(out)
}

pub fn hy2_auth_string(username: &str, password: &str) -> String {
    if !username.is_empty() && !password.is_empty() {
        format!("{username}:{password}")
    } else if !password.is_empty() {
        password.to_owned()
    } else {
        username.to_owned()
    }
}

fn role_layer(role: HopRole) -> &'static str {
    match role {
        HopRole::FirstHop => "system_proxy",
        HopRole::Profile => "profile",
    }
}

fn connect_failed_error(role: HopRole, msg: impl Into<String>) -> ChainError {
    let code = match role {
        HopRole::FirstHop => "system_proxy_connect_failed",
        HopRole::Profile => "proxy_chain_profile_connect_failed",
    };
    ChainError::new(code, role_layer(role), msg)
}

fn timeout_error(role: HopRole, msg: impl Into<String>) -> ChainError {
    let code = match role {
        HopRole::FirstHop => "system_proxy_timeout",
        HopRole::Profile => "proxy_chain_profile_timeout",
    };
    ChainError::new(code, role_layer(role), msg)
}

fn auth_failed_error(role: HopRole, status: u16) -> ChainError {
    let code = match role {
        HopRole::FirstHop => "system_proxy_auth_failed",
        HopRole::Profile => "proxy_chain_profile_auth_failed",
    };
    ChainError::new(
        code,
        role_layer(role),
        "The Hysteria 2 proxy rejected authentication. Check its password and SNI settings.",
    )
    .with_proxy_response("hy2", "authentication", status, None)
}

fn tls_failed_error(role: HopRole, msg: impl Into<String>) -> ChainError {
    let code = match role {
        HopRole::FirstHop => "system_proxy_tls_failed",
        HopRole::Profile => "proxy_chain_profile_tls_failed",
    };
    ChainError::new(code, role_layer(role), msg)
}

pub fn requires_udp_first_hop_error() -> ChainError {
    ChainError::new(
        "proxy_chain_hy2_requires_udp_first_hop",
        "configuration",
        "Hysteria 2 uses UDP/QUIC and cannot tunnel through an HTTP/HTTPS first hop. Choose Direct, a UDP-capable SOCKS5 proxy, or a UDP-capable Hysteria 2 proxy.",
    )
}

pub fn first_hop_no_udp_error(msg: impl Into<String>) -> ChainError {
    ChainError::new("proxy_chain_first_hop_no_udp", "system_proxy", msg)
}

// ---- TLS Certificate Verifiers ----

#[derive(Debug)]
struct InsecureCertVerifier {
    algs: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for InsecureCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

#[derive(Debug)]
struct PinSha256CertVerifier {
    expected: [u8; 32],
    algs: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinSha256CertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let actual: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        let mut diff = 0u8;
        for (a, b) in actual.iter().zip(self.expected.iter()) {
            diff |= a ^ b;
        }
        if diff == 0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::InvalidCertificate(
                rustls::CertificateError::BadSignature,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

fn build_quic_client_config(cfg: &Hy2Config, role: HopRole) -> Result<quinn::ClientConfig, ChainError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let algs = provider.signature_verification_algorithms;
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| tls_failed_error(role, "Failed to initialize TLS 1.3 for Hysteria 2."))?;

    let mut tls_config = if let Some(pin) = decode_pin_sha256(&cfg.pin_sha256) {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinSha256CertVerifier { expected: pin, algs }))
            .with_no_client_auth()
    } else if cfg.insecure {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(InsecureCertVerifier { algs }))
            .with_no_client_auth()
    } else {
        let roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    tls_config.alpn_protocols = vec![b"h3".to_vec()];
    let quic_tls = quinn::crypto::rustls::QuicClientConfig::try_from(tls_config)
        .map_err(|_| tls_failed_error(role, "Failed to configure QUIC TLS for Hysteria 2."))?;
    let mut client = quinn::ClientConfig::new(Arc::new(quic_tls));
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(Some(
        Duration::from_secs(60)
            .try_into()
            .expect("valid idle timeout"),
    ));
    transport.keep_alive_interval(Some(Duration::from_secs(15)));
    transport.datagram_receive_buffer_size(Some(2 * 1024 * 1024));
    transport.datagram_send_buffer_size(2 * 1024 * 1024);
    client.transport_config(Arc::new(transport));
    Ok(client)
}

// ---- QUIC VarInt & Wire Helpers ----

pub(crate) fn encode_varint(v: u64, out: &mut Vec<u8>) {
    if v < 1 << 6 {
        out.push(v as u8);
    } else if v < 1 << 14 {
        let x = (v as u16) | (0b01 << 14);
        out.extend_from_slice(&x.to_be_bytes());
    } else if v < 1 << 30 {
        let x = (v as u32) | (0b10 << 30);
        out.extend_from_slice(&x.to_be_bytes());
    } else {
        let x = v | (0b11 << 62);
        out.extend_from_slice(&x.to_be_bytes());
    }
}

pub(crate) fn decode_varint(buf: &[u8]) -> Option<(u64, usize)> {
    let first = *buf.first()?;
    let tag = first >> 6;
    let len = 1usize << tag;
    if buf.len() < len {
        return None;
    }
    let val = match len {
        1 => (first & 0x3f) as u64,
        2 => u16::from_be_bytes([first & 0x3f, buf[1]]) as u64,
        4 => u32::from_be_bytes([first & 0x3f, buf[1], buf[2], buf[3]]) as u64,
        8 => u64::from_be_bytes([
            first & 0x3f,
            buf[1],
            buf[2],
            buf[3],
            buf[4],
            buf[5],
            buf[6],
            buf[7],
        ]),
        _ => return None,
    };
    Some((val, len))
}

async fn read_varint<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<u64> {
    let first = r.read_u8().await?;
    let tag = first >> 6;
    let len = 1usize << tag;
    let mut b = [0u8; 8];
    b[0] = first & 0x3f;
    if len > 1 {
        r.read_exact(&mut b[1..len]).await?;
    }
    Ok(match len {
        1 => b[0] as u64,
        2 => u16::from_be_bytes([b[0], b[1]]) as u64,
        4 => u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64,
        8 => u64::from_be_bytes(b),
        _ => unreachable!(),
    })
}

// ---- QPACK + RFC 7541 Huffman Codec ----

fn qpack_encode_prefixed_int(prefix_bits: u8, first_byte_high: u8, mut val: u64, out: &mut Vec<u8>) {
    let max_prefix = (1u64 << prefix_bits) - 1;
    if val < max_prefix {
        out.push(first_byte_high | (val as u8));
        return;
    }
    out.push(first_byte_high | (max_prefix as u8));
    val -= max_prefix;
    while val >= 128 {
        out.push(((val & 0x7f) as u8) | 0x80);
        val >>= 7;
    }
    out.push(val as u8);
}

fn qpack_decode_prefixed_int(prefix_bits: u8, buf: &[u8]) -> Option<(u64, usize)> {
    let first = *buf.first()?;
    let mask = ((1u16 << prefix_bits) - 1) as u8;
    let mut val = (first & mask) as u64;
    if val < mask as u64 {
        return Some((val, 1));
    }
    let mut shift = 0u32;
    let mut idx = 1usize;
    loop {
        let b = *buf.get(idx)?;
        idx += 1;
        val = val.checked_add(((b & 0x7f) as u64).checked_shl(shift)?)?;
        if b & 0x80 == 0 {
            return Some((val, idx));
        }
        shift = shift.checked_add(7)?;
        if shift > 56 {
            return None;
        }
    }
}

fn qpack_encode_literal_header(name: &[u8], value: &[u8], out: &mut Vec<u8>) {
    // QPACK Literal Field Line With Literal Name: 001 N(0) H(0) | NameLen(3+)
    qpack_encode_prefixed_int(3, 0x20, name.len() as u64, out);
    out.extend_from_slice(name);
    // Value: H(0) | ValueLen(7+)
    qpack_encode_prefixed_int(7, 0x00, value.len() as u64, out);
    out.extend_from_slice(value);
}

fn build_h3_auth_frame(auth: &str, padding: &str) -> Vec<u8> {
    let mut block = Vec::with_capacity(256);
    // Required Insert Count = 0, S=0 + Delta Base = 0
    block.push(0x00);
    block.push(0x00);
    qpack_encode_literal_header(b":method", b"POST", &mut block);
    qpack_encode_literal_header(b":scheme", b"https", &mut block);
    qpack_encode_literal_header(b":authority", b"hysteria", &mut block);
    qpack_encode_literal_header(b":path", b"/auth", &mut block);
    qpack_encode_literal_header(b"hysteria-auth", auth.as_bytes(), &mut block);
    qpack_encode_literal_header(b"hysteria-cc-rx", b"0", &mut block);
    qpack_encode_literal_header(b"hysteria-padding", padding.as_bytes(), &mut block);

    let mut frame = Vec::with_capacity(block.len() + 8);
    encode_varint(H3_FRAME_HEADERS, &mut frame);
    encode_varint(block.len() as u64, &mut frame);
    frame.extend_from_slice(&block);
    frame
}

fn static_header(index: u64) -> Option<(&'static str, &'static str)> {
    Some(match index {
        24 => (":status", "103"),
        25 => (":status", "200"),
        26 => (":status", "304"),
        27 => (":status", "404"),
        28 => (":status", "503"),
        63 => (":status", "100"),
        64 => (":status", "204"),
        65 => (":status", "206"),
        66 => (":status", "302"),
        67 => (":status", "400"),
        68 => (":status", "403"),
        69 => (":status", "421"),
        70 => (":status", "425"),
        71 => (":status", "500"),
        _ => return None,
    })
}

fn qpack_decode_str<'a>(buf: &'a [u8], huffman: bool, len: usize) -> Option<(String, &'a [u8])> {
    if buf.len() < len {
        return None;
    }
    let (raw, rest) = buf.split_at(len);
    let text = if huffman {
        let decoded = huffman_decode(raw)?;
        String::from_utf8(decoded).ok()?
    } else {
        String::from_utf8(raw.to_vec()).ok()?
    };
    Some((text, rest))
}

fn parse_h3_response_headers(block: &[u8]) -> Option<Vec<(String, String)>> {
    let (_req_insert, n1) = qpack_decode_prefixed_int(8, block)?;
    let rest = &block[n1..];
    let (_delta_base, n2) = qpack_decode_prefixed_int(7, rest)?;
    let mut cur = &rest[n2..];
    let mut headers = Vec::new();
    while !cur.is_empty() {
        let b = cur[0];
        if b & 0x80 != 0 {
            // Indexed field line: 1 T idx(6+)
            let static_bit = (b & 0x40) != 0;
            let (idx, used) = qpack_decode_prefixed_int(6, cur)?;
            cur = &cur[used..];
            if static_bit {
                if let Some((n, v)) = static_header(idx) {
                    headers.push((n.to_owned(), v.to_owned()));
                }
            }
        } else if b & 0xc0 == 0x40 {
            // Literal field line with name reference: 01 N T name_idx(4+)
            let static_bit = (b & 0x10) != 0;
            let (idx, used) = qpack_decode_prefixed_int(4, cur)?;
            cur = &cur[used..];
            let v_first = *cur.first()?;
            let huff = (v_first & 0x80) != 0;
            let (vlen, vused) = qpack_decode_prefixed_int(7, cur)?;
            cur = &cur[vused..];
            let (val, next) = qpack_decode_str(cur, huff, vlen as usize)?;
            cur = next;
            if static_bit {
                if let Some((n, _)) = static_header(idx) {
                    headers.push((n.to_owned(), val));
                }
            }
        } else if b & 0xe0 == 0x20 {
            // Literal field line with literal name: 001 N H name_len(3+)
            let nhuff = (b & 0x08) != 0;
            let (nlen, nused) = qpack_decode_prefixed_int(3, cur)?;
            cur = &cur[nused..];
            let (name, after_name) = qpack_decode_str(cur, nhuff, nlen as usize)?;
            cur = after_name;
            let v_first = *cur.first()?;
            let vhuff = (v_first & 0x80) != 0;
            let (vlen, vused) = qpack_decode_prefixed_int(7, cur)?;
            cur = &cur[vused..];
            let (val, next) = qpack_decode_str(cur, vhuff, vlen as usize)?;
            cur = next;
            headers.push((name.to_ascii_lowercase(), val));
        } else if b & 0xf0 == 0x10 {
            // Indexed field line with post-base index
            let (_idx, used) = qpack_decode_prefixed_int(4, cur)?;
            cur = &cur[used..];
        } else {
            // Literal field line with post-base name reference
            let (_idx, used) = qpack_decode_prefixed_int(3, cur)?;
            cur = &cur[used..];
            let v_first = *cur.first()?;
            let huff = (v_first & 0x80) != 0;
            let (vlen, vused) = qpack_decode_prefixed_int(7, cur)?;
            cur = &cur[vused..];
            let (_val, next) = qpack_decode_str(cur, huff, vlen as usize)?;
            cur = next;
        }
    }
    Some(headers)
}

// RFC 7541 Appendix B Huffman codes (symbol 0..=256 where 256 is EOS).
const HUFFMAN_TABLE: [(u32, u8); 257] = [
    (0x1ff8, 13), (0x7fffd8, 23), (0xfffffe2, 28), (0xfffffe3, 28), (0xfffffe4, 28), (0xfffffe5, 28),
    (0xfffffe6, 28), (0xfffffe7, 28), (0xfffffe8, 28), (0xffffea, 24), (0x3ffffffc, 30), (0xfffffe9, 28),
    (0xfffffea, 28), (0x3ffffffd, 30), (0xfffffeb, 28), (0xfffffec, 28), (0xfffffed, 28), (0xfffffee, 28),
    (0xfffffef, 28), (0xffffff0, 28), (0xffffff1, 28), (0xffffff2, 28), (0x3ffffffe, 30), (0xffffff3, 28),
    (0xffffff4, 28), (0xffffff5, 28), (0xffffff6, 28), (0xffffff7, 28), (0xffffff8, 28), (0xffffff9, 28),
    (0xffffffa, 28), (0xffffffb, 28), (0x14, 6), (0x3f8, 10), (0x3f9, 10), (0xffa, 12),
    (0x1ff9, 13), (0x15, 6), (0xf8, 8), (0x7fa, 11), (0x3fa, 10), (0x3fb, 10),
    (0xf9, 8), (0x7fb, 11), (0xfa, 8), (0x16, 6), (0x17, 6), (0x18, 6),
    (0x0, 5), (0x1, 5), (0x2, 5), (0x19, 6), (0x1a, 6), (0x1b, 6),
    (0x1c, 6), (0x1d, 6), (0x1e, 6), (0x1f, 6), (0x5c, 7), (0xfb, 8),
    (0x7ffc, 15), (0x20, 6), (0xffb, 12), (0x3fc, 10), (0x1ffa, 13), (0x21, 6),
    (0x5d, 7), (0x5e, 7), (0x5f, 7), (0x60, 7), (0x61, 7), (0x62, 7),
    (0x63, 7), (0x64, 7), (0x65, 7), (0x66, 7), (0x67, 7), (0x68, 7),
    (0x69, 7), (0x6a, 7), (0x6b, 7), (0x6c, 7), (0x6d, 7), (0x6e, 7),
    (0x6f, 7), (0x70, 7), (0x71, 7), (0x72, 7), (0xfc, 8), (0x73, 7),
    (0xfd, 8), (0x1ffb, 13), (0x7fff0, 19), (0x1ffc, 13), (0x3ffc, 14), (0x22, 6),
    (0x7ffd, 15), (0x3, 5), (0x23, 6), (0x4, 5), (0x24, 6), (0x5, 5),
    (0x25, 6), (0x26, 6), (0x27, 6), (0x6, 5), (0x74, 7), (0x75, 7),
    (0x28, 6), (0x29, 6), (0x2a, 6), (0x7, 5), (0x2b, 6), (0x76, 7),
    (0x2c, 6), (0x8, 5), (0x9, 5), (0x2d, 6), (0x77, 7), (0x78, 7),
    (0x79, 7), (0x7a, 7), (0x7b, 7), (0x7ffe, 15), (0x7fc, 11), (0x3ffd, 14),
    (0x1ffd, 13), (0xffffffc, 28), (0xfffe6, 20), (0x3fffd2, 22), (0xfffe7, 20), (0xfffe8, 20),
    (0x3fffd3, 22), (0x3fffd4, 22), (0x3fffd5, 22), (0x7fffd9, 23), (0x3fffd6, 22), (0x7fffda, 23),
    (0x7fffdb, 23), (0x7fffdc, 23), (0x7fffdd, 23), (0x7fffde, 23), (0xffffeb, 24), (0x7fffdf, 23),
    (0xffffec, 24), (0xffffed, 24), (0x3fffd7, 22), (0x7fffe0, 23), (0xffffee, 24), (0x7fffe1, 23),
    (0x7fffe2, 23), (0x7fffe3, 23), (0x7fffe4, 23), (0x1fffdc, 21), (0x3fffd8, 22), (0x7fffe5, 23),
    (0x3fffd9, 22), (0x7fffe6, 23), (0x7fffe7, 23), (0xffffef, 24), (0x3fffda, 22), (0x1fffdd, 21),
    (0xfffe9, 20), (0x3fffdb, 22), (0x3fffdc, 22), (0x7fffe8, 23), (0x7fffe9, 23), (0x1fffde, 21),
    (0x7fffea, 23), (0x3fffdd, 22), (0x3fffde, 22), (0xfffff0, 24), (0x1fffdf, 21), (0x3fffdf, 22),
    (0x7fffeb, 23), (0x7fffec, 23), (0x1fffe0, 21), (0x1fffe1, 21), (0x3fffe0, 22), (0x1fffe2, 21),
    (0x7fffed, 23), (0x3fffe1, 22), (0x7fffee, 23), (0x7fffef, 23), (0xfffea, 20), (0x3fffe2, 22),
    (0x3fffe3, 22), (0x3fffe4, 22), (0x7ffff0, 23), (0x3fffe5, 22), (0x3fffe6, 22), (0x7ffff1, 23),
    (0x3ffffe0, 26), (0x3ffffe1, 26), (0xfffeb, 20), (0x7fff1, 19), (0x3fffe7, 22), (0x7ffff2, 23),
    (0x3fffe8, 22), (0x1ffffec, 25), (0x3ffffe2, 26), (0x3ffffe3, 26), (0x3ffffe4, 26), (0x7ffffde, 27),
    (0x7ffffdf, 27), (0x3ffffe5, 26), (0xfffff1, 24), (0x1ffffed, 25), (0x7fff2, 19), (0x1fffe3, 21),
    (0x3ffffe6, 26), (0x7ffffe0, 27), (0x7ffffe1, 27), (0x3ffffe7, 26), (0x7ffffe2, 27), (0xfffff2, 24),
    (0x1fffe4, 21), (0x1fffe5, 21), (0x3ffffe8, 26), (0x3ffffe9, 26), (0xffffffd, 28), (0x7ffffe3, 27),
    (0x7ffffe4, 27), (0x7ffffe5, 27), (0xfffec, 20), (0xfffff3, 24), (0xfffed, 20), (0x1fffe6, 21),
    (0x3fffe9, 22), (0x1fffe7, 21), (0x1fffe8, 21), (0x7ffff3, 23), (0x3fffea, 22), (0x3fffeb, 22),
    (0x1ffffee, 25), (0x1ffffef, 25), (0xfffff4, 24), (0xfffff5, 24), (0x3ffffea, 26), (0x7ffff4, 23),
    (0x3ffffeb, 26), (0x7ffffe6, 27), (0x3ffffec, 26), (0x3ffffed, 26), (0x7ffffe7, 27), (0x7ffffe8, 27),
    (0x7ffffe9, 27), (0x7ffffea, 27), (0x7ffffeb, 27), (0xffffffe, 28), (0x7ffffec, 27), (0x7ffffed, 27),
    (0x7ffffee, 27), (0x7ffffef, 27), (0x7fffff0, 27), (0x3ffffee, 26), (0x3fffffff, 30),
];

pub(crate) fn huffman_decode(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() * 2);
    let mut acc: u64 = 0;
    let mut bits: u8 = 0;
    for &byte in data {
        acc = (acc << 8) | (byte as u64);
        bits += 8;
        while bits >= 5 {
            let mut matched = None;
            for (sym, &(code, len)) in HUFFMAN_TABLE.iter().enumerate() {
                if len <= bits {
                    let top = ((acc >> (bits - len)) & ((1u64 << len) - 1)) as u32;
                    if top == code {
                        matched = Some((sym, len));
                        break;
                    }
                }
            }
            match matched {
                Some((256, _)) => return None,
                Some((sym, len)) => {
                    out.push(sym as u8);
                    bits -= len;
                    if bits > 0 {
                        acc &= (1u64 << bits) - 1;
                    } else {
                        acc = 0;
                    }
                }
                None => {
                    if bits >= 30 {
                        return None;
                    }
                    break;
                }
            }
        }
    }
    if bits > 7 {
        return None;
    }
    let pad_mask = (1u64 << bits) - 1;
    if (acc & pad_mask) != pad_mask {
        return None;
    }
    Some(out)
}

// ---- Salamander UDP Obfuscation Wrapper ----

fn salamander_xor(password: &[u8], salt: &[u8], data: &mut [u8]) {
    let mut hasher = Blake2b::<blake2::digest::consts::U32>::new();
    hasher.update(password);
    hasher.update(salt);
    let key = hasher.finalize();
    for (i, b) in data.iter_mut().enumerate() {
        *b ^= key[i & 31];
    }
}

#[derive(Debug)]
struct SalamanderSocket {
    inner: Arc<dyn AsyncUdpSocket>,
    password: Vec<u8>,
    rng: SystemRandom,
}

impl SalamanderSocket {
    fn new(inner: Arc<dyn AsyncUdpSocket>, password: &str) -> Self {
        Self {
            inner,
            password: password.as_bytes().to_vec(),
            rng: SystemRandom::new(),
        }
    }

    fn send_one(&self, transmit: &Transmit<'_>, payload: &[u8]) -> io::Result<()> {
        let mut salt = [0u8; 8];
        self.rng
            .fill(&mut salt)
            .map_err(|_| io::Error::other("rng failed"))?;
        let mut buf = Vec::with_capacity(8 + payload.len());
        buf.extend_from_slice(&salt);
        buf.extend_from_slice(payload);
        salamander_xor(&self.password, &salt, &mut buf[8..]);
        let wrapped = Transmit {
            destination: transmit.destination,
            ecn: transmit.ecn,
            contents: &buf,
            segment_size: None,
            src_ip: transmit.src_ip,
        };
        self.inner.try_send(&wrapped)
    }
}

impl AsyncUdpSocket for SalamanderSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        self.inner.clone().create_io_poller()
    }

    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        if let Some(seg) = transmit.segment_size {
            if seg > 0 && transmit.contents.len() > seg {
                for chunk in transmit.contents.chunks(seg) {
                    self.send_one(transmit, chunk)?;
                }
                return Ok(());
            }
        }
        self.send_one(transmit, transmit.contents)
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        loop {
            match self.inner.poll_recv(cx, bufs, meta) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(0)) => return Poll::Ready(Ok(0)),
                Poll::Ready(Ok(n)) => {
                    let mut valid = 0usize;
                    for i in 0..n {
                        let len = meta[i].len;
                        if len <= 8 || bufs[i].len() < len {
                            continue;
                        }
                        let mut salt = [0u8; 8];
                        salt.copy_from_slice(&bufs[i][..8]);
                        let plain_len = len - 8;
                        salamander_xor(&self.password, &salt, &mut bufs[i][8..len]);
                        bufs[i].copy_within(8..len, 0);
                        let mut m = meta[i];
                        m.len = plain_len;
                        m.stride = plain_len;
                        if valid != i {
                            let (dst_slice, src_slice) = bufs.split_at_mut(i);
                            dst_slice[valid][..plain_len].copy_from_slice(&src_slice[0][..plain_len]);
                        }
                        meta[valid] = m;
                        valid += 1;
                    }
                    if valid > 0 {
                        return Poll::Ready(Ok(valid));
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    fn max_transmit_segments(&self) -> usize {
        1
    }

    fn max_receive_segments(&self) -> usize {
        1
    }

    fn may_fragment(&self) -> bool {
        self.inner.may_fragment()
    }
}

// ---- SOCKS5 UDP ASSOCIATE Transport (First Hop SOCKS5 -> HY2) ----

struct Socks5UdpSocket {
    udp: Arc<UdpSocket>,
    local: SocketAddr,
    relay_addr: SocketAddr,
    target_host: String,
    target_port: u16,
    synthetic_remote: SocketAddr,
    recv_scratch: Mutex<Vec<u8>>,
    _control_tcp: Mutex<Option<TcpStream>>,
}

impl fmt::Debug for Socks5UdpSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Socks5UdpSocket")
            .field("local", &self.local)
            .field("relay_addr", &self.relay_addr)
            .finish_non_exhaustive()
    }
}

impl Socks5UdpSocket {
    async fn establish(
        first_hop: &ProxyHop,
        target_host: &str,
        target_port: u16,
        synthetic_remote: SocketAddr,
        budget: Duration,
    ) -> Result<Arc<Self>, ChainError> {
        tokio::time::timeout(budget, async {
            let mut tcp = TcpStream::connect((first_hop.host.as_str(), first_hop.port))
                .await
                .map_err(|_| {
                    connect_failed_error(HopRole::FirstHop, "Could not connect to the SOCKS5 first hop.")
                })?;
            let _ = tcp.set_nodelay(true);
            let server_ip = tcp
                .peer_addr()
                .map(|a| a.ip())
                .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

            // Greeting + User/Pass auth
            let has_creds = !first_hop.username.is_empty() || !first_hop.password.is_empty();
            let greeting: &[u8] = if has_creds {
                &[0x05, 0x02, 0x00, 0x02]
            } else {
                &[0x05, 0x01, 0x00]
            };
            tcp.write_all(greeting)
                .await
                .map_err(|_| connect_failed_error(HopRole::FirstHop, "SOCKS5 greeting failed."))?;
            let mut resp = [0u8; 2];
            tcp.read_exact(&mut resp)
                .await
                .map_err(|_| connect_failed_error(HopRole::FirstHop, "SOCKS5 greeting reply failed."))?;
            if resp[0] != 0x05 {
                return Err(connect_failed_error(HopRole::FirstHop, "First hop is not SOCKS5."));
            }
            match resp[1] {
                0x00 => {}
                0x02 => {
                    if !has_creds || first_hop.username.len() > 255 || first_hop.password.len() > 255 {
                        return Err(auth_failed_error(HopRole::FirstHop, 0xff));
                    }
                    let mut auth = Vec::with_capacity(3 + first_hop.username.len() + first_hop.password.len());
                    auth.push(0x01);
                    auth.push(first_hop.username.len() as u8);
                    auth.extend_from_slice(first_hop.username.as_bytes());
                    auth.push(first_hop.password.len() as u8);
                    auth.extend_from_slice(first_hop.password.as_bytes());
                    tcp.write_all(&auth)
                        .await
                        .map_err(|_| connect_failed_error(HopRole::FirstHop, "SOCKS5 auth write failed."))?;
                    let mut aresp = [0u8; 2];
                    tcp.read_exact(&mut aresp)
                        .await
                        .map_err(|_| connect_failed_error(HopRole::FirstHop, "SOCKS5 auth read failed."))?;
                    if aresp[0] != 0x01 || aresp[1] != 0x00 {
                        return Err(ChainError::new(
                            "system_proxy_auth_failed",
                            "system_proxy",
                            "The SOCKS5 first-hop proxy rejected authentication.",
                        )
                        .with_proxy_response("socks5", "authentication", aresp[1] as u16, None));
                    }
                }
                _ => {
                    return Err(ChainError::new(
                        "system_proxy_auth_failed",
                        "system_proxy",
                        "The SOCKS5 first-hop proxy rejected our authentication methods.",
                    ));
                }
            }

            // CMD = 0x03 (UDP ASSOCIATE) with 0.0.0.0:0 or [::]:0 matching server address family
            let req: &[u8] = if server_ip.is_ipv6() {
                &[5, 3, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
            } else {
                &[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]
            };
            tcp.write_all(req)
                .await
                .map_err(|_| first_hop_no_udp_error("Failed to send SOCKS5 UDP ASSOCIATE request."))?;
            let mut head = [0u8; 4];
            tcp.read_exact(&mut head)
                .await
                .map_err(|_| first_hop_no_udp_error("SOCKS5 first hop did not answer UDP ASSOCIATE."))?;
            if head[0] != 0x05 || head[1] != 0x00 {
                return Err(first_hop_no_udp_error(format!(
                    "The SOCKS5 first-hop proxy does not support UDP ASSOCIATE (reply {}). Hysteria 2 second-hop requires a UDP-capable first hop.",
                    head[1]
                ))
                .with_proxy_response("socks5", "udp_associate", head[1] as u16, None));
            }
            let bnd_ip = match head[3] {
                0x01 => {
                    let mut v = [0u8; 4];
                    tcp.read_exact(&mut v)
                        .await
                        .map_err(|_| first_hop_no_udp_error("Invalid SOCKS5 UDP ASSOCIATE IPv4 reply."))?;
                    IpAddr::V4(Ipv4Addr::from(v))
                }
                0x04 => {
                    let mut v = [0u8; 16];
                    tcp.read_exact(&mut v)
                        .await
                        .map_err(|_| first_hop_no_udp_error("Invalid SOCKS5 UDP ASSOCIATE IPv6 reply."))?;
                    IpAddr::V6(Ipv6Addr::from(v))
                }
                0x03 => {
                    let len = tcp
                        .read_u8()
                        .await
                        .map_err(|_| first_hop_no_udp_error("Invalid SOCKS5 UDP ASSOCIATE domain reply."))?
                        as usize;
                    let mut d = vec![0u8; len];
                    tcp.read_exact(&mut d)
                        .await
                        .map_err(|_| first_hop_no_udp_error("Invalid SOCKS5 UDP ASSOCIATE domain reply."))?;
                    let s = std::str::from_utf8(&d).unwrap_or("");
                    s.parse::<IpAddr>().unwrap_or(server_ip)
                }
                _ => return Err(first_hop_no_udp_error("Unsupported SOCKS5 UDP ASSOCIATE address type.")),
            };
            let bnd_port = tcp
                .read_u16()
                .await
                .map_err(|_| first_hop_no_udp_error("Missing SOCKS5 UDP ASSOCIATE port."))?;
            if bnd_port == 0 {
                return Err(first_hop_no_udp_error("SOCKS5 UDP ASSOCIATE returned port 0."));
            }
            let actual_ip = if bnd_ip.is_unspecified() {
                server_ip
            } else {
                bnd_ip
            };
            let relay_addr = SocketAddr::new(actual_ip, bnd_port);
            let bind_addr: SocketAddr = if relay_addr.is_ipv6() {
                (Ipv6Addr::UNSPECIFIED, 0).into()
            } else {
                (Ipv4Addr::UNSPECIFIED, 0).into()
            };
            let udp = UdpSocket::bind(bind_addr).await.map_err(|_| {
                first_hop_no_udp_error("Could not bind local UDP socket for SOCKS5 UDP relay.")
            })?;
            let local = udp.local_addr().map_err(|_| {
                first_hop_no_udp_error("Could not inspect local UDP socket address.")
            })?;
            Ok(Arc::new(Self {
                udp: Arc::new(udp),
                local,
                relay_addr,
                target_host: target_host.to_owned(),
                target_port,
                synthetic_remote,
                recv_scratch: Mutex::new(vec![0u8; 65535]),
                _control_tcp: Mutex::new(Some(tcp)),
            }))
        })
        .await
        .map_err(|_| timeout_error(HopRole::FirstHop, "SOCKS5 first-hop UDP ASSOCIATE timed out."))?
    }
}

fn encode_socks5_udp_packet(host: &str, port: u16, payload: &[u8]) -> io::Result<Vec<u8>> {
    let mut pkt = Vec::with_capacity(10 + host.len() + payload.len());
    pkt.extend_from_slice(&[0x00, 0x00, 0x00]); // RSV(2), FRAG(0)
    if let Ok(ip) = host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                pkt.push(0x01);
                pkt.extend_from_slice(&v4.octets());
            }
            IpAddr::V6(v6) => {
                pkt.push(0x04);
                pkt.extend_from_slice(&v6.octets());
            }
        }
    } else {
        if host.len() > 255 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "host too long"));
        }
        pkt.push(0x03);
        pkt.push(host.len() as u8);
        pkt.extend_from_slice(host.as_bytes());
    }
    pkt.extend_from_slice(&port.to_be_bytes());
    pkt.extend_from_slice(payload);
    Ok(pkt)
}

fn decode_socks5_udp_payload(packet: &[u8]) -> Option<&[u8]> {
    if packet.len() < 4 || packet[2] != 0x00 {
        return None;
    }
    let header_len = match packet[3] {
        0x01 => 4 + 4 + 2,
        0x04 => 4 + 16 + 2,
        0x03 => {
            let dlen = *packet.get(4)? as usize;
            5 + dlen + 2
        }
        _ => return None,
    };
    if packet.len() < header_len {
        return None;
    }
    Some(&packet[header_len..])
}

struct TokioUdpPoller {
    udp: Arc<UdpSocket>,
    fut: Option<Pin<Box<dyn Future<Output = io::Result<()>> + Send + Sync>>>,
}

impl fmt::Debug for TokioUdpPoller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokioUdpPoller").finish_non_exhaustive()
    }
}

impl UdpPoller for TokioUdpPoller {
    fn poll_writable(mut self: Pin<&mut Self>, cx: &mut Context) -> Poll<io::Result<()>> {
        if self.fut.is_none() {
            let udp = self.udp.clone();
            self.fut = Some(Box::pin(async move { udp.writable().await }));
        }
        let res = self.fut.as_mut().unwrap().as_mut().poll(cx);
        if res.is_ready() {
            self.fut = None;
        }
        res
    }
}

impl AsyncUdpSocket for Socks5UdpSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(TokioUdpPoller {
            udp: self.udp.clone(),
            fut: None,
        })
    }

    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        let send_slice = |chunk: &[u8]| -> io::Result<()> {
            let pkt = encode_socks5_udp_packet(&self.target_host, self.target_port, chunk)?;
            self.udp.try_send_to(&pkt, self.relay_addr)?;
            Ok(())
        };
        if let Some(seg) = transmit.segment_size {
            if seg > 0 && transmit.contents.len() > seg {
                for chunk in transmit.contents.chunks(seg) {
                    send_slice(chunk)?;
                }
                return Ok(());
            }
        }
        send_slice(transmit.contents)
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        if bufs.is_empty() || meta.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let mut scratch = self.recv_scratch.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let mut rbuf = ReadBuf::new(&mut scratch);
            match self.udp.poll_recv_from(cx, &mut rbuf) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(_peer)) => {
                    let Some(payload) = decode_socks5_udp_payload(rbuf.filled()) else {
                        continue;
                    };
                    if payload.len() > bufs[0].len() {
                        continue;
                    }
                    bufs[0][..payload.len()].copy_from_slice(payload);
                    meta[0] = RecvMeta {
                        addr: self.synthetic_remote,
                        len: payload.len(),
                        stride: payload.len(),
                        ecn: None,
                        dst_ip: Some(self.local.ip()),
                    };
                    return Poll::Ready(Ok(1));
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local)
    }

    fn max_transmit_segments(&self) -> usize {
        1
    }

    fn max_receive_segments(&self) -> usize {
        1
    }
}

// ---- HY2 UDP Datagram Relay Socket (First Hop HY2 -> Second Hop HY2) ----

#[derive(Debug)]
struct AlwaysWritablePoller;

impl UdpPoller for AlwaysWritablePoller {
    fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

struct Hy2UdpSocket {
    session: Arc<Hy2UdpSession>,
    inbound: Mutex<mpsc::Receiver<(String, Vec<u8>)>>,
    target_addr: String,
    synthetic_remote: SocketAddr,
    local: SocketAddr,
}

impl fmt::Debug for Hy2UdpSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hy2UdpSocket")
            .field("target_addr", &self.target_addr)
            .finish_non_exhaustive()
    }
}

impl AsyncUdpSocket for Hy2UdpSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(AlwaysWritablePoller)
    }

    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        if let Some(seg) = transmit.segment_size {
            if seg > 0 && transmit.contents.len() > seg {
                for chunk in transmit.contents.chunks(seg) {
                    self.session
                        .send(&self.target_addr, chunk)
                        .map_err(|e| io::Error::other(e.message))?;
                }
                return Ok(());
            }
        }
        self.session
            .send(&self.target_addr, transmit.contents)
            .map_err(|e| io::Error::other(e.message))
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        if bufs.is_empty() || meta.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let mut rx = self.inbound.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match rx.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "Hysteria 2 first-hop UDP session closed",
                    )))
                }
                Poll::Ready(Some((_addr, payload))) => {
                    if payload.len() > bufs[0].len() {
                        continue;
                    }
                    bufs[0][..payload.len()].copy_from_slice(&payload);
                    meta[0] = RecvMeta {
                        addr: self.synthetic_remote,
                        len: payload.len(),
                        stride: payload.len(),
                        ecn: None,
                        dst_ip: Some(self.local.ip()),
                    };
                    return Poll::Ready(Ok(1));
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local)
    }

    fn max_transmit_segments(&self) -> usize {
        1
    }

    fn max_receive_segments(&self) -> usize {
        1
    }
}

// ---- HY2 Client, TCP Stream & UDP Session ----

struct PendingFragments {
    addr: String,
    count: u8,
    received: u8,
    parts: Vec<Option<Vec<u8>>>,
}

pub struct Hy2Client {
    endpoint: quinn::Endpoint,
    conn: quinn::Connection,
    _control_send: quinn::SendStream,
    udp_enabled: bool,
    sessions: Arc<Mutex<HashMap<u32, mpsc::Sender<(String, Vec<u8>)>>>>,
    next_session_id: AtomicU32,
    reader_started: AtomicBool,
    rng: SystemRandom,
    role: HopRole,
}

impl fmt::Debug for Hy2Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hy2Client")
            .field("udp_enabled", &self.udp_enabled)
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl Drop for Hy2Client {
    fn drop(&mut self) {
        self.conn.close(quinn::VarInt::from_u32(0), b"bye");
        self.endpoint.close(quinn::VarInt::from_u32(0), b"bye");
    }
}

pub struct Hy2UdpSession {
    client: Arc<Hy2Client>,
    session_id: u32,
    next_packet_id: AtomicU16,
    inbound: Mutex<Option<mpsc::Receiver<(String, Vec<u8>)>>>,
}

impl Drop for Hy2UdpSession {
    fn drop(&mut self) {
        self.client
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.session_id);
    }
}

impl Hy2UdpSession {
    pub fn send(&self, target_addr: &str, payload: &[u8]) -> Result<(), ChainError> {
        if !self.client.udp_enabled {
            return Err(first_hop_no_udp_error(
                "Hysteria 2 server reported UDP disabled (Hysteria-UDP: false).",
            ));
        }
        let packet_id = self.next_packet_id.fetch_add(1, Ordering::Relaxed);
        let max_dgram = self.client.conn.max_datagram_size().unwrap_or(1200).max(256);
        let mut hdr_probe = Vec::with_capacity(64);
        hdr_probe.extend_from_slice(&self.session_id.to_be_bytes());
        hdr_probe.extend_from_slice(&packet_id.to_be_bytes());
        hdr_probe.push(0); // frag_id
        hdr_probe.push(1); // frag_count
        encode_varint(target_addr.len() as u64, &mut hdr_probe);
        hdr_probe.extend_from_slice(target_addr.as_bytes());
        encode_varint(0, &mut hdr_probe); // pad_len = 0

        if hdr_probe.len() + payload.len() <= max_dgram {
            let mut msg = BytesMut::with_capacity(hdr_probe.len() + payload.len());
            msg.put_slice(&hdr_probe);
            msg.put_slice(payload);
            self.client.conn.send_datagram(msg.freeze()).map_err(|_| {
                connect_failed_error(self.client.role, "Failed to send Hysteria 2 UDP datagram.")
            })?;
            return Ok(());
        }

        let overhead = hdr_probe.len();
        let max_chunk = max_dgram.saturating_sub(overhead).max(64);
        let chunks: Vec<&[u8]> = payload.chunks(max_chunk).collect();
        if chunks.len() > usize::from(u8::MAX) {
            return Err(ChainError::new(
                "proxy_chain_invalid_config",
                role_layer(self.client.role),
                "Hysteria 2 UDP payload exceeds maximum fragment count.",
            ));
        }
        let frag_count = chunks.len() as u8;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let mut msg = BytesMut::with_capacity(overhead + chunk.len());
            msg.put_slice(&self.session_id.to_be_bytes());
            msg.put_slice(&packet_id.to_be_bytes());
            msg.put_u8(idx as u8);
            msg.put_u8(frag_count);
            let mut var = Vec::with_capacity(8);
            encode_varint(target_addr.len() as u64, &mut var);
            msg.put_slice(&var);
            msg.put_slice(target_addr.as_bytes());
            msg.put_u8(0); // pad_len = 0
            msg.put_slice(chunk);
            self.client.conn.send_datagram(msg.freeze()).map_err(|_| {
                connect_failed_error(self.client.role, "Failed to send fragmented Hysteria 2 UDP datagram.")
            })?;
        }
        Ok(())
    }

    pub async fn recv(&mut self, timeout: Duration) -> Result<(String, Vec<u8>), ChainError> {
        let mut rx = self
            .inbound
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| connect_failed_error(self.client.role, "UDP session receiver already taken."))?;
        let res = tokio::time::timeout(timeout, rx.recv()).await;
        *self.inbound.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
        match res {
            Ok(Some(item)) => Ok(item),
            Ok(None) => Err(connect_failed_error(
                self.client.role,
                "Hysteria 2 UDP session closed.",
            )),
            Err(_) => Err(timeout_error(
                self.client.role,
                "Timed out waiting for Hysteria 2 UDP response.",
            )),
        }
    }

    pub fn take_receiver(&self) -> Option<mpsc::Receiver<(String, Vec<u8>)>> {
        self.inbound.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

fn parse_hy2_datagram(raw: &[u8]) -> Option<(u32, u16, u8, u8, String, &[u8])> {
    if raw.len() < 8 {
        return None;
    }
    let session_id = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let packet_id = u16::from_be_bytes([raw[4], raw[5]]);
    let frag_id = raw[6];
    let frag_count = raw[7];
    if frag_count == 0 || frag_id >= frag_count {
        return None;
    }
    let mut off = 8usize;
    let (addr_len, n1) = decode_varint(&raw[off..])?;
    off += n1;
    let addr_len = addr_len as usize;
    if raw.len() < off + addr_len {
        return None;
    }
    let addr = std::str::from_utf8(&raw[off..off + addr_len]).ok()?.to_owned();
    off += addr_len;
    let (pad_len, n2) = decode_varint(&raw[off..])?;
    off += n2;
    let pad_len = pad_len as usize;
    if raw.len() < off + pad_len {
        return None;
    }
    off += pad_len;
    Some((session_id, packet_id, frag_id, frag_count, addr, &raw[off..]))
}

#[cfg(test)]
use bytes::Bytes;

#[cfg(test)]
pub(crate) fn encode_hy2_datagram(
    session_id: u32,
    packet_id: u16,
    frag_id: u8,
    frag_count: u8,
    addr: &str,
    payload: &[u8],
) -> Bytes {
    let mut out = Vec::with_capacity(16 + addr.len() + payload.len());
    out.extend_from_slice(&session_id.to_be_bytes());
    out.extend_from_slice(&packet_id.to_be_bytes());
    out.push(frag_id);
    out.push(frag_count);
    encode_varint(addr.len() as u64, &mut out);
    out.extend_from_slice(addr.as_bytes());
    out.push(0);
    out.extend_from_slice(payload);
    Bytes::from(out)
}

impl Hy2Client {
    pub async fn connect(
        hop: &ProxyHop,
        via: Option<&ProxyHop>,
        role: HopRole,
        budget: Duration,
    ) -> Result<Arc<Self>, ChainError> {
        let cfg = hop.hy2.clone().unwrap_or_default();
        cfg.validate()?;
        if hop.host.is_empty() || hop.port == 0 {
            return Err(ChainError::new(
                "proxy_chain_invalid_config",
                role_layer(role),
                "Hysteria 2 proxy host and port are required.",
            ));
        }

        let sni = if !cfg.sni.trim().is_empty() {
            cfg.sni
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned()
        } else {
            hop.host
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned()
        };

        let runtime: Arc<dyn quinn::Runtime> = Arc::new(TokioRuntime);
        let (remote_addr, base_socket): (SocketAddr, Arc<dyn AsyncUdpSocket>) = match via {
            None => {
                let addr = tokio::time::timeout(
                    budget,
                    tokio::net::lookup_host((hop.host.as_str(), hop.port)),
                )
                .await
                .map_err(|_| timeout_error(role, "DNS lookup for Hysteria 2 proxy timed out."))?
                .map_err(|_| connect_failed_error(role, "Could not resolve Hysteria 2 host."))?
                .next()
                .ok_or_else(|| connect_failed_error(role, "Hysteria 2 host resolved to no addresses."))?;
                let bind: SocketAddr = if addr.is_ipv6() {
                    (Ipv6Addr::UNSPECIFIED, 0).into()
                } else {
                    (Ipv4Addr::UNSPECIFIED, 0).into()
                };
                let std_sock = std::net::UdpSocket::bind(bind).map_err(|_| {
                    connect_failed_error(role, "Could not open UDP socket for Hysteria 2.")
                })?;
                let sock = runtime.wrap_udp_socket(std_sock).map_err(|_| {
                    connect_failed_error(role, "Could not prepare UDP socket for Hysteria 2.")
                })?;
                (addr, sock)
            }
            Some(first) => match first.kind {
                connector::ProxyKind::Http | connector::ProxyKind::Https => {
                    return Err(requires_udp_first_hop_error());
                }
                connector::ProxyKind::Socks5 => {
                    let synthetic_remote: SocketAddr =
                        format!("192.0.2.2:{}", hop.port).parse().expect("valid synthetic addr");
                    let sock = Socks5UdpSocket::establish(
                        first,
                        &hop.host,
                        hop.port,
                        synthetic_remote,
                        budget,
                    )
                    .await?;
                    (synthetic_remote, sock as Arc<dyn AsyncUdpSocket>)
                }
                connector::ProxyKind::Hy2 => {
                    let first_client =
                        Box::pin(Self::connect(first, None, HopRole::FirstHop, budget)).await?;
                    let udp_sess = Arc::new(first_client.open_udp_session()?);
                    let inbound = udp_sess.take_receiver().ok_or_else(|| {
                        first_hop_no_udp_error("Failed to open first-hop Hysteria 2 UDP stream.")
                    })?;
                    let synthetic_remote: SocketAddr =
                        format!("192.0.2.3:{}", hop.port).parse().expect("valid synthetic addr");
                    let target_addr = if hop.host.parse::<Ipv6Addr>().is_ok() {
                        format!("[{}]:{}", hop.host, hop.port)
                    } else {
                        format!("{}:{}", hop.host, hop.port)
                    };
                    let sock = Arc::new(Hy2UdpSocket {
                        session: udp_sess,
                        inbound: Mutex::new(inbound),
                        target_addr,
                        synthetic_remote,
                        local: "127.0.0.1:1".parse().unwrap(),
                    });
                    (synthetic_remote, sock as Arc<dyn AsyncUdpSocket>)
                }
            },
        };

        let socket: Arc<dyn AsyncUdpSocket> = if cfg.obfs.eq_ignore_ascii_case("salamander") {
            Arc::new(SalamanderSocket::new(base_socket, &cfg.obfs_password))
        } else {
            base_socket
        };

        let mut endpoint = quinn::Endpoint::new_with_abstract_socket(
            quinn::EndpointConfig::default(),
            None,
            socket,
            runtime,
        )
        .map_err(|_| connect_failed_error(role, "Failed to initialize QUIC endpoint."))?;
        let client_cfg = build_quic_client_config(&cfg, role)?;
        endpoint.set_default_client_config(client_cfg);

        let work = async {
            let connecting = endpoint
                .connect(remote_addr, &sni)
                .map_err(|_| tls_failed_error(role, "Invalid Hysteria 2 SNI or remote address."))?;
            let conn = connecting.await.map_err(|e| {
                let s = e.to_string().to_ascii_lowercase();
                if s.contains("cert") || s.contains("tls") || s.contains("crypto") {
                    tls_failed_error(
                        role,
                        "Hysteria 2 TLS verification failed. Check SNI, certificate, or Insecure/Pin SHA-256.",
                    )
                } else {
                    connect_failed_error(
                        role,
                        "Hysteria 2 QUIC handshake failed. Check host, port, and Salamander obfuscation.",
                    )
                }
            })?;

            // Keep HTTP/3 unidirectional control stream alive for the connection lifetime.
            let mut ctrl_send = conn.open_uni().await.map_err(|_| {
                connect_failed_error(role, "Failed to open Hysteria 2 HTTP/3 control stream.")
            })?;
            ctrl_send
                .write_all(&[H3_STREAM_CONTROL, H3_FRAME_SETTINGS as u8, 0x00])
                .await
                .map_err(|_| {
                    connect_failed_error(role, "Failed to write Hysteria 2 HTTP/3 SETTINGS.")
                })?;

            let (mut req_send, mut req_recv) = conn.open_bi().await.map_err(|_| {
                connect_failed_error(role, "Failed to open Hysteria 2 HTTP/3 auth stream.")
            })?;
            let rng = SystemRandom::new();
            let mut pad_bytes = [0u8; 32];
            let _ = rng.fill(&mut pad_bytes);
            let padding: String = pad_bytes.iter().map(|b| format!("{b:02x}")).collect();
            let auth = hy2_auth_string(&hop.username, &hop.password);
            let frame = build_h3_auth_frame(&auth, &padding);
            req_send
                .write_all(&frame)
                .await
                .map_err(|_| connect_failed_error(role, "Failed to send Hysteria 2 auth request."))?;
            let _ = req_send.finish();

            let resp_headers = loop {
                let ftype = read_varint(&mut req_recv).await.map_err(|_| {
                    connect_failed_error(role, "Hysteria 2 server closed auth stream without reply.")
                })?;
                let flen = read_varint(&mut req_recv).await.map_err(|_| {
                    connect_failed_error(role, "Hysteria 2 server returned truncated HTTP/3 frame.")
                })? as usize;
                if flen > MAX_H3_FRAME {
                    return Err(connect_failed_error(
                        role,
                        "Hysteria 2 HTTP/3 auth response exceeded maximum frame size.",
                    ));
                }
                let mut payload = vec![0u8; flen];
                req_recv.read_exact(&mut payload).await.map_err(|_| {
                    connect_failed_error(role, "Hysteria 2 HTTP/3 auth response ended early.")
                })?;
                if ftype == H3_FRAME_HEADERS {
                    break parse_h3_response_headers(&payload).ok_or_else(|| {
                        connect_failed_error(role, "Malformed Hysteria 2 HTTP/3 QPACK response.")
                    })?;
                }
            };

            let status = resp_headers
                .iter()
                .find(|(k, _)| k == ":status")
                .and_then(|(_, v)| v.parse::<u16>().ok())
                .unwrap_or(0);
            if status != 233 {
                return Err(auth_failed_error(role, status));
            }
            let udp_enabled = resp_headers
                .iter()
                .find(|(k, _)| k == "hysteria-udp")
                .is_some_and(|(_, v)| v.trim().eq_ignore_ascii_case("true"));

            Ok(Arc::new(Self {
                endpoint,
                conn,
                _control_send: ctrl_send,
                udp_enabled,
                sessions: Arc::new(Mutex::new(HashMap::new())),
                next_session_id: AtomicU32::new(1),
                reader_started: AtomicBool::new(false),
                rng,
                role,
            }))
        };

        tokio::time::timeout(budget, work)
            .await
            .map_err(|_| timeout_error(role, "Hysteria 2 connection timed out."))?
    }

    pub fn is_alive(&self) -> bool {
        self.conn.close_reason().is_none()
    }

    pub fn udp_enabled(&self) -> bool {
        self.udp_enabled
    }

    pub async fn open_tcp(
        &self,
        target: &Target,
        budget: Duration,
    ) -> Result<Hy2TcpStream, ChainError> {
        let authority = if target.host.parse::<Ipv6Addr>().is_ok() {
            format!("[{}]:{}", target.host, target.port)
        } else {
            format!("{}:{}", target.host, target.port)
        };
        let work = async {
            let (mut send, mut recv) = self.conn.open_bi().await.map_err(|_| {
                connect_failed_error(self.role, "Failed to open Hysteria 2 TCP stream.")
            })?;
            let mut pad = [0u8; 32];
            let _ = self.rng.fill(&mut pad);
            let mut req = Vec::with_capacity(16 + authority.len() + pad.len());
            encode_varint(HY2_REQUEST_TCP, &mut req);
            encode_varint(authority.len() as u64, &mut req);
            req.extend_from_slice(authority.as_bytes());
            encode_varint(pad.len() as u64, &mut req);
            req.extend_from_slice(&pad);
            send.write_all(&req).await.map_err(|_| {
                connect_failed_error(self.role, "Failed to send Hysteria 2 TCP target request.")
            })?;

            let status = recv.read_u8().await.map_err(|_| {
                connect_failed_error(self.role, "Hysteria 2 closed stream before TCP reply.")
            })?;
            let msg_len = read_varint(&mut recv).await.map_err(|_| {
                connect_failed_error(self.role, "Truncated Hysteria 2 TCP reply.")
            })? as usize;
            if msg_len > MAX_HY2_RESP_STR {
                return Err(connect_failed_error(
                    self.role,
                    "Hysteria 2 TCP reply message exceeded limit.",
                ));
            }
            let mut msg = vec![0u8; msg_len];
            recv.read_exact(&mut msg).await.map_err(|_| {
                connect_failed_error(self.role, "Truncated Hysteria 2 TCP reply message.")
            })?;
            let pad_len = read_varint(&mut recv).await.map_err(|_| {
                connect_failed_error(self.role, "Truncated Hysteria 2 TCP reply padding.")
            })? as usize;
            if pad_len > MAX_HY2_RESP_STR {
                return Err(connect_failed_error(
                    self.role,
                    "Hysteria 2 TCP reply padding exceeded limit.",
                ));
            }
            if pad_len > 0 {
                let mut skip = vec![0u8; pad_len];
                recv.read_exact(&mut skip).await.map_err(|_| {
                    connect_failed_error(self.role, "Truncated Hysteria 2 TCP reply padding.")
                })?;
            }
            if status != 0 {
                let detail = String::from_utf8_lossy(&msg);
                return Err(connect_failed_error(
                    self.role,
                    if detail.is_empty() {
                        format!("Hysteria 2 refused TCP connect (status {status}).")
                    } else {
                        format!("Hysteria 2 refused TCP connect: {detail}")
                    },
                )
                .with_proxy_response("hy2", "connect", status as u16, None));
            }
            Ok(Hy2TcpStream { recv, send })
        };
        tokio::time::timeout(budget, work)
            .await
            .map_err(|_| timeout_error(self.role, "Hysteria 2 TCP connect timed out."))?
    }

    pub fn open_udp_session(self: &Arc<Self>) -> Result<Hy2UdpSession, ChainError> {
        if !self.udp_enabled {
            return Err(first_hop_no_udp_error(
                "Hysteria 2 server reported UDP disabled (Hysteria-UDP: false).",
            ));
        }
        self.ensure_datagram_reader();
        let session_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(MAX_UDP_CHANNEL);
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session_id, tx);
        Ok(Hy2UdpSession {
            client: self.clone(),
            session_id,
            next_packet_id: AtomicU16::new(1),
            inbound: Mutex::new(Some(rx)),
        })
    }

    fn ensure_datagram_reader(self: &Arc<Self>) {
        if self.reader_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let conn = self.conn.clone();
        let sessions = self.sessions.clone();
        tokio::spawn(async move {
            let mut pending: HashMap<(u32, u16), PendingFragments> = HashMap::new();
            while let Ok(dgram) = conn.read_datagram().await {
                let Some((sid, pid, fid, fcount, addr, payload)) = parse_hy2_datagram(&dgram)
                else {
                    continue;
                };
                if fcount == 1 {
                    let tx = sessions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(&sid)
                        .cloned();
                    if let Some(tx) = tx {
                        let _ = tx.try_send((addr, payload.to_vec()));
                    }
                    continue;
                }
                if pending.len() >= MAX_REASSEMBLY_PENDING {
                    pending.clear();
                }
                let entry = pending.entry((sid, pid)).or_insert_with(|| PendingFragments {
                    addr: addr.clone(),
                    count: fcount,
                    received: 0,
                    parts: vec![None; fcount as usize],
                });
                if entry.count == fcount && entry.parts[fid as usize].is_none() {
                    entry.parts[fid as usize] = Some(payload.to_vec());
                    entry.received += 1;
                    if entry.received == entry.count {
                        let done = pending.remove(&(sid, pid)).unwrap();
                        let total: usize = done
                            .parts
                            .iter()
                            .filter_map(|p| p.as_ref().map(|v| v.len()))
                            .sum();
                        let mut full = Vec::with_capacity(total);
                        for p in done.parts.into_iter().flatten() {
                            full.extend_from_slice(&p);
                        }
                        let tx = sessions
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&sid)
                            .cloned();
                        if let Some(tx) = tx {
                            let _ = tx.try_send((done.addr, full));
                        }
                    }
                }
            }
        });
    }
}

pub struct Hy2TcpStream {
    recv: quinn::RecvStream,
    send: quinn::SendStream,
}

impl AsyncRead for Hy2TcpStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.recv).poll_read(cx, buf)
    }
}

impl AsyncWrite for Hy2TcpStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.send)
            .poll_write(cx, buf)
            .map_err(io::Error::other)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.send)
            .poll_flush(cx)
            .map_err(io::Error::other)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.send)
            .poll_shutdown(cx)
            .map_err(io::Error::other)
    }
}

// ---- Connection Pool for Tunnel Reuse ----

#[derive(Clone)]
pub struct Hy2Pool {
    hy2_hop: ProxyHop,
    first_hop: Option<ProxyHop>,
    role: HopRole,
    client: Arc<AsyncMutex<Option<Arc<Hy2Client>>>>,
}

impl Hy2Pool {
    pub fn new(hy2_hop: ProxyHop, first_hop: Option<ProxyHop>, role: HopRole) -> Self {
        Self {
            hy2_hop,
            first_hop,
            role,
            client: Arc::new(AsyncMutex::new(None)),
        }
    }

    pub async fn open_tcp(
        &self,
        target: &Target,
        budget: Duration,
    ) -> Result<OwnedHy2TcpStream, ChainError> {
        let deadline = tokio::time::Instant::now() + budget;
        let client = {
            let mut guard = self.client.lock().await;
            if let Some(existing) = guard.as_ref().filter(|c| c.is_alive()).cloned() {
                existing
            } else {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    return Err(timeout_error(self.role, "Hysteria 2 connection timed out."));
                }
                let created = Hy2Client::connect(
                    &self.hy2_hop,
                    self.first_hop.as_ref(),
                    self.role,
                    remaining,
                )
                .await?;
                *guard = Some(created.clone());
                created
            }
        };
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(timeout_error(self.role, "Hysteria 2 TCP stream timed out."));
        }
        let stream = client.open_tcp(target, remaining).await?;
        Ok(OwnedHy2TcpStream {
            stream,
            _client: client,
        })
    }
}

/// Owned stream + client handle for one-shot `connector::connect` calls.
pub struct OwnedHy2TcpStream {
    stream: Hy2TcpStream,
    _client: Arc<Hy2Client>,
}

impl AsyncRead for OwnedHy2TcpStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for OwnedHy2TcpStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

pub(crate) async fn connect_owned_tcp(
    hop: &ProxyHop,
    target: &Target,
    budget: Duration,
    role: HopRole,
) -> Result<OwnedHy2TcpStream, ChainError> {
    let deadline = tokio::time::Instant::now() + budget;
    let client = Hy2Client::connect(hop, None, role, budget).await?;
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return Err(timeout_error(role, "Hysteria 2 TCP stream timed out."));
    }
    let stream = client.open_tcp(target, remaining).await?;
    Ok(OwnedHy2TcpStream {
        stream,
        _client: client,
    })
}

// ---- Direct Probes (TCP + UDP STUN) ----

pub async fn probe_tcp(entry: &ProxyEntry, target: (&str, u16)) -> anyhow::Result<u128> {
    let hop = ProxyHop::from_entry(entry)?;
    let target = Target::new(target.0, target.1)?;
    let started = Instant::now();
    let client = Hy2Client::connect(&hop, None, HopRole::Profile, Duration::from_secs(6)).await?;
    let stream = client.open_tcp(&target, Duration::from_secs(4)).await?;
    drop(stream);
    drop(client);
    Ok(started.elapsed().as_millis())
}

pub async fn probe_udp_stun(entry: &ProxyEntry, stun_addr: SocketAddr) -> anyhow::Result<u128> {
    let hop = ProxyHop::from_entry(entry)?;
    let started = Instant::now();
    let client = Hy2Client::connect(&hop, None, HopRole::Profile, Duration::from_secs(6)).await?;
    if !client.udp_enabled() {
        anyhow::bail!("Hysteria 2 server has UDP disabled (Hysteria-UDP: false)");
    }
    let mut sess = client.open_udp_session()?;
    let mut txid = [0u8; 12];
    SystemRandom::new()
        .fill(&mut txid)
        .map_err(|_| anyhow::anyhow!("rng failed"))?;
    let mut req = [0u8; 20];
    req[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
    req[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    req[8..20].copy_from_slice(&txid);
    sess.send(&stun_addr.to_string(), &req)?;
    let (_from, resp) = sess.recv(Duration::from_secs(3)).await?;
    if resp.len() < 20 || resp[0] != 0x01 || resp[1] != 0x01 || resp[8..20] != txid {
        anyhow::bail!("unexpected STUN response over Hysteria 2 UDP");
    }
    Ok(started.elapsed().as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::PrivateKeyDer;
    use tokio::net::TcpListener;

    struct MockHy2Server {
        addr: SocketAddr,
        cert_sha256: String,
        endpoint: quinn::Endpoint,
    }

    impl Drop for MockHy2Server {
        fn drop(&mut self) {
            self.endpoint.close(quinn::VarInt::from_u32(0), b"drop");
        }
    }

    fn build_h3_response_frame(status: u16, udp_enabled: bool, huffman_status: bool) -> Vec<u8> {
        let mut block = Vec::new();
        block.push(0x00);
        block.push(0x00);
        if huffman_status && status == 233 {
            // Literal ':status' (non-huffman) + Huffman '233' ([0x13, 0x2c, 0xff])
            qpack_encode_prefixed_int(3, 0x20, 7, &mut block);
            block.extend_from_slice(b":status");
            block.push(0x83);
            block.extend_from_slice(&[0x13, 0x2c, 0xff]);
        } else {
            let s = status.to_string();
            qpack_encode_literal_header(b":status", s.as_bytes(), &mut block);
        }
        qpack_encode_literal_header(
            b"hysteria-udp",
            if udp_enabled { b"true" } else { b"false" },
            &mut block,
        );
        let mut frame = Vec::new();
        encode_varint(H3_FRAME_HEADERS, &mut frame);
        encode_varint(block.len() as u64, &mut frame);
        frame.extend_from_slice(&block);
        frame
    }

    async fn spawn_hy2_server(
        expected_auth: &str,
        obfs_password: &str,
        udp_enabled: bool,
        huffman_status: bool,
    ) -> MockHy2Server {
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".into(), "hy2.test".into()])
            .expect("cert");
        let cert_der = certified.cert.der().clone();
        let sha: [u8; 32] = Sha256::digest(cert_der.as_ref()).into();
        let cert_sha256: String = sha.iter().map(|b| format!("{b:02x}")).collect();
        let key_der = PrivateKeyDer::Pkcs8(certified.key_pair.serialize_der().into());

        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert_der], key_der)
            .unwrap();
        tls.alpn_protocols = vec![b"h3".to_vec()];
        let quic_tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls).unwrap();
        let mut server_cfg = quinn::ServerConfig::with_crypto(Arc::new(quic_tls));
        let mut transport = quinn::TransportConfig::default();
        transport.datagram_receive_buffer_size(Some(2 * 1024 * 1024));
        transport.datagram_send_buffer_size(2 * 1024 * 1024);
        server_cfg.transport_config(Arc::new(transport));

        let std_sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = std_sock.local_addr().unwrap();
        let runtime: Arc<dyn quinn::Runtime> = Arc::new(TokioRuntime);
        let raw_sock = runtime.wrap_udp_socket(std_sock).unwrap();
        let sock: Arc<dyn AsyncUdpSocket> = if obfs_password.is_empty() {
            raw_sock
        } else {
            Arc::new(SalamanderSocket::new(raw_sock, obfs_password))
        };
        let endpoint = quinn::Endpoint::new_with_abstract_socket(
            quinn::EndpointConfig::default(),
            Some(server_cfg),
            sock,
            runtime,
        )
        .unwrap();

        let ep = endpoint.clone();
        let expected = expected_auth.to_owned();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let expected = expected.clone();
                tokio::spawn(async move {
                    let Ok(conn) = incoming.await else { return };
                    let Ok(mut ctrl) = conn.open_uni().await else { return };
                    let _ = ctrl.write_all(&[H3_STREAM_CONTROL, H3_FRAME_SETTINGS as u8, 0]).await;

                    // Accept client control uni stream silently
                    let conn_uni = conn.clone();
                    tokio::spawn(async move {
                        let _ = conn_uni.accept_uni().await;
                    });

                    // Handle auth bi-stream
                    let Ok((mut send, mut recv)) = conn.accept_bi().await else { return };
                    let Ok(ftype) = read_varint(&mut recv).await else { return };
                    let Ok(flen) = read_varint(&mut recv).await else { return };
                    if ftype != H3_FRAME_HEADERS || flen > MAX_H3_FRAME as u64 {
                        return;
                    }
                    let mut payload = vec![0u8; flen as usize];
                    if recv.read_exact(&mut payload).await.is_err() {
                        return;
                    }
                    let Some(headers) = parse_h3_response_headers(&payload) else { return };
                    let got_auth = headers
                        .iter()
                        .find(|(k, _)| k == "hysteria-auth")
                        .map(|(_, v)| v.as_str())
                        .unwrap_or("");
                    if got_auth != expected {
                        let frame = build_h3_response_frame(404, false, false);
                        let _ = send.write_all(&frame).await;
                        let _ = send.finish();
                        let _ = tokio::time::timeout(Duration::from_secs(1), send.stopped()).await;
                        return;
                    }
                    let frame = build_h3_response_frame(233, udp_enabled, huffman_status);
                    if send.write_all(&frame).await.is_err() {
                        return;
                    }
                    let _ = send.finish();

                    // Spawn UDP datagram relay if enabled
                    if udp_enabled {
                        let d_conn = conn.clone();
                        tokio::spawn(async move {
                            let udp = match UdpSocket::bind("127.0.0.1:0").await {
                                Ok(s) => Arc::new(s),
                                Err(_) => return,
                            };
                            let sess_targets: Arc<Mutex<HashMap<u32, (SocketAddr, String)>>> =
                                Arc::new(Mutex::new(HashMap::new()));
                            let u_recv = udp.clone();
                            let d_reply = d_conn.clone();
                            let targets_r = sess_targets.clone();
                            tokio::spawn(async move {
                                let mut buf = vec![0u8; 65535];
                                let mut pid = 1u16;
                                while let Ok((n, from)) = u_recv.recv_from(&mut buf).await {
                                    let matching: Vec<(u32, String)> = {
                                        let g = targets_r.lock().unwrap();
                                        g.iter()
                                            .filter(|(_, (dst, _))| *dst == from)
                                            .map(|(sid, (_, label))| (*sid, label.clone()))
                                            .collect()
                                    };
                                    for (sid, label) in matching {
                                        pid = pid.wrapping_add(1).max(1);
                                        let pkt = encode_hy2_datagram(sid, pid, 0, 1, &label, &buf[..n]);
                                        let _ = d_reply.send_datagram(pkt);
                                    }
                                }
                            });
                            while let Ok(dgram) = d_conn.read_datagram().await {
                                let Some((sid, _pid, _fid, _fcount, dst, data)) =
                                    parse_hy2_datagram(&dgram)
                                else {
                                    continue;
                                };
                                if let Ok(dst_addr) = dst.parse::<SocketAddr>() {
                                    sess_targets
                                        .lock()
                                        .unwrap()
                                        .insert(sid, (dst_addr, dst.clone()));
                                    let _ = udp.send_to(data, dst_addr).await;
                                }
                            }
                        });
                    }

                    // Accept proxy TCP requests
                    while let Ok((mut s, mut r)) = conn.accept_bi().await {
                        tokio::spawn(async move {
                            let Ok(req_type) = read_varint(&mut r).await else { return };
                            if req_type != HY2_REQUEST_TCP {
                                return;
                            }
                            let Ok(addr_len) = read_varint(&mut r).await else { return };
                            let mut addr_buf = vec![0u8; addr_len as usize];
                            if r.read_exact(&mut addr_buf).await.is_err() {
                                return;
                            }
                            let Ok(pad_len) = read_varint(&mut r).await else { return };
                            let mut pad = vec![0u8; pad_len as usize];
                            let _ = r.read_exact(&mut pad).await;
                            let target_str = String::from_utf8_lossy(&addr_buf).to_string();
                            match TcpStream::connect(&target_str).await {
                                Ok(mut remote) => {
                                    if s.write_all(&[0, 0, 0]).await.is_err() {
                                        return;
                                    }
                                    let mut client = Hy2TcpStream { recv: r, send: s };
                                    let _ = tokio::io::copy_bidirectional(&mut client, &mut remote).await;
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    let mut rep = vec![1];
                                    encode_varint(msg.len() as u64, &mut rep);
                                    rep.extend_from_slice(msg.as_bytes());
                                    rep.push(0);
                                    let _ = s.write_all(&rep).await;
                                    let _ = s.finish();
                                }
                            }
                        });
                    }
                    drop(ctrl);
                });
            }
        });

        MockHy2Server {
            addr,
            cert_sha256,
            endpoint,
        }
    }

    async fn spawn_tcp_echo() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = s.read(&mut buf).await {
                        if n == 0 || s.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        addr
    }

    async fn spawn_mock_socks5(allow_udp: bool) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut greet = [0u8; 2];
                    if tcp.read_exact(&mut greet).await.is_err() {
                        return;
                    }
                    let mut methods = vec![0u8; greet[1] as usize];
                    if tcp.read_exact(&mut methods).await.is_err() {
                        return;
                    }
                    if tcp.write_all(&[5, 0]).await.is_err() {
                        return;
                    }
                    let mut head = [0u8; 4];
                    if tcp.read_exact(&mut head).await.is_err() {
                        return;
                    }
                    let dst_host = match head[3] {
                        1 => {
                            let mut v = [0u8; 4];
                            let _ = tcp.read_exact(&mut v).await;
                            Ipv4Addr::from(v).to_string()
                        }
                        4 => {
                            let mut v = [0u8; 16];
                            let _ = tcp.read_exact(&mut v).await;
                            Ipv6Addr::from(v).to_string()
                        }
                        3 => {
                            let len = tcp.read_u8().await.unwrap_or(0) as usize;
                            let mut v = vec![0u8; len];
                            let _ = tcp.read_exact(&mut v).await;
                            String::from_utf8_lossy(&v).to_string()
                        }
                        _ => return,
                    };
                    let dst_port = tcp.read_u16().await.unwrap_or(0);
                    if head[1] == 1 {
                        let Ok(mut remote) = TcpStream::connect((dst_host.as_str(), dst_port)).await else {
                            let _ = tcp.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                            return;
                        };
                        let _ = tcp.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                        let _ = tokio::io::copy_bidirectional(&mut tcp, &mut remote).await;
                    } else if head[1] == 3 {
                        if !allow_udp {
                            let _ = tcp.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                            return;
                        }
                        let relay = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                        let raddr = relay.local_addr().unwrap();
                        let IpAddr::V4(v4) = raddr.ip() else { return };
                        let mut rep = vec![5, 0, 0, 1];
                        rep.extend_from_slice(&v4.octets());
                        rep.extend_from_slice(&raddr.port().to_be_bytes());
                        if tcp.write_all(&rep).await.is_err() {
                            return;
                        }
                        let upstream = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                        let client_addr: Arc<Mutex<Option<(SocketAddr, String, u16)>>> =
                            Arc::new(Mutex::new(None));
                        let r1 = relay.clone();
                        let u1 = upstream.clone();
                        let c1 = client_addr.clone();
                        let t1 = tokio::spawn(async move {
                            let mut buf = vec![0u8; 65535];
                            while let Ok((n, from)) = r1.recv_from(&mut buf).await {
                                if n < 10 || buf[2] != 0 {
                                    continue;
                                }
                                let (host, port, off) = match buf[3] {
                                    1 => (
                                        Ipv4Addr::new(buf[4], buf[5], buf[6], buf[7]).to_string(),
                                        u16::from_be_bytes([buf[8], buf[9]]),
                                        10,
                                    ),
                                    3 => {
                                        let l = buf[4] as usize;
                                        (
                                            String::from_utf8_lossy(&buf[5..5 + l]).to_string(),
                                            u16::from_be_bytes([buf[5 + l], buf[6 + l]]),
                                            7 + l,
                                        )
                                    }
                                    _ => continue,
                                };
                                *c1.lock().unwrap() = Some((from, host.clone(), port));
                                let _ = u1.send_to(&buf[off..n], (host.as_str(), port)).await;
                            }
                        });
                        let r2 = relay;
                        let u2 = upstream;
                        let c2 = client_addr;
                        let t2 = tokio::spawn(async move {
                            let mut buf = vec![0u8; 65535];
                            while let Ok((n, _src)) = u2.recv_from(&mut buf).await {
                                let target = { c2.lock().unwrap().clone() };
                                if let Some((cli, host, port)) = target {
                                    if let Ok(pkt) = encode_socks5_udp_packet(&host, port, &buf[..n]) {
                                        let _ = r2.send_to(&pkt, cli).await;
                                    }
                                }
                            }
                        });
                        let mut dummy = [0u8; 8];
                        while let Ok(n) = tcp.read(&mut dummy).await {
                            if n == 0 {
                                break;
                            }
                        }
                        t1.abort();
                        t2.abort();
                    }
                });
            }
        });
        addr
    }

    fn hy2_hop(addr: SocketAddr, password: &str, cfg: Hy2Config) -> ProxyHop {
        ProxyHop {
            kind: connector::ProxyKind::Hy2,
            host: addr.ip().to_string(),
            port: addr.port(),
            username: String::new(),
            password: password.to_owned(),
            hy2: Some(cfg),
        }
    }

    async fn socks5_tunnel_echo(tunnel_addr: SocketAddr, target: SocketAddr, msg: &[u8]) -> Vec<u8> {
        let mut s = TcpStream::connect(tunnel_addr).await.unwrap();
        s.write_all(&[5, 1, 0]).await.unwrap();
        let mut g = [0u8; 2];
        s.read_exact(&mut g).await.unwrap();
        assert_eq!(g, [5, 0]);
        let IpAddr::V4(v4) = target.ip() else { unreachable!() };
        let mut req = vec![5, 1, 0, 1];
        req.extend_from_slice(&v4.octets());
        req.extend_from_slice(&target.port().to_be_bytes());
        s.write_all(&req).await.unwrap();
        let mut rep = [0u8; 10];
        s.read_exact(&mut rep).await.unwrap();
        assert_eq!(rep[1], 0);
        s.write_all(msg).await.unwrap();
        let mut out = vec![0u8; msg.len()];
        s.read_exact(&mut out).await.unwrap();
        out
    }

    #[test]
    fn huffman_decodes_rfc7541_bytes() {
        // '233' in RFC 7541 Huffman is 0x13 0x2c 0xff
        let decoded = huffman_decode(&[0x13, 0x2c, 0xff]).unwrap();
        assert_eq!(decoded, b"233");
    }

    #[tokio::test]
    async fn direct_hy2_tcp_and_local_socks5_tunnel_relay() {
        let echo = spawn_tcp_echo().await;
        let srv = spawn_hy2_server("hy2pass", "", true, true).await;
        let hop = hy2_hop(
            srv.addr,
            "hy2pass",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                ..Default::default()
            },
        );
        let tunnel = crate::proxy_chain::tunnel::Tunnel::bind_hy2(hop, None)
            .await
            .unwrap();
        let got = socks5_tunnel_echo(tunnel.addr(), echo, b"hello-hy2-huffman").await;
        assert_eq!(got, b"hello-hy2-huffman");
        tunnel.shutdown().await;
    }

    #[tokio::test]
    async fn hy2_wrong_password_returns_typed_auth_error() {
        let srv = spawn_hy2_server("right-secret", "", true, false).await;
        let hop = hy2_hop(
            srv.addr,
            "wrong-secret",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                ..Default::default()
            },
        );
        let err = Hy2Client::connect(&hop, None, HopRole::FirstHop, Duration::from_secs(4))
            .await
            .unwrap_err();
        assert_eq!(err.code, "system_proxy_auth_failed");
        assert_eq!(err.details.as_ref().map(|d| d.response_code), Some(404));
    }

    #[tokio::test]
    async fn hy2_salamander_obfs_and_wrong_password() {
        let echo = spawn_tcp_echo().await;
        let srv = spawn_hy2_server("pw", "sal-secret", false, false).await;
        let good_hop = hy2_hop(
            srv.addr,
            "pw",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                obfs: "salamander".into(),
                obfs_password: "sal-secret".into(),
                ..Default::default()
            },
        );
        let client = Hy2Client::connect(&good_hop, None, HopRole::Profile, Duration::from_secs(4))
            .await
            .unwrap();
        let mut stream = client
            .open_tcp(&Target::new(echo.ip().to_string(), echo.port()).unwrap(), Duration::from_secs(3))
            .await
            .unwrap();
        stream.write_all(b"salamander-ok").await.unwrap();
        let mut buf = [0u8; 13];
        stream.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"salamander-ok");

        let bad_hop = hy2_hop(
            srv.addr,
            "pw",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                obfs: "salamander".into(),
                obfs_password: "wrong-obfs".into(),
                ..Default::default()
            },
        );
        assert!(
            Hy2Client::connect(&bad_hop, None, HopRole::Profile, Duration::from_millis(600))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn hy2_pin_sha256_accepts_match_and_rejects_mismatch() {
        let srv = spawn_hy2_server("pw", "", false, false).await;
        let good = hy2_hop(
            srv.addr,
            "pw",
            Hy2Config {
                sni: "localhost".into(),
                pin_sha256: srv.cert_sha256.clone(),
                ..Default::default()
            },
        );
        assert!(
            Hy2Client::connect(&good, None, HopRole::Profile, Duration::from_secs(4))
                .await
                .is_ok()
        );
        let bad = hy2_hop(
            srv.addr,
            "pw",
            Hy2Config {
                sni: "localhost".into(),
                pin_sha256: "00".repeat(32),
                ..Default::default()
            },
        );
        let err = Hy2Client::connect(&bad, None, HopRole::Profile, Duration::from_secs(4))
            .await
            .unwrap_err();
        assert_eq!(err.code, "proxy_chain_profile_tls_failed");
    }

    #[tokio::test]
    async fn hy2_first_hop_to_socks5_second_hop() {
        let echo = spawn_tcp_echo().await;
        let hy2 = spawn_hy2_server("hop1pw", "", false, false).await;
        let socks = spawn_mock_socks5(false).await;

        let first = hy2_hop(
            hy2.addr,
            "hop1pw",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                ..Default::default()
            },
        );
        let target = Target::new(socks.ip().to_string(), socks.port()).unwrap();
        let tunnel = crate::proxy_chain::tunnel::Tunnel::bind(first, target)
            .await
            .unwrap();
        let got = socks5_tunnel_echo(tunnel.addr(), echo, b"hy2-to-socks5").await;
        assert_eq!(got, b"hy2-to-socks5");
        tunnel.shutdown().await;
    }

    #[tokio::test]
    async fn socks5_udp_first_hop_to_hy2_second_hop_and_rejection() {
        let echo = spawn_tcp_echo().await;
        let hy2 = spawn_hy2_server("hop2pw", "sal2", false, false).await;
        let socks_udp = spawn_mock_socks5(true).await;

        let first_ok = ProxyHop {
            kind: connector::ProxyKind::Socks5,
            host: socks_udp.ip().to_string(),
            port: socks_udp.port(),
            username: String::new(),
            password: String::new(),
            hy2: None,
        };
        let second = hy2_hop(
            hy2.addr,
            "hop2pw",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                obfs: "salamander".into(),
                obfs_password: "sal2".into(),
                ..Default::default()
            },
        );
        let tunnel = crate::proxy_chain::tunnel::Tunnel::bind_hy2(second.clone(), Some(first_ok))
            .await
            .unwrap();
        let got = socks5_tunnel_echo(tunnel.addr(), echo, b"socks5-udp-to-hy2").await;
        assert_eq!(got, b"socks5-udp-to-hy2");
        tunnel.shutdown().await;

        let socks_no_udp = spawn_mock_socks5(false).await;
        let first_no_udp = ProxyHop {
            kind: connector::ProxyKind::Socks5,
            host: socks_no_udp.ip().to_string(),
            port: socks_no_udp.port(),
            username: String::new(),
            password: String::new(),
            hy2: None,
        };
        let err = Hy2Client::connect(&second, Some(&first_no_udp), HopRole::Profile, Duration::from_secs(4))
            .await
            .unwrap_err();
        assert_eq!(err.code, "proxy_chain_first_hop_no_udp");
    }

    #[tokio::test]
    async fn hy2_udp_first_hop_to_hy2_second_hop_and_udp_disabled_error() {
        let echo = spawn_tcp_echo().await;
        let hy2_first = spawn_hy2_server("pw1", "", true, false).await;
        let hy2_second = spawn_hy2_server("pw2", "", false, false).await;

        let first = hy2_hop(
            hy2_first.addr,
            "pw1",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                ..Default::default()
            },
        );
        let second = hy2_hop(
            hy2_second.addr,
            "pw2",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                ..Default::default()
            },
        );
        let tunnel = crate::proxy_chain::tunnel::Tunnel::bind_hy2(second.clone(), Some(first))
            .await
            .unwrap();
        let got = socks5_tunnel_echo(tunnel.addr(), echo, b"hy2-to-hy2").await;
        assert_eq!(got, b"hy2-to-hy2");
        tunnel.shutdown().await;

        // Disabled UDP on Hop 1 must fail fast with proxy_chain_first_hop_no_udp
        let hy2_no_udp = spawn_hy2_server("pw-noudp", "", false, false).await;
        let first_no_udp = hy2_hop(
            hy2_no_udp.addr,
            "pw-noudp",
            Hy2Config {
                sni: "localhost".into(),
                insecure: true,
                ..Default::default()
            },
        );
        let err = Hy2Client::connect(&second, Some(&first_no_udp), HopRole::Profile, Duration::from_secs(4))
            .await
            .unwrap_err();
        assert_eq!(err.code, "proxy_chain_first_hop_no_udp");
    }

    #[tokio::test]
    async fn http_and_https_first_hop_to_hy2_rejected_cleanly() {
        let second = hy2_hop(
            "127.0.0.1:443".parse().unwrap(),
            "pw",
            Hy2Config {
                insecure: true,
                ..Default::default()
            },
        );
        for kind in [connector::ProxyKind::Http, connector::ProxyKind::Https] {
            let first = ProxyHop {
                kind,
                host: "127.0.0.1".into(),
                port: 8080,
                username: String::new(),
                password: String::new(),
                hy2: None,
            };
            let err = crate::proxy_chain::tunnel::Tunnel::bind_hy2(second.clone(), Some(first))
                .await
                .err()
                .expect("HTTP/HTTPS first hop must be rejected");
            assert_eq!(err.code, "proxy_chain_hy2_requires_udp_first_hop");
        }
    }

    #[tokio::test]
    async fn hy2_udp_stun_probe_succeeds() {
        let stun = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let stun_addr = stun.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 64];
            if let Ok((n, peer)) = stun.recv_from(&mut buf).await {
                if n >= 20 {
                    let mut resp = [0u8; 20];
                    resp[0..2].copy_from_slice(&0x0101u16.to_be_bytes());
                    resp[4..8].copy_from_slice(&buf[4..8]);
                    resp[8..20].copy_from_slice(&buf[8..20]);
                    let _ = stun.send_to(&resp, peer).await;
                }
            }
        });
        let srv = spawn_hy2_server("stunpw", "", true, false).await;
        let mut entry: ProxyEntry = serde_json::from_value(serde_json::json!({
            "id": "hy2-stun-test",
            "name": "hy2-stun",
            "kind": "hy2",
            "host": srv.addr.ip().to_string(),
            "port": srv.addr.port(),
            "username": "",
            "password": "stunpw",
            "provider_options": {
                "hy2_sni": "localhost",
                "hy2_insecure": "true"
            }
        }))
        .unwrap();
        entry.capabilities.udp = true;
        let ms = probe_udp_stun(&entry, stun_addr).await.unwrap();
        assert!(ms < 5000);
    }
}
