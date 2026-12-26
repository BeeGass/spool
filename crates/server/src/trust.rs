//! Whether the other side is the printer that the owner has set up.
//!
//! Nobody that a computer knows has signed the printer's certificate. So the service remembers the
//! certificate itself, and takes no other one. The printer also has to prove that it holds the key to it.

use std::fmt::Write as _;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{self, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
};
use sha2::{Digest, Sha256};
use x509_parser::prelude::{FromDer, X509Certificate};

use crate::store::Printer;

static CRYPTO: LazyLock<Arc<CryptoProvider>> =
    LazyLock::new(|| Arc::new(crypto::aws_lc_rs::default_provider()));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Right,
    /// Another serial number is in the certificate than the one that the owner typed.
    WrongSerial,
    /// It is not the certificate from First start.
    OtherCertificate,
}

/// Looks at the certificate of one connection.
#[derive(Debug)]
pub struct Check {
    serial: String,
    certificate: Option<String>,
    seen: Mutex<Option<(String, Verdict)>>,
}

impl Check {
    pub fn new(printer: &Printer) -> Arc<Self> {
        Arc::new(Self {
            serial: printer.serial.clone(),
            certificate: printer.certificate.clone(),
            seen: Mutex::new(None),
        })
    }

    /// The certificate that the other side has shown, and what is to be thought of it.
    pub fn seen(&self) -> Option<(String, Verdict)> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn judge(&self, certificate: &[u8], hash: &str) -> Verdict {
        match &self.certificate {
            Some(known) if known == hash => Verdict::Right,
            Some(_) => Verdict::OtherCertificate,
            None if serial_in(certificate).as_ref() == Some(&self.serial) => Verdict::Right,
            None => Verdict::WrongSerial,
        }
    }
}

impl ServerCertVerifier for Check {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let hash = hash(end_entity);
        let verdict = self.judge(end_entity, &hash);
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some((hash, verdict));
        match verdict {
            Verdict::Right => Ok(ServerCertVerified::assertion()),
            Verdict::WrongSerial | Verdict::OtherCertificate => {
                Err(CertificateError::ApplicationVerificationFailure.into())
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let key = key_of(cert).ok_or(CertificateError::BadEncoding)?;
        let (kind, key) = parts_of(&key).ok_or(CertificateError::BadEncoding)?;
        // This version of the protocol does not say which curve a signature is for, so the key decides.
        let works = CRYPTO
            .signature_verification_algorithms
            .mapping
            .iter()
            .filter(|(scheme, _)| *scheme == dss.scheme)
            .flat_map(|(_, algorithms)| *algorithms)
            .filter(|algorithm| algorithm.public_key_alg_id().as_ref() == kind)
            .any(|algorithm| {
                algorithm
                    .verify_signature(key, message, dss.signature())
                    .is_ok()
            });
        works
            .then(HandshakeSignatureValid::assertion)
            .ok_or_else(|| CertificateError::BadSignature.into())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let key = key_of(cert).ok_or(CertificateError::BadEncoding)?;
        let key = SubjectPublicKeyInfoDer::from(key);
        let known = &CRYPTO.signature_verification_algorithms;
        crypto::verify_tls13_signature_with_raw_key(message, &key, dss, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        CRYPTO.signature_verification_algorithms.supported_schemes()
    }
}

/// Encryption for a connection to the printer that `check` looks at.
pub fn client(check: Arc<Check>) -> ClientConfig {
    ClientConfig::builder_with_provider(Arc::clone(&CRYPTO))
        .with_safe_default_protocol_versions()
        .expect("the library knows both versions of the protocol")
        .dangerous()
        .with_custom_certificate_verifier(check)
        .with_no_client_auth()
}

/// Encryption for a server on the internet, whose certificate is signed by somebody that every browser
/// knows.
pub fn known_to_everybody() -> ClientConfig {
    let roots = webpki_roots::TLS_SERVER_ROOTS.to_vec();
    ClientConfig::builder_with_provider(Arc::clone(&CRYPTO))
        .with_safe_default_protocol_versions()
        .expect("the library knows both versions of the protocol")
        .with_root_certificates(RootCertStore { roots })
        .with_no_client_auth()
}

/// SHA-256 in hexadecimal digits.
pub fn hash(certificate: &[u8]) -> String {
    Sha256::digest(certificate)
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").expect("a String takes everything");
            text
        })
}

/// The printer writes its serial number into its certificate as its name.
fn serial_in(certificate: &[u8]) -> Option<String> {
    let (_, certificate) = X509Certificate::from_der(certificate).ok()?;
    let name = certificate.subject().iter_common_name().next()?;
    Some(name.as_str().ok()?.trim().to_owned())
}

/// The public key with its kind. Read here and not by the library for encryption, because that one takes
/// only certificates of the newest form, and the printer may well have an old one.
fn key_of(certificate: &[u8]) -> Option<Vec<u8>> {
    let (_, certificate) = X509Certificate::from_der(certificate).ok()?;
    Some(certificate.public_key().raw.to_vec())
}

/// The kind of a public key, and the key itself.
fn parts_of(key: &[u8]) -> Option<(&[u8], &[u8])> {
    const SEQUENCE: u8 = 0x30;
    const BITS: u8 = 0x03;
    let (whole, _) = unwrap(key, SEQUENCE)?;
    let (kind, rest) = unwrap(whole, SEQUENCE)?;
    let (bits, _) = unwrap(rest, BITS)?;
    // The first byte says how many bits at the end do not count. With keys it is always 0.
    Some((kind, bits.strip_prefix(&[0])?))
}

/// The content of an element of DER, and what follows it.
fn unwrap(bytes: &[u8], kind: u8) -> Option<(&[u8], &[u8])> {
    let (head, rest) = bytes.split_at_checked(2)?;
    if head[0] != kind {
        return None;
    }
    if head[1] < 0x80 {
        return rest.split_at_checked(usize::from(head[1]));
    }
    let (size, rest) = rest.split_at_checked(usize::from(head[1] & 0x7F))?;
    let size = size.iter().try_fold(0_usize, |size, byte| {
        Some(size.checked_mul(256)? + usize::from(*byte))
    })?;
    rest.split_at_checked(size)
}
