//! The certificate that the printer shows. Its serial number is the only name in it, and it is signed by
//! somebody whom no computer knows.

use std::io;
use std::sync::Arc;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::TlsAcceptor;

#[derive(Debug)]
pub struct Identity {
    certificate: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    pub fn new(serial: &str) -> io::Result<Self> {
        Self::signed(serial).map_err(io::Error::other)
    }

    fn signed(serial: &str) -> Result<Self, rcgen::Error> {
        let mut maker = CertificateParams::default();
        maker.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        maker
            .distinguished_name
            .push(DnType::CommonName, "A maker that nobody knows");
        let maker = Issuer::new(maker, KeyPair::generate()?);
        let mut printer = CertificateParams::default();
        printer.distinguished_name.push(DnType::CommonName, serial);
        let key = KeyPair::generate()?;
        let certificate = printer.signed_by(&key, &maker)?;
        Ok(Self {
            certificate: certificate.der().clone(),
            key: PrivatePkcs8KeyDer::from(key.serialize_der()),
        })
    }

    /// For one of the three ports. Each remembers its own encrypted connections, so that a client can come
    /// back to one.
    pub fn acceptor(&self, only_the_old_way: bool) -> io::Result<TlsAcceptor> {
        let versions: &[_] = if only_the_old_way {
            &[&rustls::version::TLS12]
        } else {
            &[&rustls::version::TLS13, &rustls::version::TLS12]
        };
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(versions)
            .and_then(|builder| {
                builder.with_no_client_auth().with_single_cert(
                    vec![self.certificate.clone()],
                    PrivateKeyDer::Pkcs8(self.key.clone_key()),
                )
            })
            .map_err(io::Error::other)?;
        Ok(TlsAcceptor::from(Arc::new(config)))
    }
}
