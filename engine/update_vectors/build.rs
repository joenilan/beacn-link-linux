// The source as it is, without the file's own heading, which `include!` refuses.
fn main() {
    let from = "../../app-gpui/src/updates.rs";
    println!("cargo::rerun-if-changed={from}");
    let text = std::fs::read_to_string(from).unwrap();
    let body: Vec<&str> = text.lines().skip_while(|l| l.starts_with("//!")).collect();
    std::fs::write(format!("{}/updates.rs", std::env::var("OUT_DIR").unwrap()), body.join("\n")).unwrap();
}
