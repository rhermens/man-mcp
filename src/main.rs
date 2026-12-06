use anyhow::Ok;
use clap::Parser;
use man_mcp::{cli::CliArgs, man::ManIndex, mcp::ManMcp};
use rmcp::{ServiceExt, transport::stdio};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = CliArgs::parse();
    let index = ManIndex::new();

    match args.command {
        man_mcp::cli::Command::Serve => {
            let service = ManMcp::new(index).await?;
            let server = service.serve(stdio()).await?;
            server.waiting().await?;
        }
        man_mcp::cli::Command::Query { search } => {
            let res = index.search(search).await?;
            for item in res {
                println!("{} - {}", item.name, item.description);
            }
        }
        man_mcp::cli::Command::Describe { query } => {
            let res = index.describe(query).await?;
            println!("{}", res);
        }
    }
    Ok(())
}
