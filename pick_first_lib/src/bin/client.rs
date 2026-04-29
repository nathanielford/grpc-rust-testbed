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
struct MockWorkScheduler;
impl WorkScheduler for MockWorkScheduler {
    fn schedule_work(&self) {}
}

// --- 2. Mock Subchannel (RAW TCP) ---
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
        println!("  [LB Policy] Requested connection to: {}", self.address.address);
    }
}

// --- 3. Mock Channel Controller ---
struct MockChannelController {
    picker: Arc<Mutex<Option<Arc<dyn Picker>>>>,
    subchannels_map: Arc<Mutex<HashMap<String, Arc<MockSubchannel>>>>,
}

impl ChannelController for MockChannelController {
    fn new_subchannel(&mut self, address: &Address) -> (Arc<dyn Subchannel>, SubchannelState) {
        let addr_str = address.address.to_string();
        let sc = Arc::new(MockSubchannel::new(address.clone()));
        self.subchannels_map.lock().insert(addr_str, sc.clone());

        (sc, SubchannelState {
            connectivity_state: ConnectivityState::Idle,
            last_connection_error: None,
        })
    }

    fn update_picker(&mut self, state: LbState) {
        *self.picker.lock() = Some(state.picker);
    }

    fn request_resolution(&mut self) {
        println!("  [Controller] Re-resolution requested.");
    }
}

// --- 4. The Testbed Execution ---
#[tokio::main]
async fn main() {
    println!("=== Pick-First LB Testbed (Manual Component Wiring) ===");

    let work_scheduler = Arc::new(MockWorkScheduler);
    let runtime = grpc::rt::default_runtime();
    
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

    // Step 1: Resolver Update (Feed 55051 and 55052)
    let endpoints = vec![
        Endpoint { addresses: vec![Address { address: ByteStr::from("127.0.0.1:55051"), ..Default::default() }], ..Default::default() },
        Endpoint { addresses: vec![Address { address: ByteStr::from("127.0.0.1:55052"), ..Default::default() }], ..Default::default() },
    ];

    policy.resolver_update(ResolverUpdate { endpoints: Ok(endpoints), ..Default::default() }, None, &mut controller).unwrap();

    // Step 2: Connect to Primary
    let sc_55051 = subchannels_map.lock().get("127.0.0.1:55051").unwrap().clone();
    sc_55051.connect_tcp().await.expect("Server 55051 must be running");
    
    policy.subchannel_update(
        sc_55051.clone() as Arc<dyn Subchannel>,
        &SubchannelState { connectivity_state: ConnectivityState::Ready, last_connection_error: None },
        &mut controller,
    );

    // Step 3: Verify Primary
    let current_picker = picker_ref.lock().as_ref().unwrap().clone();
    match current_picker.pick(&RequestHeaders::default()) {
        PickResult::Pick(pick) => {
            let addr = pick.subchannel.address().address.to_string();
            let active_sc = subchannels_map.lock().get(&addr).unwrap().clone();
            let resp = active_sc.send_message("Hello Server!").await.unwrap();
            println!("  [Client] Server response: {}", resp);
        },
        _ => panic!("No subchannel picked"),
    }

    // Step 4: Simulate Failure
    println!("--- Simulating Primary Failure ---");
    sc_55051.disconnect_tcp().await;
    
    policy.subchannel_update(
        sc_55051.clone() as Arc<dyn Subchannel>,
        &SubchannelState { connectivity_state: ConnectivityState::TransientFailure, last_connection_error: Some("Reset".to_string()) },
        &mut controller,
    );

    // Step 5: Verify Failover
    let sc_55052 = subchannels_map.lock().get("127.0.0.1:55052").unwrap().clone();
    sc_55052.connect_tcp().await.expect("Server 55052 must be running");

    policy.subchannel_update(
        sc_55052.clone() as Arc<dyn Subchannel>,
        &SubchannelState { connectivity_state: ConnectivityState::Ready, last_connection_error: None },
        &mut controller,
    );

    let new_picker = picker_ref.lock().as_ref().unwrap().clone();
    match new_picker.pick(&RequestHeaders::default()) {
        PickResult::Pick(pick) => {
            let addr = pick.subchannel.address().address.to_string();
            let active_sc = subchannels_map.lock().get(&addr).unwrap().clone();
            let resp = active_sc.send_message("Hello Failover Server!").await.unwrap();
            println!("  [Client] Server response: {}", resp);
        },
        _ => panic!("Failover failed"),
    }
}
