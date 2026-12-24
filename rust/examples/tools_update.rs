//! Run the yt-dlp/Deno update check now, in the library given by REELSTOW_HOME.
//!   $env:REELSTOW_HOME = "C:\temp\rs"; cargo run --release --example tools_update

fn main() -> anyhow::Result<()> {
    let result = rust_lib_reelstow::engine::tools::auto_update(0, &|p| {
        if p.stage != "download" {
            println!("{} {} {}", p.tool, p.stage, p.message.unwrap_or_default());
        }
    })?;
    println!("updated: {result:?}");
    Ok(())
}
