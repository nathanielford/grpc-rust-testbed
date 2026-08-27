# PR #2423 Validation Report: IPv6 TLS Endpoint Support

- **Pull Request**: [grpc/grpc-rust#2423](https://github.com/grpc/grpc-rust/pull/2423)
- **Issue**: [grpc/grpc-rust#2422](https://github.com/grpc/grpc-rust/issues/2422)

---

## How to Reproduce and Verify

This branch in [`testbed/grpc-rust-testbed`](file:///usr/local/google/home/nathanielford/repos/grpc/testbed/grpc-rust-testbed) contains a standalone reproduction crate in [`ipv6_tls_repro`](file:///usr/local/google/home/nathanielford/repos/grpc/testbed/grpc-rust-testbed/ipv6_tls_repro).

The fixture exercises three test cases against an IPv6 target (`https://[::1]:50059`):
1. **Endpoint and ClientTlsConfig Initialization**: URI parsing and default TLS connector generation.
2. **Standard TLS Client-Server**: Complete connection and gRPC RPC with standard CA verification.
3. **Custom ServerCertVerifier TLS Client-Server**: Complete connection and gRPC RPC using [`Endpoint::tls_config_with_verifier`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/endpoint.rs#L434-L450).

### Reproduction Steps

1. **Run against unpatched Tonic**:
   ```bash
   cargo run --manifest-path testbed/grpc-rust-testbed/ipv6_tls_repro/Cargo.toml
   ```
   **Observation**: Both Step 2 and Step 3 fail with `InvalidDnsNameError`.

2. **Apply the fix in `build_tls_connector` and re-run**:
   ```bash
   cargo run --manifest-path testbed/grpc-rust-testbed/ipv6_tls_repro/Cargo.toml
   ```
   **Observation**: All three steps succeed, and health check RPC responses are received over IPv6 TLS.

---

## Root Cause Analysis

When an IPv6 URI (such as `https://[::1]:50051`) is parsed into `http::Uri`, `Uri::host()` returns the literal IPv6 address enclosed in square brackets (`"[::1]"` per RFC 3986 §3.2.2).

In unpatched Tonic:
1. `ClientTlsConfig` defaults `domain` directly to `uri.host()`, passing `"[::1]"` to `TlsConnector::new`.
2. `TlsConnector::new` invokes `rustls_pki_types::ServerName::try_from(domain)`.
3. `ServerName::try_from("[::1]")` fails with `InvalidDnsNameError` because:
   - `std::net::IpAddr::from_str("[::1]")` rejects bracketed strings.
   - DNS name validation rejects square bracket and colon characters.

PR #2423 fixes this by stripping enclosing `[` and `]` characters from `uri.host()` before initializing `TlsConnector`:
```rust
let domain = match &self.domain {
    Some(domain) => domain,
    None => {
        let host = uri.host().ok_or_else(Error::new_invalid_uri)?;
        if host.starts_with('[') && host.ends_with(']') {
            &host[1..host.len() - 1]
        } else {
            host
        }
    }
};
```

---

## Reproduction and Validation Telemetry

### 1. Unpatched Mainline

```
==================================================
Step 1: Testing Channel / Endpoint / ClientTlsConfig initialization
==================================================
URI: https://[::1]:50051/
URI host(): Some("[::1]")

Attempting Channel::from_shared("https://[::1]:50051")...
Channel::from_shared SUCCESS

Attempting Endpoint::from_static("http://[::1]:50051").tls_config(ClientTlsConfig::new())...
Endpoint::tls_config FAILED: tonic::transport::Error(Transport, InvalidDnsNameError)

==================================================
Step 2: Testing standard TLS gRPC Client-Server on IPv6
==================================================
Starting TLS gRPC server on [::1]:50059...
Connecting client to https://[::1]:50059 with server CA...
Client endpoint.tls_config FAILED: tonic::transport::Error(Transport, InvalidDnsNameError)

==================================================
Step 3: Testing custom ServerCertVerifier on IPv6
==================================================
Connecting client to https://[::1]:50059 with custom ServerCertVerifier...
Client endpoint.tls_config_with_verifier FAILED: tonic::transport::Error(Transport, InvalidDnsNameError)
```

### 2. Patched Mainline (Fix in `build_tls_connector`)

```
==================================================
Step 1: Testing Channel / Endpoint / ClientTlsConfig initialization
==================================================
URI: https://[::1]:50051/
URI host(): Some("[::1]")

Attempting Channel::from_shared("https://[::1]:50051")...
Channel::from_shared SUCCESS

Attempting Endpoint::from_static("http://[::1]:50051").tls_config(ClientTlsConfig::new())...
Endpoint::tls_config SUCCESS

==================================================
Step 2: Testing standard TLS gRPC Client-Server on IPv6
==================================================
Starting TLS gRPC server on [::1]:50059...
Connecting client to https://[::1]:50059 with server CA...
Client connected successfully over IPv6 TLS!
Health check response: HealthCheckResponse { status: Serving }

==================================================
Step 3: Testing custom ServerCertVerifier on IPv6
==================================================
Connecting client to https://[::1]:50059 with custom ServerCertVerifier...
Client connected successfully with custom verifier over IPv6 TLS!
Health check response: HealthCheckResponse { status: Serving }
```

### 3. Unit Tests in PR #2423

`cargo test --package tonic --features tls-ring,tls-webpki-roots --lib -- channel::tls::tests`

```
running 4 tests
test transport::channel::tls::tests::test_into_tls_connector_with_ipv4 ... ok
test transport::channel::tls::tests::test_into_tls_connector_with_domain_name ... ok
test transport::channel::tls::tests::test_into_tls_connector_with_explicit_domain ... ok
test transport::channel::tls::tests::test_into_tls_connector_with_ipv6_ ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 72 filtered out; finished in 0.00s
```

---

## Detailed Analysis: Custom Verifier Architecture (`into_tls_connector_with_verifier`)

### Why Custom Verifiers Have the Same Failure Mode
In Tonic mainline, custom certificate verifiers are configured via [`Endpoint::tls_config_with_verifier`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/endpoint.rs#L434-L450), which delegates to [`ClientTlsConfig::into_tls_connector_with_verifier`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L166-L172).

Even when custom verification logic is supplied, `TlsConnector::new` still extracts and parses the target server name from `domain` using `ServerName::try_from(domain)`:
- This server name is required for SNI and for passing to `rustls::client::danger::ServerCertVerifier::verify_server_cert(..., server_name, ...)`.
- If `domain` contains `"[::1]"`, `ServerName::try_from("[::1]")` fails immediately during endpoint construction before any TLS handshake or verifier invocation occurs.

### Why the PR Diff Must Target `build_tls_connector`
PR #2423 was authored against Tonic 0.14.1, where `into_tls_connector` directly constructed `TlsConnector`. In current mainline:
1. [`into_tls_connector`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L162-L164) calls `self.build_tls_connector(uri, None)`.
2. [`into_tls_connector_with_verifier`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L166-L172) calls `self.build_tls_connector(uri, Some(verifier))`.
3. Both share [`build_tls_connector`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L174-L197).

If the fix is only applied inside `into_tls_connector`, `into_tls_connector_with_verifier` remains broken for IPv6 endpoints. Placing the fix in `build_tls_connector` secures both entry points.

### Code Diff for Mainline Tonic

```diff
diff --git a/tonic/src/transport/channel/tls.rs b/tonic/src/transport/channel/tls.rs
index e06f477..1e4a1a3 100644
--- a/tonic/src/transport/channel/tls.rs
+++ b/tonic/src/transport/channel/tls.rs
@@ -178,7 +178,14 @@ impl ClientTlsConfig {
     ) -> Result<TlsConnector, crate::BoxError> {
         let domain = match &self.domain {
             Some(domain) => domain,
-            None => uri.host().ok_or_else(Error::new_invalid_uri)?,
+            None => {
+                let host = uri.host().ok_or_else(Error::new_invalid_uri)?;
+                if host.starts_with('[') && host.ends_with(']') {
+                    &host[1..host.len() - 1]
+                } else {
+                    host
+                }
+            }
         };
         TlsConnector::new(
             self.certs,
```
