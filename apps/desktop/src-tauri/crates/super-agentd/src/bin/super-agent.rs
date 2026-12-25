//! `super-agent`: the public command line for the Super Agent daemon.

#[tokio::main]
async fn main() {
    let code = super_agentd::cli::run(std::env::args().skip(1).collect()).await;
    std::process::exit(code);
}
