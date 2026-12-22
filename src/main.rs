use anyhow::Result;
use clap::{Parser, Subcommand};
use openwrt_devices::{catalog, export, sync};

#[derive(Parser)]
#[command(name = "openwrt-devices", about = "OpenWrt active hardware catalog builder")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Shallow clone and sync OpenWrt repos, versions.json, and toh.json
    Sync { #[arg(long)] check_only: bool, #[arg(long)] force: bool },
    /// Build openwrt_devices.json (and openwrt_devices.html unless --no-html)
    Build { #[arg(long)] no_html: bool },
    /// Embed openwrt_devices.json into template.html to generate openwrt_devices.html
    Export {
        #[arg(default_value = "openwrt_devices.json")] input: String,
        #[arg(default_value = "openwrt_devices.html")] output: String,
        #[arg(long, default_value = "template.html")] template: String,
    },
    /// Run full pipeline: sync -> build -> export
    All { #[arg(long)] skip_sync: bool, #[arg(long)] force: bool },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Commands::Sync { check_only, force } => {
            if !sync::sync_all(check_only, force)? {
                std::process::exit(1);
            }
        }
        Commands::Build { no_html } => {
            let json_str = catalog::build_and_write_catalog()?;
            if !no_html {
                export::generate_html_from_json_str(&json_str, "openwrt_devices.html", "template.html")?;
            }
        }
        Commands::Export { input, output, template } => {
            export::generate_html_from_file(&input, &output, &template)?;
        }
        Commands::All { skip_sync, force } => {
            if !skip_sync && !sync::sync_all(false, force)? {
                std::process::exit(1);
            }
            let json_str = catalog::build_and_write_catalog()?;
            export::generate_html_from_json_str(&json_str, "openwrt_devices.html", "template.html")?;
            println!("\n✨ All build steps completed successfully!");
        }
    }
    Ok(())
}
