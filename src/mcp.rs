use anyhow::Result;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    schemars, tool, tool_handler, tool_router,
};
use serde::Deserialize;

use crate::man::ManIndex;

pub struct ManMcp {
    index: ManIndex,
}

impl ManMcp {
    pub async fn new(index: ManIndex) -> Result<Self> {
        Ok(Self { index })
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchRequest {
    /// Keyword to pass to `man -k`. The keyword is lowercased first.
    pub query: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DescribeRequest {
    /// Manual page name to pass to `man`, such as `git`.
    pub name: String,
}

#[tool_handler(
    name = "man-mcp",
    instructions = "Use this server to find local command-line tools and read their manual pages before choosing a command or its flags. Use search with a task keyword or command name to find candidate manual pages; it runs `man -k`. Use describe with a manual page name to read the full page; it runs `man`. Results come from the manual pages installed in the server's environment. This server does not execute the commands it finds."
)]
impl rmcp::ServerHandler for ManMcp {}

#[tool_router]
impl ManMcp {
    #[tool(
        description = "Search manual page names and short descriptions with `man -k`; returns one result per matching page"
    )]
    pub async fn search(&self, Parameters(request): Parameters<SearchRequest>) -> CallToolResult {
        let response = self.index.search(request.query).await;

        match response {
            Ok(response) => CallToolResult::success(
                response
                    .into_iter()
                    .map(|point| {
                        ContentBlock::text(format!(
                            "{} - {}",
                            point.get("name"),
                            point.get("description")
                        ))
                    })
                    .collect(),
            ),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
        }
    }

    #[tool(description = "Get the full manual page for a name with `man`")]
    pub async fn describe(
        &self,
        Parameters(request): Parameters<DescribeRequest>,
    ) -> CallToolResult {
        match self.index.describe(request.name).await {
            Ok(o) => CallToolResult::success(vec![ContentBlock::text(o)]),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
        }
    }
}
