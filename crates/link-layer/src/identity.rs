use std::fmt;
use std::path::{Path, PathBuf};

use aws_lc_rs::signature::{KeyPair as _, ML_DSA_65_SIGNING, PqdsaKeyPair};
use core_ring::trust::PUBKEY_LEN;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair, KeyUsagePurpose,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct,
    DistinguishedName as TlsDistinguishedName, Error as TlsError, ServerConfig, SignatureScheme,
};

use crate::HostId;
use crate::link::resumption::SessionTickets;
use crate::trust::{SharedTrustStore, TrustStore};

const DEVICE_KEY_FILE: &str = "device.key";
/// What an ML-DSA-65 public key is preceded by in a certificate
/// (SubjectPublicKeyInfo, RFC 9881): the algorithm, and the key's length.
const ML_DSA_65_SPKI_PREFIX: [u8; 22] = [
    0x30, 0x82, 0x07, 0xb2, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03,
    0x12, 0x03, 0x82, 0x07, 0xa1, 0x00,
];
pub const QUIC_ALPN: &[u8] = b"amux/1";

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to generate a device key")]
    KeyGeneration,
    #[error("invalid ML-DSA-65 device key")]
    InvalidDeviceKey,
    #[error("invalid ML-DSA-65 device certificate")]
    InvalidDeviceCertificate,
    #[error("TLS config error: {0}")]
    TlsConfig(String),
    #[error("trust store lock is poisoned")]
    TrustStorePoisoned,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub host_id: HostId,
    private_key_pkcs8: Vec<u8>,
    pubkey: Vec<u8>,
    /// How the links this identity makes and accepts notice a silent peer.
    pub liveness: LinkLiveness,
}

/// How a QUIC link notices its peer went silent: it sends a keepalive
/// every `keep_alive` and closes after `idle_timeout` with nothing heard.
/// QUIC restarts the idle timer at the first keepalive after the last
/// packet received, so a dead link closes at most `keep_alive` plus
/// `idle_timeout` after the cut, and the shorter timeout of a link's two
/// ends wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkLiveness {
    pub keep_alive: std::time::Duration,
    pub idle_timeout: std::time::Duration,
}

#[cfg(test)]
mod liveness_tests {
    /// A desktop notices a silently dead link within forty seconds: its
    /// keepalive and idle timeout sum to that bound.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    #[test]
    fn a_desktop_notices_a_dead_link_within_forty_seconds() {
        let liveness = super::LinkLiveness::default();
        assert!(liveness.keep_alive + liveness.idle_timeout <= std::time::Duration::from_secs(40));
    }
}

impl Default for LinkLiveness {
    /// A link that died silently (a cut cable, a sleeping laptop, a
    /// firewall eating datagrams) is noticed only at the idle timeout, and
    /// until then its host's agents read live and current. Ten seconds of
    /// keepalive under a thirty-second timeout notices within forty seconds
    /// and costs a few packets a minute. A phone keeps a longer pair for
    /// its battery.
    fn default() -> Self {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let (keep_alive, idle_timeout) = (20, 60);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let (keep_alive, idle_timeout) = (10, 30);
        Self {
            keep_alive: std::time::Duration::from_secs(keep_alive),
            idle_timeout: std::time::Duration::from_secs(idle_timeout),
        }
    }
}

impl DeviceIdentity {
    pub fn public_key(&self) -> &[u8] {
        &self.pubkey
    }

    #[cfg(test)]
    pub(crate) fn for_test(host_id: HostId) -> Self {
        Self::generated(host_id).unwrap()
    }

    /// A fresh key for `host_id`, kept nowhere: an identity that lasts as
    /// long as the process holding it.
    pub fn generated(host_id: HostId) -> Result<Self, IdentityError> {
        Self::from_parts(host_id, generate_device_key()?)
    }

    /// A new device key for a host that is not there yet: the secret, as
    /// [`install_device_key`] takes it there, and the key it answers under.
    pub fn new_key() -> Result<(Vec<u8>, Vec<u8>), IdentityError> {
        let secret = generate_device_key()?;
        let public = parse_device_key(&secret)?;
        let public = public.public_key().as_ref().to_vec();
        Ok((secret, public))
    }

    fn from_parts(host_id: HostId, private_key_pkcs8: Vec<u8>) -> Result<Self, IdentityError> {
        let key_pair = parse_device_key(&private_key_pkcs8)?;
        Ok(Self {
            host_id,
            private_key_pkcs8,
            pubkey: key_pair.public_key().as_ref().to_vec(),
            liveness: LinkLiveness::default(),
        })
    }

    pub fn certificate_der(&self) -> Result<Vec<u8>, IdentityError> {
        let signing_key = KeyPair::from_pkcs8_der_and_sign_algo(
            &PrivatePkcs8KeyDer::from(self.private_key_pkcs8.as_slice()),
            &rcgen::PKCS_ML_DSA_65,
        )
        .map_err(|_| IdentityError::InvalidDeviceKey)?;

        let mut distinguished_name = DistinguishedName::new();
        distinguished_name.push(DnType::CommonName, format!("amux:{}", self.host_id));
        let mut params = CertificateParams::default();
        params.distinguished_name = distinguished_name;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        let cert = params
            .self_signed(&signing_key)
            .map_err(|_| IdentityError::InvalidDeviceCertificate)?;
        Ok(cert.der().as_ref().to_vec())
    }

    pub fn server_tls_config(
        &self,
        trust_store: SharedTrustStore,
    ) -> Result<ServerConfig, IdentityError> {
        let verifier = std::sync::Arc::new(PinnedClientCertVerifier::new(trust_store));
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.private_key_pkcs8.clone()));
        let config = ServerConfig::builder_with_provider(tls::links())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("the links provider speaks TLS 1.3")
            .with_client_cert_verifier(verifier)
            .with_single_cert(vec![CertificateDer::from(self.certificate_der()?)], key)
            .map_err(|error| IdentityError::TlsConfig(error.to_string()))?;
        Ok(config)
    }

    pub fn client_tls_config_for_peer(
        &self,
        trust_store: SharedTrustStore,
        peer: HostId,
    ) -> Result<ClientConfig, IdentityError> {
        self.client_tls_config(PinnedServerCertVerifier::new(peer, trust_store))
    }

    fn client_tls_config(
        &self,
        verifier: PinnedServerCertVerifier,
    ) -> Result<ClientConfig, IdentityError> {
        let verifier = std::sync::Arc::new(verifier);
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.private_key_pkcs8.clone()));
        let config = ClientConfig::builder_with_provider(tls::links())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("the links provider speaks TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_auth_cert(vec![CertificateDer::from(self.certificate_der()?)], key)
            .map_err(|error| IdentityError::TlsConfig(error.to_string()))?;
        Ok(config)
    }

    /// The configuration this host answers links with, issuing session
    /// tickets from `tickets`.
    pub fn quic_server_config(
        &self,
        trust_store: SharedTrustStore,
        tickets: &std::sync::Arc<SessionTickets>,
    ) -> Result<quinn::ServerConfig, IdentityError> {
        let tls = self.server_tls_config(trust_store.clone())?;
        quic_server_config_issuing(tls, tickets, Some(trust_store), self.liveness)
            .map_err(IdentityError::TlsConfig)
    }

    pub fn quic_client_config_for_peer(
        &self,
        trust_store: SharedTrustStore,
        peer: HostId,
    ) -> Result<quinn::ClientConfig, IdentityError> {
        self.quic_client_config_keeping(trust_store, peer, None)
    }

    /// The configuration to dial `peer` with, keeping the tickets the peer
    /// gives it in `tickets` (loaded into it now) when given, in memory
    /// otherwise.
    pub fn quic_client_config_keeping(
        &self,
        trust_store: SharedTrustStore,
        peer: HostId,
        tickets: Option<std::sync::Arc<crate::link::client_tickets::ClientTickets>>,
    ) -> Result<quinn::ClientConfig, IdentityError> {
        let mut tls = self.client_tls_config_for_peer(trust_store, peer)?;
        tls.alpn_protocols = vec![QUIC_ALPN.to_vec()];
        tls.resumption = match &tickets {
            Some(tickets) => rustls::client::Resumption::store(tickets.clone()),
            None => crate::link::resumption::client_resumption(),
        };
        // Only a launch's first flight (`QuicCarrier::first_flight`) writes
        // early data; other dials wait for the handshake as before.
        tls.enable_early_data = true;
        if let Some(tickets) = tickets {
            tickets.serve(&tls);
        }

        let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls)
            .map_err(|error| IdentityError::TlsConfig(error.to_string()))?;
        let mut config = quinn::ClientConfig::new(std::sync::Arc::new(crypto));
        config.transport_config(quic_transport_config(self.liveness));
        Ok(config)
    }
}

/// A QUIC server configuration from `tls` that issues session tickets from
/// `tickets` and accepts early data on it; where `pinning`
/// is given, only to a client presenting a certificate it pins
/// ([`PinnedSessions`](crate::link::resumption::PinnedSessions)). rustls allows
/// 0-RTT only while no stateless ticketer is set, so the store keeps
/// every ticket's session; quinn's address-validation tokens come from
/// the store's secret, so a restarted server still honours them.
pub(crate) fn quic_server_config_issuing(
    mut tls: ServerConfig,
    tickets: &std::sync::Arc<SessionTickets>,
    pinning: Option<SharedTrustStore>,
    liveness: LinkLiveness,
) -> Result<quinn::ServerConfig, String> {
    let hosts = pinning.is_some();
    tls.alpn_protocols = vec![QUIC_ALPN.to_vec()];
    tls.session_storage = match pinning {
        Some(trust) => std::sync::Arc::new(crate::link::resumption::PinnedSessions::new(
            tickets.clone(),
            trust,
        )),
        None => tickets.clone(),
    };
    // One for the next link. A host gives a spare, since a link spends its
    // ticket and brings none where it ends before its handshake does: two
    // hosts dialling each other at once keep one link and refuse the other.
    // The relay holds each ticket for a week for every host there is, and
    // refuses no such link.
    tls.send_tls13_tickets = if hosts { 2 } else { 1 };
    // QUIC allows nothing between none and unbounded.
    tls.max_early_data_size = u32::MAX;

    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls)
        .map_err(|error| error.to_string())?;
    let mut config = quinn::ServerConfig::new(std::sync::Arc::new(crypto), tickets.token_key());
    config.transport_config(quic_transport_config(liveness));
    config.migration(true);
    crate::link::validation::issue_tokens(&mut config);
    Ok(config)
}

/// How much of one stream may be on its way at once, which is the most it
/// carries in a round trip: a gigabit a second over 60 ms. How much is on
/// its way is the congestion control's to say, not this limit's.
const STREAM_WINDOW: u32 = 8 * 1024 * 1024;

/// The round trip a link assumes until it measures one, which says how soon
/// a lost opening packet is sent again: after three of these. Chromium's
/// QUIC assumes as much. RFC 9002's 333 ms has every such loss wait a second.
const INITIAL_RTT: std::time::Duration = std::time::Duration::from_millis(100);

pub(crate) fn quic_transport_config(
    liveness: LinkLiveness,
) -> std::sync::Arc<quinn::TransportConfig> {
    // A launch's first flight is every host's inventory and the fleet's
    // session openings at once; through a relay they all ride one fresh
    // connection. The ten-packet initial window of RFC 9002 holds about a
    // third of that, so the rest waited a round trip per doubling. Thirty-
    // two packets is what Chromium's QUIC starts with.
    let congestion = crate::link::congestion::CopaConfig {
        initial_window: 32 * 1200,
    };
    let mut transport = quic_transport_base();
    transport
        .keep_alive_interval(Some(liveness.keep_alive))
        .max_idle_timeout(Some(
            liveness
                .idle_timeout
                .try_into()
                .expect("QUIC idle timeout fits in a QUIC variable integer"),
        ))
        .max_concurrent_bidi_streams(64_u32.into())
        .max_concurrent_uni_streams(0_u32.into())
        .initial_rtt(INITIAL_RTT)
        .stream_receive_window(STREAM_WINDOW.into())
        .congestion_controller_factory(std::sync::Arc::new(congestion));
    std::sync::Arc::new(transport)
}

/// What every QUIC connection's transport starts from. Every datagram is
/// [`MAX_DATAGRAM`](crate::link::socket::MAX_DATAGRAM) bytes on every path,
/// so a path switch never needs a new MTU search: discovery is off and the
/// MTU is set here rather than left to quinn's defaults, which turn
/// discovery off only while the socket says it may fragment.
pub(crate) fn quic_transport_base() -> quinn::TransportConfig {
    let mtu = u16::try_from(crate::link::socket::MAX_DATAGRAM).expect("the datagram size fits");
    let mut transport = quinn::TransportConfig::default();
    transport
        .mtu_discovery_config(None)
        .initial_mtu(mtu)
        .min_mtu(mtu);
    transport
}

/// Every QUIC endpoint's config. None offers to grease the fixed bit: the
/// link socket tells its own datagrams from QUIC by that bit, and a peer
/// clears it only when offered.
///
/// Connection ids are eight random bytes. quinn's own are three behind a
/// hash of them, and it hands a new client one it does not check against
/// those in use: at a thousand links about one new client in three thousand
/// was given another link's, its handshake went to that link and it timed
/// out (quinn-rs/quinn#3033).
pub fn quic_endpoint_config() -> quinn::EndpointConfig {
    let mut config = quinn::EndpointConfig::default();
    config.grease_quic_bit(false);
    config.cid_generator(|| Box::new(RandomConnectionIds));
    config
}

/// See [`quic_endpoint_config`].
struct RandomConnectionIds;

impl RandomConnectionIds {
    const LEN: usize = 8;
}

impl quinn::ConnectionIdGenerator for RandomConnectionIds {
    fn generate_cid(&mut self) -> quinn::ConnectionId {
        let mut id = [0; Self::LEN];
        aws_lc_rs::rand::fill(&mut id).expect("the system's randomness");
        quinn::ConnectionId::new(&id)
    }

    fn cid_len(&self) -> usize {
        Self::LEN
    }

    fn cid_lifetime(&self) -> Option<std::time::Duration> {
        None
    }
}

pub fn host_id_for_certificate(
    trust_store: &TrustStore,
    cert: &CertificateDer<'_>,
) -> Result<Option<HostId>, IdentityError> {
    let pubkey = device_key_from_certificate(cert)?;
    Ok(trust_store.host_id_for_pubkey(&pubkey))
}

fn refuse_certificate(reason: impl fmt::Display) {
    tracing::warn!(reason = %reason, "a peer's certificate was refused");
}

fn refuse_certificate_of(host_id: HostId, reason: impl fmt::Display) {
    tracing::warn!(host_id = %host_id, reason = %reason, "a peer's certificate was refused");
}

#[derive(Clone)]
struct PinnedClientCertVerifier {
    trust_store: SharedTrustStore,
    supported_algs: WebPkiSupportedAlgorithms,
}

impl PinnedClientCertVerifier {
    fn new(trust_store: SharedTrustStore) -> Self {
        Self {
            trust_store,
            supported_algs: tls::links().signature_verification_algorithms,
        }
    }
}

impl fmt::Debug for PinnedClientCertVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedClientCertVerifier")
            .finish_non_exhaustive()
    }
}

impl ClientCertVerifier for PinnedClientCertVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[TlsDistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        let pubkey = device_key_from_certificate(end_entity).map_err(|_| {
            refuse_certificate("client certificate pubkey decode failed");
            TlsError::InvalidCertificate(CertificateError::BadEncoding)
        })?;
        let trust_store = self
            .trust_store
            .read()
            .map_err(|_| TlsError::General("trust store lock is poisoned".to_string()))?;
        if trust_store.host_id_for_pubkey(&pubkey).is_some() {
            Ok(ClientCertVerified::assertion())
        } else {
            // Revoked, not an unknown issuer: only a host that trusts this
            // one presents its certificate here, so the refusal tells it
            // this host no longer trusts it. The dialler reads the
            // certificate_revoked alert closing its handshake as that, on
            // any route, which is how a host revoked while its link was
            // down learns it.
            refuse_certificate("client certificate pubkey is not trusted");
            Err(TlsError::InvalidCertificate(CertificateError::Revoked))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.supported_algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.supported_algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.supported_algs.supported_schemes()
    }
}

#[derive(Clone)]
struct PinnedServerCertVerifier {
    expected_host_id: HostId,
    /// The trust store, read as of the handshake.
    trust_store: SharedTrustStore,
    supported_algs: WebPkiSupportedAlgorithms,
}

impl PinnedServerCertVerifier {
    fn new(expected_host_id: HostId, trust_store: SharedTrustStore) -> Self {
        Self {
            expected_host_id,
            trust_store,
            supported_algs: tls::links().signature_verification_algorithms,
        }
    }
}

impl fmt::Debug for PinnedServerCertVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedServerCertVerifier")
            .field("expected_host_id", &self.expected_host_id)
            .finish_non_exhaustive()
    }
}

impl ServerCertVerifier for PinnedServerCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let pubkey = device_key_from_certificate(end_entity).map_err(|_| {
            refuse_certificate_of(
                self.expected_host_id,
                "server certificate pubkey decode failed",
            );
            TlsError::InvalidCertificate(CertificateError::BadEncoding)
        })?;
        let expected = self
            .trust_store
            .read()
            .map_err(|_| TlsError::General("trust store lock is poisoned".to_string()))?
            .pubkey_for_host(self.expected_host_id)
            .map(<[u8]>::to_vec);
        match expected {
            Some(expected) if expected == pubkey => Ok(ServerCertVerified::assertion()),
            Some(_) => {
                refuse_certificate_of(
                    self.expected_host_id,
                    "server certificate pubkey does not match trust store",
                );
                Err(TlsError::InvalidCertificate(CertificateError::BadSignature))
            }
            None => {
                refuse_certificate_of(
                    self.expected_host_id,
                    "server certificate host is not trusted",
                );
                Err(TlsError::InvalidCertificate(
                    CertificateError::UnknownIssuer,
                ))
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.supported_algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.supported_algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.supported_algs.supported_schemes()
    }
}

/// The profile's identity: its host id, which is the profile's own id and
/// public, and the device key kept in its directory, the identity's
/// secret, made on first use. A new key takes none of the tickets the last
/// one left: a link resumed with one checks no certificate, so a peer that
/// pins the old key would go on linking to this host under the new one.
pub fn load_or_create_device_identity_in(
    data_dir: &Path,
    host_id: HostId,
) -> Result<DeviceIdentity, IdentityError> {
    ensure_data_dir(data_dir)?;
    let key_path = device_key_path(data_dir);
    if !key_path.try_exists()? {
        for tickets in [
            crate::link::resumption::TICKETS_DIR,
            crate::link::client_tickets::CLIENT_TICKETS_DIR,
        ] {
            match std::fs::remove_dir_all(data_dir.join(tickets)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
    }
    let private_key_pkcs8 = load_or_create_device_key(&key_path)?;
    DeviceIdentity::from_parts(host_id, private_key_pkcs8)
}

/// Keeps `secret` as the device key in `data_dir`, unless there is one.
pub fn install_device_key(data_dir: &Path, secret: &[u8]) -> Result<(), IdentityError> {
    parse_device_key(secret)?;
    ensure_data_dir(data_dir)?;
    match create_private_file(&device_key_path(data_dir), secret) {
        Err(IdentityError::Io(error)) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Ok(())
        }
        done => done,
    }
}

fn load_or_create_device_key(path: &Path) -> Result<Vec<u8>, IdentityError> {
    match load_device_key(path) {
        Ok(device_key) => Ok(device_key),
        Err(IdentityError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            let device_key = generate_device_key()?;
            match create_private_file(path, &device_key) {
                Ok(()) => Ok(device_key),
                Err(IdentityError::Io(error))
                    if error.kind() == std::io::ErrorKind::AlreadyExists =>
                {
                    load_device_key(path)
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn load_device_key(path: &Path) -> Result<Vec<u8>, IdentityError> {
    ensure_private_file_mode(path)?;
    // Patient: of two first runs, the one that lost the creation reads the
    // key the other just put in place, which on Windows stays open in its
    // writer, shared with nobody, for a moment more.
    let private_key_pkcs8 = os::fs::read_patiently(path)?;
    parse_device_key(&private_key_pkcs8)?;
    Ok(private_key_pkcs8)
}

fn generate_device_key() -> Result<Vec<u8>, IdentityError> {
    PqdsaKeyPair::generate(&ML_DSA_65_SIGNING)
        .and_then(|pair| pair.to_pkcs8v1())
        .map(|pkcs8| pkcs8.as_ref().to_vec())
        .map_err(|_| IdentityError::KeyGeneration)
}

fn parse_device_key(pkcs8: &[u8]) -> Result<PqdsaKeyPair, IdentityError> {
    PqdsaKeyPair::from_pkcs8(&ML_DSA_65_SIGNING, pkcs8).map_err(|_| IdentityError::InvalidDeviceKey)
}

/// The public key a device's certificate holds, which is what a peer pins.
pub fn device_key_from_certificate(cert: &CertificateDer<'_>) -> Result<Vec<u8>, IdentityError> {
    let parsed =
        ParsedCertificate::try_from(cert).map_err(|_| IdentityError::InvalidDeviceCertificate)?;
    parsed
        .subject_public_key_info()
        .as_ref()
        .strip_prefix(&ML_DSA_65_SPKI_PREFIX)
        .filter(|key| key.len() == PUBKEY_LEN)
        .map(<[u8]>::to_vec)
        .ok_or(IdentityError::InvalidDeviceCertificate)
}

/// Writes a secret that is never replaced, only this user's: a crash leaves
/// all of it or none, and of two writers one wins and the other sees
/// `AlreadyExists`.
pub(crate) fn create_private_file(path: &Path, bytes: &[u8]) -> Result<(), IdentityError> {
    if let Some(parent) = path.parent() {
        ensure_data_dir(parent)?;
    }
    Ok(os::fs::create_new_durably(path, bytes)?)
}

/// Replaces a secret, only this user's, all at once and on the drive.
pub fn atomic_replace_private(path: &Path, bytes: &[u8]) -> Result<(), IdentityError> {
    if let Some(parent) = path.parent() {
        ensure_data_dir(parent)?;
    }
    Ok(os::fs::write_durably(path, bytes)?)
}

/// The folder a secret is kept in, made only this user's, whatever it was
/// left as: each load makes it, and the key ([`ensure_private_file_mode`]),
/// this user's alone again.
fn ensure_data_dir(path: &Path) -> Result<(), IdentityError> {
    Ok(os::fs::create_private_dir(path)?)
}

pub(crate) fn ensure_private_file_mode(path: &Path) -> Result<(), IdentityError> {
    Ok(os::fs::make_private(path)?)
}

pub fn device_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DEVICE_KEY_FILE)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    use core_ring::trust::TrustError;
    use rustls::pki_types::{CertificateDer, UnixTime};
    use tempfile::TempDir;

    use super::*;
    use crate::trust::{Reachability, TrustEntry};

    fn temp_data_dir() -> TempDir {
        tempfile::tempdir().unwrap()
    }

    fn trust_store_with_pubkey(host_id: HostId, pubkey: &[u8]) -> TrustStore {
        let mut store = TrustStore::default();
        store.insert_for_test(
            host_id,
            TrustEntry {
                pubkey: pubkey.to_vec(),
                name: "peer".to_string(),
                push_key: None,
                on_account: true,
                direct: Vec::new(),
                ssh: None,
                signed_in: None,
                platform: wire::Platform::Unspecified,
                listed: Vec::new(),
                paired_at_ms: 0,
                last_seen_ms: None,
                introduced_by: None,
                seen: true,
                role: Default::default(),
            },
        );
        store
    }

    /// The identity of a profile whose directory is `data_dir`, under an id
    /// derived from the directory: the same on every load, another for every
    /// other directory.
    fn identity_in(data_dir: &Path) -> Result<DeviceIdentity, IdentityError> {
        let host = HostId::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            data_dir.to_string_lossy().as_bytes(),
        );
        load_or_create_device_identity_in(data_dir, host)
    }

    #[test]
    fn device_identity_is_created_and_reused() {
        let dir = temp_data_dir();

        let first = identity_in(dir.path()).unwrap();
        let second = identity_in(dir.path()).unwrap();

        assert_eq!(first.host_id, second.host_id);
        assert_eq!(first.public_key(), second.public_key());
        assert_eq!(first.private_key_pkcs8, second.private_key_pkcs8);
        assert_eq!(first.public_key().len(), PUBKEY_LEN);

        let is_private = os::testing::is_private;
        assert!(is_private(dir.path()).unwrap());
        assert!(is_private(&device_key_path(dir.path())).unwrap());
    }

    #[test]
    fn pinned_client_cert_verifier_accepts_only_trusted_device_pubkeys() {
        let trusted_dir = temp_data_dir();
        let untrusted_dir = temp_data_dir();
        let trusted = identity_in(trusted_dir.path()).unwrap();
        let untrusted = identity_in(untrusted_dir.path()).unwrap();
        let trust_store = trust_store_with_pubkey(trusted.host_id, trusted.public_key());
        let verifier = PinnedClientCertVerifier::new(Arc::new(std::sync::RwLock::new(trust_store)));
        let now = UnixTime::since_unix_epoch(Duration::from_secs(1_700_000_000));

        let trusted_cert = CertificateDer::from(trusted.certificate_der().unwrap());
        verifier
            .verify_client_cert(&trusted_cert, &[], now)
            .unwrap();

        let untrusted_cert = CertificateDer::from(untrusted.certificate_der().unwrap());
        assert!(
            verifier
                .verify_client_cert(&untrusted_cert, &[], now)
                .is_err()
        );
    }

    #[test]
    fn pinned_client_cert_verifier_reads_live_trust_store_updates() {
        let peer_dir = temp_data_dir();
        let peer = identity_in(peer_dir.path()).unwrap();
        let trust_store = Arc::new(std::sync::RwLock::new(TrustStore::default()));
        let verifier = PinnedClientCertVerifier::new(trust_store.clone());
        let now = UnixTime::since_unix_epoch(Duration::from_secs(1_700_000_000));
        let cert = CertificateDer::from(peer.certificate_der().unwrap());

        assert!(verifier.verify_client_cert(&cert, &[], now).is_err());

        trust_store
            .write()
            .unwrap()
            .upsert_paired_peer(
                peer.host_id,
                peer.public_key().to_vec(),
                "peer".to_string(),
                Reachability::Cloud,
            )
            .unwrap();

        verifier.verify_client_cert(&cert, &[], now).unwrap();

        assert_eq!(
            trust_store
                .write()
                .unwrap()
                .remove(peer.host_id)
                .unwrap()
                .pubkey,
            peer.public_key()
        );
        assert!(
            verifier.verify_client_cert(&cert, &[], now).is_err(),
            "revoked peer certificate must not be accepted from a stale cache"
        );
    }

    #[test]
    fn pinned_server_cert_verifier_reads_live_trust_store_updates() {
        let peer_dir = temp_data_dir();
        let peer = identity_in(peer_dir.path()).unwrap();
        let rotated_peer = DeviceIdentity::for_test(peer.host_id);
        let trust_store = Arc::new(std::sync::RwLock::new(TrustStore::default()));
        let verifier = PinnedServerCertVerifier::new(peer.host_id, trust_store.clone());
        let now = UnixTime::since_unix_epoch(Duration::from_secs(1_700_000_000));
        let server_name = ServerName::try_from("peer.amux.invalid").unwrap();
        let peer_cert = CertificateDer::from(peer.certificate_der().unwrap());
        let rotated_cert = CertificateDer::from(rotated_peer.certificate_der().unwrap());
        let pair = |identity: &DeviceIdentity| {
            trust_store.write().unwrap().upsert_paired_peer(
                peer.host_id,
                identity.public_key().to_vec(),
                "peer".to_string(),
                Reachability::Cloud,
            )
        };

        assert!(
            verifier
                .verify_server_cert(&peer_cert, &[], &server_name, &[], now)
                .is_err()
        );

        pair(&peer).unwrap();
        verifier
            .verify_server_cert(&peer_cert, &[], &server_name, &[], now)
            .unwrap();

        // Another key for the paired host is refused; the pinned one stays.
        assert!(matches!(
            pair(&rotated_peer),
            Err(TrustError::PairedUnderAnotherKey { .. })
        ));
        verifier
            .verify_server_cert(&peer_cert, &[], &server_name, &[], now)
            .unwrap();
        assert!(
            verifier
                .verify_server_cert(&rotated_cert, &[], &server_name, &[], now)
                .is_err()
        );

        // Unpaired and paired again, only the new key is trusted.
        trust_store.write().unwrap().remove(peer.host_id).unwrap();
        pair(&rotated_peer).unwrap();
        assert!(
            verifier
                .verify_server_cert(&peer_cert, &[], &server_name, &[], now)
                .is_err()
        );
        verifier
            .verify_server_cert(&rotated_cert, &[], &server_name, &[], now)
            .unwrap();
    }

    #[test]
    fn concurrent_first_run_uses_one_persisted_identity() {
        let dir = temp_data_dir();
        let data_dir = Arc::new(dir.path().to_path_buf());
        let barrier = Arc::new(Barrier::new(8));
        let handles = (0..8)
            .map(|_| {
                let data_dir = data_dir.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    identity_in(&data_dir).unwrap()
                })
            })
            .collect::<Vec<_>>();

        let identities = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>();
        let first = identities.first().unwrap();
        assert!(
            identities
                .iter()
                .all(|identity| identity.host_id == first.host_id
                    && identity.public_key() == first.public_key())
        );

        let reloaded = identity_in(&data_dir).unwrap();
        assert_eq!(reloaded.host_id, first.host_id);
        assert_eq!(reloaded.public_key(), first.public_key());
    }

    #[test]
    fn loading_the_identity_makes_its_directory_and_key_private_again() {
        use os::testing::is_private;
        use os::testing::private::open_to_others;
        let dir = temp_data_dir();
        identity_in(dir.path()).unwrap();
        open_to_others(dir.path()).unwrap();
        open_to_others(&device_key_path(dir.path())).unwrap();
        assert!(!is_private(dir.path()).unwrap());

        identity_in(dir.path()).unwrap();
        assert!(is_private(dir.path()).unwrap());
        assert!(is_private(&device_key_path(dir.path())).unwrap());
    }
}
