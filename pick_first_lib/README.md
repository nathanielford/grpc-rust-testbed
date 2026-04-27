# PickFirst Prototype Test Application

This is a small sample application to exercise the `pick_first` load balancer functionality implemented in the `tonic/grpc` library.

## Important Notes About Stubs

The following parts are **stub implementations** created to scaffold the prototype because the official library (`tonic/grpc`) is still in progress and exposes low-level APIs that require custom integration:

- **`src/bin/server.rs`**: The `MyTcpListener` and dummy streams are stubs that wrap `tokio::net::TcpListener` to feed raw calls into the official library's `Server::serve()` method.
- **`src/bin/client.rs`**: The client uses a manual loop over TCP connections to simulate the "pick first" failover behavior, as a high-level generic client was not readily available in the official library without using stubs.

These stubs allow us to faithfully reproduce and observe the load balancer's behavior in a simulated network environment.

## Steps to Run the Prototype

### Setup
Ensure the `PROTOC` environment variable is set to the local version 34.0, or that the `.cargo/config.toml` file is in place to handle it automatically.

### Running the Servers

Run multiple instances of the server on different ports.

In Terminal 1:
```bash
cargo run --bin server 50051
```

In Terminal 2:
```bash
cargo run --bin server 50052
```

### Running the Client

Run the client in Terminal 3:
```bash
cargo run --bin client
```

### Exercising Failover

1. Start both servers on ports 50051 and 50052.
2. Start the client and observe it connecting to the first server (50051).
3. Stop the first server (Ctrl+C in Terminal 1).
4. Run the client again and observe that it fails to connect to 50051, and then **automatically failovers** to connect to 50052!
