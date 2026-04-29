use tokio::net::TcpListener;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn run_server(port: u16) -> std::io::Result<()> {
    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr).await?;
    println!("Backend server listening on {}", addr);

    loop {
        let (mut socket, peer) = listener.accept().await?;
        println!("[Port {}] Accepted connection from {}", port, peer);

        tokio::spawn(async move {
            let mut buf = [0; 1024];

            // Read data from the client
            match socket.read(&mut buf).await {
                Ok(0) => return, // connection closed
                Ok(n) => {
                    println!("[Port {}] Received {} bytes: {:?}", port, n, String::from_utf8_lossy(&buf[..n]));
                    
                    // Respond with a pong message that identifies which backend this is
                    let response = format!("PONG from {}", port);
                    if let Err(e) = socket.write_all(response.as_bytes()).await {
                        eprintln!("[Port {}] Failed to send response: {:?}", port, e);
                    }
                }
                Err(e) => {
                    eprintln!("[Port {}] Error reading from socket: {:?}", port, e);
                }
            }
        });
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("Starting mock backend servers...");

    // Spawn server on port 50051
    let server1 = tokio::spawn(run_server(50051));

    // Spawn server on port 50052
    let server2 = tokio::spawn(run_server(50052));

    // Wait for both (they loop infinitely)
    let _ = tokio::try_join!(server1, server2)?;

    Ok(())
}
