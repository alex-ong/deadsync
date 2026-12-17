//! Export Simply Love menu screenshots.
#[path = "menus/export_menus.rs"]
mod export_menus;
#[path = "export_support.rs"]
mod export_support;

use export_support::Result;

const HELP: &str = "\
Export Simply Love menu screenshots.

cargo run -p deadsync-theme-simply-love --example export_screenshot -- [OPTIONS]

  --preset NAME  Select a preset; repeat to select several (default: all)
  --help         Show this help

Available presets: vga, svga, xga, 5-4, square, 16-10, 720p, ultrawide,
uwqhd, portrait-9-16, portrait-10-16.";
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("menus" | "export_menus") => {
            args.remove(0);
        }
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some(argument) if !argument.starts_with('-') => {
            return Err(format!("unknown mode '{argument}'; use --help").into());
        }
        _ => {}
    }
    export_menus::run(args)
}
