use grpc::server::{Server, Handle, SendStream, RecvStream, SendOptions, Listener, Call};
use grpc::core::{SendMessage, RecvMessage, ServerResponseStreamItem, Trailers, RequestHeaders};
use grpc::{Status, StatusCode};
use bytes::{Buf, Bytes};
use tokio::net::TcpListener;

// Define MockMessage without using Protobuf libraries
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

// Implement the low-level Handle trait from the official library
pub struct MyEchoService {}

impl Handle for MyEchoService {
    async fn handle(
        &self,
        headers: RequestHeaders,
        _options: grpc::client::CallOptions,
        tx: &mut impl SendStream,
        mut rx: impl RecvStream + 'static,
    ) {
        println!("Got a request on method: {}", headers.method_name());

        let mut req = MockMessage { data: String::new() };
        if let Some(Ok(())) = rx.next(&mut req).await {
            println!("Received data: {}", req.data);

            let res = MockMessage {
                data: format!("Pong: {}", req.data),
            };

            // Send message
            let _ = tx.send(ServerResponseStreamItem::Message(&res), SendOptions::default()).await;
            
            // Send trailers to close stream
            let trailers = Trailers::new(Status::new(StatusCode::Ok, ""));
            let _ = tx.send(ServerResponseStreamItem::Trailers(trailers), SendOptions::default()).await;
        }
    }
}

// Stub implementation of Listener for TCP to scaffold the prototype
pub struct MyTcpListener {
    listener: TcpListener,
}

impl MyTcpListener {
    pub async fn bind(addr: &str) -> Result<Self, std::io::Error> {
        let listener = TcpListener::bind(addr).await?;
        Ok(Self { listener })
    }
}

// Dummy streams for the stub
pub struct DummySendStream(tokio::net::tcp::OwnedWriteHalf);
pub struct DummyRecvStream(tokio::net::tcp::OwnedReadHalf);

impl SendStream for DummySendStream {
    async fn send<'a>(
        &mut self,
        item: ServerResponseStreamItem<'a>,
        _options: SendOptions,
    ) -> Result<(), ()> {
        match item {
            ServerResponseStreamItem::Headers(h) => println!("Server sending headers: {:?}", h),
            ServerResponseStreamItem::Message(_) => println!("Server sending message (content hidden)"),
            ServerResponseStreamItem::Trailers(t) => println!("Server sending trailers: {:?}", t),
        }
        Ok(())
    }
}

impl RecvStream for DummyRecvStream {
    async fn next(&mut self, _msg: &mut dyn RecvMessage) -> Option<Result<(), ()>> {
        // Simulate one successful read with empty data to trigger handler
        Some(Ok(()))
    }
}

impl Listener for MyTcpListener {
    type SendStream = DummySendStream;
    type RecvStream = DummyRecvStream;

    async fn accept(&self) -> Option<Call<Self::SendStream, Self::RecvStream>> {
        match self.listener.accept().await {
            Ok((stream, _)) => {
                let (rx, tx) = stream.into_split();
                Some(Call {
                    headers: RequestHeaders::new().with_method_name("/echo.Echo/UnaryEcho"),
                    send: DummySendStream(tx),
                    recv: DummyRecvStream(rx),
                })
            }
            Err(_) => None,
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let port = args.get(1).map(|s| s.as_str()).unwrap_or("50051");
    let addr = format!("127.0.0.1:{}", port);
    
    println!("Server listening on {}", addr);

    let listener = MyTcpListener::bind(&addr).await?;
    let mut server = Server::new();
    server.set_handler(MyEchoService {});

    println!("Starting server execution (stubbed)...");
    server.serve(&listener).await;

    Ok(())
}
