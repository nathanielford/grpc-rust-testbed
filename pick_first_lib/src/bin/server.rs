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

            match socket.read(&mut buf).await {
                Ok(0) => return,
                Ok(n) => {
                    println!("[Port {}] Received {} bytes: {:?}", port, n, String::from_utf8_lossy(&buf[..n]));
                    
                    let response = format!("PONG from {}", port);
                    let _ = socket.write_all(response.as_bytes()).await;
                }
                Err(_) => {}
            }
        });
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("Starting mock backend servers (RAW TCP)...");

    let server1 = tokio::spawn(run_server(55051));
    let server2 = tokio::spawn(run_server(55052));

    let _ = tokio::try_join!(server1, server2)?;

    Ok(())
}
