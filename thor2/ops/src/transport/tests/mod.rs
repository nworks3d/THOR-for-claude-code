use super::*;
use thor_core::event_store::EventKind;

mod capture_inbox;
mod shipping;

async fn start_test_receiver(replica: Arc<Mutex<EventStore>>, token: &str) -> (String, tokio::task::JoinHandle<()>) {
    let app = receiver_router(replica, token.to_string(), None);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), handle)
}
