# PR #2423 Validation Report: IPv6 TLS Endpoint Support

- **Pull Request**: [grpc/grpc-rust#2423](https://github.com/grpc/grpc-rust/pull/2423)
- **Issue**: [grpc/grpc-rust#2422](https://github.com/grpc/grpc-rust/issues/2422)

---

## How to Reproduce and Verify

This testbed branch contains a standalone reproduction crate in [`ipv6_tls_repro`](file:///usr/local/google/home/nathanielford/repos/grpc/testbed/grpc-rust-testbed/ipv6_tls_repro).

### Reproduction Steps

1. **Test on Unpatched Tonic (Mainline / Base)**:
   - Ensure the local `tonic` dependency points to unpatched code (e.g. `refactor/pick-first-state-machine` or `main`).
   - Run the reproduction test:
     ```bash
     cargo run --manifest-path ipv6_tls_repro/Cargo.toml
     ```
   - **Result**: Fails during TLS client configuration:
     ```
     Client endpoint.tls_config FAILED: tonic::transport::Error(Transport, InvalidDnsNameError)
     ```

2. **Test on Patched Tonic (PR #2423 branch `pr-2423`)**:
   - Switch the `tonic` repository to `pr-2423`:
     ```bash
     git checkout pr-2423
     ```
   - Run the reproduction test:
     ```bash
     cargo run --manifest-path ipv6_tls_repro/Cargo.toml
     ```
   - **Result**: Successfully establishes TLS over IPv6 and completes gRPC health check:
     ```
     Client connected successfully over IPv6 TLS!
     Health check response: HealthCheckResponse { status: Serving }
     ```

---

## Root Cause Analysis

When an IPv6 URI (such as `https://[::1]:50051`) is parsed into `http::Uri`, `Uri::host()` returns the literal IPv6 address enclosed in square brackets (`"[::1]"` per RFC 3986 §3.2.2).

In unpatched Tonic:
1. `ClientTlsConfig::into_tls_connector` defaults `domain` directly to `uri.host()`, passing `"[::1]"` to `TlsConnector::new`.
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

## Full Test Execution Logs

### 1. Unpatched Branch (`refactor/pick-first-state-machine` / base)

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
Step 2: Testing full TLS gRPC Client-Server on IPv6
==================================================
Starting TLS gRPC server on [::1]:50059...
Connecting client to https://[::1]:50059 with server CA...
Client endpoint.tls_config FAILED: tonic::transport::Error(Transport, InvalidDnsNameError)
```

### 2. Patched Branch (`pr-2423`)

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
Step 2: Testing full TLS gRPC Client-Server on IPv6
==================================================
Starting TLS gRPC server on [::1]:50059...
Connecting client to https://[::1]:50059 with server CA...
Client connected successfully over IPv6 TLS!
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

## Detailed Explanation of Mainline Architecture and Required Code Change

### What Changed in Mainline
In tonic 0.14.1 (the base version PR #2423 was authored against), `into_tls_connector` directly constructed `TlsConnector`.

In current mainline tonic (`grpc-rust-nford`), support was added for custom certificate verifiers via [`Endpoint::tls_config_with_verifier`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/endpoint.rs#L434). As part of that change:
1. [`into_tls_connector`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L162-L164) became a wrapper calling `self.build_tls_connector(uri, None)`.
2. [`into_tls_connector_with_verifier`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L166-L172) was introduced, calling `self.build_tls_connector(uri, Some(verifier))`.
3. The common logic was consolidated into [`build_tls_connector`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs#L174-L197).

### Why the Location of the Fix Matters
If the bracket-stripping fix is applied only to `into_tls_connector` as written in PR #2423:
- It causes a merge conflict with mainline.
- More importantly, it leaves `into_tls_connector_with_verifier` broken for IPv6 endpoints.

### Mainline Code Change
Placing the fix inside `build_tls_connector` fixes both default and custom verifier pathways.

Here is the exact code change for [`tonic/src/transport/channel/tls.rs`](file:///usr/local/google/home/nathanielford/repos/grpc/grpc-rust-nford/tonic/src/transport/channel/tls.rs):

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
