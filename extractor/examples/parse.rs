//! `cargo run --example parse -- <prefs-js|static-yaml|static-h> <file>`
use browser_flags::model::Format;
use browser_flags::parse::parse;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [format, path] = args.as_slice() else {
        eprintln!("usage: parse <prefs-js|static-yaml|static-h> <file>");
        std::process::exit(2);
    };
    let format: Format = format.parse().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let bytes = std::fs::read(path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(1);
    });
    let out = parse(format, &String::from_utf8_lossy(&bytes));
    println!(
        "{}",
        serde_json::to_string_pretty(&out.prefs).unwrap_or_default()
    );
    for w in &out.warnings {
        eprintln!("warning: {w}");
    }
    eprintln!("{} prefs, {} warnings", out.prefs.len(), out.warnings.len());
}
