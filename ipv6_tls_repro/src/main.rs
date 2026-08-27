use http::Uri;
use rcgen::{CertificateParams, KeyPair, SanType};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::DigitallySignedStruct;
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint, Identity, Server, ServerTlsConfig};

#[derive(Debug)]
struct CustomAllowAllVerifier;

impl ServerCertVerifier for CustomAllowAllVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::ring::default_provider().install_default();

    println!("==================================================");
    println!("Step 1: Testing Channel / Endpoint / ClientTlsConfig initialization");
    println!("==================================================");

    let uri = "https://[::1]:50051".parse::<Uri>().unwrap();
    println!("URI: {uri}");
    println!("URI host(): {:?}", uri.host());

    println!("\nAttempting Channel::from_shared(\"https://[::1]:50051\")...");
    match Channel::from_shared("https://[::1]:50051".to_string()) {
        Ok(_) => println!("Channel::from_shared SUCCESS"),
        Err(e) => println!("Channel::from_shared FAILED: {e:?}"),
    }

    println!("\nAttempting Endpoint::from_static(\"http://[::1]:50051\").tls_config(ClientTlsConfig::new())...");
    match Endpoint::from_static("http://[::1]:50051").tls_config(ClientTlsConfig::new()) {
        Ok(_) => println!("Endpoint::tls_config SUCCESS"),
        Err(e) => println!("Endpoint::tls_config FAILED: {e:?}"),
    }

    println!("\n==================================================");
    println!("Step 2: Testing standard TLS gRPC Client-Server on IPv6");
    println!("==================================================");

    let mut params = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    params
        .subject_alt_names
        .push(SanType::IpAddress(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    let key_pair = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key_pair).unwrap();
    let cert_pem = cert.pem();
    let key_pem = key_pair.serialize_pem();

    let server_identity = Identity::from_pem(cert_pem.as_bytes(), key_pem.as_bytes());
    let server_tls = ServerTlsConfig::new().identity(server_identity);

    let server_addr: SocketAddr = "[::1]:50059".parse().unwrap();
    println!("Starting TLS gRPC server on {server_addr}...");

    let server_handle = tokio::spawn(async move {
        let (_health_reporter, health_service) = tonic_health::server::health_reporter();

        let _ = Server::builder()
            .tls_config(server_tls)
            .unwrap()
            .add_service(health_service)
            .serve(server_addr)
            .await;
    });

    tokio::time::sleep(Duration::from_millis(200)).await;

    let target_url = format!("https://[::1]:50059");
    println!("Connecting client to {target_url} with server CA...");

    let client_ca = Certificate::from_pem(cert_pem.as_bytes());
    let client_tls = ClientTlsConfig::new().ca_certificate(client_ca);

    let endpoint_res = Endpoint::from_shared(target_url);
    match endpoint_res {
        Ok(endpoint) => {
            match endpoint.tls_config(client_tls) {
                Ok(ep) => {
                    match ep.connect().await {
                        Ok(channel) => {
                            println!("Client connected successfully over IPv6 TLS!");
                            let mut health_client = tonic_health::pb::health_client::HealthClient::new(channel);
                            let req = tonic_health::pb::HealthCheckRequest {
                                service: "".to_string(),
                            };
                            match health_client.check(req).await {
                                Ok(resp) => println!("Health check response: {:?}", resp.into_inner()),
                                Err(status) => println!("Health check RPC failed: {status:?}"),
                            }
                        }
                        Err(err) => {
                            println!("Client connect FAILED: {err:?}");
                        }
                    }
                }
                Err(err) => {
                    println!("Client endpoint.tls_config FAILED: {err:?}");
                }
            }
        }
        Err(err) => {
            println!("Endpoint::from_shared FAILED before connecting: {err:?}");
        }
    }

    println!("\n==================================================");
    println!("Step 3: Testing custom ServerCertVerifier on IPv6");
    println!("==================================================");

    let custom_verifier = Arc::new(CustomAllowAllVerifier);
    let target_url_custom = format!("https://[::1]:50059");
    println!("Connecting client to {target_url_custom} with custom ServerCertVerifier...");

    match Endpoint::from_shared(target_url_custom) {
        Ok(endpoint) => {
            match endpoint.tls_config_with_verifier(ClientTlsConfig::new(), custom_verifier) {
                Ok(ep) => {
                    match ep.connect().await {
                        Ok(channel) => {
                            println!("Client connected successfully with custom verifier over IPv6 TLS!");
                            let mut health_client = tonic_health::pb::health_client::HealthClient::new(channel);
                            let req = tonic_health::pb::HealthCheckRequest {
                                service: "".to_string(),
                            };
                            match health_client.check(req).await {
                                Ok(resp) => println!("Health check response: {:?}", resp.into_inner()),
                                Err(status) => println!("Health check RPC failed: {status:?}"),
                            }
                        }
                        Err(err) => println!("Client connect FAILED with custom verifier: {err:?}"),
                    }
                }
                Err(err) => println!("Client endpoint.tls_config_with_verifier FAILED: {err:?}"),
            }
        }
        Err(err) => println!("Endpoint::from_shared FAILED before connecting: {err:?}"),
    }

    server_handle.abort();
}
