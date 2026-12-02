//! The client binary. Everything lives in the library (`lib.rs`), so tests and tools can build
//! the same app.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    iwbtg_client::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    iwbtg_client::run_web();
}
