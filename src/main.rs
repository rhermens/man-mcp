use anyhow::Ok;
use clap::Parser;
use man_mcp::{Inventory, SearchRequest, cli::CliArgs};
use rmcp::{ServiceExt, handler::server::wrapper::Parameters, transport::stdio};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = CliArgs::parse();
    let service = Inventory::new().await?;

    match args.command {
        man_mcp::cli::Command::Serve => {
            let server = service.serve(stdio()).await?;
            server.waiting().await?;
        }
        man_mcp::cli::Command::Query { search } => {
            let res = service
                .search(Parameters(SearchRequest { query: search }))
                .await;
            println!("{:?}", res);
        }
    }
    Ok(())
}
