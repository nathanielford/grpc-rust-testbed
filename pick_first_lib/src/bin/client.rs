use grpc::client::load_balancing::{
    ChannelController, LbPolicy, LbPolicyBuilder, LbPolicyOptions, Picker, PickResult,
    Subchannel, SubchannelState, WorkScheduler, LbState,
};
use grpc::client::name_resolution::{Address, Endpoint, ResolverUpdate};
use grpc::client::ConnectivityState;
use grpc::core::RequestHeaders;
use grpc::byte_str::ByteStr;

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

// --- 1. Mock Work Scheduler ---
// The LB policy uses this to schedule async work. For our test, we don't need
// advanced scheduling, so it's a no-op.
struct MockWorkScheduler;
impl WorkScheduler for MockWorkScheduler {
    fn schedule_work(&self) {}
}

// --- 2. Mock Subchannel ---
// Wraps an actual Tokio TCP Stream.
#[derive(Clone)]
struct MockSubchannel {
    address: Address,
    stream: Arc<tokio::sync::Mutex<Option<TcpStream>>>,
}

impl MockSubchannel {
    fn new(address: Address) -> Self {
        Self {
            address,
            stream: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    async fn connect_tcp(&self) -> Result<(), String> {
        let addr_str = self.address.address.to_string();
        println!("  [Network] Dialing {}...", addr_str);
        match TcpStream::connect(&addr_str).await {
            Ok(stream) => {
                println!("  [Network] Connected to {}", addr_str);
                *self.stream.lock().await = Some(stream);
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    async fn disconnect_tcp(&self) {
        println!("  [Network] Disconnecting {}...", self.address.address.to_string());
        *self.stream.lock().await = None;
    }

    async fn send_message(&self, msg: &str) -> Result<String, String> {
        let mut lock = self.stream.lock().await;
        if let Some(stream) = lock.as_mut() {
            stream.write_all(msg.as_bytes()).await.map_err(|e| e.to_string())?;
            let mut buf = [0; 1024];
            let n = stream.read(&mut buf).await.map_err(|e| e.to_string())?;
            Ok(String::from_utf8_lossy(&buf[..n]).to_string())
        } else {
            Err("Not connected".to_string())
        }
    }
}

impl Subchannel for MockSubchannel {
    fn address(&self) -> Address {
        self.address.clone()
    }
    fn connect(&self) {
        // In a real implementation, this would spawn a connection attempt.
        // For deterministic testing, we drive the connections from the main loop.
        println!("  [LB Policy] Requested connection to: {}", self.address.address);
    }
}

// --- 3. Mock Channel Controller ---
// Bridges the LB policy with the subchannels and stores the active Picker.
struct MockChannelController {
    picker: Arc<Mutex<Option<Arc<dyn Picker>>>>,
    subchannels_map: Arc<Mutex<HashMap<String, Arc<MockSubchannel>>>>,
}

impl ChannelController for MockChannelController {
    fn new_subchannel(&mut self, address: &Address) -> (Arc<dyn Subchannel>, SubchannelState) {
        let addr_str = address.address.to_string();
        println!("  [Controller] Creating subchannel for {}", addr_str);
        
        let sc = Arc::new(MockSubchannel::new(address.clone()));
        self.subchannels_map.lock().insert(addr_str, sc.clone());

        (sc, SubchannelState {
            connectivity_state: ConnectivityState::Idle,
            last_connection_error: None,
        })
    }

    fn update_picker(&mut self, state: LbState) {
        println!("  [Controller] Picker updated. State: {:?}", state.connectivity_state);
        *self.picker.lock() = Some(state.picker);
    }

    fn request_resolution(&mut self) {
        println!("  [Controller] Re-resolution requested.");
    }
}

// --- 4. The Testbed Execution ---
#[tokio::main]
async fn main() {
    println!("=== Pick-First Load Balancer Testbed ===");

    // 1. Setup the Policy environment
    let work_scheduler = Arc::new(MockWorkScheduler);
    let runtime = grpc::rt::default_runtime();
    
    // We import the global registry implicitly, but we can just instantiate PickFirst builder directly.
    // In this codebase, `PickFirstBuilder` might be crate-private, so we rely on the global registry or LbPolicyBuilder.
    // Since it's in the same workspace and we want to test it, we assume `grpc::client::load_balancing::pick_first::PickFirstBuilder` is accessible.
    // If it's not public, we use the registry.
    let builder = grpc::client::load_balancing::GLOBAL_LB_REGISTRY.get_builder("pick_first").expect("PickFirst not registered");

    let mut policy = builder.build(LbPolicyOptions {
        work_scheduler: work_scheduler.clone(),
        runtime,
    });

    let picker_ref = Arc::new(Mutex::new(None));
    let subchannels_map = Arc::new(Mutex::new(HashMap::new()));

    let mut controller = MockChannelController {
        picker: picker_ref.clone(),
        subchannels_map: subchannels_map.clone(),
    };

    // 2. Feed the endpoints to the Policy
    println!("\n--- Step 1: Initial Resolver Update ---");
    let endpoints = vec![
        Endpoint {
            addresses: vec![Address { address: ByteStr::from("127.0.0.1:50051"), ..Default::default() }],
            ..Default::default()
        },
        Endpoint {
            addresses: vec![Address { address: ByteStr::from("127.0.0.1:50052"), ..Default::default() }],
            ..Default::default()
        },
    ];

    policy.resolver_update(
        ResolverUpdate { endpoints: Ok(endpoints), ..Default::default() },
        None,
        &mut controller,
    ).unwrap();

    // The policy should have created subchannels and requested connection to the first one (50051).
    let sc_50051 = subchannels_map.lock().get("127.0.0.1:50051").unwrap().clone();

    // 3. Simulate successful connection to 50051
    println!("\n--- Step 2: Connecting to Primary (50051) ---");
    sc_50051.connect_tcp().await.expect("Server 50051 must be running");
    
    // Notify policy of success
    policy.subchannel_update(
        sc_50051.clone() as Arc<dyn Subchannel>,
        &SubchannelState {
            connectivity_state: ConnectivityState::Ready,
            last_connection_error: None,
        },
        &mut controller,
    );

    // 4. Use the Picker to send a message
    println!("\n--- Step 3: Validating Primary Connection ---");
    let current_picker = picker_ref.lock().as_ref().unwrap().clone();
    match current_picker.pick(&RequestHeaders::default()) {
        PickResult::Pick(pick) => {
            let addr_str = pick.subchannel.address().address.to_string();
            println!("  [Client] Picker selected: {}", addr_str);
            
            let active_sc = subchannels_map.lock().get(&addr_str).unwrap().clone();
            let resp = active_sc.send_message("Hello Server!").await.unwrap();
            println!("  [Client] Server response: {}", resp);
        },
        _ => panic!("Picker did not return a subchannel!"),
    }

    // 5. Failover Test
    println!("\n--- Step 4: Simulating Primary Failure (Failover to 50052) ---");
    sc_50051.disconnect_tcp().await;
    
    // Notify policy of failure
    policy.subchannel_update(
        sc_50051.clone() as Arc<dyn Subchannel>,
        &SubchannelState {
            connectivity_state: ConnectivityState::TransientFailure,
            last_connection_error: Some("Connection reset".to_string()),
        },
        &mut controller,
    );

    // Policy should automatically try the next address (50052).
    let sc_50052 = subchannels_map.lock().get("127.0.0.1:50052").unwrap().clone();
    sc_50052.connect_tcp().await.expect("Server 50052 must be running");

    policy.subchannel_update(
        sc_50052.clone() as Arc<dyn Subchannel>,
        &SubchannelState {
            connectivity_state: ConnectivityState::Ready,
            last_connection_error: None,
        },
        &mut controller,
    );

    // 6. Use the new Picker
    println!("\n--- Step 5: Validating Failover Connection ---");
    let new_picker = picker_ref.lock().as_ref().unwrap().clone();
    match new_picker.pick(&RequestHeaders::default()) {
        PickResult::Pick(pick) => {
            let addr_str = pick.subchannel.address().address.to_string();
            println!("  [Client] Picker selected: {}", addr_str);
            
            let active_sc = subchannels_map.lock().get(&addr_str).unwrap().clone();
            let resp = active_sc.send_message("Hello Failover Server!").await.unwrap();
            println!("  [Client] Server response: {}", resp);
        },
        _ => panic!("Failover Picker did not return a subchannel!"),
    }

    println!("\n=== Test Complete: Load Balancer successfully failed over. ===");
}
