//! MCP server entry point.

use crate::cli::ServeArgs;
use rmcp::ServiceExt;
use server::RipseekServer;
use std::path::Path;

pub mod bridge;
pub mod cache;
pub mod instructions;
pub mod params;
pub mod paths;
pub mod server;

/// Run the native MCP stdio server.
pub fn run(args: ServeArgs) -> Result<i32, String> {
    if !args.mcp {
        return Err(
            "serve requires --mcp to select the Model Context Protocol stdio server".to_string(),
        );
    }
    let workspace = paths::Workspace::new(&args.root)?;
    let root = workspace.root().to_path_buf();
    std::env::set_current_dir(&root).map_err(|err| {
        format!(
            "failed to switch to workspace root {}: {err}",
            root.display()
        )
    })?;
    let server = RipseekServer::new(Path::new(&root))?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ripseek-mcp-async")
        .enable_all()
        .build()
        .map_err(|err| format!("failed to start async runtime: {err}"))?;

    runtime.block_on(async move {
        let transport = rmcp::transport::stdio();
        let service = server
            .serve(transport)
            .await
            .map_err(|err| format!("failed to initialize MCP server: {err}"))?;
        service
            .waiting()
            .await
            .map_err(|err| format!("MCP server task failed: {err}"))?;
        Ok::<(), String>(())
    })?;
    Ok(0)
}
