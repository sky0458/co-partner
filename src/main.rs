#![forbid(unsafe_code)]
#[tokio::main]
async fn main() {
    if let Err(message) = co_partner::start().await {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
