use grpc::core::{SendMessage, RecvMessage};
use bytes::{Buf, Bytes};
use tokio::net::TcpStream;
use tokio::io::AsyncWriteExt;

// Define MockMessage here as well
pub struct MockMessage {
    pub data: String,
}

impl SendMessage for MockMessage {
    fn encode(&self) -> Result<Box<dyn Buf + Send + Sync>, String> {
        let bytes = Bytes::from(self.data.clone());
        Ok(Box::new(bytes))
    }
}

impl RecvMessage for MockMessage {
    fn decode(&mut self, data: &mut dyn Buf) -> Result<(), String> {
        let mut bytes = vec![0; data.remaining()];
        data.copy_to_slice(&mut bytes);
        self.data = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("Client connecting to servers...");

    // For testing load balancer failover, we need to connect to multiple addresses!
    // This is a stub client that connects to a hardcoded address to show connection.
    
    let addrs = vec!["127.0.0.1:50051", "127.0.0.1:50052"];
    let mut connected = false;

    for addr in addrs {
        println!("Trying to connect to {}...", addr);
        match TcpStream::connect(addr).await {
            Ok(mut stream) => {
                println!("Successfully connected to {}", addr);
                
                // Send dummy message to trigger server handler
                let msg = "Hello from stub client!".as_bytes();
                let _ = stream.write_all(msg).await;
                println!("Sent dummy message.");
                connected = true;
                break; // Success, stop trying others
            }
            Err(e) => {
                println!("Failed to connect to {}: {:?}", addr, e);
            }
        }
    }

    if !connected {
        println!("Exhausted all addresses. Connection failed.");
    }

    Ok(())
}
