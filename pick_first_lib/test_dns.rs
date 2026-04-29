use std::net::ToSocketAddrs;
fn main() {
    let addrs: Vec<_> = "localhost:50051".to_socket_addrs().unwrap().collect();
    println!("{:?}", addrs);
}
